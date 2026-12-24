//! Las cuentas de una carpeta con todo lo que tiene dentro.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use core_vfs::kind;

pub const KINDS: [&str; 8] = ["Imágenes", "Vídeo", "Audio", "Documentos", "Código", "Comprimidos", "Programas", "Otros"];
const TOP: usize = 5;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Sum {
    pub bytes: u64,
    /// Lo que ocupa de verdad, si se sabe.
    pub disk: u64,
    pub files: usize,
    pub dirs: usize,
    /// Carpetas que no tienen nada.
    pub empty: usize,
    pub hidden: usize,
    /// Cuantos y cuanto, en el orden de `KINDS`.
    pub kinds: [(usize, u64); 8],
    /// Los mas grandes, con su ruta desde la carpeta.
    pub big: Vec<(u64, String)>,
    pub newest: Option<(SystemTime, String)>,
    pub oldest: Option<(SystemTime, String)>,
    /// Aun se esta contando.
    pub busy: bool,
}

#[cfg(unix)]
fn blocks(m: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::blocks(m) * 512
}
/// En Windows habria que preguntarlo archivo por archivo.
#[cfg(not(unix))]
fn blocks(_: &std::fs::Metadata) -> u64 {
    0
}

/// Suma lo que hay en una carpeta y va contando como lleva.
pub fn weigh(root: &Path, old: &dyn Fn() -> bool, tell: &mut dyn FnMut(Sum)) {
    let mut s = Sum { busy: true, ..Default::default() };
    let mut todo: Vec<PathBuf> = vec![root.into()];
    let mut told = Instant::now();
    while let Some(d) = todo.pop() {
        let mut any = false;
        // Nombre, si es carpeta, tamaño, fecha y si esta oculto. De los enlaces cuenta el enlace, no aquello a lo que apuntan.
        let mut add = |name: std::ffi::OsString, dir: bool, (len, disk): (u64, u64), modified: Option<SystemTime>, hidden: bool| {
            any = true;
            let p = d.join(&name);
            s.hidden += usize::from(hidden);
            s.disk += disk;
            if dir {
                s.dirs += 1;
                // Los archivos inventados por el nucleo de Linux dicen medir terabytes.
                if !(cfg!(target_os = "linux") && ["/proc", "/sys"].iter().any(|x| p == Path::new(x))) {
                    todo.push(p);
                }
            } else {
                s.files += 1;
                s.bytes += len;
                let k = &mut s.kinds[kind(&name.to_string_lossy())];
                (k.0, k.1) = (k.0 + 1, k.1 + len);
                let rel = || p.strip_prefix(root).map_or(String::new(), |p| p.to_string_lossy().into_owned());
                if s.big.len() < TOP || s.big.last().is_some_and(|b| len > b.0) {
                    let i = s.big.partition_point(|b| b.0 >= len);
                    s.big.insert(i, (len, rel()));
                    s.big.truncate(TOP);
                }
                if let Some(t) = modified {
                    if s.newest.as_ref().is_none_or(|n| t > n.0) {
                        s.newest = Some((t, rel()));
                    }
                    if s.oldest.as_ref().is_none_or(|n| t < n.0) {
                        s.oldest = Some((t, rel()));
                    }
                }
            }
            if told.elapsed() > Duration::from_millis(150) {
                told = Instant::now();
                tell(s.clone());
            }
        };
        if core_remote::is_remote(&d) {
            if old() {
                return;
            }
            for i in core_remote::list(&d).unwrap_or_default() {
                add(i.name.into(), i.dir && !i.link, (i.size, 0), i.modified, i.hidden);
            }
        } else {
            let Ok(list) = std::fs::read_dir(&d) else { continue };
            for e in list.flatten() {
                if old() {
                    return;
                }
                let Ok(m) = e.metadata() else { continue };
                add(e.file_name(), m.is_dir(), (m.len(), blocks(&m)), m.modified().ok(), core_vfs::hidden(&e));
            }
        }
        s.empty += usize::from(!any && d != root);
    }
    s.busy = false;
    tell(s);
}
