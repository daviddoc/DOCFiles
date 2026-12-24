//! Lo que se sabe de un archivo por dentro, para el cuadro de propiedades.

use std::path::{Path, PathBuf};

use core_meta::Meta;

use crate::{ext, ffmpeg, tools, VIDEOS};

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Details {
    pub rows: Vec<(String, String)>,
    /// Si es de los que se pueden cambiar.
    pub meta: Option<Meta>,
}

fn time(s: f64) -> String {
    let s = s.round() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Tarda: hay que llamarlo fuera de la ventana. Un archivo estropeado no la cierra.
pub fn details(p: &Path, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> Details {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(p, dirs, old))).unwrap_or_default()
}

fn make(p: &Path, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> Details {
    let mut d = Details::default();
    let Ok(m) = std::fs::metadata(p) else { return d };
    if !m.is_file() || m.len() == 0 || crate::in_the_cloud(&m) {
        return d;
    }
    #[cfg(windows)]
    crate::win::start();
    let ext = ext(p);
    match core_meta::read(p) {
        Ok(Some(mut m)) => {
            d.rows = std::mem::take(&mut m.rows).into_iter().map(|(a, b)| (a.to_string(), b)).collect();
            d.meta = Some(m);
            return d;
        }
        Ok(None) => {}
        Err(e) => d.rows.push(("No se puede leer".into(), e.to_string())),
    }
    let mut add = |v: Vec<(&'static str, String)>| d.rows.extend(v.into_iter().map(|(a, b)| (a.to_string(), b)));
    let exe = ffmpeg(dirs);
    if core_audio::EXTS.contains(&ext.as_str()) {
        if let Ok(v) = core_audio::facts(p) {
            add(core_audio::info(p).ok().and_then(|i| i.secs).map(|s| ("Duración", time(s))).into_iter().collect());
            add(v);
            return d;
        }
    }
    if VIDEOS.contains(&ext.as_str()) || core_audio::EXTS.contains(&ext.as_str()) || ext == "opus" {
        add(core_video::info(p, exe.as_deref()).ok().and_then(|i| i.secs).map(|s| ("Duración", time(s))).into_iter().collect());
        add(core_video::facts(p, exe.as_deref()));
    } else if ext == "pdf" {
        add(pdf(p, dirs, old));
    } else if let Some((w, h)) = image::ImageReader::open(p).ok().and_then(|r| r.with_guessed_format().ok()).and_then(|r| r.into_dimensions().ok()) {
        add(vec![("Medidas", format!("{w} × {h}"))]);
    }
    d
}

/// Centimetros, y el nombre si es un papel conocido.
fn paper(w: f64, h: f64) -> String {
    let cm = |n: f64| format!("{:.1}", n / 72.0 * 2.54).replace('.', ",");
    let (a, b) = (w.min(h), w.max(h));
    let name = [("A3", 842.0, 1191.0), ("A4", 595.0, 842.0), ("A5", 420.0, 595.0), ("carta", 612.0, 792.0)].into_iter().find(|n| (n.1 - a).abs() < 4.0 && (n.2 - b).abs() < 4.0);
    format!("{} × {} cm{}", cm(w), cm(h), name.map_or(String::new(), |n| format!(" ({}{})", n.0, if w > h { " apaisado" } else { "" })))
}

#[cfg(not(windows))]
fn pdf(p: &Path, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> Vec<(&'static str, String)> {
    let Some(exe) = tools::find("pdfinfo", dirs) else { return Vec::new() };
    let a = ["-isodates".as_ref(), p.as_os_str()];
    let Ok((out, said)) = tools::run(&exe, &a, old) else { return Vec::new() };
    if said.contains("password") {
        return vec![("Protección", "Pide contraseña para abrirlo".into())];
    }
    poppler(&String::from_utf8_lossy(&out))
}

#[cfg_attr(windows, allow(dead_code))]
fn poppler(t: &str) -> Vec<(&'static str, String)> {
    let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix(':')).map(|v| v.trim().to_string()).filter(|v| !v.is_empty() && v != "none");
    // 2026-12-24T18:30:05+01
    let when = |k: &str| get(k).and_then(|v| Some(format!("{}/{}/{} {}", v.get(8..10)?, v.get(5..7)?, v.get(..4)?, v.get(11..16)?)));
    let size = get("Page size").and_then(|v| {
        let w: Vec<&str> = v.split_whitespace().collect();
        Some(paper(w.first()?.parse().ok()?, w.get(2)?.parse().ok()?))
    });
    let lock = get("Encrypted").filter(|v| v.starts_with("yes")).map(|v| {
        let no: Vec<&str> = [("print:no", "imprimir"), ("copy:no", "copiar"), ("change:no", "modificar"), ("addNotes:no", "anotar")].into_iter().filter(|x| v.contains(x.0)).map(|x| x.1).collect();
        if no.is_empty() { "Cifrado, sin limitaciones".into() } else { format!("No deja {}", no.join(", ")) }
    });
    [("Título", get("Title")), ("Autor", get("Author")), ("Asunto", get("Subject")), ("Palabras clave", get("Keywords")), ("Páginas", get("Pages")), ("Medidas de la página", size), ("Creado", when("CreationDate")), ("Modificado", when("ModDate")), ("Programa", get("Creator")), ("Hecho con", get("Producer")), ("Protección", lock), ("Versión", get("PDF version"))]
        .into_iter()
        .filter_map(|(n, v)| Some((n, v?)))
        .collect()
}

#[cfg(windows)]
fn pdf(p: &Path, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> Vec<(&'static str, String)> {
    use pdf_extract::{Document, Object};
    let _ = (dirs, old, tools::find);
    let mut v = Vec::new();
    if let Ok(d) = Document::load(p) {
        let info = d.trailer.get(b"Info").ok().and_then(|o| d.dereference(o).ok()).and_then(|o| o.1.as_dict().ok());
        let text = |k: &[u8]| {
            let Ok(Object::String(b, _)) = info?.get(k).and_then(|o| d.dereference(o)).map(|o| o.1) else { return None };
            let t = match b.strip_prefix(b"\xFE\xFF") {
                Some(b) => String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
                None => match b.strip_prefix(b"\xEF\xBB\xBF") {
                    Some(b) => String::from_utf8_lossy(b).into_owned(),
                    None => b.iter().map(|c| char::from(*c)).collect(),
                },
            };
            Some(t.trim().to_string()).filter(|t| !t.is_empty())
        };
        // D:20261224183005+01'00'
        let when = |k: &[u8]| text(k).and_then(|t| { let t = t.strip_prefix("D:").unwrap_or(&t).to_string(); Some(format!("{}/{}/{} {}:{}", t.get(6..8)?, t.get(4..6)?, t.get(..4)?, t.get(8..10)?, t.get(10..12)?)) });
        v.extend([("Título", text(b"Title")), ("Autor", text(b"Author")), ("Asunto", text(b"Subject")), ("Palabras clave", text(b"Keywords")), ("Creado", when(b"CreationDate")), ("Modificado", when(b"ModDate")), ("Programa", text(b"Creator")), ("Hecho con", text(b"Producer")), ("Versión", Some(d.version.clone()))].into_iter().filter_map(|(n, v)| Some((n, v?))));
        if d.trailer.get(b"Encrypt").is_ok() {
            v.push(("Protección", "Cifrado".into()));
        }
    }
    if let Ok(s) = crate::win::Pdf::open(p).and_then(|p| p.sizes()) {
        v.insert(0, ("Páginas", s.len().to_string()));
        // Windows las da en noventaiseisavos de pulgada.
        v.extend(s.first().map(|s| ("Medidas de la página", paper(f64::from(s.0) * 0.75, f64::from(s.1) * 0.75))));
    } else if v.is_empty() {
        v.push(("Protección", "Pide contraseña para abrirlo, o está dañado".into()));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datos_de_un_pdf() {
        let v = poppler("Title:          Acta\nAuthor:\nCreationDate:   2026-12-24T18:30:05+01\nPages:          3\nEncrypted:      yes (print:yes copy:no change:no addNotes:yes algorithm:AES)\nPage size:      841.89 x 595.276 pts (A4)\n");
        assert_eq!(v, [("Título", "Acta".to_string()), ("Páginas", "3".into()), ("Medidas de la página", "29,7 × 21,0 cm (A4 apaisado)".into()), ("Creado", "24/12/2026 18:30".into()), ("Protección", "No deja copiar, modificar".into())]);
        assert_eq!((time(65.4), time(3725.0)), ("1:05".into(), "1:02:05".into()));
    }

    #[test]
    fn de_los_de_muestra() {
        let m = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../pruebas/muestras");
        let pdf = details(&m.join("hoja.pdf"), &[], &|| false);
        assert!(cfg!(not(windows)) && tools::find("pdfinfo", &[]).is_none() || pdf.rows.iter().any(|r| r.0 == "Páginas"), "{pdf:?}");
        assert_eq!(details(&m.join("no-existe"), &[], &|| false), Details::default());
    }
}
