//! Las opciones que otros programas añaden al menu del Explorador. Las suyas son bibliotecas que se cargan dentro de quien pregunta: para
//! que una que falle no se lleve la ventana por delante, pregunta otro proceso, que es este mismo programa sin ventana.

use std::cell::Cell;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use windows::core::{s, Interface, BOOL, HSTRING, PCSTR, PSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{IContextMenu, IContextMenu2, IShellFolder, SHBindToParent, SHCreateThreadRef, SHParseDisplayName, SHSetInstanceExplorer, CMF_EXPLORE, CMF_NODEFAULT, CMINVOKECOMMANDINFO, GCS_VERBW};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreatePopupMenu, DispatchMessageW, EnumWindows, GetMenuItemCount, GetMenuItemInfoW, GetWindowThreadProcessId, IsWindowVisible, PeekMessageW, TranslateMessage, HMENU, MENUITEMINFOW, MFS_DISABLED, MFT_SEPARATOR,
    MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU, MSG, PM_REMOVE, SW_SHOWNORMAL, WM_INITMENUPOPUP,
};

/// Con que se arranca el proceso que pregunta.
pub const FLAG: &str = "--menu-del-sistema";
const EJECT: &str = "--expulsar";

/// Una opcion del menu del Explorador.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub id: u32,
    pub text: String,
    /// Una raya.
    pub line: bool,
    pub sub: Vec<Item>,
}

/// Lo que ya hace DOCFiles.
const OURS: [&str; 13] = ["open", "openas", "opennewwindow", "opennewtab", "explore", "cut", "copy", "paste", "pastelink", "delete", "rename", "copyaspath", "windows.copyaspath"];

fn menu_of(files: &[PathBuf]) -> Option<IContextMenu> {
    let mut ids: Vec<*mut ITEMIDLIST> = Vec::new();
    // SAFETY: cada lista la da el sistema y vive hasta que acaba el proceso; las relativas apuntan dentro de ellas.
    unsafe {
        for f in files {
            let mut id = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(f.as_path()), None, &mut id, 0, None).ok()?;
            ids.push(id);
        }
        let mut last: Vec<*const ITEMIDLIST> = Vec::new();
        let mut folder: Option<IShellFolder> = None;
        for id in &ids {
            let mut l = std::ptr::null_mut();
            let f: IShellFolder = SHBindToParent(*id, Some(&mut l)).ok()?;
            folder.get_or_insert(f);
            last.push(l);
        }
        folder?.GetUIObjectOf(HWND::default(), &last, None).ok()
    }
}

/// Lo que hay en un menu ya relleno.
fn read(m: &IContextMenu, h: HMENU, deep: usize) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    // SAFETY: el menu es nuestro, y cada texto se escribe en un hueco del tamaño que se dice.
    unsafe {
        for i in 0..GetMenuItemCount(Some(h)).max(0) as u32 {
            let mut text = [0u16; 512];
            let mut mi = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_STRING | MIIM_SUBMENU,
                dwTypeData: PWSTR(text.as_mut_ptr()),
                cch: text.len() as u32,
                ..Default::default()
            };
            if GetMenuItemInfoW(h, i, true, &mut mi).is_err() {
                continue;
            }
            if mi.fType.0 & MFT_SEPARATOR.0 != 0 {
                if out.last().is_some_and(|l| !l.line) {
                    out.push(Item { id: 0, text: String::new(), line: true, sub: Vec::new() });
                }
                continue;
            }
            let n = text.iter().position(|c| *c == 0).unwrap_or(0);
            // Una raya bajo la letra de cada opcion, y el atajo detras de un tabulador.
            let t = String::from_utf16_lossy(&text[..n]);
            let t = t.split('\t').next().unwrap_or("").replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&").trim().to_string();
            if t.is_empty() || mi.fState.0 & MFS_DISABLED.0 != 0 {
                continue;
            }
            let mut sub = Vec::new();
            if !mi.hSubMenu.is_invalid() {
                if deep == 0 {
                    continue;
                }
                // Muchos no se rellenan hasta que se van a enseñar.
                if let Ok(m2) = m.cast::<IContextMenu2>() {
                    let _ = m2.HandleMenuMsg(WM_INITMENUPOPUP, WPARAM(mi.hSubMenu.0 as usize), LPARAM(i as isize));
                }
                sub = read(m, mi.hSubMenu, deep - 1);
                if sub.is_empty() {
                    continue;
                }
            } else {
                let mut verb = [0u16; 128];
                let ok = m.GetCommandString((mi.wID - 1) as usize, GCS_VERBW, None, PSTR(verb.as_mut_ptr().cast()), 127).is_ok();
                let v = String::from_utf16_lossy(&verb[..verb.iter().position(|c| *c == 0).unwrap_or(0)]).to_lowercase();
                if ok && OURS.contains(&v.as_str()) {
                    continue;
                }
            }
            out.push(Item { id: mi.wID, text: t, line: false, sub });
        }
    }
    if out.last().is_some_and(|l| l.line) {
        out.pop();
    }
    out
}

fn write(v: &[Item], deep: usize, out: &mut String) {
    for i in v {
        out.push_str(&format!("{deep}\t{}\t{}\t{}\n", i.id, i.line as u8, i.text.replace(['\n', '\r', '\t'], " ")));
        write(&i.sub, deep + 1, out);
    }
}

/// Vuelve a montar el menu. Las lineas vienen con su nivel delante.
fn parse(lines: &[String]) -> Vec<Item> {
    fn level(l: &[(usize, Item)], at: &mut usize, deep: usize) -> Vec<Item> {
        let mut v: Vec<Item> = Vec::new();
        while let Some((d, i)) = l.get(*at) {
            if *d < deep {
                break;
            }
            if *d > deep {
                let sub = level(l, at, *d);
                if let Some(p) = v.last_mut() {
                    p.sub = sub;
                }
                continue;
            }
            v.push(i.clone());
            *at += 1;
        }
        v
    }
    let l: Vec<(usize, Item)> = lines
        .iter()
        .filter_map(|l| {
            let mut p = l.splitn(4, '\t');
            Some((p.next()?.parse().ok()?, Item { id: p.next()?.parse().ok()?, line: p.next()? == "1", text: p.next()?.into(), sub: Vec::new() }))
        })
        .collect();
    level(&l, &mut 0, 0)
}

unsafe extern "system" fn seen(w: HWND, l: LPARAM) -> BOOL {
    let mut pid = 0;
    // SAFETY: `l` es la direccion de una celda que vive mientras dura la llamada a EnumWindows.
    unsafe {
        GetWindowThreadProcessId(w, Some(&mut pid));
        if pid == std::process::id() && IsWindowVisible(w).as_bool() {
            (*(l.0 as *const Cell<bool>)).set(true);
        }
    }
    true.into()
}

/// Hace lo elegido y espera a que acabe: algunas opciones siguen trabajando, o tienen una ventana, dentro de este proceso.
fn invoke(m: &IContextMenu, verb: PCSTR) -> bool {
    // SAFETY: COM ya esta en marcha en este hilo, y todo lo que se pasa vive hasta el final.
    unsafe {
        let busy = Box::leak(Box::new(0i32));
        let mut token = None;
        if SHCreateThreadRef(busy, &mut token).is_ok() {
            SHSetInstanceExplorer(token.as_ref());
        }
        let rest = *busy;
        let c = CMINVOKECOMMANDINFO { cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32, lpVerb: verb, nShow: SW_SHOWNORMAL.0, ..Default::default() };
        let ok = m.InvokeCommand(&c).is_ok();
        let mut quiet = Instant::now();
        while quiet.elapsed() < Duration::from_secs(4) {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let any = Cell::new(false);
            let _ = EnumWindows(Some(seen), LPARAM(&any as *const Cell<bool> as isize));
            if any.get() || std::ptr::read_volatile(busy) > rest {
                quiet = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        ok
    }
}

/// Si este proceso es el que pregunta, lo hace y devuelve verdadero: no hay que abrir ninguna ventana.
pub fn serve() -> bool {
    let mut a = std::env::args_os().skip(1);
    let Some(first) = a.next() else { return false };
    if first != FLAG && first != EJECT {
        return false;
    }
    // SAFETY: es lo primero que hace este hilo.
    unsafe {
        let _ = OleInitialize(None);
    }
    if first == EJECT {
        if let Some(m) = a.next().and_then(|d| menu_of(&[PathBuf::from(d)])) {
            // Hay que rellenar el menu para que la opcion exista.
            // SAFETY: un menu nuevo y numeros validos.
            unsafe {
                if let Ok(h) = CreatePopupMenu() {
                    let _ = m.QueryContextMenu(h, 0, 1, 0x7FFF, CMF_EXPLORE);
                }
            }
            invoke(&m, s!("eject"));
        }
        return true;
    }
    let mut lines = BufReader::new(std::io::stdin()).lines().map_while(Result::ok);
    let files: Vec<PathBuf> = lines.by_ref().take_while(|l| !l.is_empty()).map(PathBuf::from).collect();
    let m = menu_of(&files);
    let mut text = String::new();
    if let Some(m) = &m {
        // SAFETY: un menu nuevo y numeros validos.
        unsafe {
            if let Ok(h) = CreatePopupMenu() {
                let _ = m.QueryContextMenu(h, 0, 1, 0x7FFF, CMF_EXPLORE | CMF_NODEFAULT);
                write(&read(m, h, 3), 0, &mut text);
            }
        }
    }
    let mut out = std::io::stdout();
    let _ = out.write_all(text.as_bytes()).and_then(|()| out.write_all(b".\n")).and_then(|()| out.flush());
    // El numero de lo elegido. Si se cierra el menu sin elegir nada, se cierra la entrada.
    if let (Some(m), Some(id)) = (m, lines.next().and_then(|l| l.parse::<u32>().ok()).filter(|i| *i > 0)) {
        invoke(&m, PCSTR((id - 1) as usize as *const u8));
    }
    true
}

/// Un menu ya preguntado, a la espera de que se elija algo.
pub struct Asked {
    pub items: Vec<Item>,
    child: Child,
    input: Option<ChildStdin>,
}

impl Asked {
    pub fn choose(mut self, id: u32) {
        // SAFETY: solo deja que lo que abra el otro proceso salga por delante.
        unsafe {
            let _ = AllowSetForegroundWindow(self.child.id());
        }
        if let Some(mut i) = self.input.take() {
            let _ = writeln!(i, "{id}");
        }
    }
}
impl Drop for Asked {
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.child.try_wait();
    }
}

fn helper() -> std::io::Result<Command> {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new(std::env::current_exe()?);
    // Sin ventana de consola.
    c.creation_flags(0x0800_0000).stderr(Stdio::null());
    Ok(c)
}

/// Que opciones hay para estos archivos, que tienen que estar en la misma carpeta. Tarda: hay que llamarlo fuera de la ventana.
pub fn ask(files: &[PathBuf]) -> Result<Asked, String> {
    let say = |e: std::io::Error| e.to_string();
    let mut child = helper().map_err(say)?.arg(FLAG).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(say)?;
    let mut input = child.stdin.take().ok_or("sin entrada")?;
    let out = child.stdout.take().ok_or("sin salida")?;
    let names: String = files.iter().filter_map(|f| f.to_str()).map(|f| format!("{f}\n")).collect();
    write!(input, "{names}\n").and_then(|()| input.flush()).map_err(say)?;
    // Si una de las bibliotecas se queda colgada, no se espera para siempre.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut v = Vec::new();
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if l == "." {
                let _ = tx.send(v);
                return;
            }
            v.push(l);
        }
    });
    match rx.recv_timeout(Duration::from_secs(20)) {
        Ok(v) => Ok(Asked { items: parse(&v), child, input: Some(input) }),
        Err(_) => {
            let _ = child.kill();
            Err("una de las opciones de otros programas no contesta".into())
        }
    }
}

/// Si un disco se puede sacar: los extraibles, y los que van por USB aunque no lo digan.
pub fn removable(root: &Path) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::{CreateFileW, GetDriveTypeW, BusType1394, BusTypeFileBackedVirtual, BusTypeMmc, BusTypeSd, BusTypeUsb, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows::Win32::System::Ioctl::{PropertyStandardQuery, StorageDeviceProperty, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY};
    use windows::Win32::System::IO::DeviceIoControl;
    let root = root.to_string_lossy();
    // SAFETY: huecos nuestros con su tamaño, y el asidero se cierra.
    unsafe {
        // 2, extraible; 3, fijo; 5, CD.
        match GetDriveTypeW(&HSTRING::from(&*root)) {
            2 | 5 => return true,
            3 => {}
            _ => return false,
        }
        let Ok(h) = CreateFileW(&HSTRING::from(format!("\\\\.\\{}", root.trim_end_matches('\\'))), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) else { return false };
        let q = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
        let mut b = [0u64; 128];
        let r = DeviceIoControl(h, IOCTL_STORAGE_QUERY_PROPERTY, Some((&raw const q).cast()), size_of_val(&q) as u32, Some(b.as_mut_ptr().cast()), size_of_val(&b) as u32, None, None);
        let _ = CloseHandle(h);
        if r.is_err() {
            return false;
        }
        // Campo a campo: lo que devuelve el sistema puede no ser un «bool» valido.
        let d = b.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>();
        let bus = std::ptr::read_unaligned(&raw const (*d).BusType);
        [BusTypeUsb, BusType1394, BusTypeSd, BusTypeMmc, BusTypeFileBackedVirtual].contains(&bus)
    }
}

/// Expulsa un disco como lo hace el Explorador, y comprueba que ya no esta.
pub fn eject(root: &str) -> Result<(), String> {
    let there = || std::fs::read_dir(root).is_ok();
    let mut c = helper().and_then(|mut c| c.arg(EJECT).arg(root).stdin(Stdio::null()).stdout(Stdio::null()).spawn()).map_err(|e| e.to_string())?;
    let t = Instant::now();
    while there() {
        // Con un programa usandolo, Windows pregunta en una ventana suya: se espera a que se conteste.
        if t.elapsed() > Duration::from_secs(3) && !matches!(c.try_wait(), Ok(None)) {
            return Err("no se ha podido expulsar: puede que algún programa lo esté usando".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    std::thread::spawn(move || c.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_menu_de_un_archivo() {
        // SAFETY: cada prueba tiene su hilo.
        unsafe {
            let _ = OleInitialize(None);
        }
        let f = std::env::temp_dir().join("menu de prueba.txt");
        std::fs::write(&f, "x").unwrap();
        let m = menu_of(&[f.clone()]).unwrap();
        // SAFETY: un menu nuevo.
        let v = unsafe {
            let h = CreatePopupMenu().unwrap();
            let _ = m.QueryContextMenu(h, 0, 1, 0x7FFF, CMF_EXPLORE | CMF_NODEFAULT);
            read(&m, h, 3)
        };
        let mut text = String::new();
        write(&v, 0, &mut text);
        println!("{text}");
        assert!(v.iter().any(|i| !i.line) && v.iter().any(|i| !i.sub.is_empty()));
        assert_eq!(parse(&text.lines().map(String::from).collect::<Vec<_>>()), v);
        std::fs::remove_file(f).unwrap();
    }

    #[test]
    fn el_disco_del_sistema_no_se_saca() {
        assert!(!removable(Path::new("C:\\")));
    }
}
