//! Copia segura: a un archivo temporal que solo recibe su nombre al terminar, y sin sobrescribir nunca nada.
//! En la version 0.1 no se mueve ni se borra: lo unico que se elimina es el temporal propio de una copia interrumpida.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::Arc;

#[derive(Default)]
pub struct Progress {
    pub total: AtomicU64,
    pub done: AtomicU64,
    pub cancel: AtomicBool,
}

#[derive(Default, Debug)]
pub struct Report {
    pub copied: usize,
    pub errors: Vec<String>,
    pub cancelled: bool,
}

struct Job {
    from: Vec<PathBuf>,
    to: PathBuf,
}

/// Cola FIFO: los trabajos se hacen de uno en uno, en su propio hilo.
pub struct Queue {
    tx: Sender<Job>,
    pending: Arc<AtomicUsize>,
    pub progress: Arc<Progress>,
}

impl Queue {
    pub fn new(finished: impl Fn(PathBuf, Report) + Send + 'static) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let progress = Arc::new(Progress::default());
        let pending = Arc::new(AtomicUsize::new(0));
        let (p, n) = (progress.clone(), pending.clone());
        std::thread::spawn(move || {
            for j in rx {
                p.done.store(0, Relaxed);
                p.total.store(0, Relaxed);
                let r = copy_into(&j.from, &j.to, &p);
                // Cancelar vacia tambien los trabajos que esperaban; el ultimo quita la marca.
                if n.fetch_sub(1, Relaxed) == 1 {
                    p.cancel.store(false, Relaxed);
                }
                finished(j.to, r);
            }
        });
        Self { tx, pending, progress }
    }
    pub fn copy(&self, from: Vec<PathBuf>, to: PathBuf) {
        self.pending.fetch_add(1, Relaxed);
        let _ = self.tx.send(Job { from, to });
    }
    pub fn pending(&self) -> usize {
        self.pending.load(Relaxed)
    }
    pub fn cancel(&self) {
        if self.pending() > 0 {
            self.progress.cancel.store(true, Relaxed);
        }
    }
}

pub fn copy_into(from: &[PathBuf], dir: &Path, p: &Progress) -> Report {
    let mut r = Report::default();
    p.total.fetch_add(from.iter().map(|f| tree_size(f, p)).sum(), Relaxed);
    for f in from {
        if p.cancel.load(Relaxed) {
            break;
        }
        let res = check(f, dir).and_then(|name| copy_tree(f, dir, &name, p, &mut r.errors));
        match res {
            Ok(()) => r.copied += 1,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => break,
            Err(e) => r.errors.push(format!("{}: {}", f.display(), explain(&e))),
        }
    }
    r.cancelled = p.cancel.load(Relaxed);
    r
}

/// El mensaje del sistema, en espanol para los casos corrientes.
pub fn explain(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "ya no existe".into(),
        io::ErrorKind::PermissionDenied => "sin permiso".into(),
        io::ErrorKind::StorageFull => "no queda espacio en el disco".into(),
        io::ErrorKind::ReadOnlyFilesystem => "el disco es de solo lectura".into(),
        _ => e.to_string(),
    }
}

fn check(src: &Path, dir: &Path) -> io::Result<OsString> {
    let name = src.file_name().ok_or_else(|| io::Error::other("no se puede copiar un disco entero"))?;
    // Con las rutas reales, para que un enlace simbolico no esconda la recursion.
    if let (Ok(s), Ok(d)) = (src.canonicalize(), dir.canonicalize()) {
        if fs::symlink_metadata(src)?.is_dir() && d.starts_with(&s) {
            return Err(io::Error::other("una carpeta no cabe dentro de sí misma"));
        }
    }
    Ok(name.to_owned())
}

fn tree_size(p: &Path, prog: &Progress) -> u64 {
    if prog.cancel.load(Relaxed) {
        return 0;
    }
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::read_dir(p).map_or(0, |d| d.flatten().map(|e| tree_size(&e.path(), prog)).sum()),
        Ok(m) if m.is_file() => m.len(),
        _ => 0,
    }
}

fn copy_tree(src: &Path, dir: &Path, name: &OsStr, p: &Progress, errors: &mut Vec<String>) -> io::Result<()> {
    if p.cancel.load(Relaxed) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let m = fs::symlink_metadata(src)?;
    if m.file_type().is_symlink() {
        let to = fs::read_link(src)?;
        return with_free_name(dir, name, |dst| symlink(&to, dst, src));
    }
    if m.is_dir() {
        let mut made = PathBuf::new();
        with_free_name(dir, name, |dst| {
            made = dst.to_path_buf();
            fs::create_dir(dst)
        })?;
        for e in fs::read_dir(src)? {
            let e = e?;
            match copy_tree(&e.path(), &made, &e.file_name(), p, errors) {
                Err(x) if x.kind() == io::ErrorKind::Interrupted => return Err(x),
                // Un archivo que falla se anota y no impide copiar los demas.
                Err(x) => errors.push(format!("{}: {}", e.path().display(), explain(&x))),
                Ok(()) => {}
            }
        }
        // Al final: una carpeta de solo lectura no dejaria escribir dentro.
        let _ = fs::set_permissions(&made, m.permissions());
        return Ok(());
    }
    if !m.is_file() {
        return Err(io::Error::other("no es un archivo normal"));
    }
    let mut r = File::open(src)?;
    write_new(dir, name, |w| {
        loop {
            if p.cancel.load(Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            // `io::copy` usa copy_file_range en Linux; por bloques, para poder cancelar.
            let n = io::copy(&mut (&mut r).take(8 << 20), w)?;
            if n == 0 {
                break;
            }
            p.done.fetch_add(n, Relaxed);
        }
        if let Ok(t) = m.modified() {
            let _ = w.set_modified(t);
        }
        let _ = w.set_permissions(m.permissions());
        Ok(())
    })
    .map(|_| ())
}

/// Guarda unos datos recibidos (la imagen de un navegador, un texto) con un nombre libre.
pub fn save_bytes(dir: &Path, name: &str, data: &[u8]) -> io::Result<PathBuf> {
    write_new(dir, OsStr::new(&clean_name(name)), |w| w.write_all(data))
}

/// Un nombre valido en Windows y en Linux, que no puede salir de su carpeta.
pub fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let s: String = base.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).take(120).collect();
    let s = s.trim().trim_end_matches('.');
    if s.is_empty() { "sin nombre".into() } else { s.into() }
}

static N: AtomicU64 = AtomicU64::new(0);

fn write_new(dir: &Path, name: &OsStr, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<PathBuf> {
    let tmp = dir.join(format!(".docfiles-{}-{}.part", std::process::id(), N.fetch_add(1, Relaxed)));
    let mut f = File::options().write(true).create_new(true).open(&tmp)?;
    let mut done = fill(&mut f).and_then(|()| f.flush());
    drop(f);
    let mut to = PathBuf::new();
    if done.is_ok() {
        done = with_free_name(dir, name, |dst| {
            to = dst.to_path_buf();
            rename_new(&tmp, dst)
        });
    }
    if let Err(e) = done {
        remove_own(&tmp);
        return Err(e);
    }
    Ok(to)
}

fn remove_own(tmp: &Path) {
    // Windows no borra un archivo marcado como de solo lectura.
    #[cfg(windows)]
    if let Ok(m) = fs::metadata(tmp) {
        let mut p = m.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(false);
        let _ = fs::set_permissions(tmp, p);
    }
    let _ = fs::remove_file(tmp);
}

/// Prueba «nombre.ext», «nombre (2).ext»… hasta que `make` no choque con algo que ya existe.
fn with_free_name(dir: &Path, name: &OsStr, mut make: impl FnMut(&Path) -> io::Result<()>) -> io::Result<()> {
    let p = Path::new(name);
    for n in 1..10_000 {
        let mut full = name.to_owned();
        if n > 1 {
            full = p.file_stem().unwrap_or(name).to_owned();
            full.push(format!(" ({n})"));
            if let Some(x) = p.extension() {
                full.push(".");
                full.push(x);
            }
        }
        match make(&dir.join(full)) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            r => return r,
        }
    }
    Err(io::Error::other("demasiadas copias con el mismo nombre"))
}

/// Renombra sin pisar: si el destino existe, `AlreadyExists`.
#[cfg(target_os = "linux")]
fn rename_new(a: &Path, b: &Path) -> io::Result<()> {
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
        _ => Err(e),
    }
}
#[cfg(windows)]
fn rename_new(a: &Path, b: &Path) -> io::Result<()> {
    use windows::core::HSTRING;
    // SAFETY: cadenas terminadas en cero. Sin MOVEFILE_REPLACE_EXISTING no sobrescribe.
    unsafe { windows::Win32::Storage::FileSystem::MoveFileExW(&HSTRING::from(a), &HSTRING::from(b), Default::default()) }
        .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xFFFF))
}

#[cfg(unix)]
fn symlink(to: &Path, dst: &Path, _: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(to, dst)
}
#[cfg(windows)]
fn symlink(to: &Path, dst: &Path, src: &Path) -> io::Result<()> {
    if src.is_dir() {
        std::os::windows::fs::symlink_dir(to, dst)
    } else {
        std::os::windows::fs::symlink_file(to, dst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("ops-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
            fs::create_dir_all(p.join("dst")).unwrap();
            Self(p)
        }
        fn put(&self, p: &str, s: &str) -> PathBuf {
            let f = self.0.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(&f, s).unwrap();
            f
        }
        fn read(&self, p: &str) -> String {
            fs::read_to_string(self.0.join(p)).unwrap()
        }
        fn dst(&self) -> Vec<String> {
            let mut v: Vec<_> = fs::read_dir(self.0.join("dst")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            v.sort();
            v
        }
        fn copy(&self, f: &[PathBuf]) -> Report {
            copy_into(f, &self.0.join("dst"), &Progress::default())
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn copia_un_arbol_con_fecha_y_sin_temporales() {
        let t = Tmp::new();
        let f = t.put("src/a/ñ 1.txt", "uno");
        t.put("src/b.txt", "dos");
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        File::options().write(true).open(&f).unwrap().set_modified(old).unwrap();
        let r = t.copy(&[t.0.join("src")]);
        assert!(r.errors.is_empty() && r.copied == 1, "{r:?}");
        assert_eq!(t.read("dst/src/a/ñ 1.txt"), "uno");
        assert_eq!(fs::metadata(t.0.join("dst/src/a/ñ 1.txt")).unwrap().modified().unwrap(), old);
        assert_eq!(t.dst(), ["src"]);
        assert_eq!(fs::read_dir(t.0.join("dst/src")).unwrap().count(), 2);
        assert_eq!(t.read("src/b.txt"), "dos");
    }
    #[test]
    fn nunca_sobrescribe() {
        let t = Tmp::new();
        let f = t.put("x.tar.gz", "nuevo");
        t.put("dst/x.tar.gz", "viejo");
        t.copy(&[f.clone()]);
        t.copy(&[f]);
        assert_eq!(t.dst(), ["x.tar (2).gz", "x.tar (3).gz", "x.tar.gz"]);
        assert_eq!(t.read("dst/x.tar.gz"), "viejo");
    }
    #[test]
    fn una_carpeta_no_entra_en_si_misma() {
        let t = Tmp::new();
        t.put("dst/n", "1");
        let r = t.copy(&[t.0.clone(), t.0.join("dst")]);
        assert_eq!((r.copied, r.errors.len()), (0, 2));
        assert_eq!(t.dst(), ["n"]);
    }
    #[test]
    fn si_falta_uno_se_copia_el_resto() {
        let t = Tmp::new();
        let f = t.put("si", "1");
        let r = t.copy(&[t.0.join("no"), f]);
        assert_eq!((r.copied, r.errors.len()), (1, 1));
        assert!(r.errors[0].ends_with("ya no existe"));
    }
    #[test]
    fn cancelar_no_deja_restos() {
        let t = Tmp::new();
        let f = t.put("x", "1");
        let e = write_new(&t.0.join("dst"), OsStr::new("x"), |w| {
            w.write_all(b"medio")?;
            Err(io::ErrorKind::Interrupted.into())
        });
        assert!(e.is_err());
        let p = Progress::default();
        p.cancel.store(true, Relaxed);
        let r = copy_into(&[f], &t.0.join("dst"), &p);
        assert!(r.cancelled && r.copied == 0);
        assert!(t.dst().is_empty());
    }
    #[test]
    fn la_cola_sigue_despues_de_cancelar() {
        let t = Tmp::new();
        let f = t.put("x", "1");
        let (tx, rx) = std::sync::mpsc::channel();
        let q = Queue::new(move |_, r| drop(tx.send(r)));
        q.copy(vec![f.clone()], t.0.join("dst"));
        q.cancel();
        rx.recv().unwrap();
        q.copy(vec![f], t.0.join("dst"));
        let r = rx.recv().unwrap();
        assert!(!r.cancelled && r.copied == 1);
        assert_eq!(q.pending(), 0);
    }
    #[cfg(unix)]
    #[test]
    fn enlaces_permisos_y_carpeta_prohibida() {
        use std::os::unix::fs::PermissionsExt;
        let t = Tmp::new();
        t.put("src/f", "1");
        fs::set_permissions(t.0.join("src/f"), fs::Permissions::from_mode(0o750)).unwrap();
        // Un enlace que apunta a su propia carpeta: se copia el enlace, no se entra.
        std::os::unix::fs::symlink(".", t.0.join("src/bucle")).unwrap();
        let r = t.copy(&[t.0.join("src")]);
        assert!(r.errors.is_empty(), "{r:?}");
        assert_eq!(fs::read_link(t.0.join("dst/src/bucle")).unwrap(), Path::new("."));
        assert_eq!(fs::metadata(t.0.join("dst/src/f")).unwrap().permissions().mode() & 0o777, 0o750);
        assert!(!copy_into(&[t.0.join("src/f")], Path::new("/proc"), &Progress::default()).errors.is_empty());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn disco_lleno_se_explica() {
        let e = File::options().write(true).open("/dev/full").unwrap().write_all(b"x").unwrap_err();
        assert_eq!(explain(&e), "no queda espacio en el disco");
    }
    #[test]
    fn nombres_recibidos() {
        assert_eq!(clean_name("../../etc/x.sh"), "x.sh");
        assert_eq!(clean_name("a:b?.png"), "a_b_.png");
        assert_eq!(clean_name(".."), "sin nombre");
        let t = Tmp::new();
        save_bytes(&t.0.join("dst"), "web.png", b"1").unwrap();
        save_bytes(&t.0.join("dst"), "web.png", b"2").unwrap();
        assert_eq!(t.dst(), ["web (2).png", "web.png"]);
    }
}
