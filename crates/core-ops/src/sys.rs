//! Lo que cada sistema hace a su manera: copiar un archivo, renombrar sin pisar y vaciar al disco.

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;

use crate::Progress;

/// Copia el contenido, la fecha, los permisos y los atributos a `tmp`, que no debe existir.
#[cfg(not(windows))]
pub fn copy_file(src: &Path, tmp: &Path, p: &Progress) -> io::Result<()> {
    use std::io::Read;
    let mut r = File::open(src)?;
    let m = r.metadata()?;
    let mut w = File::options().write(true).create_new(true).open(tmp)?;
    #[cfg(target_os = "linux")]
    let whole = !holes(&mut r, &mut w, &m, p)?;
    #[cfg(not(target_os = "linux"))]
    let whole = true;
    while whole {
        p.check()?;
        // `io::copy` usa copy_file_range (y clona los bloques si el disco sabe); por trozos, para poder cancelar.
        let n = io::copy(&mut (&mut r).take(8 << 20), &mut w)?;
        if n == 0 {
            break;
        }
        p.done.fetch_add(n, Relaxed);
    }
    #[cfg(target_os = "linux")]
    copy_xattrs(&r, &w);
    if let Ok(t) = m.modified() {
        let _ = w.set_modified(t);
    }
    let _ = w.set_permissions(m.permissions());
    Ok(())
}

/// Un archivo con huecos (el disco de una maquina virtual) se copia con ellos: si no, ocuparia lo que dice y no lo que tiene. `false`: no los tiene.
#[cfg(target_os = "linux")]
fn holes(r: &mut File, w: &mut File, m: &fs::Metadata, p: &Progress) -> io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;
    let len = m.len();
    if len < 1 << 16 || m.blocks() * 512 >= len {
        return Ok(false);
    }
    // SAFETY: un descriptor abierto y dos numeros.
    let seek = |r: &File, at: u64, how: i32| unsafe { libc::lseek(r.as_raw_fd(), at as i64, how) };
    let mut at = 0;
    while at < len {
        p.check()?;
        let from = match seek(r, at, libc::SEEK_DATA) {
            n if n >= 0 => (n as u64).min(len),
            // Ya no hay mas datos.
            _ if io::Error::last_os_error().raw_os_error() == Some(libc::ENXIO) => len,
            // El disco no sabe: a la manera de siempre.
            _ if at == 0 => {
                r.seek(SeekFrom::Start(0))?;
                return Ok(false);
            }
            _ => return Err(io::Error::last_os_error()),
        };
        p.done.fetch_add(from - at, Relaxed);
        if from >= len {
            break;
        }
        let end = seek(r, from, libc::SEEK_HOLE);
        let end = if end < 0 { len } else { (end as u64).min(len) };
        r.seek(SeekFrom::Start(from))?;
        w.seek(SeekFrom::Start(from))?;
        at = from;
        while at < end {
            p.check()?;
            let n = io::copy(&mut (&mut *r).take((end - at).min(8 << 20)), w)?;
            if n == 0 {
                return Err(io::Error::other("ha cambiado mientras se copiaba"));
            }
            p.done.fetch_add(n, Relaxed);
            at += n;
        }
    }
    w.set_len(len)?;
    Ok(true)
}

/// Lo mismo, de una carpeta a otra.
#[cfg(target_os = "linux")]
pub fn copy_dir_xattrs(src: &Path, dst: &Path) {
    if let (Ok(r), Ok(w)) = (File::open(src), File::open(dst)) {
        copy_xattrs(&r, &w);
    }
}

/// Las etiquetas y comentarios de Dolphin viven en estos atributos.
#[cfg(target_os = "linux")]
fn copy_xattrs(r: &File, w: &File) {
    use std::os::fd::AsRawFd;
    let (r, w) = (r.as_raw_fd(), w.as_raw_fd());
    // SAFETY: descriptores abiertos y zonas de memoria con su tamano.
    unsafe {
        let n = libc::flistxattr(r, std::ptr::null_mut(), 0);
        if n <= 0 {
            return;
        }
        let mut names = vec![0u8; n as usize];
        let n = libc::flistxattr(r, names.as_mut_ptr().cast(), names.len());
        for name in names[..n.max(0) as usize].split_inclusive(|b| *b == 0).filter(|n| n.starts_with(b"user.") && n.ends_with(b"\0")) {
            let c = name.as_ptr().cast();
            let len = libc::fgetxattr(r, c, std::ptr::null_mut(), 0);
            let mut v = vec![0u8; len.max(0) as usize];
            let len = libc::fgetxattr(r, c, v.as_mut_ptr().cast(), v.len());
            if len >= 0 {
                libc::fsetxattr(w, c, v.as_ptr().cast(), len as usize, 0);
            }
        }
    }
}

#[cfg(windows)]
pub fn copy_file(src: &Path, tmp: &Path, p: &Progress) -> io::Result<()> {
    use std::ffi::c_void;
    use windows::core::BOOL;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::*;
    struct Cx<'a>(&'a Progress, u64);
    unsafe extern "system" fn tick(
        _: i64, done: i64, _: i64, _: i64, _: u32, _: LPPROGRESS_ROUTINE_CALLBACK_REASON, _: HANDLE, _: HANDLE, data: *const c_void,
    ) -> COPYPROGRESSROUTINE_PROGRESS {
        // SAFETY: `data` es el `Cx` de abajo, vivo durante toda la llamada y usado solo desde este hilo.
        let cx = unsafe { &mut *(data as *mut Cx) };
        let done = done.max(0) as u64;
        cx.0.done.fetch_add(done.saturating_sub(cx.1), Relaxed);
        cx.1 = cx.1.max(done);
        if cx.0.check().is_err() { PROGRESS_CANCEL } else { PROGRESS_CONTINUE }
    }
    p.check()?;
    let mut cx = Cx(p, 0);
    let mut stop = BOOL(0);
    // SAFETY: cadenas acabadas en cero y punteros vivos hasta que vuelve la llamada.
    let r = unsafe {
        CopyFileExW(&long(src), &long(tmp), Some(tick), Some((&mut cx as *mut Cx).cast()), Some(&mut stop), COPY_FILE_FAIL_IF_EXISTS)
    };
    match r {
        Ok(()) => Ok(()),
        Err(_) if p.cancel.load(Relaxed) => Err(io::ErrorKind::Interrupted.into()),
        Err(e) => Err(to_io(e)),
    }
}

/// La ruta para las llamadas de Windows. Sin este prefijo no admiten mas de 260 letras; la biblioteca de Rust ya se lo pone en las suyas.
#[cfg(windows)]
pub fn long(p: &Path) -> windows::core::HSTRING {
    use std::ffi::OsString;
    let plain = || windows::core::HSTRING::from(p);
    if p.as_os_str().len() < 240 || p.as_os_str().as_encoded_bytes().starts_with(br"\\?\") {
        return plain();
    }
    let Ok(full) = std::path::absolute(p) else { return plain() };
    let mut s = OsString::new();
    match full.as_os_str().to_str().and_then(|t| t.strip_prefix(r"\\")) {
        Some(net) => {
            s.push(r"\\?\UNC\");
            s.push(net);
        }
        None => {
            s.push(r"\\?\");
            s.push(&full);
        }
    }
    windows::core::HSTRING::from(s.as_os_str())
}

#[cfg(windows)]
pub fn to_io(e: windows::core::Error) -> io::Error {
    let c = e.code().0;
    // 0x8007xxxx: un error de Win32 envuelto.
    if (c as u32) >> 16 == 0x8007 { io::Error::from_raw_os_error(c & 0xFFFF) } else { io::Error::other(e.message()) }
}

/// Renombra sin pisar: si el destino existe, `AlreadyExists`. En otro disco, `CrossesDevices`.
#[cfg(target_os = "linux")]
pub fn rename_new(a: &Path, b: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other);
    let (ca, cb) = (c(a)?, c(b)?);
    // SAFETY: dos cadenas C validas.
    let r = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, ca.as_ptr(), libc::AT_FDCWD, cb.as_ptr(), 1u32) };
    if r == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        // Sistemas de archivos sin esa orden (algunos FUSE y de red).
        Some(libc::EINVAL | libc::ENOSYS | libc::ENOTSUP) => {
            if fs::symlink_metadata(b).is_ok() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            fs::rename(a, b)
        }
        // Cambiar solo mayusculas en un disco que no las distingue: es el mismo archivo.
        Some(libc::EEXIST) if a != b && same_file(a, b) && a.file_name().map(|n| n.to_ascii_lowercase()) == b.file_name().map(|n| n.to_ascii_lowercase()) => {
            fs::rename(a, b)
        }
        _ => Err(e),
    }
}
#[cfg(windows)]
pub fn rename_new(a: &Path, b: &Path) -> io::Result<()> {
    // SAFETY: cadenas terminadas en cero. Sin MOVEFILE_REPLACE_EXISTING no sobrescribe; sin COPY_ALLOWED no copia entre discos.
    unsafe { windows::Win32::Storage::FileSystem::MoveFileExW(&long(a), &long(b), Default::default()) }.map_err(to_io)
}

/// El mismo archivo por dos caminos.
pub fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(x), Ok(y)) = (fs::symlink_metadata(a), fs::symlink_metadata(b)) {
            // Un enlace duro es otro nombre del mismo archivo: solo cuenta si ademas es la misma entrada de la carpeta.
            return x.dev() == y.dev() && x.ino() == y.ino() && (x.is_dir() || x.nlink() == 1);
        }
        false
    }
    #[cfg(not(unix))]
    matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

#[cfg(unix)]
pub fn symlink(to: &Path, dst: &Path, _: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(to, dst)
}
#[cfg(windows)]
pub fn symlink(to: &Path, dst: &Path, src: &Path) -> io::Result<()> {
    if src.is_dir() {
        std::os::windows::fs::symlink_dir(to, dst)
    } else {
        std::os::windows::fs::symlink_file(to, dst)
    }
}

/// Windows no borra lo marcado como de solo lectura.
pub fn writable(p: &Path) {
    #[cfg(windows)]
    if let Ok(m) = fs::symlink_metadata(p) {
        let mut q = m.permissions();
        if q.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            q.set_readonly(false);
            let _ = fs::set_permissions(p, q);
        }
    }
    #[cfg(not(windows))]
    let _ = p;
}

/// Espera a que lo copiado este de verdad en el disco, antes de borrar los originales.
pub fn flush(files: &[std::path::PathBuf]) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let Some(f) = files.first() else { return Ok(()) };
        let d = File::open(f.parent().unwrap_or(Path::new("/")))?;
        // SAFETY: descriptor abierto.
        if unsafe { libc::syncfs(d.as_raw_fd()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        for f in files {
            // Un archivo de solo lectura no se puede abrir para vaciarlo; Windows lo hara igualmente.
            if let Ok(f) = File::options().write(true).open(f) {
                f.sync_all()?;
            }
        }
        Ok(())
    }
}

/// Windows apunta junto a lo que se baja de internet de donde viene, y avisa antes de ejecutarlo.
#[cfg(windows)]
const ZONE: &str = ":Zone.Identifier";
#[cfg(windows)]
fn zone(p: &Path) -> std::ffi::OsString {
    let mut s = p.as_os_str().to_os_string();
    s.push(ZONE);
    s
}
#[cfg(windows)]
pub fn marked(p: &Path) -> Option<Vec<u8>> {
    if core_remote::is_remote(p) {
        return None;
    }
    fs::read(zone(p)).ok().filter(|b| !b.is_empty() && b.len() < 4096)
}
/// En un disco que no sabe guardarlo, se queda sin aviso.
#[cfg(windows)]
pub fn mark(p: &Path, m: &[u8]) {
    let _ = fs::write(zone(p), m);
}
