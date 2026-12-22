//! Lo que lleva dentro un archivo comprimido, sin sacarlo.

use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::{Guard, Names};

/// `None`: no es de los que se conocen.
pub fn list(path: &Path, name: &str, head: &[u8], mut f: Guard<'_>) -> Option<io::Result<Names>> {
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
    let tar = head.get(257..262) == Some(b"ustar") || name.ends_with(".tar");
    let inner = [".tar.gz", ".tgz", ".tar.bz2", ".tbz2", ".tbz", ".tar.xz", ".txz", ".tar.zst", ".tzst"].iter().any(|e| name.ends_with(e));
    if !tar && !inner {
        return None;
    }
    if let Err(e) = f.seek(SeekFrom::Start(0)) {
        return Some(Err(e));
    }
    let f = BufReader::with_capacity(1 << 16, f);
    Some(match head {
        _ if tar => untar(f),
        [0x1F, 0x8B, ..] => untar(flate2::read::MultiGzDecoder::new(f)),
        [b'B', b'Z', b'h', ..] => untar(bzip2::read::MultiBzDecoder::new(f)),
        [0xFD, b'7', b'z', b'X', ..] => untar(lzma_rust2::XzReader::new(f, true)),
        [0x28, 0xB5, 0x2F, 0xFD, ..] => zstd::Decoder::new(f).and_then(untar),
        _ => Err(io::Error::other("no tiene la forma esperada")),
    })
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
