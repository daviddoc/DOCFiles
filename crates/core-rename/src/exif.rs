//! La fecha en que se hizo una foto, sin mas: ni la imagen ni el resto de sus datos.

use std::io::Read;
use std::path::Path;

use chrono::NaiveDateTime;

/// Los datos van al principio, tambien en HEIC, WebP y en los RAW mas corrientes.
const HEAD: u64 = 1 << 20;

pub fn taken(p: &Path) -> Option<NaiveDateTime> {
    let mut b = Vec::new();
    std::fs::File::open(p).ok()?.take(HEAD).read_to_end(&mut b).ok()?;
    find(&b)
}

fn find(b: &[u8]) -> Option<NaiveDateTime> {
    let tiff = |b: &[u8]| b.starts_with(b"II*\0") || b.starts_with(b"MM\0*");
    if tiff(b) {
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
    (0..b.len().saturating_sub(16)).filter(|i| b[*i..].starts_with(b"Exif") || b[*i..].starts_with(b"eXIf")).find_map(|i| (4..12).map(|n| &b[i + n..]).find(|t| tiff(t)).and_then(read))
}

fn read(b: &[u8]) -> Option<NaiveDateTime> {
    let little = b.first()? == &b'I';
    let u16_ = |i: usize| b.get(i..i + 2).map(|x| if little { u16::from_le_bytes([x[0], x[1]]) } else { u16::from_be_bytes([x[0], x[1]]) });
    let u32_ = |i: usize| b.get(i..i + 4).map(|x| [x[0], x[1], x[2], x[3]]).map(|x| if little { u32::from_le_bytes(x) } else { u32::from_be_bytes(x) } as usize);
    // El valor de una etiqueta en la tabla que empieza en `at`.
    let tag = |at: usize, want: u16| (0..usize::from(u16_(at)?)).map(|n| at + 2 + n * 12).find(|e| u16_(*e) == Some(want)).and_then(|e| u32_(e + 8));
    let text = |at: usize| NaiveDateTime::parse_from_str(std::str::from_utf8(b.get(at..at + 19)?).ok()?, "%Y:%m:%d %H:%M:%S").ok();
    let first = u32_(4)?;
    // Cuando se hizo; si no, cuando se digitalizo; si no, la fecha de la imagen.
    let own = tag(first, 0x8769).and_then(|sub| [0x9003, 0x9004].into_iter().find_map(|t| text(tag(sub, t)?)));
    own.or_else(|| text(tag(first, 0x0132)?))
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
