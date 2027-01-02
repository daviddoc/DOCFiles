//! Lo que cambia de un sistema a otro: arrastre, lugares y unidades, abrir archivos y memoria.

#[cfg(target_os = "linux")]
pub mod apps;
#[cfg(target_os = "linux")]
use core_remote::bus;
#[cfg(target_os = "linux")]
pub mod disks;
#[cfg(windows)]
#[path = "apps_win.rs"]
pub mod apps;
#[cfg(windows)]
pub mod dialog;
pub mod dnd;
#[cfg(any(windows, target_os = "linux"))]
pub mod dock;
#[cfg(target_os = "linux")]
pub mod manager;
pub mod one;
pub mod stat;
pub mod update;
#[cfg(target_os = "linux")]
pub mod portal;
#[cfg(target_os = "linux")]
mod scope;
#[cfg(windows)]
pub mod shell;
#[cfg(windows)]
pub mod shell_menu;
#[cfg(target_os = "linux")]
pub mod theme;
#[cfg(windows)]
mod win;
#[cfg(target_os = "linux")]
mod wl;

use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Debug)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Drive {
    pub name: String,
    pub path: PathBuf,
    pub free: u64,
    pub total: u64,
    /// En Linux, la particion; en Windows, la letra si se puede expulsar. Si `path` esta vacio, no esta montada.
    pub device: String,
    /// Se puede sacar.
    pub eject: bool,
}
#[cfg(target_os = "linux")]
pub use disks::{drives, facts};

/// Carpeta personal y las habituales que existan.
#[cfg(target_os = "linux")]
pub fn places() -> Vec<Place> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    let conf = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from).join("user-dirs.dirs");
    let mut out = vec![Place { name: "Carpeta personal".into(), path: home.clone() }];
    let text = std::fs::read_to_string(conf).unwrap_or_default();
    for key in ["DESKTOP", "DOCUMENTS", "DOWNLOAD", "PICTURES", "MUSIC", "VIDEOS"] {
        let k = format!("XDG_{key}_DIR=");
        let Some(v) = text.lines().find_map(|l| l.trim().strip_prefix(&k)) else { continue };
        let v = v.trim_matches('"');
        let path = v.strip_prefix("$HOME").map_or_else(|| PathBuf::from(v), |r| home.join(r.trim_start_matches('/')));
        if path != home && path.is_dir() {
            out.push(Place { name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(), path });
        }
    }
    out
}

/// El Escritorio, donde lo tenga cada uno.
#[cfg(target_os = "linux")]
pub fn desktop() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let conf = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from).join("user-dirs.dirs");
    let text = std::fs::read_to_string(conf).unwrap_or_default();
    let said = text.lines().find_map(|l| l.trim().strip_prefix("XDG_DESKTOP_DIR=")).map(|v| v.trim_matches('"')).map(|v| v.strip_prefix("$HOME").map_or_else(|| PathBuf::from(v), |r| home.join(r.trim_start_matches('/'))));
    // Apuntando a la carpeta personal es que no lo hay.
    said.into_iter().chain([home.join("Desktop"), home.join("Escritorio")]).find(|d| *d != home && d.is_dir())
}

#[cfg(target_os = "linux")]
fn space(p: &Path) -> (u64, u64) {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) else { return (0, 0) };
    // SAFETY: cadena valida y una estructura que la llamada rellena.
    unsafe {
        let mut v: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut v) != 0 {
            return (0, 0);
        }
        (v.f_bavail as u64 * v.f_frsize as u64, v.f_blocks as u64 * v.f_frsize as u64)
    }
}

/// En Wayland el icono de una ventana sale de su entrada en el menu: si no esta, se crea. Si apunta a un programa que ya no existe, se corrige.
#[cfg(target_os = "linux")]
pub fn menu_entry(svg: &str) {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let Some(data) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or(home.map(|h| h.join(".local/share"))) else { return };
    if let Ok(exe) = update::exe() {
        let _ = entry(&data, &exe, svg);
    }
}

/// KDE guarda en memoria los iconos que ya ha dibujado: sin decirselo, enseña el de antes hasta cerrar la sesion.
#[cfg(target_os = "linux")]
fn icon_changed() {
    use core_remote::bus::{Bus, Message, Value};
    // 4: una señal, que no espera respuesta. El cero, los iconos del escritorio.
    let m = Message { kind: 4, flags: 1, ..Message::call("", "/KIconLoader", "org.kde.KIconLoader", "iconChanged", vec![Value::I32(0)]) };
    let _ = Bus::session().and_then(|mut b| b.tell(&m));
}

#[cfg(target_os = "linux")]
fn entry(data: &Path, exe: &Path, svg: &str) -> std::io::Result<()> {
    use std::fs;
    let icon = data.join("icons/hicolor/scalable/apps/docfiles.svg");
    if fs::read_to_string(&icon).ok().as_deref() != Some(svg) {
        fs::create_dir_all(icon.parent().unwrap())?;
        fs::write(&icon, svg)?;
        icon_changed();
    }
    let Some(run) = exec_line(exe) else { return Ok(()) };
    let f = data.join("applications/docfiles.desktop");
    let old = match fs::read_to_string(&f) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(f.parent().unwrap())?;
            return fs::write(&f, format!("[Desktop Entry]\nType=Application\nName=DOCFiles\nGenericName=Gestor de archivos\nComment=Gestor de archivos por columnas\n{run} %f\nIcon=docfiles\nTerminal=false\nCategories=System;FileTools;FileManager;\nStartupWMClass=docfiles\n"));
        }
        Err(e) => return Err(e),
    };
    // Lo demas que haya puesto el usuario se respeta. Si el programa de antes sigue en su sitio, tambien.
    let Some(line) = old.lines().find(|l| l.starts_with("Exec=")) else { return Ok(()) };
    let was = line[5..].trim_start().strip_prefix('"').and_then(|l| l.split_once('"'));
    if was.is_some_and(|(w, _)| line.strip_suffix(was.unwrap().1) != Some(&run) && w.starts_with('/') && !w.contains(['\\', '%']) && !Path::new(w).exists()) {
        fs::write(&f, old.replacen(line, &format!("{run}{}", was.unwrap().1), 1))?;
    }
    Ok(())
}

/// La linea de un acceso directo que arranca ese programa, sin lo que se le pasa.
#[cfg(target_os = "linux")]
pub(crate) fn exec_line(exe: &Path) -> Option<String> {
    let exe = exe.to_str().filter(|e| !e.contains(['\n', '\r']))?;
    // Entre comillas, estos signos llevan una barra; y las barras, en un .desktop, van dobles. Un tanto por ciento, dos.
    let mut path = String::new();
    for c in exe.chars() {
        match c {
            '\\' => path += "\\\\\\\\",
            '"' | '`' | '$' => path.extend(["\\\\", c.encode_utf8(&mut [0; 4])]),
            '%' => path += "%%",
            c => path.push(c),
        }
    }
    Some(format!("Exec=\"{path}\""))
}

/// Enseña la papelera con el programa del sistema.
pub fn trash() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if manager::elsewhere(Path::new("trash:/")) {
        return Ok(());
    }
    open(Path::new(if cfg!(windows) { "shell:RecycleBinFolder" } else { "trash:/" }))
}

/// Abre un archivo con su programa predeterminado.
#[cfg(target_os = "linux")]
pub fn open(p: &Path) -> Result<(), String> {
    use std::process::{Command, Stdio};
    // Siendo DOCFiles el que abre las carpetas, volveria aqui mismo.
    if p.is_dir() && manager::elsewhere(p) {
        return Ok(());
    }
    let mut c = scope::spawn(Command::new("xdg-open").arg(p).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()), "xdg-open").map_err(|e| format!("xdg-open: {e}"))?;
    std::thread::spawn(move || c.wait());
    Ok(())
}

/// Como llama el sistema a cada tipo de video; algunos, de dos maneras.
#[cfg(target_os = "linux")]
fn kinds(ext: &str) -> &'static [&'static str] {
    match ext {
        "mkv" => &["video/x-matroska", "video/matroska"],
        "mp4" | "m4v" => &["video/mp4", "video/x-m4v"],
        "avi" => &["video/vnd.avi", "video/x-msvideo"],
        "mov" => &["video/quicktime"],
        "webm" => &["video/webm"],
        "mpg" | "mpeg" => &["video/mpeg"],
        "wmv" => &["video/x-ms-wmv"],
        "ogv" => &["video/ogg"],
        "3gp" => &["video/3gpp"],
        "m2ts" | "mts" => &["video/mp2t"],
        "flv" => &["video/x-flv"],
        _ => &[],
    }
}

/// El reproductor predeterminado para `ext`, si sabe abrir direcciones web y no solo archivos. Es la orden, y lo que lleva delante y detras.
#[cfg(target_os = "linux")]
fn player(ext: &str) -> Option<Vec<String>> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let own = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or(home.map(|h| h.join(".local/share")));
    let all = std::env::var("XDG_DATA_DIRS").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let dirs: Vec<PathBuf> = own.into_iter().chain(all.split(':').map(PathBuf::from)).map(|d| d.join("applications")).collect();
    kinds(ext).iter().find_map(|k| {
        let o = std::process::Command::new("xdg-mime").args(["query", "default", k]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
        let said = String::from_utf8(o.stdout).ok()?;
        // El nombre de uno que esta en una subcarpeta lleva un guion en lugar de la barra.
        said.trim().split(';').filter(|n| n.ends_with(".desktop") && !n.contains('/')).find_map(|n| dirs.iter().find_map(|d| std::fs::read_to_string(d.join(n)).or_else(|_| std::fs::read_to_string(d.join(n.replacen('-', "/", 1)))).ok()))
    })
    .and_then(|d| orders(&d))
}

/// La orden de un `.desktop`, partida; donde va la direccion queda `%u`. `None`: solo admite archivos de este equipo.
#[cfg(target_os = "linux")]
fn orders(desktop: &str) -> Option<Vec<String>> {
    let main = desktop.lines().skip_while(|l| l.trim() != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('['));
    let get = |k: &str| main.clone().find_map(|l| l.strip_prefix(k)?.trim_start().strip_prefix('=')).map(str::trim);
    if get("Terminal") == Some("true") || get("X-KDE-Protocols").is_some_and(|p| !p.split([',', ';']).any(|p| matches!(p.trim(), "http" | "KIO"))) {
        return None;
    }
    let out = apps::words(get("Exec")?);
    let mut takes = false;
    let out: Vec<String> = out
        .into_iter()
        .filter_map(|w| match w.as_str() {
            "%u" | "%U" => {
                takes = true;
                Some("%u".into())
            }
            "%i" | "%c" | "%k" => None,
            _ => Some(w.replace("%%", "%")),
        })
        .collect();
    (takes && out.first().is_some_and(|w| w != "%u")).then_some(out)
}

/// Abre un video por su direccion con el reproductor predeterminado. `false`: no lo hay, o no sabe.
#[cfg(target_os = "linux")]
pub fn play(url: &str, ext: &str) -> bool {
    use std::process::{Command, Stdio};
    let Some(v) = player(ext) else { return false };
    let v: Vec<&str> = v.iter().map(|w| if w == "%u" { url } else { w }).collect();
    let who = v[0].rsplit('/').next().unwrap_or(v[0]);
    let Ok(mut c) = scope::spawn(Command::new(v[0]).args(&v[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()), who) else { return false };
    std::thread::spawn(move || c.wait());
    true
}

#[cfg(target_os = "linux")]
pub fn private_bytes() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    Some(s.lines().filter(|l| l.starts_with("Private_")).filter_map(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()).sum::<u64>() * 1024)
}

/// Abre otra ventana de DOCFiles.
pub fn window(c: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    #[cfg(target_os = "linux")]
    return scope::spawn(c, "docfiles");
    #[cfg(not(target_os = "linux"))]
    c.spawn()
}

/// Acaba el programa, con todo ya guardado.
pub fn quit(code: i32) -> ! {
    // En Windows, lo que cargan en nuestro proceso las miniaturas y los PDF falla a veces al descargarse: se termina sin esperarlo.
    #[cfg(windows)]
    // SAFETY: es nuestro propio proceso.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        let _ = TerminateProcess(GetCurrentProcess(), code as u32);
    }
    std::process::exit(code)
}

#[cfg(windows)]
mod sys {
    use super::*;
    use windows::core::{w, HSTRING};
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::GetCurrentProcess;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, SW_SHOWNORMAL};

    pub fn places() -> Vec<Place> {
        let ids = [(FOLDERID_Profile, "Carpeta personal"), (FOLDERID_Desktop, "Escritorio"), (FOLDERID_Documents, "Documentos"), (FOLDERID_Downloads, "Descargas"), (FOLDERID_Pictures, "Imágenes"), (FOLDERID_Music, "Música"), (FOLDERID_Videos, "Vídeos")];
        ids.iter()
            .filter_map(|(id, name)| unsafe {
                let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
                let s = p.to_string().ok();
                windows::Win32::System::Com::CoTaskMemFree(Some(p.0.cast()));
                Some(Place { name: (*name).into(), path: s?.into() })
            })
            .collect()
    }

    pub fn desktop() -> Option<PathBuf> {
        places().into_iter().find(|p| p.name == "Escritorio").map(|p| p.path)
    }

    pub fn drives() -> Vec<Drive> {
        let bits = unsafe { GetLogicalDrives() };
        (0..26u8)
            .filter(|i| bits & (1 << i) != 0)
            .map(|i| {
                let root = format!("{}:\\", (b'A' + i) as char);
                let h = HSTRING::from(&root);
                let (mut free, mut total, mut label) = (0, 0, [0u16; 64]);
                unsafe {
                    let _ = GetDiskFreeSpaceExW(&h, Some(&mut free), Some(&mut total), None);
                    let _ = GetVolumeInformationW(&h, Some(&mut label), None, None, None, None);
                }
                let label = String::from_utf16_lossy(&label[..label.iter().position(|c| *c == 0).unwrap_or(0)]);
                let name = if label.is_empty() { format!("Disco ({})", &root[..2]) } else { format!("{label} ({})", &root[..2]) };
                Drive { name, path: root.clone().into(), free, total, device: if crate::shell_menu::removable(std::path::Path::new(&root)) { root.clone() } else { String::new() }, eject: false }
            })
            .map(|d| Drive { eject: !d.device.is_empty(), ..d })
            .collect()
    }

    /// Lo que se sabe de un disco.
    pub fn facts(d: &Drive) -> Vec<(&'static str, String)> {
        let h = HSTRING::from(d.path.as_path());
        let text = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
        let (mut label, mut kind, mut serial, mut flags) = ([0u16; 64], [0u16; 32], 0u32, 0u32);
        // SAFETY: cadena acabada en cero y huecos vivos durante la llamada.
        let (ok, what) = unsafe { (GetVolumeInformationW(&h, Some(&mut label), Some(&mut serial), None, Some(&mut flags), Some(&mut kind)).is_ok(), GetDriveTypeW(&h)) };
        let what = match what {
            2 => "Extraíble",
            3 => "Disco fijo",
            4 => "Unidad de red",
            5 => "Lector de CD o DVD",
            6 => "Disco en memoria",
            _ => "",
        };
        const READ_ONLY: u32 = 0x8_0000;
        let v = [
            ("Etiqueta", text(&label)),
            ("Unidad", d.path.display().to_string()),
            ("Sistema de archivos", text(&kind)),
            ("Tipo", what.into()),
            ("Solo lectura", if flags & READ_ONLY != 0 { "Sí".into() } else { String::new() }),
            ("Número de serie", if ok { format!("{:04X}-{:04X}", serial >> 16, serial & 0xFFFF) } else { String::new() }),
        ];
        v.into_iter().filter(|x| !x.1.is_empty()).collect()
    }

    pub fn open(p: &Path) -> Result<(), String> {
        // Un programa empieza en su carpeta, como en el Explorador.
        let dir = HSTRING::from(p.parent().filter(|d| d.is_dir()).unwrap_or(Path::new("")));
        let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(p), None, &dir, SW_SHOWNORMAL) };
        if r.0 as usize > 32 { Ok(()) } else { Err("Windows no sabe con qué abrirlo".into()) }
    }

    /// Un aviso del sistema, para cuando no hay ventana donde ponerlo.
    pub fn alert(s: &str) {
        unsafe {
            MessageBoxW(None, &HSTRING::from(s), w!("DOCFiles"), MB_OK | MB_ICONERROR);
        }
    }

    pub fn private_bytes() -> Option<u64> {
        let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
        let n = size_of_val(&m) as u32;
        unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(), n) }.ok()?;
        Some(m.PrivateUsage as u64)
    }
}
#[cfg(windows)]
pub use sys::{alert, desktop, drives, facts, open, places, private_bytes};

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    #[test]
    fn ordenes_de_un_reproductor() {
        let d = |exec: &str, more: &str| orders(&format!("[Desktop Entry]\nName=X\nExec={exec}\n{more}\n[Desktop Action a]\nExec=otro %U\n"));
        let v = |s: &str| Some(s.split('|').map(String::from).collect::<Vec<_>>());
        assert_eq!(d("/usr/bin/vlc --started-from-file %U", "X-KDE-Protocols=ftp,http,https,smb"), v("/usr/bin/vlc|--started-from-file|%u"));
        assert_eq!(d("mpv --player-operation-mode=pseudo-gui -- %U", ""), v("mpv|--player-operation-mode=pseudo-gui|--|%u"));
        assert_eq!(d("flatpak run --file-forwarding org.x @@u %U @@", ""), v("flatpak|run|--file-forwarding|org.x|@@u|%u|@@"));
        assert_eq!(d("\"/opt/mi programa/x\" -t \"a b\" %i %u", ""), v("/opt/mi programa/x|-t|a b|%u"));
        assert_eq!(d("viejo %f", ""), None);
        assert_eq!(d("x %U", "X-KDE-Protocols=file,smb"), None);
        assert_eq!(d("x %U", "Terminal=true"), None);
        assert_eq!(orders("nada"), None);
    }
    #[test]
    fn entrada_del_menu() {
        let d = std::env::temp_dir().join(format!("menu-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("applications/docfiles.desktop");
        let text = || std::fs::read_to_string(&f).unwrap();
        entry(&d, &d.join("50% $x/docfiles"), "<svg/>").unwrap();
        assert!(text().contains("/50%% \\\\$x/docfiles\" %f\n") && d.join("icons/hicolor/scalable/apps/docfiles.svg").exists(), "{}", text());
        std::fs::remove_file(&f).unwrap();
        let (a, b) = (d.join("a b"), d.join("c"));
        std::fs::write(&a, "").unwrap();
        entry(&d, &a, "<svg/>").unwrap();
        std::fs::write(&f, text() + "NoDisplay=true\n").unwrap();
        // El de antes existe: no se toca. Cuando falta, solo cambia esa linea.
        entry(&d, &b, "<svg/>").unwrap();
        assert!(text().contains("/a b\" %f"));
        std::fs::remove_file(&a).unwrap();
        entry(&d, &b, "<svg/>").unwrap();
        assert!(text().contains("/c\" %f") && text().contains("NoDisplay=true"));
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn el_sistema_siempre_sale() {
        assert!(drives()[0].total > 0);
    }
}
