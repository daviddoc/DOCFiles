//! Lo que cambia de un sistema a otro: arrastre, lugares y unidades, abrir archivos y memoria.

pub mod dnd;
#[cfg(windows)]
pub mod gl;
#[cfg(windows)]
pub mod shell;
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
}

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

#[cfg(target_os = "linux")]
pub fn drives() -> Vec<Drive> {
    parse_mounts(&std::fs::read_to_string("/proc/self/mounts").unwrap_or_default())
        .into_iter()
        .map(|path| {
            let name = if path == Path::new("/") { "Sistema".into() } else { path.file_name().unwrap_or_default().to_string_lossy().into_owned() };
            let (free, total) = space(&path);
            Drive { name, path, free, total }
        })
        .collect()
}

/// La raiz y lo montado donde los escritorios montan discos y memorias USB.
#[cfg(target_os = "linux")]
fn parse_mounts(s: &str) -> Vec<PathBuf> {
    let mut out = vec![PathBuf::from("/")];
    for m in s.lines().filter_map(|l| l.split(' ').nth(1)) {
        let m = m.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\");
        if ["/media/", "/run/media/", "/mnt/"].iter().any(|p| m.starts_with(p)) && !out.contains(&PathBuf::from(&m)) {
            out.push(m.into());
        }
    }
    out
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
    if let Ok(exe) = std::env::current_exe() {
        let _ = entry(&data, &exe, svg);
    }
}

#[cfg(target_os = "linux")]
fn entry(data: &Path, exe: &Path, svg: &str) -> std::io::Result<()> {
    use std::fs;
    let icon = data.join("icons/hicolor/scalable/apps/docfiles.svg");
    if fs::read_to_string(&icon).ok().as_deref() != Some(svg) {
        fs::create_dir_all(icon.parent().unwrap())?;
        fs::write(&icon, svg)?;
    }
    let Some(exe) = exe.to_str().filter(|e| !e.contains(['\n', '\r'])) else { return Ok(()) };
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
    let run = format!("Exec=\"{path}\" %f");
    let f = data.join("applications/docfiles.desktop");
    let old = match fs::read_to_string(&f) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(f.parent().unwrap())?;
            return fs::write(&f, format!("[Desktop Entry]\nType=Application\nName=DOCFiles\nGenericName=Gestor de archivos\nComment=Gestor de archivos por columnas\n{run}\nIcon=docfiles\nTerminal=false\nCategories=System;FileTools;FileManager;\nStartupWMClass=docfiles\n"));
        }
        Err(e) => return Err(e),
    };
    // Lo demas que haya puesto el usuario se respeta. Si el programa de antes sigue en su sitio, tambien.
    let Some(line) = old.lines().find(|l| l.starts_with("Exec=")) else { return Ok(()) };
    let was = line[5..].trim_start().strip_prefix('"').and_then(|l| l.split_once('"')).map(|l| l.0);
    if line != run && was.is_some_and(|w| w.starts_with('/') && !w.contains(['\\', '%']) && !Path::new(w).exists()) {
        fs::write(&f, old.replacen(line, &run, 1))?;
    }
    Ok(())
}

/// Enseña la papelera con el programa del sistema.
pub fn trash() -> Result<(), String> {
    open(Path::new(if cfg!(windows) { "shell:RecycleBinFolder" } else { "trash:/" }))
}

/// Abre un archivo con su programa predeterminado.
#[cfg(target_os = "linux")]
pub fn open(p: &Path) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut c = Command::new("xdg-open").arg(p).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("xdg-open: {e}"))?;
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
    let (mut out, mut word, mut open, mut some) = (Vec::new(), String::new(), false, false);
    let mut c = get("Exec")?.replace("\\\\", "\\").chars().collect::<Vec<_>>().into_iter();
    while let Some(x) = c.next() {
        match x {
            '"' => (open, some) = (!open, true),
            '\\' if open => word.extend(c.next()),
            ' ' if !open => {
                if some || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                some = false;
            }
            x => word.push(x),
        }
    }
    if some || !word.is_empty() {
        out.push(word);
    }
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
    let Ok(mut c) = Command::new(v[0]).args(&v[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return false };
    std::thread::spawn(move || c.wait());
    true
}

#[cfg(target_os = "linux")]
pub fn private_bytes() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    Some(s.lines().filter(|l| l.starts_with("Private_")).filter_map(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()).sum::<u64>() * 1024)
}

/// Acaba el programa, con todo ya guardado.
pub fn quit() -> ! {
    // En Windows, lo que cargan en nuestro proceso las miniaturas y los PDF falla a veces al descargarse: se termina sin esperarlo.
    #[cfg(windows)]
    // SAFETY: es nuestro propio proceso.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::exit(0)
}

#[cfg(windows)]
mod sys {
    use super::*;
    use windows::core::{w, HSTRING};
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives, GetVolumeInformationW};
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
                Drive { name, path: root.into(), free, total }
            })
            .collect()
    }

    pub fn open(p: &Path) -> Result<(), String> {
        let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(p), None, None, SW_SHOWNORMAL) };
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
pub use sys::{alert, drives, open, places, private_bytes};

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
    fn unidades_montadas() {
        let m = "proc /proc proc rw 0 0\n/dev/sdb1 /run/media/ana/Mi\\040USB vfat rw 0 0\n/dev/sdc1 /mnt/datos ext4 rw 0 0\n";
        assert_eq!(parse_mounts(m), [Path::new("/"), Path::new("/run/media/ana/Mi USB"), Path::new("/mnt/datos")]);
        assert!(drives()[0].total > 0);
    }
}
