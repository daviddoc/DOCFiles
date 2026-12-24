//! Cambiar unos pocos archivos de un ZIP sin tocar los demas: se copian tal cual, comprimidos como estan.

use std::io;

use crate::bad;

pub struct Item {
    pub name: String,
    /// En el indice, y su cabecera.
    index: std::ops::Range<usize>,
    at: usize,
    method: u16,
    packed: usize,
    flags: u16,
}

pub struct Zip<'a> {
    b: &'a [u8],
    pub items: Vec<Item>,
    /// El indice, y el anuncio del final.
    dir: std::ops::Range<usize>,
    end: usize,
}

fn u16_at(b: &[u8], i: usize) -> io::Result<u16> {
    b.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(|| bad("el documento está dañado"))
}
fn u32_at(b: &[u8], i: usize) -> io::Result<usize> {
    b.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(|| bad("el documento está dañado"))
}

pub fn crc(b: &[u8]) -> u32 {
    const T: [u32; 256] = {
        let mut t = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    !b.iter().fold(!0u32, |c, x| T[((c ^ u32::from(*x)) & 0xFF) as usize] ^ (c >> 8))
}

impl<'a> Zip<'a> {
    pub fn new(b: &'a [u8]) -> io::Result<Self> {
        let from = b.len().saturating_sub(65_557);
        let end = (from..b.len().saturating_sub(21)).rev().find(|i| b[*i..].starts_with(b"PK\x05\x06")).ok_or_else(|| bad("el documento está dañado"))?;
        let (n, size, at) = (u16_at(b, end + 10)?, u32_at(b, end + 12)?, u32_at(b, end + 16)?);
        let dir = at..at.checked_add(size).filter(|e| *e <= end).ok_or_else(|| bad("el documento es demasiado grande o está dañado"))?;
        let (mut items, mut i) = (Vec::new(), at);
        while i < dir.end && b[i..].starts_with(b"PK\x01\x02") {
            let (name, x, c) = (usize::from(u16_at(b, i + 28)?), usize::from(u16_at(b, i + 30)?), usize::from(u16_at(b, i + 32)?));
            let to = i + 46 + name + x + c;
            let text = b.get(i + 46..i + 46 + name).ok_or_else(|| bad("el documento está dañado"))?;
            let (packed, at) = (u32_at(b, i + 20)?, u32_at(b, i + 42)?);
            if to > dir.end || at >= dir.start || packed == u32::MAX as usize {
                return Err(bad("el documento está dañado"));
            }
            items.push(Item { name: String::from_utf8_lossy(text).into_owned(), index: i..to, at, method: u16_at(b, i + 10)?, packed, flags: u16_at(b, i + 8)? });
            i = to;
        }
        if items.len() != usize::from(n) || items.is_empty() {
            return Err(bad("el documento está dañado"));
        }
        Ok(Self { b, items, dir, end })
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let i = self.items.iter().find(|i| i.name == name).filter(|i| i.flags & 1 == 0)?;
        let h = self.b.get(i.at..i.at + 30).filter(|h| h.starts_with(b"PK\x03\x04"))?;
        let from = i.at + 30 + usize::from(u16_at(h, 26).ok()?) + usize::from(u16_at(h, 28).ok()?);
        let d = self.b.get(from..from.checked_add(i.packed)?)?;
        match i.method {
            0 => Some(d.to_vec()),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(d, 64 << 20).ok(),
            _ => None,
        }
    }

    /// El mismo ZIP con esos archivos cambiados.
    pub fn with(&self, new: &[(String, Vec<u8>)]) -> io::Result<Vec<u8>> {
        let mut order: Vec<usize> = (0..self.items.len()).collect();
        order.sort_by_key(|i| self.items[*i].at);
        let mut out = self.b[..self.items[order[0]].at].to_vec();
        let mut index: Vec<(usize, Vec<u8>)> = Vec::new();
        for (k, i) in order.iter().enumerate() {
            let e = &self.items[*i];
            let mut entry = self.b[e.index.clone()].to_vec();
            let at = out.len() as u32;
            let head = self.b.get(e.at..e.at + 30).filter(|h| h.starts_with(b"PK\x03\x04")).ok_or_else(|| bad("el documento está dañado"))?;
            if let Some((_, data)) = new.iter().find(|n| n.0 == e.name) {
                let packed = miniz_oxide::deflate::compress_to_vec(data, 6);
                let name = usize::from(u16_at(head, 26)?);
                let mut h = head.to_vec();
                // Los tamaños van delante, y no detras de los datos.
                let flags = (e.flags & 0x0800).to_le_bytes();
                let sums = [crc(data).to_le_bytes(), (packed.len() as u32).to_le_bytes(), (data.len() as u32).to_le_bytes()].concat();
                h[6..8].copy_from_slice(&flags);
                h[8..10].copy_from_slice(&8u16.to_le_bytes());
                h[14..26].copy_from_slice(&sums);
                h[28..30].fill(0);
                out.extend(h);
                out.extend(self.b.get(e.at + 30..e.at + 30 + name).ok_or_else(|| bad("el documento está dañado"))?);
                out.extend(packed);
                entry[8..10].copy_from_slice(&flags);
                entry[10..12].copy_from_slice(&8u16.to_le_bytes());
                entry[16..28].copy_from_slice(&sums);
            } else {
                let to = order.get(k + 1).map_or(self.dir.start, |n| self.items[*n].at);
                out.extend(&self.b[e.at..to]);
            }
            entry[42..46].copy_from_slice(&at.to_le_bytes());
            index.push((*i, entry));
        }
        let at = out.len();
        index.sort_by_key(|x| x.0);
        index.iter().for_each(|x| out.extend(&x.1));
        let size = out.len() - at;
        // Lo que hubiera entre el indice y el final (firmas, ZIP64) ya no valdria.
        if self.dir.end != self.end {
            return Err(io::Error::other("el documento usa un formato que no se puede cambiar"));
        }
        let mut e = self.b[self.end..].to_vec();
        e[12..16].copy_from_slice(&(size as u32).to_le_bytes());
        e[16..20].copy_from_slice(&(at as u32).to_le_bytes());
        out.extend(e);
        Ok(out)
    }
}
