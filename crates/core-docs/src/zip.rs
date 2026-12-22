//! Lo justo de los ZIP para ver que llevan dentro y sacar un archivo pequeño: los documentos de Office tambien son ZIP.

use std::io::{self, Read, Seek, SeekFrom};

pub struct Item {
    pub name: String,
    /// Lo que ocupa fuera.
    pub size: u64,
    method: u16,
    packed: u64,
    at: u64,
}

fn bad() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "el ZIP está dañado")
}

fn u16_at(b: &[u8], i: usize) -> io::Result<u16> {
    b.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(bad)
}
fn u32_at(b: &[u8], i: usize) -> io::Result<u32> {
    b.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(bad)
}

pub fn list(f: &mut (impl Read + Seek)) -> io::Result<Vec<Item>> {
    let len = f.seek(SeekFrom::End(0))?;
    // El indice se anuncia al final, delante de un comentario de hasta 64 KB.
    let tail = len.min(65_557);
    f.seek(SeekFrom::Start(len - tail))?;
    let mut b = Vec::new();
    f.take(tail).read_to_end(&mut b)?;
    let e = (0..b.len().saturating_sub(21)).rev().find(|i| b[*i..].starts_with(b"PK\x05\x06")).ok_or_else(bad)?;
    let (size, at) = (u32_at(&b, e + 12)?, u32_at(&b, e + 16)?);
    if at == u32::MAX || size > 64 << 20 {
        return Err(io::Error::other("demasiado grande"));
    }
    f.seek(SeekFrom::Start(at.into()))?;
    let mut d = Vec::new();
    f.take(size.into()).read_to_end(&mut d)?;
    let (mut out, mut i) = (Vec::new(), 0);
    while d.get(i..).is_some_and(|r| r.starts_with(b"PK\x01\x02")) {
        let (n, x, c) = (usize::from(u16_at(&d, i + 28)?), usize::from(u16_at(&d, i + 30)?), usize::from(u16_at(&d, i + 32)?));
        let name = d.get(i + 46..i + 46 + n).ok_or_else(bad)?;
        out.push(Item { name: String::from_utf8_lossy(name).replace('\\', "/"), method: u16_at(&d, i + 10)?, packed: u32_at(&d, i + 20)?.into(), size: u32_at(&d, i + 24)?.into(), at: u32_at(&d, i + 42)?.into() });
        i += 46 + n + x + c;
    }
    Ok(out)
}

/// Un archivo de dentro, hasta `max` bytes: lo que pase de ahi se corta.
pub fn read(f: &mut (impl Read + Seek), i: &Item, max: usize) -> io::Result<Vec<u8>> {
    f.seek(SeekFrom::Start(i.at))?;
    let mut h = [0; 30];
    f.read_exact(&mut h)?;
    if !h.starts_with(b"PK\x03\x04") || i.packed > 64 << 20 {
        return Err(bad());
    }
    f.seek(SeekFrom::Current(i64::from(u16_at(&h, 26)?) + i64::from(u16_at(&h, 28)?)))?;
    let mut b = Vec::new();
    f.take(i.packed).read_to_end(&mut b)?;
    match i.method {
        0 => {
            b.truncate(max);
            Ok(b)
        }
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(&b, max).or_else(|e| if e.output.is_empty() { Err(bad()) } else { Ok(e.output) }),
        _ => Err(io::Error::other("usa una compresión que no se conoce")),
    }
}
