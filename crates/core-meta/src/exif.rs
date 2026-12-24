//! Los datos EXIF de una foto: un TIFF en pequeño, con tablas de etiquetas que apuntan a sus valores.

use std::io::Read;
use std::path::Path;

use chrono::NaiveDateTime;

/// Los datos van al principio, tambien en HEIC, WebP y en los RAW mas corrientes.
const HEAD: u64 = 1 << 20;

/// La fecha en que se hizo una foto, sin mirar nada mas.
pub fn taken(p: &Path) -> Option<NaiveDateTime> {
    let mut b = Vec::new();
    std::fs::File::open(p).ok()?.take(HEAD).read_to_end(&mut b).ok()?;
    find(&b)
}

pub fn is_tiff(b: &[u8]) -> bool {
    b.starts_with(b"II*\0") || b.starts_with(b"MM\0*")
}

fn find(b: &[u8]) -> Option<NaiveDateTime> {
    let read = |b: &[u8]| Tiff::new(b)?.taken().map(|t| t.0);
    if is_tiff(b) {
        return read(b);
    }
    // JPEG: solo se miran sus bloques, no la imagen. Los demas formatos lo llevan tras la palabra «Exif» (en PNG, «eXIf»).
    if b.starts_with(&[0xFF, 0xD8]) {
        let mut at = 2;
        while let Some(&[0xFF, kind, h, l]) = b.get(at..at + 4) {
            if kind == 0xDA {
                break;
            }
            let end = at + 2 + usize::from(u16::from_be_bytes([h, l]));
            if let Some(t) = b.get(at + 4..end.min(b.len())).and_then(|s| s.strip_prefix(b"Exif\0\0")).filter(|_| kind == 0xE1) {
                return read(t);
            }
            at = end;
        }
        return None;
    }
    (0..b.len().saturating_sub(16)).filter(|i| b[*i..].starts_with(b"Exif") || b[*i..].starts_with(b"eXIf")).find_map(|i| (4..12).map(|n| &b[i + n..]).find(|t| is_tiff(t)).and_then(read))
}

/// Donde esta cada cosa, contado desde el principio del TIFF.
pub struct Tiff<'a> {
    pub b: &'a [u8],
    little: bool,
}

/// Una etiqueta: su sitio en la tabla, y donde estan sus datos.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub tag: u16,
    pub at: usize,
    pub kind: u16,
    pub count: usize,
    pub data: usize,
    pub len: usize,
}

pub const EXIF: u16 = 0x8769;
pub const GPS: u16 = 0x8825;
pub const ORIENTATION: u16 = 0x0112;

impl<'a> Tiff<'a> {
    pub fn new(b: &'a [u8]) -> Option<Self> {
        is_tiff(b).then(|| Self { b, little: b[0] == b'I' })
    }
    pub fn u16(&self, i: usize) -> Option<u16> {
        self.b.get(i..i.checked_add(2)?).map(|x| [x[0], x[1]]).map(|x| if self.little { u16::from_le_bytes(x) } else { u16::from_be_bytes(x) })
    }
    pub fn u32(&self, i: usize) -> Option<u32> {
        self.b.get(i..i.checked_add(4)?).map(|x| [x[0], x[1], x[2], x[3]]).map(|x| if self.little { u32::from_le_bytes(x) } else { u32::from_be_bytes(x) })
    }
    pub fn bytes16(&self, n: u16) -> [u8; 2] {
        if self.little { n.to_le_bytes() } else { n.to_be_bytes() }
    }
    pub fn first(&self) -> Option<usize> {
        self.u32(4).map(|n| n as usize)
    }
    /// Las etiquetas de la tabla que empieza en `at`. Lo que se salga del archivo no cuenta.
    pub fn table(&self, at: usize) -> Vec<Entry> {
        let n = usize::from(self.u16(at).unwrap_or(0));
        (0..n)
            .map_while(|i| {
                let at = at + 2 + i * 12;
                self.b.get(at..at + 12)?;
                let (tag, kind, count) = (self.u16(at)?, self.u16(at + 2)?, self.u32(at + 4)? as usize);
                let one = match kind { 1 | 2 | 6 | 7 => 1, 3 | 8 => 2, 4 | 9 | 11 | 13 => 4, 5 | 10 | 12 => 8, _ => 0 };
                let len = count.checked_mul(one)?;
                let data = if len <= 4 { at + 8 } else { self.u32(at + 8)? as usize };
                let ok = data.checked_add(len).is_some_and(|e| e <= self.b.len());
                Some(Entry { tag, at, kind, count, data, len: if ok { len } else { 0 } })
            })
            .collect()
    }
    pub fn main(&self) -> Vec<Entry> {
        self.first().map(|f| self.table(f)).unwrap_or_default()
    }
    /// La tabla a la que apunta otra etiqueta de la principal.
    pub fn sub(&self, tag: u16) -> Vec<Entry> {
        self.main().iter().find(|e| e.tag == tag).and_then(|e| self.u32(e.at + 8)).map(|a| self.table(a as usize)).unwrap_or_default()
    }
    pub fn text(&self, e: &Entry) -> Option<String> {
        let t = String::from_utf8_lossy(self.b.get(e.data..e.data + e.len)?);
        let t = t.split('\0').next().unwrap_or("").trim().to_string();
        (!t.is_empty()).then_some(t)
    }
    pub fn number(&self, e: &Entry) -> Option<f64> {
        self.numbers(e).first().copied()
    }
    pub fn numbers(&self, e: &Entry) -> Vec<f64> {
        if e.len == 0 {
            return Vec::new();
        }
        (0..e.count.min(8)).filter_map(|i| match e.kind {
            3 => self.u16(e.data + i * 2).map(f64::from),
            4 => self.u32(e.data + i * 4).map(f64::from),
            5 => {
                let (a, b) = (self.u32(e.data + i * 8)?, self.u32(e.data + i * 8 + 4)?);
                (b != 0).then(|| f64::from(a) / f64::from(b))
            }
            1 => self.b.get(e.data + i).map(|b| f64::from(*b)),
            _ => None,
        }).collect()
    }
    /// Cuando se hizo; si no, cuando se digitalizo; si no, la fecha de la imagen. Y en que etiqueta.
    pub fn taken(&self) -> Option<(NaiveDateTime, u16)> {
        let own = self.sub(EXIF);
        let main = self.main();
        let found = [(&own, 0x9003), (&own, 0x9004), (&main, 0x0132)].into_iter().find_map(|(v, t)| Some((self.date(v.iter().find(|e| e.tag == t)?)?, t)));
        found
    }
    fn date(&self, e: &Entry) -> Option<NaiveDateTime> {
        NaiveDateTime::parse_from_str(std::str::from_utf8(self.b.get(e.data..e.data + e.len.min(19))?).ok()?, "%Y:%m:%d %H:%M:%S").ok()
    }
    /// Los sitios donde estan escritas esas fechas.
    pub fn dates(&self) -> Vec<usize> {
        let Some((_, tag)) = self.taken() else { return Vec::new() };
        let v = if tag == 0x0132 { self.main() } else { self.sub(EXIF) };
        v.iter().filter(|e| (e.tag == tag || tag != 0x0132 && e.tag == 0x9004) && self.date(e).is_some()).map(|e| e.data).collect()
    }
    /// Latitud y longitud, en grados.
    pub fn place(&self) -> Option<(f64, f64)> {
        let g = self.sub(GPS);
        let get = |r: u16, v: u16, minus: &str| {
            let n = self.numbers(g.iter().find(|e| e.tag == v)?);
            let d = n.first()? + n.get(1).unwrap_or(&0.0) / 60.0 + n.get(2).unwrap_or(&0.0) / 3600.0;
            let sign = g.iter().find(|e| e.tag == r).and_then(|e| self.text(e)).is_some_and(|t| t.eq_ignore_ascii_case(minus));
            Some(if sign { -d } else { d })
        };
        let (a, b) = (get(1, 2, "S")?, get(3, 4, "W")?);
        (a.abs() <= 90.0 && b.abs() <= 180.0).then_some((a, b))
    }
}

/// Un EXIF con lo justo: como hay que girar la foto, o cuando se hizo.
pub fn small(turn: Option<u16>, taken: Option<NaiveDateTime>) -> Vec<u8> {
    let mut b = b"MM\0*\0\0\0\x08".to_vec();
    let n = u16::from(turn.is_some()) + u16::from(taken.is_some());
    b.extend(n.to_be_bytes());
    let mut entry = |tag: u16, kind: u16, count: u32, v: [u8; 4]| {
        b.extend(tag.to_be_bytes());
        b.extend(kind.to_be_bytes());
        b.extend(count.to_be_bytes());
        b.extend(v);
    };
    if let Some(t) = turn {
        let t = t.to_be_bytes();
        entry(ORIENTATION, 3, 1, [t[0], t[1], 0, 0]);
    }
    let sub = 8 + 2 + 12 * u32::from(n) + 4;
    if taken.is_some() {
        entry(EXIF, 4, 1, sub.to_be_bytes());
    }
    b.extend([0; 4]);
    if let Some(d) = taken {
        b.extend(1u16.to_be_bytes());
        b.extend(0x9003u16.to_be_bytes());
        b.extend(2u16.to_be_bytes());
        b.extend(20u32.to_be_bytes());
        b.extend((sub + 2 + 12 + 4).to_be_bytes());
        b.extend([0; 4]);
        b.extend(d.format("%Y:%m:%d %H:%M:%S\0").to_string().as_bytes());
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiff(big: bool) -> Vec<u8> {
        let w = |n: u16| if big { n.to_be_bytes() } else { n.to_le_bytes() };
        let d = |n: u32| if big { n.to_be_bytes() } else { n.to_le_bytes() };
        let mut b = if big { b"MM\0*".to_vec() } else { b"II*\0".to_vec() };
        b.extend(d(8));
        b.extend(w(1));
        for (t, k, n, v) in [(0x8769, 4, 1, 26u32)] {
            b.extend(w(t));
            b.extend(w(k));
            b.extend(d(n));
            b.extend(d(v));
        }
        b.extend(d(0));
        b.extend(w(1));
        b.extend(w(0x9003));
        b.extend(w(2));
        b.extend(d(20));
        b.extend(d(44));
        b.extend(d(0));
        b.extend(b"2024:07:15 18:30:05\0");
        b
    }
    #[test]
    fn fecha_de_la_foto() {
        for big in [false, true] {
            let t = tiff(big);
            let want = NaiveDateTime::parse_from_str("2024-07-15 18:30:05", "%Y-%m-%d %H:%M:%S").ok();
            assert_eq!(find(&t), want);
            let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2, 0xFF, 0xE1];
            j.extend((t.len() as u16 + 8).to_be_bytes());
            j.extend(b"Exif\0\0");
            j.extend(&t);
            assert_eq!(find(&j), want);
            let mut w = b"RIFF....WEBPVP8XEXIF....Exif\0\0".to_vec();
            w.extend(&t);
            assert_eq!(find(&w), want);
            // Cortado por cualquier sitio, no falla.
            (0..j.len()).for_each(|n| _ = find(&j[..n]));
            (0..t.len()).for_each(|n| _ = find(&t[..n]));
        }
        assert_eq!(find(b""), None);
        assert_eq!(find(&[0xFF, 0xD8, 0xFF, 0xE1, 0, 0, 0, 0]), None);
    }
}
