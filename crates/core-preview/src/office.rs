//! El texto de los documentos de Word, Excel, PowerPoint y LibreOffice. Sin formato: es para saber que documento es.

use std::io::{self, Read, Seek};

use crate::zip::{self, Item};

const XML: usize = 12 << 20;
/// Con esto sobra para llenar la vista previa.
const ENOUGH: usize = 60_000;

enum Ev<'a> {
    Open(&'a str, &'a str),
    Close(&'a str),
    Text(&'a str),
}

/// Recorre un XML. `f` devuelve `false` para dejarlo.
fn walk(s: &str, mut f: impl FnMut(Ev) -> bool) {
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        if i > 0 && !f(Ev::Text(&rest[..i])) {
            return;
        }
        let Some(j) = rest[i..].find('>') else { return };
        let tag = &rest[i + 1..i + j];
        rest = &rest[i + j + 1..];
        if tag.starts_with(['?', '!']) {
            continue;
        }
        let go = if let Some(n) = tag.strip_prefix('/') {
            f(Ev::Close(n.trim()))
        } else {
            let (body, alone) = tag.strip_suffix('/').map_or((tag, false), |t| (t, true));
            let (n, attrs) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
            f(Ev::Open(n, attrs)) && (!alone || f(Ev::Close(n)))
        };
        if !go {
            return;
        }
    }
}

fn attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let i = attrs.find(&format!("{name}=\""))? + name.len() + 2;
    attrs[i..].split('"').next()
}

fn push(out: &mut String, s: &str) {
    if !s.contains('&') {
        out.push_str(s);
        return;
    }
    let mut parts = s.split('&');
    out.push_str(parts.next().unwrap_or(""));
    for p in parts {
        let Some((e, r)) = p.split_once(';') else {
            out.push('&');
            out.push_str(p);
            continue;
        };
        let c = match e {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => e.strip_prefix('#').and_then(|n| n.strip_prefix('x').map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())).and_then(char::from_u32),
        };
        out.extend(c);
        out.push_str(r);
    }
}

pub fn text(f: &mut (impl Read + Seek), items: &[Item], ext: &str) -> Option<io::Result<String>> {
    let mut xml = |name: &str| -> io::Result<String> {
        let i = items.iter().find(|i| i.name == name).ok_or_else(|| io::Error::other("no tiene la forma esperada"))?;
        Ok(String::from_utf8_lossy(&zip::read(f, i, XML)?).into_owned())
    };
    Some(match ext {
        "docx" | "docm" | "dotx" => xml("word/document.xml").map(|x| words(&x)),
        "odt" | "ott" | "odp" | "ods" => xml("content.xml").map(|x| open(&x, ext == "ods")),
        "pptx" | "pptm" | "ppsx" => {
            let mut n: Vec<u32> = items.iter().filter_map(|i| i.name.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?.parse().ok()).collect();
            n.sort_unstable();
            let mut out = String::new();
            for i in n {
                let Ok(x) = xml(&format!("ppt/slides/slide{i}.xml")) else { continue };
                out += &format!("— Diapositiva {i} —\n{}\n", words(&x));
                if out.len() > ENOUGH {
                    break;
                }
            }
            Ok(out)
        }
        "xlsx" | "xlsm" => {
            let shared = xml("xl/sharedStrings.xml").map(|x| strings(&x)).unwrap_or_default();
            let first = items.iter().map(|i| i.name.as_str()).filter(|n| n.starts_with("xl/worksheets/sheet")).min_by_key(|n| (n.len(), *n)).unwrap_or("");
            xml(first).map(|x| sheet(&x, &shared))
        }
        _ => return None,
    })
}

/// Word (`w:`) y PowerPoint (`a:`) se parecen lo bastante.
fn words(x: &str) -> String {
    let (mut out, mut on) = (String::new(), false);
    walk(x, |e| {
        match e {
            Ev::Open("w:t" | "a:t", _) => on = true,
            Ev::Close("w:t" | "a:t") => on = false,
            Ev::Close("w:p" | "a:p" | "w:br" | "a:br") => out.push('\n'),
            Ev::Close("w:tab") => out.push_str("    "),
            Ev::Close("w:tc") => {
                // Las celdas de una fila, en la misma linea.
                while out.ends_with('\n') {
                    out.pop();
                }
                out.push_str("  |  ");
            }
            Ev::Close("w:tr") => out.push('\n'),
            Ev::Text(t) if on => push(&mut out, t),
            _ => {}
        }
        out.len() < ENOUGH
    });
    out
}

fn open(x: &str, sheet: bool) -> String {
    let (mut out, mut on, mut note) = (String::new(), false, 0);
    walk(x, |e| {
        match e {
            Ev::Open("office:body", _) => on = true,
            Ev::Open("office:annotation" | "presentation:notes", _) => note += 1,
            Ev::Close("office:annotation" | "presentation:notes") => note -= 1,
            Ev::Close("text:p" | "text:h") if on && note == 0 => out.push_str(if sheet { "  |  " } else { "\n" }),
            Ev::Close("table:table-row") if sheet && !out.ends_with('\n') => out.push('\n'),
            Ev::Close("text:tab") => out.push_str("    "),
            Ev::Close("text:s") => out.push(' '),
            Ev::Text(t) if on && note == 0 => push(&mut out, t.trim_matches('\n')),
            _ => {}
        }
        out.len() < ENOUGH
    });
    out
}

fn strings(x: &str) -> Vec<String> {
    let (mut v, mut on) = (Vec::new(), false);
    walk(x, |e| {
        match e {
            Ev::Open("si", _) => v.push(String::new()),
            Ev::Open("t", _) => on = true,
            Ev::Close("t") => on = false,
            Ev::Text(t) if on => {
                if let Some(s) = v.last_mut() {
                    push(s, t);
                }
            }
            _ => {}
        }
        true
    });
    v
}

fn sheet(x: &str, shared: &[String]) -> String {
    let (mut out, mut on, mut by_index, mut cell) = (String::new(), false, false, String::new());
    walk(x, |e| {
        match e {
            Ev::Open("c", a) => {
                by_index = attr(a, "t") == Some("s");
                cell.clear();
            }
            Ev::Open("v" | "t", _) => on = true,
            Ev::Close("v" | "t") => on = false,
            Ev::Text(t) if on => push(&mut cell, t),
            Ev::Close("c") => {
                let s = if by_index { cell.parse::<usize>().ok().and_then(|i| shared.get(i)).map_or("", String::as_str) } else { &cell };
                out.push_str(s);
                out.push_str("  |  ");
            }
            Ev::Close("row") => out.push('\n'),
            _ => {}
        }
        out.len() < ENOUGH
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_saca_el_texto() {
        assert_eq!(words("<?xml?><w:p><w:r><w:t xml:space=\"preserve\">Año &amp; </w:t></w:r><w:t>m&#225;s</w:t></w:p><w:p/><w:instrText>NO</w:instrText>"), "Año & más\n\n");
        assert_eq!(words("<w:tr><w:tc><w:p><w:t>a</w:t></w:p></w:tc><w:tc><w:p><w:t>b</w:t></w:p></w:tc></w:tr>"), "a  |  b  |  \n");
        let s = strings("<si><t>uno</t></si><si><r><t>d</t></r><r><t>os</t></r></si>");
        assert_eq!(sheet("<row><c r=\"A1\" t=\"s\"><v>1</v></c><c><f>1+2</f><v>3</v></c><c t=\"s\"><v>99</v></c></row>", &s), "dos  |  3  |    |  \n");
        assert_eq!(open("<x>no</x><office:body><text:h>T</text:h><text:p>a<text:tab/>b</text:p>", false), "T\na    b\n");
        assert_eq!(words("<w:t>roto"), "");
    }
}
