// Copiado de rustyfiles (https://github.com/gelenmedya/rustyfiles), commit c8f38642, `crates/rf-convert/src/text.rs`.
// Copyright (c) 2026 Özer Güzel (gelenmedya). Licencia MIT: el texto esta en `LICENSE-rustyfiles`.
// Cambios en DOCFiles: solo estas dos funciones, y la pagina de codigos por defecto es Windows-1252, no la turca.

/// A text file's bytes as text: UTF-8 (with or without its mark), or UTF-16 with its mark. A file whose first byte that is no UTF-8
/// comes before any UTF-8 letter is read as Windows-1254, the Turkish ANSI page Notepad and Excel used to write.
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let utf16 = |rest: &[u8], le: bool| {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, false);
    }
    let bad = match std::str::from_utf8(bytes) {
        Ok(text) => return text.to_string(),
        Err(bad) => bad,
    };
    // UTF-8 with a fault in it stays UTF-8: a file cut off inside its last character, or a stray byte after letters that were UTF-8
    if bad.error_len().is_none() || !bytes[..bad.valid_up_to()].is_ascii() {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    // not UTF-8: Windows-1252. It differs from Latin-1 in 0x80-0x9F: the euro
    // sign, curly quotes and dashes there, not control characters; the seven codes it leaves free stay as they are
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}',
        '\u{2039}', '\u{0152}', '\u{8D}', '\u{017D}', '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}',
        '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{9D}', '\u{017E}', '\u{0178}',
    ];
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => HIGH[usize::from(b - 0x80)],
            b => b as char,
        })
        .collect()
}

/// The character references of HTML that pages use: the five of XML, `&nbsp;` and a few typographic ones by name, and every one by
/// number. An unknown one stays as written.
pub(crate) fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let end = rest[1..].find(';').map(|e| e + 1).filter(|&e| e <= 12);
        let Some(end) = end else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            "hellip" => Some('…'),
            "laquo" => Some('«'),
            "raquo" => Some('»'),
            "ldquo" => Some('“'),
            "rdquo" => Some('”'),
            "lsquo" => Some('‘'),
            "rsquo" => Some('’'),
            "copy" => Some('©'),
            "reg" => Some('®'),
            "euro" => Some('€'),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        if name == "shy" {
            // (a soft hyphen: only a place where a word may break)
            rest = &rest[end + 1..];
            continue;
        }
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}
