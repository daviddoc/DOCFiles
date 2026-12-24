//! Fotos. La imagen no se toca: solo se cambian o se quitan los bloques de datos que la acompañan.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::ops::Range;

use crate::exif::{is_tiff, small, Tiff, EXIF, GPS, ORIENTATION};
use crate::{bad, read_date, show_date, Change, Clean, Field, Meta};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Jpeg,
    Png,
    Webp,
    Heic,
    /// TIFF y los RAW que son un TIFF por dentro.
    Tiff,
}

pub fn kind(b: &[u8]) -> Option<Kind> {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Kind::Jpeg)
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Kind::Png)
    } else if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        Some(Kind::Webp)
    } else if b.get(4..8) == Some(b"ftyp") && b.get(8..12).is_some_and(|k| [&b"heic"[..], b"heix", b"hevc", b"mif1", b"msf1", b"avif"].contains(&k)) {
        Some(Kind::Heic)
    } else {
        is_tiff(b).then_some(Kind::Tiff)
    }
}

fn all(b: &[u8], what: &[u8]) -> Vec<usize> {
    let mut v = Vec::new();
    let mut i = 0;
    while let Some(rest) = b.get(i..) {
        // Buscar antes el primer signo es mucho mas rapido que comparar en cada sitio.
        let Some(n) = rest.iter().position(|c| *c == what[0]) else { break };
        if rest[n..].starts_with(what) {
            v.push(i + n);
        }
        i += n + 1;
    }
    v
}

/// Los bloques de un JPEG hasta la imagen: la clase y sus bytes, con la marca.
fn segments(b: &[u8]) -> Vec<(u8, Range<usize>)> {
    let (mut v, mut at) = (Vec::new(), 2);
    while let Some(&[0xFF, k, h, l]) = b.get(at..at + 4) {
        // Puede haber relleno entre bloques.
        if k == 0xFF {
            at += 1;
            continue;
        }
        let end = at + 2 + usize::from(u16::from_be_bytes([h, l]));
        if end > b.len() {
            break;
        }
        v.push((k, at..end));
        if k == 0xDA {
            break;
        }
        at = end;
    }
    v
}

/// Donde acaba la imagen principal. Detras puede haber otras: un mapa de luces, o el video de una foto con movimiento.
fn jpeg_end(b: &[u8]) -> Option<usize> {
    let (k, r) = segments(b).pop()?;
    if k != 0xDA {
        return None;
    }
    let mut i = r.end;
    loop {
        i += b.get(i..)?.iter().position(|c| *c == 0xFF)?;
        match *b.get(i + 1)? {
            0 | 0xD0..=0xD7 => i += 2,
            0xFF => i += 1,
            0xD9 => return Some(i + 2),
            _ => i += 2 + usize::from(u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?])),
        }
    }
}

/// Los bloques de un PNG: el nombre, los datos y el bloque entero.
fn chunks(b: &[u8]) -> Vec<([u8; 4], Range<usize>, Range<usize>)> {
    let (mut v, mut at) = (Vec::new(), 8);
    while let Some(h) = b.get(at..at + 8) {
        let n = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
        let Some(end) = (at + 12).checked_add(n).filter(|e| *e <= b.len()) else { break };
        let name = [h[4], h[5], h[6], h[7]];
        v.push((name, at + 8..at + 8 + n, at..end));
        at = end;
        if &name == b"IEND" {
            break;
        }
    }
    v
}

/// Lo mismo, de un WebP.
fn parts(b: &[u8]) -> Vec<([u8; 4], Range<usize>, Range<usize>)> {
    let (mut v, mut at) = (Vec::new(), 12);
    while let Some(h) = b.get(at..at + 8) {
        let n = u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as usize;
        let Some(end) = (at + 8).checked_add(n).filter(|e| *e <= b.len()) else { break };
        // Los de tamaño impar llevan un cero de mas.
        let next = (end + n % 2).min(b.len());
        v.push(([h[0], h[1], h[2], h[3]], at + 8..end, at..next));
        at = next;
    }
    v
}

fn crc(b: &[u8]) -> u32 {
    crate::zip::crc(b)
}

/// Donde empieza el EXIF de la foto.
fn main_exif(b: &[u8], k: Kind) -> Option<Range<usize>> {
    let skip = |r: Range<usize>| {
        let from = if b[r.clone()].starts_with(b"Exif\0\0") { r.start + 6 } else { r.start };
        is_tiff(b.get(from..r.end)?).then_some(from..r.end)
    };
    match k {
        Kind::Jpeg => segments(b).into_iter().filter(|s| s.0 == 0xE1).find_map(|s| skip(s.1.start + 4..s.1.end)),
        Kind::Png => chunks(b).into_iter().filter(|c| &c.0 == b"eXIf").find_map(|c| skip(c.1)),
        Kind::Webp => parts(b).into_iter().filter(|c| &c.0 == b"EXIF").find_map(|c| skip(c.1)),
        Kind::Heic => all(b, b"Exif\0\0").into_iter().map(|i| i + 6).find(|i| is_tiff(&b[*i..])).map(|i| i..b.len()),
        Kind::Tiff => Some(0..b.len()),
    }
}

/// El de la foto y los de las que lleve detras.
fn every_exif(b: &[u8], k: Kind) -> Vec<usize> {
    let mut v: Vec<usize> = main_exif(b, k).into_iter().map(|r| r.start).collect();
    if k != Kind::Tiff {
        v.extend(all(b, b"Exif\0\0").into_iter().map(|i| i + 6).filter(|i| is_tiff(&b[*i..])));
    }
    v.sort_unstable();
    v.dedup();
    v
}

fn xmp(b: &[u8]) -> Vec<Range<usize>> {
    let end = b"</x:xmpmeta>";
    all(b, b"<x:xmpmeta").into_iter().filter_map(|i| Some(i..i + find(&b[i..], end)? + end.len())).collect()
}

fn find(b: &[u8], what: &[u8]) -> Option<usize> {
    b.windows(what.len()).position(|w| w == what)
}

const PLACES: [&[u8]; 10] = [b"City", b"State", b"Country", b"CountryCode", b"CountryName", b"Location", b"Sublocation", b"LocationCreated", b"LocationShown", b"ProvinceState"];

/// Tapa con espacios, dentro de un texto XMP, lo que diga donde se hizo. No cambia de tamaño: nada de lo demas se mueve.
fn blank_xmp(x: &mut [u8]) -> usize {
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    let (mut i, mut n) = (0, 0);
    while i < x.len() {
        if x[i] != b':' {
            i += 1;
            continue;
        }
        let end = x[i + 1..].iter().position(|c| !word(*c)).map_or(x.len(), |e| i + 1 + e);
        let name = &x[i + 1..end];
        let from = x[..i].iter().rposition(|c| !word(*c)).map_or(0, |p| p + 1);
        if !(name.starts_with(b"GPS") || PLACES.contains(&name)) || from == 0 {
            i = end.max(i + 1);
            continue;
        }
        let cut = if x[from - 1] == b'<' {
            // Un elemento: hasta que se cierre, el mismo o con su final.
            let close: Vec<u8> = [b"</", &x[from..end], b">"].concat();
            let head = x[end..].iter().position(|c| *c == b'>').map(|e| end + e);
            match head {
                Some(h) if x[h - 1] == b'/' => Some(from - 1..h + 1),
                Some(h) => find(&x[h..], &close).map(|e| from - 1..h + e + close.len()),
                None => None,
            }
        } else if matches!(x.get(end), Some(b'=')) && matches!(x.get(end + 1), Some(b'"' | b'\'')) {
            let q = x[end + 1];
            x[end + 2..].iter().position(|c| *c == q).map(|e| from..end + 3 + e)
        } else {
            None
        };
        match cut {
            Some(r) => {
                i = r.end;
                x[r].fill(b' ');
                n += 1;
            }
            None => i = end.max(i + 1),
        }
    }
    n
}

/// Los datos de prensa (IPTC): ciudad, provincia, pais.
fn blank_iptc(b: &mut [u8]) -> usize {
    let mut n = 0;
    for i in all(b, b"8BIM\x04\x04") {
        let name = usize::from(b.get(i + 6).copied().unwrap_or(0));
        let at = i + 6 + (name + 2) / 2 * 2;
        let Some(size) = b.get(at..at + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]) as usize) else { continue };
        let end = (at + 4).saturating_add(size).min(b.len());
        let mut p = at + 4;
        while let Some(&[0x1C, rec, id, h, l]) = b.get(p..p + 5) {
            let to = p + 5 + usize::from(u16::from_be_bytes([h, l]));
            if to > end {
                break;
            }
            if rec == 2 && [26, 27, 90, 92, 95, 100, 101].contains(&id) && b[p + 5..to].iter().any(|c| *c != b' ') {
                b[p + 5..to].fill(b' ');
                n += 1;
            }
            p = to;
        }
    }
    n
}

/// Quita la tabla de la ubicacion de un EXIF, sin mover nada mas. Devuelve si la habia.
fn blank_gps(b: &mut [u8]) -> bool {
    let Some(t) = Tiff::new(b) else { return false };
    let main = t.main();
    let (Some(first), Some(e)) = (t.first(), main.iter().find(|e| e.tag == GPS)) else { return false };
    let inner = t.sub(GPS);
    let table = t.u32(e.at + 8).map(|a| a as usize);
    let less = t.bytes16(main.len() as u16 - 1);
    // Las etiquetas de detras, y lo que va tras ellas, suben un puesto.
    let (at, end) = (e.at, first + 2 + main.len() * 12 + 4);
    if end > b.len() || usize::from(t.u16(first).unwrap_or(0)) != main.len() {
        return false;
    }
    for g in &inner {
        if let Some(d) = b.get_mut(g.data..g.data + g.len) {
            d.fill(0);
        }
        b[g.at..g.at + 12].fill(0);
    }
    if let Some(a) = table.filter(|a| a + 2 <= b.len()) {
        b[a..a + 2].fill(0);
    }
    b.copy_within(at + 12..end, at);
    b[end - 12..end].fill(0);
    b[first..first + 2].copy_from_slice(&less);
    true
}

/// Quita de todos los sitios donde se hizo la foto. El archivo mide lo mismo.
fn no_place(b: &mut [u8], k: Kind) -> usize {
    let mut n = 0;
    for i in every_exif(b, k) {
        // Un EXIF no pasa de 64 KB: mas alla, seria la imagen.
        let end = (i + 65_536).min(b.len());
        n += usize::from(blank_gps(&mut b[i..end]));
    }
    for r in xmp(b) {
        n += blank_xmp(&mut b[r]);
    }
    n += blank_iptc(b);
    // El video de una foto con movimiento lo lleva a su manera.
    if let Some(end) = (k == Kind::Jpeg).then(|| jpeg_end(b)).flatten().filter(|e| find(&b[*e..], b"ftyp").is_some()) {
        for i in all(&b[end..], b"\xA9xyz").into_iter().map(|i| i + end) {
            let size = i.checked_sub(4).and_then(|s| b.get(s..i)).map_or(0, |x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]) as usize);
            if (8..256).contains(&size) && i - 4 + size <= b.len() {
                b[i..i + 4].copy_from_slice(b"free");
                b[i + 4..i - 4 + size].fill(0);
                n += 1;
            }
        }
    }
    if k == Kind::Png {
        seal(b);
    }
    n
}

/// Vuelve a poner la suma de control de los bloques de un PNG que se han cambiado.
fn seal(b: &mut [u8]) {
    for (name, _, r) in chunks(b) {
        if [b"eXIf", b"iTXt"].contains(&&name) {
            let c = crc(&b[r.start + 4..r.end - 4]);
            b[r.end - 4..r.end].copy_from_slice(&c.to_be_bytes());
        }
    }
}

fn turn(b: &[u8], k: Kind) -> Option<u16> {
    let t = Tiff::new(&b[main_exif(b, k)?])?;
    let n = t.number(t.main().iter().find(|e| e.tag == ORIENTATION)?)? as u16;
    (2..=8).contains(&n).then_some(n)
}

fn app1(tiff: &[u8]) -> Vec<u8> {
    let mut v = vec![0xFF, 0xE1];
    v.extend((tiff.len() as u16 + 8).to_be_bytes());
    v.extend(b"Exif\0\0");
    v.extend(tiff);
    v
}

/// Solo la imagen, sus colores y como hay que girarla.
fn bare(b: &[u8], k: Kind) -> io::Result<Vec<u8>> {
    let turn = turn(b, k);
    let mut out = Vec::with_capacity(b.len());
    match k {
        Kind::Jpeg => {
            let end = jpeg_end(b).ok_or_else(|| bad("la foto está incompleta"))?;
            let v = segments(b);
            out.extend(&b[..2]);
            let mut put = turn.map(|t| app1(&small(Some(t), None)));
            for (kind, r) in &v {
                // El JFIF va siempre el primero.
                if *kind != 0xE0 {
                    out.extend(put.take().unwrap_or_default());
                }
                let keep = match kind {
                    0xE0 => b[r.start + 4..].starts_with(b"JFIF"),
                    0xE2 => b[r.start + 4..].starts_with(b"ICC_PROFILE"),
                    0xEE => b[r.start + 4..].starts_with(b"Adobe"),
                    0xE1..=0xEF | 0xFE => false,
                    _ => true,
                };
                if keep {
                    out.extend(&b[r.clone()]);
                }
            }
            out.extend(&b[v.last().map_or(end, |s| s.1.end)..end]);
        }
        Kind::Png => {
            out.extend(&b[..8]);
            for (name, _, r) in chunks(b) {
                if [b"eXIf", b"tEXt", b"zTXt", b"iTXt", b"tIME"].contains(&&name) {
                    continue;
                }
                out.extend(&b[r]);
                if let Some(t) = turn.filter(|_| &name == b"IHDR") {
                    let t = small(Some(t), None);
                    let from = out.len() + 4;
                    out.extend((t.len() as u32).to_be_bytes());
                    out.extend(b"eXIf");
                    out.extend(t);
                    let c = crc(&out[from..]);
                    out.extend(c.to_be_bytes());
                }
            }
        }
        Kind::Webp => {
            out.extend(&b[..12]);
            for (name, data, r) in parts(b) {
                if [b"EXIF", b"XMP "].contains(&&name) {
                    continue;
                }
                let at = out.len();
                out.extend(&b[r]);
                if &name == b"VP8X" && !data.is_empty() {
                    out[at + 8] &= if turn.is_some() { !0x04 } else { !0x0C };
                }
            }
            if let Some(t) = turn {
                let t = small(Some(t), None);
                out.extend(b"EXIF");
                out.extend((t.len() as u32).to_le_bytes());
                out.extend(&t);
            }
            let n = (out.len() as u32 - 8).to_le_bytes();
            out[4..8].copy_from_slice(&n);
        }
        Kind::Heic | Kind::Tiff => return Err(io::Error::other("en este formato solo se puede quitar la ubicación")),
    }
    Ok(out)
}

fn set_taken(b: Vec<u8>, k: Kind, t: &str) -> io::Result<Vec<u8>> {
    let d = read_date(t).ok_or_else(|| bad("la fecha no se entiende: escríbela como 31/12/2026 18:30"))?;
    let mut b = b;
    match main_exif(&b, k) {
        Some(r) => {
            let at = Tiff::new(&b[r.clone()]).map(|t| t.dates()).unwrap_or_default();
            if at.is_empty() {
                return Err(bad("la foto no lleva ninguna fecha que cambiar"));
            }
            let text = d.format("%Y:%m:%d %H:%M:%S").to_string();
            at.iter().for_each(|a| b[r.start + a..r.start + a + 19].copy_from_slice(text.as_bytes()));
            if k == Kind::Png {
                seal(&mut b);
            }
            Ok(b)
        }
        None if k == Kind::Jpeg => {
            let v = segments(&b);
            let at = v.first().filter(|s| s.0 == 0xE0).map_or(2, |s| s.1.end);
            b.splice(at..at, app1(&small(None, Some(d))));
            Ok(b)
        }
        None => Err(bad("la foto no lleva ninguna fecha que cambiar")),
    }
}

/// La imagen, punto por punto. `None`: no se sabe leer.
fn pixels(b: &[u8]) -> Option<u64> {
    let i = image::load_from_memory(b).ok()?;
    let mut h = DefaultHasher::new();
    (i.width(), i.height(), i.as_bytes()).hash(&mut h);
    Some(h.finish())
}

pub fn change(b: &[u8], c: &Change) -> io::Result<Vec<u8>> {
    let k = kind(b).ok_or_else(|| bad("no se conoce el formato"))?;
    let mut new = match c.clean {
        Some(Clean::All) => bare(b, k)?,
        Some(Clean::Place) if k == Kind::Tiff => return Err(io::Error::other("en este formato no se puede cambiar nada")),
        Some(Clean::Place) => {
            let mut v = b.to_vec();
            no_place(&mut v, k);
            v
        }
        None => b.to_vec(),
    };
    for (f, t) in &c.fields {
        match f {
            Field::Taken if k != Kind::Tiff => new = set_taken(new, k, t)?,
            _ => return Err(io::Error::other(format!("en una foto no se puede cambiar «{}»", f.name()))),
        }
    }
    if new == b {
        return Ok(new);
    }
    // Antes de darlo por bueno: que siga siendo la misma imagen, y que se haya quitado de verdad.
    if let Some(p) = pixels(b) {
        if pixels(&new) != Some(p) {
            return Err(bad("la foto no queda igual, y se ha dejado como estaba"));
        }
    }
    let after = read(&new);
    if c.clean.is_some() && after.carries.contains(&"ubicación") || c.clean == Some(Clean::All) && c.fields.is_empty() && !after.carries.is_empty() {
        return Err(bad("no se han podido quitar todos los datos, y se ha dejado como estaba"));
    }
    Ok(new)
}

fn exposure(s: f64) -> String {
    if s > 0.0 && s < 0.4 { format!("1/{:.0} s", 1.0 / s) } else { format!("{} s", short(s)) }
}
fn short(n: f64) -> String {
    let t = format!("{n:.1}");
    t.strip_suffix(".0").unwrap_or(&t).replace('.', ",")
}

pub fn read(b: &[u8]) -> Meta {
    let mut m = Meta::default();
    let Some(k) = kind(b) else { return m };
    let exif = main_exif(b, k);
    let tiff = exif.clone().and_then(|r| Tiff::new(&b[r]));
    let size = image::ImageReader::new(io::Cursor::new(b)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok());
    let (main, own) = tiff.as_ref().map(|t| (t.main(), t.sub(EXIF))).unwrap_or_default();
    let text = |v: &[crate::exif::Entry], tag| v.iter().find(|e| e.tag == tag).and_then(|e| tiff.as_ref()?.text(e));
    let num = |v: &[crate::exif::Entry], tag| v.iter().find(|e| e.tag == tag).and_then(|e| tiff.as_ref()?.number(e));
    let size = size.or_else(|| Some((num(&own, 0xA002)? as u32, num(&own, 0xA003)? as u32)));
    if let Some((w, h)) = size {
        // Girada, como se ve.
        let (w, h) = if turn(b, k).is_some_and(|t| t >= 5) && k != Kind::Heic { (h, w) } else { (w, h) };
        let n = f64::from(w) * f64::from(h) / 1e6;
        m.rows.push(("Medidas", if n < 0.95 { format!("{w} × {h}") } else { format!("{w} × {h} ({} megapíxeles)", short(n)) }));
    }
    let taken = tiff.as_ref().and_then(Tiff::taken);
    if let Some((d, _)) = taken.filter(|_| k == Kind::Tiff) {
        m.rows.push((Field::Taken.name(), show_date(d)));
    }
    let camera = match (text(&main, 0x010F), text(&main, 0x0110)) {
        (Some(a), Some(b)) => Some(if b.to_lowercase().starts_with(&a.to_lowercase()) { b } else { format!("{a} {b}") }),
        (a, b) => a.or(b),
    };
    let shot: Vec<String> = [
        num(&own, 0x829A).map(exposure),
        num(&own, 0x829D).filter(|n| *n > 0.0).map(|n| format!("f/{}", short(n))),
        num(&own, 0x8827).map(|n| format!("ISO {n}")),
        num(&own, 0x920A).filter(|n| *n > 0.0).map(|n| format!("{} mm", short(n))),
    ].into_iter().flatten().collect();
    let serial = text(&own, 0xA431);
    let author = text(&main, 0x013B);
    for (name, v) in [("Cámara", camera.clone()), ("Objetivo", text(&own, 0xA434)), ("Exposición", (!shot.is_empty()).then(|| shot.join("   "))), ("Número de serie", serial.clone()), ("Autor", author.clone()), ("Derechos", text(&main, 0x8298)), ("Descripción", text(&main, 0x010E)), ("Programa", text(&main, 0x0131))] {
        m.rows.extend(v.map(|v| (name, v)));
    }
    m.place = tiff.as_ref().and_then(Tiff::place);
    // Lo mismo que se quitaria, contado sobre una copia de los textos.
    let texts: Vec<Vec<u8>> = xmp(b).into_iter().map(|r| b[r].to_vec()).collect();
    let mut press: Vec<u8> = if k == Kind::Jpeg { segments(b).into_iter().filter(|s| s.0 == 0xED).flat_map(|s| b[s.1].to_vec()).collect() } else { Vec::new() };
    let told = !press.is_empty();
    let there = tiff.as_ref().is_some_and(|t| t.sub(GPS).iter().any(|e| (1..=4).contains(&e.tag))) || texts.iter().any(|t| blank_xmp(&mut t.clone()) > 0) || blank_iptc(&mut press) > 0;
    let note = match k {
        Kind::Jpeg => segments(b).iter().any(|s| s.0 == 0xFE),
        Kind::Png => chunks(b).iter().any(|c| [b"tEXt", b"zTXt", b"iTXt"].contains(&&c.0)),
        _ => false,
    };
    // El video de una foto con movimiento cuenta: enseña y se oye lo de antes de la foto.
    let film = k == Kind::Jpeg && jpeg_end(b).is_some_and(|e| find(&b[e..], b"ftyp").is_some());
    let more = main.iter().any(|e| ![ORIENTATION, EXIF, GPS].contains(&e.tag)) || !own.is_empty();
    for (on, t) in [
        (there, "ubicación"), (camera.is_some(), "cámara"), (serial.is_some(), "número de serie"), (author.is_some(), "autor"), (taken.is_some(), "fecha"), (film, "un vídeo corto"),
        (note, "comentarios"), (told || !texts.is_empty(), "textos añadidos por programas"),
    ] {
        if on {
            m.carries.push(t);
        }
    }
    if m.carries.is_empty() && more {
        m.carries.push("datos técnicos");
    }
    if k != Kind::Tiff {
        // Sin EXIF se puede poner uno; con el y sin fecha, no.
        if taken.is_some() || k == Kind::Jpeg && exif.is_none() {
            m.fields.push((Field::Taken, taken.map(|t| show_date(t.0)).unwrap_or_default()));
        }
        if there {
            m.clean.push(Clean::Place);
        }
        if k != Kind::Heic && !m.carries.is_empty() {
            m.clean.push(Clean::All);
        }
    }
    m.note = match k {
        Kind::Tiff => Some("En este formato los datos solo se pueden ver"),
        Kind::Heic => Some("En este formato se puede quitar la ubicación, pero no lo demás"),
        _ => None,
    };
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    const X: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:Description exif:GPSLatitude="41,39.1N" xmp:Rating="5" photoshop:City='Valladolid'><Iptc4xmpExt:LocationCreated><rdf:Bag><rdf:li Iptc4xmpExt:City="Valladolid"/></rdf:Bag></Iptc4xmpExt:LocationCreated><dc:title>Con sitio: Location</dc:title></rdf:Description></x:xmpmeta>"#;

    fn tiff(gps: bool) -> Vec<u8> {
        // Marca, giro, fecha y ubicacion, en orden.
        let mut b = b"II*\0\x08\0\0\0".to_vec();
        let n: u16 = if gps { 4 } else { 3 };
        let after = 8 + 2 + u32::from(n) * 12 + 4;
        b.extend(n.to_le_bytes());
        let e = |b: &mut Vec<u8>, t: u16, k: u16, c: u32, v: u32| {
            b.extend(t.to_le_bytes());
            b.extend(k.to_le_bytes());
            b.extend(c.to_le_bytes());
            b.extend(v.to_le_bytes());
        };
        e(&mut b, 0x010F, 2, 6, after);
        e(&mut b, ORIENTATION, 3, 1, 6);
        e(&mut b, EXIF, 4, 1, after + 6);
        let sub = after + 6 + 2 + 12 + 4 + 20;
        if gps {
            e(&mut b, GPS, 4, 1, sub);
        }
        b.extend([0; 4]);
        b.extend(b"Canon\0");
        b.extend(1u16.to_le_bytes());
        e(&mut b, 0x9003, 2, 20, after + 6 + 2 + 12 + 4);
        b.extend([0; 4]);
        b.extend(b"2024:07:15 18:30:05\0");
        if gps {
            let v = sub + 2 + 4 * 12 + 4;
            b.extend(4u16.to_le_bytes());
            e(&mut b, 1, 2, 2, u32::from(b'N'));
            e(&mut b, 2, 5, 3, v);
            e(&mut b, 3, 2, 2, u32::from(b'W'));
            e(&mut b, 4, 5, 3, v + 24);
            b.extend([0; 4]);
            for (n, d) in [(41u32, 1u32), (39, 1), (81, 10), (4, 1), (43, 1), (30, 1)] {
                b.extend(n.to_le_bytes());
                b.extend(d.to_le_bytes());
            }
        }
        b
    }
    fn picture(f: image::ImageFormat) -> Vec<u8> {
        let i = image::RgbImage::from_fn(40, 24, |x, y| image::Rgb([x as u8 * 6, y as u8 * 10, 90]));
        let mut c = io::Cursor::new(Vec::new());
        i.write_to(&mut c, f).unwrap();
        c.into_inner()
    }
    fn jpeg() -> Vec<u8> {
        let b = picture(image::ImageFormat::Jpeg);
        let mut out = b[..2].to_vec();
        out.extend(app1(&tiff(true)));
        out.extend([0xFF, 0xE1]);
        let x = [b"http://ns.adobe.com/xap/1.0/\0", X.as_bytes()].concat();
        out.extend((x.len() as u16 + 2).to_be_bytes());
        out.extend(x);
        let city = b"Photoshop 3.0\08BIM\x04\x04\0\0\0\0\0\x0F\x1C\x02\x5A\0\x0AValladolid\0";
        out.extend([0xFF, 0xED]);
        out.extend((city.len() as u16 + 2).to_be_bytes());
        out.extend(city);
        out.extend(b"\xFF\xFE\0\x06hola");
        out.extend(&b[2..]);
        // Una foto con movimiento.
        out.extend(b"\0\0\0\x10ftypmp42\0\0\0\0\0\0\0\x1E\xA9xyz\0\x12\x15\xC7+41.6523-004.7245/");
        out
    }
    fn go(b: &[u8], clean: Option<Clean>, date: Option<&str>) -> io::Result<Vec<u8>> {
        change(b, &Change { fields: date.map(|d| (Field::Taken, d.to_string())).into_iter().collect(), clean })
    }
    fn has(b: &[u8], t: &str) -> bool {
        find(b, t.as_bytes()).is_some()
    }

    #[test]
    fn se_leen_los_datos() {
        let m = read(&jpeg());
        let (a, o) = m.place.unwrap();
        assert!((a - 41.65225).abs() < 1e-4 && (o + 4.725).abs() < 1e-4, "{a} {o}");
        assert!(m.rows.contains(&("Cámara", "Canon".into())) && m.rows[0].1 == "24 × 40", "{:?}", m.rows);
        assert_eq!(m.fields, [(Field::Taken, "15/07/2024 18:30:05".into())]);
        assert_eq!(m.clean, [Clean::Place, Clean::All]);
        assert_eq!(m.carries, ["ubicación", "cámara", "fecha", "un vídeo corto", "comentarios", "textos añadidos por programas"]);
    }

    #[test]
    fn quitar_solo_la_ubicacion() {
        let old = jpeg();
        let new = go(&old, Some(Clean::Place), None).unwrap();
        assert_eq!(new.len(), old.len());
        assert!(!has(&new, "Valladolid") && !has(&new, "GPSLat") && !has(&new, "41.6523") && has(&new, "xmp:Rating=\"5\"") && has(&new, "Con sitio: Location"));
        let m = read(&new);
        assert_eq!((m.place, m.clean.as_slice()), (None, &[Clean::All][..]));
        assert_eq!(m.fields[0].1, "15/07/2024 18:30:05");
        assert!(m.rows.iter().any(|r| r.0 == "Cámara") && turn(&new, Kind::Jpeg) == Some(6));
        // Ni un resto de las coordenadas en el EXIF.
        let r = main_exif(&new, Kind::Jpeg).unwrap();
        assert!(!has(&new[r.start..r.start + tiff(true).len()], "\u{29}\0\0\0\u{1}\0\0\0"));
        // Otra vez no cambia nada.
        assert_eq!(go(&new, Some(Clean::Place), None).unwrap(), new);
    }

    #[test]
    fn quitarlo_todo_deja_la_imagen_y_el_giro() {
        let new = go(&jpeg(), Some(Clean::All), None).unwrap();
        let m = read(&new);
        assert!(m.carries.is_empty() && m.clean.is_empty() && m.rows.len() == 1, "{m:?}");
        assert_eq!(turn(&new, Kind::Jpeg), Some(6));
        assert!(!has(&new, "ftyp") && !has(&new, "hola") && !has(&new, "Canon"));
        let dated = go(&jpeg(), Some(Clean::All), Some("01/02/2025 09:00"));
        // Con el giro puesto ya no hay donde escribir la fecha: se dice, y no se cambia nada.
        assert!(dated.is_err());
    }

    #[test]
    fn cambiar_la_fecha() {
        let new = go(&jpeg(), None, Some("01/02/2025 09:00")).unwrap();
        assert_eq!(read(&new).fields[0].1, "01/02/2025 09:00:00");
        // Una sin datos.
        let b = picture(image::ImageFormat::Jpeg);
        assert_eq!(read(&b).fields, [(Field::Taken, String::new())]);
        let new = go(&b, None, Some("2025-02-01 09:00:30")).unwrap();
        assert_eq!(read(&new).fields[0].1, "01/02/2025 09:00:30");
        assert_eq!(crate::exif::Tiff::new(&new[main_exif(&new, Kind::Jpeg).unwrap()]).unwrap().taken().unwrap().1, 0x9003);
        assert!(go(&b, None, Some("ayer")).is_err());
    }

    #[test]
    fn png_y_webp() {
        let p = picture(image::ImageFormat::Png);
        let mut b = p[..33].to_vec();
        for (n, d) in [(b"eXIf", tiff(true)), (b"tEXt", b"Author\0Ana".to_vec()), (b"iTXt", [b"XML:com.adobe.xmp\0\0\0\0\0", X.as_bytes()].concat())] {
            b.extend((d.len() as u32).to_be_bytes());
            let from = b.len();
            b.extend(n);
            b.extend(d);
            let c = crc(&b[from..]);
            b.extend(c.to_be_bytes());
        }
        b.extend(&p[33..]);
        let new = go(&b, Some(Clean::Place), Some("01/02/2025 09:00")).unwrap();
        assert!(read(&new).place.is_none() && !has(&new, "Valladolid") && has(&new, "Ana"));
        assert_eq!(read(&new).fields[0].1, "01/02/2025 09:00:00");
        let sums = |b: &[u8]| chunks(b).iter().all(|c| crc(&b[c.2.start + 4..c.2.end - 4]).to_be_bytes() == b[c.2.end - 4..c.2.end]);
        assert!(sums(&new));
        let new = go(&b, Some(Clean::All), None).unwrap();
        assert!(read(&new).carries.is_empty() && !has(&new, "Ana") && turn(&new, Kind::Png) == Some(6) && sums(&new));

        let w = picture(image::ImageFormat::WebP);
        let mut b = w[..12].to_vec();
        b.extend(b"VP8X\x0A\0\0\0\x0C\0\0\0\x27\0\0\x17\0\0");
        b.extend(&w[12..]);
        let t = tiff(true);
        b.extend(b"EXIF");
        b.extend((t.len() as u32).to_le_bytes());
        b.extend(&t);
        let n = (b.len() as u32 - 8).to_le_bytes();
        b[4..8].copy_from_slice(&n);
        assert!(read(&b).place.is_some());
        assert!(read(&go(&b, Some(Clean::Place), None).unwrap()).place.is_none());
        let new = go(&b, Some(Clean::All), None).unwrap();
        assert!(read(&new).carries.is_empty() && turn(&new, Kind::Webp) == Some(6));
    }

    #[test]
    fn lo_dañado_no_rompe_nada() {
        let b = jpeg();
        for n in (0..b.len()).step_by(3) {
            let _ = read(&b[..n]);
            let _ = go(&b[..n], Some(Clean::Place), Some("01/02/2025 09:00"));
            let _ = go(&b[..n], Some(Clean::All), None);
        }
        let head = b.len() - picture(image::ImageFormat::Jpeg).len();
        for i in 0..head {
            let mut c = b.clone();
            c[i] ^= 0xFF;
            let _ = read(&c);
            if let Ok(new) = go(&c, Some(Clean::Place), None) {
                assert_eq!(new.len(), c.len());
            }
        }
    }
}
