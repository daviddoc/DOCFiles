//! Accesos directos. En Windows, un `.lnk`; en Linux, un enlace o, si es un programa, un `.desktop`, que es lo que entiende el escritorio.

use std::io;
use std::path::{Path, PathBuf};

use crate::transfer::Cx;
use crate::undo::Step;
use crate::Deed;

/// Como se va a llamar: con su nombre si esta libre y, si no, diciendo lo que es. `n` empieza en cero.
fn name(src: &Path, end: &str, near: bool, n: usize) -> String {
    let full = src.file_name().map_or_else(|| src.display().to_string().replace([':', '/', '\\'], ""), |n| n.to_string_lossy().into_owned());
    // Con extension propia va detras del nombre entero; un enlace conserva la suya, que es por la que se sabe con que se abre.
    let (stem, ext) = if !end.is_empty() || src.is_dir() { (full.clone(), end.to_string()) } else { full.rsplit_once('.').filter(|x| !x.0.is_empty()).map_or((full.clone(), String::new()), |(a, b)| (a.to_string(), format!(".{b}"))) };
    match n + usize::from(near) {
        0 => format!("{stem}{ext}"),
        1 => format!("{stem} - acceso directo{ext}"),
        n => format!("{stem} - acceso directo ({n}){ext}"),
    }
}

impl Cx<'_> {
    /// Un acceso directo en `dir` a cada cosa. Devuelve cuantos, y el ultimo.
    pub fn link_all(&mut self, items: &[PathBuf], dir: &Path) -> (usize, Option<PathBuf>) {
        let mut last = None;
        self.p.track.deed(Deed::Copy);
        let ok = self.each(items, |cx, src| {
            let p = link(src, dir)?;
            cx.steps.push(Step::Created(p.clone()));
            last = Some(p);
            Ok(())
        });
        (ok, last)
    }
}

fn link(src: &Path, dir: &Path) -> io::Result<PathBuf> {
    if core_remote::is_remote(src) || core_remote::is_remote(dir) {
        return Err(io::Error::other("los accesos directos son solo para lo que hay en este equipo"));
    }
    std::fs::symlink_metadata(src)?;
    let entry = program(src);
    let end = if cfg!(windows) { ".lnk" } else if entry { ".desktop" } else { "" };
    let near = src.parent() == Some(dir);
    for n in 0..1000 {
        let at = dir.join(name(src, end, near, n));
        match make(src, &at, entry) {
            Ok(()) => return Ok(at),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Un binario con permiso. Un guion no: unos son para leerlos, y otros necesitan una terminal.
#[cfg(unix)]
fn program(p: &Path) -> bool {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let mut b = [0; 18];
    let lib = p.file_name().is_some_and(|n| n.to_string_lossy().contains(".so"));
    !lib && std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0) && std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && b.starts_with(b"\x7fELF") && matches!(u16::from_le_bytes([b[16], b[17]]), 2 | 3)
}
#[cfg(windows)]
fn program(_: &Path) -> bool {
    false
}

/// Una ruta dentro de `Exec`: entre comillas, con lo que ahi es especial escapado dos veces, una por las comillas y otra por el archivo.
#[cfg(unix)]
fn exec(p: &str) -> String {
    let mut s = String::from("\"");
    for c in p.chars() {
        match c {
            '\\' => s += r"\\\\",
            '"' | '`' | '$' => {
                s += r"\\";
                s.push(c);
            }
            '%' => s += "%%",
            c => s.push(c),
        }
    }
    s + "\""
}

#[cfg(unix)]
fn make(src: &Path, at: &Path, entry: bool) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if !entry {
        // En los discos con formato de Windows no los hay, y el sistema lo dice como si fuera un permiso.
        return std::os::unix::fs::symlink(src, at).map_err(|e| if e.raw_os_error() == Some(libc::EPERM) { io::Error::other("ese disco no admite enlaces") } else { e });
    }
    let (path, dir) = (src.to_str(), src.parent().and_then(Path::to_str));
    let (Some(path), Some(dir)) = (path.filter(|p| !p.contains('\n')), dir) else { return Err(io::Error::other("el nombre tiene signos que no caben en un acceso directo")) };
    let name = src.file_stem().unwrap_or_default().to_string_lossy();
    let esc = |s: &str| s.replace('\\', r"\\");
    let text = format!("[Desktop Entry]\nType=Application\nName={}\nExec={}\nPath={}\nIcon=application-x-executable\nTerminal=false\n", esc(&name), exec(path), esc(dir));
    // Sin permiso de ejecucion, KDE pregunta cada vez si se fia de el.
    let mut f = std::fs::File::options().write(true).create_new(true).mode(0o755).open(at)?;
    f.write_all(text.as_bytes())
}

#[cfg(windows)]
fn make(src: &Path, at: &Path, _: bool) -> io::Result<()> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    if std::fs::symlink_metadata(at).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    // Con las barras de Windows: con las otras guarda la ruta sin mirar lo que es.
    let src: PathBuf = src.components().collect();
    com(|| {
        // SAFETY: cadenas acabadas en cero y vivas durante cada llamada.
        unsafe {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.SetPath(&HSTRING::from(src.as_path()))?;
            if let Some(d) = src.parent().filter(|_| !src.is_dir()) {
                l.SetWorkingDirectory(&HSTRING::from(d))?;
            }
            l.cast::<IPersistFile>()?.Save(&HSTRING::from(at), true)
        }
    })
    .map_err(|e| io::Error::other(e.message()))
}

/// En un hilo aparte: asi da igual como tenga COM el que llama.
#[cfg(windows)]
fn com<T: Send>(f: impl FnOnce() -> windows::core::Result<T> + Send) -> windows::core::Result<T> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    std::thread::scope(|s| {
        s.spawn(|| {
            // SAFETY: se cierra en el mismo hilo, con todo lo suyo ya soltado.
            unsafe {
                let on = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let r = f();
                if on.is_ok() {
                    CoUninitialize();
                }
                r
            }
        })
        .join()
        .unwrap_or_else(|_| Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL)))
    })
}

/// La carpeta a la que lleva un acceso directo de Windows, si lleva a una. No se mira si sigue ahi.
#[cfg(windows)]
pub fn folder(p: &Path) -> Option<PathBuf> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, WIN32_FIND_DATAW};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
        return None;
    }
    com(|| {
        // SAFETY: huecos vivos y del tamaño que se dice.
        unsafe {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.cast::<IPersistFile>()?.Load(&HSTRING::from(p), STGM_READ)?;
            let (mut b, mut d) = ([0u16; 1024], WIN32_FIND_DATAW::default());
            l.GetPath(&mut b, &mut d, 0)?;
            let n = b.iter().position(|c| *c == 0).unwrap_or(0);
            let to = PathBuf::from(String::from_utf16_lossy(&b[..n]));
            // Los hechos por otros programas pueden no decir lo que es: entonces se mira.
            Ok(Some(to).filter(|t| n > 0 && if d.dwFileAttributes == 0 { t.is_dir() } else { d.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0 }))
        }
    })
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres() {
        let p = Path::new("/no/hay/acta.final.pdf");
        assert_eq!([name(p, "", false, 0), name(p, "", false, 1), name(p, "", true, 1)], ["acta.final.pdf", "acta.final - acceso directo.pdf", "acta.final - acceso directo (2).pdf"]);
        assert_eq!([name(p, ".lnk", false, 0), name(p, ".lnk", true, 0)], ["acta.final.pdf.lnk", "acta.final.pdf - acceso directo.lnk"]);
        assert_eq!(name(Path::new("/no/hay/.bashrc"), "", true, 0), ".bashrc - acceso directo");
    }

    #[cfg(unix)]
    #[test]
    fn ordenes() {
        assert_eq!(exec("/a b/c"), "\"/a b/c\"");
        assert_eq!(exec("/50%/$x\\\"`"), "\"/50%%/\\\\$x\\\\\\\\\\\\\"\\\\`\"");
    }
}
