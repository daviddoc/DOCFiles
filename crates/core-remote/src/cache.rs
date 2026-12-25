//! Copias locales de archivos de un servidor: las de las vistas previas, que se borran al salir, y las de lo que se abre con otro programa.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use crate::{get, Item};

/// Lo que pueden ocupar las de las vistas previas.
const ROOM: u64 = 300 << 20;
const DAY: Duration = Duration::from_secs(86_400);

type Kept = (PathBuf, u64, Option<SystemTime>, PathBuf);
static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
static N: AtomicU64 = AtomicU64::new(0);

fn top() -> PathBuf {
    let home = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    let d = if cfg!(windows) { std::env::temp_dir() } else { home("XDG_CACHE_HOME").or_else(|| home("HOME").map(|h| h.join(".cache"))).unwrap_or_else(std::env::temp_dir) };
    d.join("docfiles-red")
}
fn mine() -> PathBuf {
    top().join(format!("vistas-{}", std::process::id()))
}

/// Solo la puede leer su dueño.
fn make(d: &Path) -> io::Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(d)
}

/// Un nombre del servidor que en Windows no se podria escribir.
fn plain(n: &str) -> String {
    if cfg!(windows) { n.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect() } else { n.into() }
}

/// Una carpeta nueva para algo que se va a abrir con otro programa.
pub fn desk() -> io::Result<PathBuf> {
    let t = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let d = top().join("abiertos").join(format!("{t:x}-{}", N.fetch_add(1, Relaxed)));
    make(&d)?;
    Ok(d)
}

/// Una carpeta de paso, que se borra al salir.
pub fn tray() -> io::Result<PathBuf> {
    let d = mine().join(N.fetch_add(1, Relaxed).to_string());
    make(&d)?;
    Ok(d)
}

/// Un archivo sin nombre, que desaparece al cerrarlo.
pub fn scrap() -> io::Result<fs::File> {
    let d = tray()?;
    let p = d.join("x");
    let f = fs::File::options().read(true).write(true).create_new(true).open(&p)?;
    // En Windows no se puede quitar abierto: se va con la carpeta, al salir.
    let _ = fs::remove_file(&p);
    let _ = fs::remove_dir(&d);
    Ok(f)
}

/// Trae un archivo para mirarlo, o da el que ya trajo si no ha cambiado.
pub fn fetch(p: &Path, i: &Item, old: &dyn Fn() -> bool) -> io::Result<PathBuf> {
    let mut k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(n) = k.iter().position(|x| x.0 == p && x.1 == i.size && x.2 == i.modified && x.3.exists()) {
        return Ok(k[n].3.clone());
    }
    while k.iter().map(|x| x.1).sum::<u64>() + i.size > ROOM && !k.is_empty() {
        let x = k.remove(0);
        let _ = x.3.parent().map(fs::remove_dir_all);
    }
    drop(k);
    let d = mine().join(N.fetch_add(1, Relaxed).to_string());
    make(&d)?;
    let to = d.join(plain(&i.name));
    let mut f = fs::File::create(&to)?;
    let r = get(p, 0, &mut |b| if old() { Err(io::Error::other("cancelado")) } else { f.write_all(b) });
    if let Err(e) = r {
        let _ = fs::remove_dir_all(&d);
        return Err(e);
    }
    if let Some(m) = i.modified {
        let _ = f.set_modified(m);
    }
    KEPT.lock().unwrap_or_else(|e| e.into_inner()).push((p.into(), i.size, i.modified, to.clone()));
    Ok(to)
}

/// Al salir.
pub fn leave() {
    let _ = fs::remove_dir_all(mine());
}

/// Al arrancar: lo que quedo de otras veces. Lo abierto se guarda una semana, por si alguien siguio escribiendo en ello.
pub fn sweep() {
    let old = |p: &Path, t: Duration| fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|m| m.elapsed().is_ok_and(|e| e > t));
    let list = |d: PathBuf| fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path());
    list(top()).filter(|p| p != &mine() && !p.ends_with("abiertos") && old(p, DAY)).for_each(|p| drop(fs::remove_dir_all(p)));
    list(top().join("abiertos")).filter(|p| old(p, 7 * DAY) && list(p.clone()).all(|f| old(&f, 7 * DAY))).for_each(|p| drop(fs::remove_dir_all(p)));
}
