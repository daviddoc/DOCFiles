//! Word, Excel, PowerPoint y LibreOffice. Sus datos estan en un XML pequeño dentro del ZIP; el contenido no se toca.

use std::io;
use std::ops::Range;

use roxmltree::{Document, Node};

use crate::zip::Zip;
use crate::{bad, Change, Clean, Field, Meta};

pub const EXTS: [&str; 20] = ["docx", "docm", "dotx", "dotm", "xlsx", "xlsm", "xltx", "xltm", "pptx", "pptm", "potx", "ppsx", "odt", "ods", "odp", "odg", "ott", "ots", "otp", "odf"];

const CORE: &str = "docProps/core.xml";
const APP: &str = "docProps/app.xml";
const META: &str = "meta.xml";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const CP: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const ODF: &str = "urn:oasis:names:tc:opendocument:xmlns:meta:1.0";

/// Los nombres dentro del XML, en Office y en LibreOffice.
fn tag(f: Field, odf: bool) -> (&'static str, &'static str, &'static str) {
    match (f, odf) {
        (Field::Title, _) => (DC, "dc", "title"),
        (Field::Subject, _) => (DC, "dc", "subject"),
        (Field::Author, false) => (DC, "dc", "creator"),
        // En LibreOffice, `dc:creator` es quien lo modifico por ultima vez.
        (Field::Author, true) => (ODF, "meta", "initial-creator"),
        (Field::Keywords, false) => (CP, "cp", "keywords"),
        (Field::Keywords, true) => (ODF, "meta", "keyword"),
        (Field::Taken, _) => ("", "", ""),
    }
}

struct Xml {
    /// El archivo dentro del ZIP.
    name: &'static str,
    text: String,
}

fn xml(z: &Zip, name: &'static str) -> Option<Xml> {
    let b = z.read(name)?;
    // Hay quien pone una marca delante.
    let t = String::from_utf8(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b).to_vec()).ok()?;
    Document::parse(&t).ok()?;
    Some(Xml { name, text: t })
}

impl Xml {
    fn with<T>(&self, f: impl FnOnce(&Document) -> T) -> T {
        f(&Document::parse(&self.text).expect("ya se ha leido"))
    }
    fn all(&self, ns: &str, name: &str) -> Vec<String> {
        self.with(|d| d.descendants().filter(|n| n.has_tag_name((ns, name))).map(|n| content(&n)).filter(|t| !t.is_empty()).collect())
    }
    /// En `app.xml`, sin mirar de que espacio es.
    fn any(&self, name: &str) -> Option<String> {
        self.with(|d| d.descendants().find(|n| n.tag_name().name() == name).map(|n| content(&n)).filter(|t| !t.is_empty()))
    }
    /// Quita esos elementos y, si `to` no esta vacio, pone uno con cada texto donde estaba el primero, o al final.
    fn set(&mut self, ns: &str, prefix: &str, name: &str, to: &[String]) -> io::Result<()> {
        let (mut cuts, near): (Vec<Range<usize>>, (usize, String, bool)) = self.with(|d| {
            let cuts = d.descendants().filter(|n| n.has_tag_name((ns, name))).map(|n| n.range()).collect::<Vec<_>>();
            // Donde van los datos: en LibreOffice, dentro de `office:meta`.
            let home = d.descendants().find(|n| n.is_element() && n.tag_name().name() == "meta").unwrap_or(d.root_element());
            let r = home.range();
            let own = &self.text[r.clone()];
            let known = home.lookup_prefix(ns).map(String::from);
            let empty = own.ends_with("/>");
            let at = if empty { r.end } else { r.start + own.rfind("</").unwrap_or(own.len()) };
            (cuts, (at, known.unwrap_or_default(), empty))
        });
        let (end, known, empty) = near;
        if empty && !to.is_empty() && cuts.is_empty() {
            return Err(bad("el documento no lleva sus datos donde es costumbre"));
        }
        let (open, close) = if known.is_empty() { (format!("{prefix}:{name} xmlns:{prefix}=\"{ns}\""), format!("{prefix}:{name}")) } else { (format!("{known}:{name}"), format!("{known}:{name}")) };
        let text: String = to.iter().map(|t| format!("<{open}>{}</{close}>", escape(t))).collect();
        let at = cuts.first().map_or(end, |c| c.start);
        cuts.sort_by_key(|c| c.start);
        for c in cuts.into_iter().rev() {
            self.text.replace_range(c, "");
        }
        self.text.insert_str(at, &text);
        Document::parse(&self.text).map(drop).map_err(|_| bad("los datos del documento no se pueden cambiar"))
    }
    fn clear(&mut self, name: &str) {
        let cuts: Vec<Range<usize>> = self.with(|d| d.descendants().filter(|n| n.is_element() && n.tag_name().name() == name).map(|n| n.range()).collect());
        cuts.into_iter().rev().for_each(|c| self.text.replace_range(c, ""));
    }
}

fn content(n: &Node) -> String {
    n.descendants().filter(Node::is_text).filter_map(|t| t.text()).collect::<String>().trim().to_string()
}

fn escape(t: &str) -> String {
    t.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect::<String>().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn date(t: &str) -> String {
    // Office la guarda en hora de Greenwich, con una Z; LibreOffice, en la del equipo.
    let show = |d: chrono::NaiveDateTime| d.format("%d/%m/%Y %H:%M").to_string();
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(t) {
        return show(d.with_timezone(&chrono::Local).naive_local());
    }
    t.get(..19).and_then(|t| chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S").ok()).map_or_else(|| t.to_string(), show)
}

fn signed(z: &Zip) -> bool {
    z.items.iter().any(|i| i.name.starts_with("_xmlsignatures/") || i.name == "META-INF/documentsignatures.xml")
}

/// Los comentarios y los cambios anotados llevan el nombre de quien los hizo.
fn names_inside(z: &Zip, odf: bool) -> bool {
    let holds = |f: &str, t: &str| z.read(f).is_some_and(|b| b.windows(t.len()).any(|w| w == t.as_bytes()));
    if odf {
        return holds("content.xml", "<dc:creator>");
    }
    z.items.iter().any(|i| ["word/comments", "xl/comments", "xl/threadedComments", "xl/persons", "ppt/comments", "ppt/authors", "word/people"].iter().any(|p| i.name.starts_with(p))) || holds("word/document.xml", " w:author=\"")
}

pub fn read(b: &[u8]) -> io::Result<Meta> {
    let z = Zip::new(b)?;
    let mut m = Meta::default();
    let (core, app, odf) = (xml(&z, CORE), xml(&z, APP), xml(&z, META));
    let is_odf = core.is_none() && odf.is_some();
    let Some(x) = core.or(odf) else {
        m.note = Some("El documento no lleva datos que se puedan cambiar");
        return Ok(m);
    };
    for f in [Field::Title, Field::Author, Field::Subject, Field::Keywords] {
        let (ns, _, name) = tag(f, is_odf);
        m.fields.push((f, x.all(ns, name).join(", ")));
    }
    let one = |ns, name| x.all(ns, name).into_iter().next();
    let author = !m.fields[1].1.is_empty();
    let last = if is_odf { one(DC, "creator") } else { one(CP, "lastModifiedBy") };
    let own = |n: &str| app.as_ref().and_then(|a| a.any(n));
    let mut company = None;
    if is_odf {
        m.rows.extend([("Modificado por", last.clone()), ("Creado", one(ODF, "creation-date").map(|t| date(&t))), ("Modificado", one(DC, "date").map(|t| date(&t))), ("Impreso por", one(ODF, "printed-by")), ("Programa", one(ODF, "generator").map(|g| g.split('$').next().unwrap_or(&g).trim_end_matches('/').replace('/', " ")))].into_iter().filter_map(|(n, v)| Some((n, v?))));
        x.with(|d| {
            let Some(s) = d.descendants().find(|n| n.has_tag_name((ODF, "document-statistic"))) else { return };
            for (a, name) in [("page-count", "Páginas"), ("word-count", "Palabras"), ("table-count", "Tablas"), ("image-count", "Imágenes")] {
                m.rows.extend(s.attribute((ODF, a)).filter(|v| *v != "0").map(|v| (name, v.to_string())));
            }
        });
    } else {
        company = own("Company").or_else(|| own("Manager"));
        let when = |n: &str| x.any(n).map(|t| date(&t));
        m.rows.extend([
            ("Modificado por", last.clone()), ("Creado", when("created")), ("Modificado", when("modified")), ("Impreso", when("lastPrinted")), ("Empresa", own("Company")), ("Responsable", own("Manager")),
            ("Comentarios", one(DC, "description")), ("Programa", own("Application").map(|a| a.split('$').next().unwrap_or(&a).to_string())), ("Páginas", own("Pages")), ("Palabras", own("Words")), ("Diapositivas", own("Slides")),
        ].into_iter().filter_map(|(n, v)| Some((n, v.filter(|v| v != "0")?))));
    }
    for (on, t) in [(author, "autor"), (last.is_some() || is_odf && one(ODF, "printed-by").is_some(), "quién lo modificó"), (company.is_some(), "empresa")] {
        if on {
            m.carries.push(t);
        }
    }
    if signed(&z) {
        m.fields.clear();
        m.note = Some("Está firmado: cambiar sus datos anularía la firma");
    } else {
        if !m.carries.is_empty() {
            m.clean.push(Clean::All);
        }
        if names_inside(&z, is_odf) {
            m.note = Some("Dentro lleva comentarios o cambios anotados, con el nombre de quien los hizo. Eso solo se quita con su programa");
        }
    }
    Ok(m)
}

pub fn change(b: &[u8], c: &Change) -> io::Result<Vec<u8>> {
    let z = Zip::new(b)?;
    if signed(&z) {
        return Err(io::Error::other("está firmado, y cambiarlo anularía la firma"));
    }
    if c.clean == Some(Clean::Place) {
        return Err(io::Error::other("un documento no lleva ubicación"));
    }
    let (core, odf) = (xml(&z, CORE), xml(&z, META));
    let is_odf = core.is_none() && odf.is_some();
    let mut x = core.or(odf).ok_or_else(|| bad("el documento no lleva datos que se puedan cambiar"))?;
    let was = x.text.clone();
    let mut new = Vec::new();
    if c.clean.is_some() {
        if is_odf {
            x.set(ODF, "meta", "initial-creator", &[])?;
            x.set(DC, "dc", "creator", &[])?;
            x.set(ODF, "meta", "printed-by", &[])?;
        } else {
            x.set(DC, "dc", "creator", &[])?;
            x.set(CP, "cp", "lastModifiedBy", &[])?;
            if let Some(mut a) = xml(&z, APP) {
                let old = a.text.clone();
                a.clear("Company");
                a.clear("Manager");
                if a.text != old {
                    new.push((a.name.to_string(), a.text.into_bytes()));
                }
            }
        }
    }
    for (f, t) in &c.fields {
        let (ns, prefix, name) = tag(*f, is_odf);
        if name.is_empty() {
            return Err(io::Error::other("un documento no lleva fecha de la toma"));
        }
        let t = t.trim();
        // LibreOffice guarda cada palabra clave por su lado.
        let v: Vec<String> = if is_odf && *f == Field::Keywords { t.split(',').map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect() } else { Some(t.to_string()).filter(|t| !t.is_empty()).into_iter().collect() };
        x.set(ns, prefix, name, &v)?;
    }
    if x.text != was {
        new.push((x.name.to_string(), x.text.into_bytes()));
    }
    if new.is_empty() {
        return Ok(b.to_vec());
    }
    let out = z.with(&new)?;
    // Antes de darlo por bueno: que todo lo demas siga ahi, igual.
    let after = Zip::new(&out)?;
    let same = after.items.len() == z.items.len() && z.items.iter().zip(&after.items).all(|(a, b)| a.name == b.name && (new.iter().any(|n| n.0 == a.name) || z.read(&a.name) == after.read(&b.name)));
    let read = new.iter().all(|n| after.read(&n.0).as_ref() == Some(&n.1));
    if !same || !read || c.clean.is_some() && c.fields.is_empty() && !self::read(&out)?.carries.is_empty() {
        return Err(bad("el documento no queda bien, y se ha dejado como estaba"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un ZIP sin comprimir.
    pub fn zip(files: &[(&str, &str)]) -> Vec<u8> {
        let (mut b, mut d) = (Vec::new(), Vec::new());
        for (n, t) in files {
            let mid = [&0x0800u16.to_le_bytes()[..], &[0; 6], &crate::zip::crc(t.as_bytes()).to_le_bytes(), &(t.len() as u32).to_le_bytes(), &(t.len() as u32).to_le_bytes(), &(n.len() as u16).to_le_bytes(), &[0; 2]].concat();
            d.extend([&b"PK\x01\x02\x14\0\x14\0"[..], &mid, &[0; 10], &(b.len() as u32).to_le_bytes(), n.as_bytes()].concat());
            b.extend([&b"PK\x03\x04\x14\0"[..], &mid, n.as_bytes(), t.as_bytes()].concat());
        }
        let (at, n) = (b.len() as u32, files.len() as u16);
        b.extend(&d);
        b.extend([&b"PK\x05\x06\0\0\0\0"[..], &n.to_le_bytes(), &n.to_le_bytes(), &(d.len() as u32).to_le_bytes(), &at.to_le_bytes(), &[0; 2]].concat());
        b
    }
    const C: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/"><dc:title>Acta</dc:title><dc:creator>Ana &amp; Luis</dc:creator><cp:lastModifiedBy>Ana</cp:lastModifiedBy><dcterms:created>2026-12-01T09:00:00Z</dcterms:created></cp:coreProperties>"#;
    const A: &str = r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Pages>3</Pages><Company>CFIE</Company></Properties>"#;
    const O: &str = r#"<office:document-meta xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/"><office:meta><meta:initial-creator>Ana</meta:initial-creator><dc:creator>Luis</dc:creator><meta:keyword>uno</meta:keyword><meta:keyword>dos</meta:keyword><meta:document-statistic meta:page-count="2"/></office:meta></office:document-meta>"#;

    fn get(m: &Meta, f: Field) -> &str {
        &m.fields.iter().find(|x| x.0 == f).unwrap().1
    }

    #[test]
    fn word() {
        let b = zip(&[("[Content_Types].xml", "<a/>"), ("word/document.xml", "<w/>"), (CORE, C), (APP, A)]);
        let m = read(&b).unwrap();
        assert_eq!((get(&m, Field::Title), get(&m, Field::Author), get(&m, Field::Keywords)), ("Acta", "Ana & Luis", ""));
        assert!(m.rows.contains(&("Páginas", "3".into())) && m.rows.contains(&("Empresa", "CFIE".into())) && m.note.is_none());
        assert_eq!(m.carries, ["autor", "quién lo modificó", "empresa"]);
        let c = Change { fields: vec![(Field::Title, "Uno < dos".into()), (Field::Keywords, "a, b".into())], clean: None };
        let new = change(&b, &c).unwrap();
        let m = read(&new).unwrap();
        assert_eq!((get(&m, Field::Title), get(&m, Field::Author), get(&m, Field::Keywords)), ("Uno < dos", "Ana & Luis", "a, b"));
        // Otra vez lo mismo no cambia nada, y se puede vaciar.
        assert_eq!(change(&new, &c).unwrap(), new);
        assert_eq!(get(&read(&change(&new, &Change { fields: vec![(Field::Title, " ".into())], clean: None }).unwrap()).unwrap(), Field::Title), "");
        let new = change(&b, &Change { fields: Vec::new(), clean: Some(Clean::All) }).unwrap();
        let m = read(&new).unwrap();
        assert!(m.carries.is_empty() && m.clean.is_empty() && get(&m, Field::Title) == "Acta" && m.rows.contains(&("Páginas", "3".into())));
        assert_eq!(Zip::new(&new).unwrap().read("word/document.xml").unwrap(), b"<w/>");
    }

    #[test]
    fn libreoffice() {
        let b = zip(&[("mimetype", "application/vnd.oasis.opendocument.text"), ("content.xml", "<c/>"), (META, O)]);
        let m = read(&b).unwrap();
        assert_eq!((get(&m, Field::Author), get(&m, Field::Keywords)), ("Ana", "uno, dos"));
        let new = change(&b, &Change { fields: vec![(Field::Keywords, "tres,cuatro , ".into()), (Field::Subject, "Curso".into())], clean: Some(Clean::All) }).unwrap();
        let m = read(&new).unwrap();
        assert_eq!((get(&m, Field::Author), get(&m, Field::Keywords), get(&m, Field::Subject)), ("", "tres, cuatro", "Curso"));
        assert!(m.carries.is_empty());
        // El tipo sigue el primero y sin comprimir: es lo que miran los demas programas.
        assert_eq!(&new[30..38], b"mimetype");
        assert_eq!(&new[8..10], [0, 0]);
    }

    #[test]
    fn lo_que_no_se_toca() {
        let c = Change { fields: vec![(Field::Title, "x".into())], clean: None };
        let signed = zip(&[(CORE, C), ("_xmlsignatures/sig1.xml", "<s/>")]);
        assert!(change(&signed, &c).is_err() && read(&signed).unwrap().fields.is_empty());
        assert!(read(&zip(&[(CORE, C), ("word/comments.xml", "<c/>")])).unwrap().note.is_some());
        let none = zip(&[("word/document.xml", "<w/>")]);
        assert!(change(&none, &c).is_err() && read(&none).unwrap().note.is_some());
        let b = zip(&[(CORE, C), (APP, A)]);
        for n in 0..b.len() {
            let _ = read(&b[..n]).map(|_| change(&b[..n], &c));
        }
        for i in 0..b.len() {
            let mut d = b.clone();
            d[i] ^= 0x55;
            let _ = read(&d);
            let _ = change(&d, &c);
        }
    }
}
