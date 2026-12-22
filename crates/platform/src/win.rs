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
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED, TYMED_HGLOBAL, TYMED_ISTREAM};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_HDROP, CF_UNICODETEXT, DROPEFFECT,
    DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, DragQueryFileW, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, FILEGROUPDESCRIPTORW, HDROP,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONUP};

use crate::dnd::{to_uri, Ev, URI};

pub struct Dnd {
    hwnd: HWND,
    own: Arc<AtomicBool>,
    tx: Sender<Ev>,
    wake: Arc<dyn Fn()>,
    pub rx: Receiver<Ev>,
}

impl Dnd {
    pub fn new(win: &(impl HasDisplayHandle + HasWindowHandle), wake: impl Fn() + Send + 'static) -> std::result::Result<Self, String> {
        let RawWindowHandle::Win32(h) = win.window_handle().map_err(|e| e.to_string())?.as_raw() else {
            return Err("la ventana no es de Windows".into());
        };
        let hwnd = HWND(h.hwnd.get() as *mut _);
        let (tx, rx) = std::sync::mpsc::channel();
        let own = Arc::new(AtomicBool::new(false));
        let wake: Arc<dyn Fn()> = Arc::new(wake);
        let target: IDropTarget = Target { hwnd, own: own.clone(), tx: tx.clone(), wake: wake.clone(), ok: AtomicBool::new(false) }.into();
        // SAFETY: se llama en el hilo de la ventana, que es el que atiende sus mensajes.
        unsafe {
            OleInitialize(None).map_err(|e| e.message())?;
            let _ = RevokeDragDrop(hwnd);
            RegisterDragDrop(hwnd, &target).map_err(|e| e.message())?;
        }
        Ok(Self { hwnd, own, tx, wake, rx })
    }

    pub fn start(&self, paths: &[PathBuf]) {
        self.own.store(true, Relaxed);
        let r = unsafe { self.drag(paths) };
        self.own.store(false, Relaxed);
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

    unsafe fn drag(&self, paths: &[PathBuf]) -> Result<DROPEFFECT> {
        let ids: Vec<*mut ITEMIDLIST> = paths.iter().map(|p| ILCreateFromPathW(&HSTRING::from(p.as_path()))).filter(|p| !p.is_null()).collect();
        let list: Vec<*const ITEMIDLIST> = ids.iter().map(|p| p.cast_const()).collect();
        let r = SHCreateShellItemArrayFromIDLists(&list)
            .and_then(|a| a.BindToHandler::<_, IDataObject>(None, &BHID_DataObject))
            // Solo copiar: con «mover» permitido, el Explorador mueve sin preguntar cuando el disco es el mismo.
            // Sin origen propio, el Explorador pone el suyo y dibuja la imagen del arrastre.
            .and_then(|d| SHDoDragDrop(Some(self.hwnd), &d, None, DROPEFFECT_COPY));
        for i in ids {
            ILFree(Some(i));
        }
        r
    }
}

impl Drop for Dnd {
    fn drop(&mut self) {
        unsafe {
            let _ = RevokeDragDrop(self.hwnd);
        }
    }
}

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    own: Arc<AtomicBool>,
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
    fn Drop(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        self.effect(e);
        let (x, y) = self.at(p);
        self.send(Ev::Leave);
        let own = self.own.load(Relaxed);
        match d.as_ref().map(|d| unsafe { read(d) }) {
            Some(Ok(v)) if !v.is_empty() => {
                for (mime, data) in v {
                    self.send(Ev::Drop { x, y, mime, data, own });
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
unsafe fn read(d: &IDataObject) -> Result<Vec<(String, Vec<u8>)>> {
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
