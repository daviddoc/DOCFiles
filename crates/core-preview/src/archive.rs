//! Lo que lleva dentro un archivo comprimido, sin sacarlo.

use std::io::{self, Read};
use std::path::Path;

use crate::{Guard, Names};

/// `None`: no es de los que se conocen.
pub fn list(path: &Path, name: &str, head: &[u8], mut f: Guard<'_>) -> Option<io::Result<Names>> {
    // Un trozo suelto parece dañado, o no parece nada: se mira el juego entero.
    if let Some(r) = core_remote::arch::joined(path) {
        return Some(r.and_then(|p| packed(&p)));
    }
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Some(core_docs::zip::list(&mut f).map(|v| {
            let mut n = Names::default();
            v.iter().for_each(|i| n.add(&i.name, i.name.ends_with('/'), i.size));
            n
        }));
    }
    if head.starts_with(b"7z\xBC\xAF\x27\x1C") || head.starts_with(b"Rar!\x1A\x07") {
        return Some(packed(path));
    }
    core_remote::arch::tar_stream(f, head, name).map(|r| r.and_then(untar))
}

fn packed(p: &Path) -> io::Result<Names> {
    let a = rarchive::Archive::open(p).map_err(|e| {
        let s = e.to_string();
        io::Error::other(if s.to_lowercase().contains("password") { "tiene contraseña, y también esconde los nombres".into() } else { s })
    })?;
    let mut n = Names::default();
    for e in a.entries() {
        n.locked |= e.encrypted;
        n.add(&e.name.replace('\\', "/"), e.is_dir, e.size);
    }
    Ok(n)
}

fn untar(r: impl Read) -> io::Result<Names> {
    let mut n = Names::default();
    let mut a = tar::Archive::new(r);
    for e in a.entries()? {
        let e = match e {
            Ok(e) => e,
            // Cortado o dañado: vale lo leido hasta aqui, si hay algo.
            Err(e) if n.total == 0 => return Err(e),
            Err(_) => break,
        };
        n.add(&String::from_utf8_lossy(&e.path_bytes()), e.header().entry_type().is_dir(), e.size());
    }
    Ok(n)
}
