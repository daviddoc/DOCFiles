//! Arrastrar y soltar en Windows con OLE. Se registra un destino propio en lugar del de winit, que no da la posicion ni entiende las
//! imagenes de un navegador.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawWindowHandle};
use windows::core::{implement, w, Ref, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, POINTL, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED, TYMED_HGLOBAL, TYMED_ISTREAM};
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GMEM_MOVEABLE, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleFlushClipboard, OleGetClipboard, OleInitialize, OleSetClipboard, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_DIB, CF_HDROP, CF_UNICODETEXT, DROPEFFECT,
    DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, DragQueryFileW, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, FILEGROUPDESCRIPTORW, HDROP,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONUP};

use crate::dnd::{dib_to_png, to_uri, Clip, Ev, URI};

pub struct Dnd {
    hwnd: HWND,
    tx: Sender<Ev>,
    wake: Arc<dyn Fn()>,
    /// Lo ultimo que hemos puesto en el portapapeles.
    clip: std::cell::Cell<Option<u32>>,
    pub rx: Receiver<Ev>,
}

impl Dnd {
    pub fn new(win: &(impl HasDisplayHandle + HasWindowHandle), wake: impl Fn() + Send + 'static) -> std::result::Result<Self, String> {
        let RawWindowHandle::Win32(h) = win.window_handle().map_err(|e| e.to_string())?.as_raw() else {
            return Err("la ventana no es de Windows".into());
        };
        let hwnd = HWND(h.hwnd.get() as *mut _);
        let (tx, rx) = std::sync::mpsc::channel();
        let wake: Arc<dyn Fn()> = Arc::new(wake);
        let target: IDropTarget = Target { hwnd, tx: tx.clone(), wake: wake.clone(), ok: AtomicBool::new(false) }.into();
        // SAFETY: se llama en el hilo de la ventana, que es el que atiende sus mensajes.
        unsafe {
            OleInitialize(None).map_err(|e| e.message())?;
            let _ = RevokeDragDrop(hwnd);
            RegisterDragDrop(hwnd, &target).map_err(|e| e.message())?;
        }
        Ok(Self { hwnd, tx, wake, clip: Default::default(), rx })
    }

    pub fn start(&self, paths: &[PathBuf]) {
        let r = unsafe { self.drag(paths) };
        // OLE se queda con el «boton soltado»: sin el, winit cree que sigue pulsado y no libera el raton nunca mas.
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_LBUTTONUP, WPARAM(0), LPARAM(0));
        }
        let _ = self.tx.send(match r {
            Ok(e) => Ev::SourceEnd(e != DROPEFFECT_NONE),
            Err(e) => Ev::DropFailed(e.message()),
        });
        (self.wake)();
    }

    pub fn copy(&self, c: Clip) {
        let r = match c {
            Clip::Files { paths, cut } => unsafe {
                files(&paths, if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY }).and_then(|d| {
                    OleSetClipboard(&d)?;
                    self.clip.set(Some(GetClipboardSequenceNumber()));
                    Ok(())
                })
            },
            Clip::Text(s) => unsafe { self.copy_text(&s) },
        };
        if let Err(e) = r {
            let _ = self.tx.send(Ev::DropFailed(format!("portapapeles: {}", e.message())));
        }
    }

    unsafe fn copy_text(&self, s: &str) -> Result<()> {
        let wide: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_ne_bytes).collect();
        let h = global(&wide)?;
        OpenClipboard(Some(self.hwnd))?;
        // Al ponerlo, la memoria pasa a ser del sistema.
        let r = EmptyClipboard().and_then(|()| SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(h.0))));
        let _ = CloseClipboard();
        r.map(|_| ())
    }

    pub fn forget(&self) {
        if let Some(d) = self.clip.take() {
            unsafe {
                // Solo si sigue siendo lo nuestro: vaciar lo que ha copiado otro programa seria perderlo.
                if GetClipboardSequenceNumber() == d {
                    let _ = OleSetClipboard(None);
                }
            }
        }
    }

    pub fn paste(&self) {
        let got = unsafe {
            OleGetClipboard().and_then(|d| {
                let cut = bytes(&d, format(custom(w!("Preferred DropEffect")), -1, TYMED_HGLOBAL)).is_ok_and(|b| b.first().is_some_and(|b| b & DROPEFFECT_MOVE.0 as u8 != 0));
                read(&d, true).map(|v| (v, cut))
            })
        };
        match got {
            Ok((v, cut)) if !v.is_empty() => v.into_iter().for_each(|(mime, data)| drop(self.tx.send(Ev::Paste { mime, data, cut }))),
            _ => drop(self.tx.send(Ev::PasteEmpty)),
        }
        (self.wake)();
    }

    unsafe fn drag(&self, paths: &[PathBuf]) -> Result<DROPEFFECT> {
        // Se admite mover, pero se pide copiar: sin eso, el Explorador mueve sin preguntar cuando el disco es el mismo.
        // Sin origen propio, el Explorador pone el suyo y dibuja la imagen del arrastre.
        SHDoDragDrop(Some(self.hwnd), &files(paths, DROPEFFECT_COPY)?, None, DROPEFFECT_COPY | DROPEFFECT_MOVE)
    }
}

/// Memoria del sistema con estos datos.
unsafe fn global(b: &[u8]) -> Result<HGLOBAL> {
    let h = GlobalAlloc(GMEM_MOVEABLE, b.len())?;
    let p = GlobalLock(h);
    if p.is_null() {
        return Err(windows::core::Error::from_thread());
    }
    std::ptr::copy_nonoverlapping(b.as_ptr(), p.cast(), b.len());
    let _ = GlobalUnlock(h);
    Ok(h)
}

/// Un objeto del Explorador con estos archivos y la operacion preferida.
unsafe fn files(paths: &[PathBuf], prefer: DROPEFFECT) -> Result<IDataObject> {
    let ids: Vec<*mut ITEMIDLIST> = paths.iter().map(|p| ILCreateFromPathW(&HSTRING::from(p.as_path()))).filter(|p| !p.is_null()).collect();
    let list: Vec<*const ITEMIDLIST> = ids.iter().map(|p| p.cast_const()).collect();
    let r = SHCreateShellItemArrayFromIDLists(&list).and_then(|a| a.BindToHandler::<_, IDataObject>(None, &BHID_DataObject));
    for i in ids {
        ILFree(Some(i));
    }
    let d = r?;
    let m = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: global(&prefer.0.to_ne_bytes())? }, pUnkForRelease: Default::default() };
    // Con `true`, la memoria pasa a ser del objeto.
    d.SetData(&format(custom(w!("Preferred DropEffect")), -1, TYMED_HGLOBAL), &m, true)?;
    Ok(d)
}

impl Dnd {
    pub fn close(&self) {
        unsafe {
            let _ = RevokeDragDrop(self.hwnd);
            // Lo copiado sigue disponible al cerrar el programa.
            let _ = OleFlushClipboard();
        }
    }
}

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    tx: Sender<Ev>,
    wake: Arc<dyn Fn()>,
    ok: AtomicBool,
}

impl Target {
    fn send(&self, e: Ev) {
        let _ = self.tx.send(e);
        (self.wake)();
    }
    fn at(&self, p: &POINTL) -> (f32, f32) {
        let mut q = POINT { x: p.x, y: p.y };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut q);
        }
        (q.x as f32, q.y as f32)
    }
    fn effect(&self, e: *mut DROPEFFECT) {
        // SAFETY: OLE pasa siempre un puntero valido.
        unsafe { *e = if self.ok.load(Relaxed) { DROPEFFECT_COPY } else { DROPEFFECT_NONE } }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        let mimes = d.as_ref().map(kinds).unwrap_or_default();
        self.ok.store(!mimes.is_empty(), Relaxed);
        self.effect(e);
        let (x, y) = self.at(p);
        self.send(Ev::Enter { mimes, x, y });
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        self.effect(e);
        let (x, y) = self.at(p);
        self.send(Ev::Motion { x, y });
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.send(Ev::Leave);
        Ok(())
    }
    fn Drop(&self, d: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        self.effect(e);
        let (x, y) = self.at(p);
        self.send(Ev::Leave);
        let mv = if keys.contains(MK_SHIFT) { Some(true) } else if keys.contains(MK_CONTROL) { Some(false) } else { None };
        match d.as_ref().map(|d| unsafe { read(d, false) }) {
            Some(Ok(v)) if !v.is_empty() => {
                for (mime, data) in v {
                    self.send(Ev::Drop { x, y, mime, data, mv });
                }
            }
            Some(Err(e)) => self.send(Ev::DropFailed(e.message())),
            _ => self.send(Ev::DropFailed("ningún formato conocido".into())),
        }
        Ok(())
    }
}

fn format(cf: u16, index: i32, tymed: TYMED) -> FORMATETC {
    FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: index, tymed: tymed.0 as u32 }
}
fn custom(name: PCWSTR) -> u16 {
    unsafe { RegisterClipboardFormatW(name) as u16 }
}
fn has(d: &IDataObject, cf: u16) -> bool {
    unsafe { d.QueryGetData(&format(cf, -1, TYMED_HGLOBAL)).is_ok() }
}

fn kinds(d: &IDataObject) -> Vec<String> {
    let all = [(CF_HDROP.0, URI), (custom(w!("FileGroupDescriptorW")), "FileGroupDescriptorW"), (custom(w!("UniformResourceLocatorW")), "UniformResourceLocatorW"), (CF_UNICODETEXT.0, "text/plain")];
    all.iter().filter(|(c, _)| has(d, *c)).map(|(_, n)| n.to_string()).collect()
}

/// Lo soltado: una lista de rutas, los archivos de una imagen de navegador, o un texto.
unsafe fn read(d: &IDataObject, paste: bool) -> Result<Vec<(String, Vec<u8>)>> {
    if has(d, CF_HDROP.0) {
        let mut m = d.GetData(&format(CF_HDROP.0, -1, TYMED_HGLOBAL))?;
        let h = HDROP(m.u.hGlobal.0);
        let mut list = String::new();
        for i in 0..DragQueryFileW(h, u32::MAX, None) {
            let mut buf = vec![0u16; DragQueryFileW(h, i, None) as usize + 1];
            let n = DragQueryFileW(h, i, Some(&mut buf)) as usize;
            let p: std::ffi::OsString = std::os::windows::ffi::OsStringExt::from_wide(&buf[..n]);
            list += &to_uri(std::path::Path::new(&p));
            list += "\r\n";
        }
        ReleaseStgMedium(&mut m);
        return Ok(vec![(URI.into(), list.into_bytes())]);
    }
    let group = custom(w!("FileGroupDescriptorW"));
    if has(d, group) {
        let raw = bytes(d, format(group, -1, TYMED_HGLOBAL))?;
        let each = size_of::<windows::Win32::UI::Shell::FILEDESCRIPTORW>();
        let first = std::mem::offset_of!(FILEGROUPDESCRIPTORW, fgd);
        let count = raw.get(..4).map_or(0, |b| u32::from_ne_bytes(b.try_into().unwrap())).min(100);
        let mut out = Vec::new();
        for i in 0..count as usize {
            let Some(item) = raw.get(first + i * each..first + (i + 1) * each) else { break };
            // SAFETY: el trozo mide justo un FILEDESCRIPTORW, que solo tiene numeros.
            let fd: windows::Win32::UI::Shell::FILEDESCRIPTORW = std::ptr::read_unaligned(item.as_ptr().cast());
            let name = fd.cFileName;
            let name = String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(name.len())]);
            let data = bytes(d, format(custom(w!("FileContents")), i as i32, TYMED(TYMED_HGLOBAL.0 | TYMED_ISTREAM.0)))?;
            out.push((format!("application/octet-stream;name=\"{name}\""), data));
        }
        return Ok(out);
    }
    // En el portapapeles, una imagen cuenta solo si no hay texto: las hojas de calculo ofrecen las dos cosas.
    if paste && !has(d, CF_UNICODETEXT.0) {
        if let Ok(b) = bytes(d, format(custom(w!("PNG")), -1, TYMED_HGLOBAL)) {
            return Ok(vec![("image/png".into(), b)]);
        }
        if let Some(b) = bytes(d, format(CF_DIB.0, -1, TYMED_HGLOBAL)).ok().and_then(|b| dib_to_png(&b)) {
            return Ok(vec![("image/png".into(), b)]);
        }
    }
    for cf in [custom(w!("UniformResourceLocatorW")), CF_UNICODETEXT.0] {
        if has(d, cf) {
            let raw = bytes(d, format(cf, -1, TYMED_HGLOBAL))?;
            let wide: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_ne_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
            return Ok(vec![("text/plain".into(), String::from_utf16_lossy(&wide).into_bytes())]);
        }
    }
    Ok(Vec::new())
}

unsafe fn bytes(d: &IDataObject, f: FORMATETC) -> Result<Vec<u8>> {
    const MAX: usize = 256 << 20;
    let mut m = d.GetData(&f)?;
    let mut out = Vec::new();
    if m.tymed == TYMED_ISTREAM.0 as u32 {
        if let Some(s) = m.u.pstm.as_ref() {
            // Chromium entrega el flujo con el cursor al final.
            let _ = s.Seek(0, windows::Win32::System::Com::STREAM_SEEK_SET, None);
            let mut buf = vec![0u8; 65536];
            loop {
                let mut n = 0u32;
                let _ = s.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut n));
                if n == 0 || out.len() > MAX {
                    break;
                }
                out.extend_from_slice(&buf[..n as usize]);
            }
        }
    } else if m.tymed == TYMED_HGLOBAL.0 as u32 {
        let h = m.u.hGlobal;
        let p = GlobalLock(h);
        if !p.is_null() {
            out.extend_from_slice(std::slice::from_raw_parts(p.cast(), GlobalSize(h).min(MAX)));
            let _ = GlobalUnlock(h);
        }
    }
    ReleaseStgMedium(&mut m);
    Ok(out)
}
