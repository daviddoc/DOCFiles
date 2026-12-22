//! PowerPoint: titulos, parrafos y fotos de cada diapositiva, en orden de lectura.

use std::io::Cursor;

use anyhow::Context;

use crate::doc::{Block, Document, Span};
use crate::read::image_from_bytes;
use crate::zip;

pub fn pptx(bytes: &[u8]) -> anyhow::Result<Document> {
    let mut f = Cursor::new(bytes);
    let items = zip::list(&mut f)?;
    let mut get = |name: &str| items.iter().find(|i| i.name == name).and_then(|i| zip::read(&mut f, i, 64 << 20).ok());
    let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
    // El orden es el de la presentacion, no el de los numeros de archivo.
    let main = text(get("ppt/presentation.xml").context("no es una presentación")?);
    let rels = text(get("ppt/_rels/presentation.xml.rels").context("no es una presentación")?);
    let (main, rels) = (roxmltree::Document::parse(&main)?, roxmltree::Document::parse(&rels)?);
    let find = |d: &roxmltree::Document, id: &str| d.descendants().find(|n| n.attribute("Id") == Some(id)).and_then(|n| n.attribute("Target")).map(String::from);
    let ids = main.descendants().filter(|n| n.tag_name().name() == "sldId").filter_map(|n| n.attributes().find(|a| a.name() == "id" && a.namespace().is_some()).map(|a| a.value()));
    let mut blocks = Vec::new();
    for (n, id) in ids.enumerate() {
        let Some(t) = find(&rels, id) else { continue };
        let file = t.trim_start_matches('/').trim_start_matches("ppt/").to_string();
        let Some(x) = get(&format!("ppt/{file}")).map(text) else { continue };
        let base = file.rsplit('/').next().unwrap_or("");
        let pics = get(&format!("ppt/slides/_rels/{base}.rels")).map(text).unwrap_or_default();
        let (Ok(x), pics) = (roxmltree::Document::parse(&x), roxmltree::Document::parse(&pics).ok()) else { continue };
        if n > 0 {
            blocks.push(Block::Rule);
        }
        blocks.push(Block::Para(vec![Span { text: format!("Diapositiva {}", n + 1), code: true, ..Span::default() }]));
        for s in x.descendants().filter(|s| matches!(s.tag_name().name(), "sp" | "pic" | "tbl")) {
            match s.tag_name().name() {
                "pic" => {
                    let id = s.descendants().find(|b| b.tag_name().name() == "blip").and_then(|b| b.attributes().find(|a| a.name() == "embed").map(|a| a.value().to_string()));
                    let t = id.and_then(|i| find(pics.as_ref()?, &i));
                    let img = t.and_then(|t| get(&format!("ppt/{}", t.trim_start_matches("../").trim_start_matches("/ppt/")))).and_then(|b| image_from_bytes(b, ""));
                    blocks.extend(img.map(Block::Image));
                }
                "tbl" => {
                    let rows = s.children().filter(|r| r.tag_name().name() == "tr").map(|r| r.children().filter(|c| c.tag_name().name() == "tc").map(|c| c.descendants().filter(|p| p.tag_name().name() == "p").flat_map(spans).collect()).collect()).collect();
                    blocks.push(Block::Table { rows, header: true });
                }
                _ => {
                    let title = s.descendants().any(|p| p.tag_name().name() == "ph" && matches!(p.attribute("type"), Some("title" | "ctrTitle")));
                    for p in s.descendants().filter(|p| p.tag_name().name() == "p") {
                        let v = spans(p);
                        if v.iter().all(|s| s.text.trim().is_empty()) {
                            continue;
                        }
                        blocks.push(if title { Block::Heading(2, v) } else { Block::Para(v) });
                    }
                }
            }
        }
    }
    Ok(Document { blocks, ..Document::default() })
}

fn spans(p: roxmltree::Node) -> Vec<Span> {
    let mut v = Vec::new();
    for r in p.children() {
        match r.tag_name().name() {
            "br" => v.push(Span::line_break()),
            "r" | "fld" => {
                let on = |k: &str| r.children().find(|c| c.tag_name().name() == "rPr").and_then(|c| c.attribute(k)).is_some_and(|x| x == "1" || x == "true");
                let text = r.children().find(|c| c.tag_name().name() == "t").and_then(|t| t.text()).unwrap_or("");
                v.push(Span { text: text.into(), bold: on("b"), italic: on("i"), ..Span::default() });
            }
            _ => {}
        }
    }
    v
}
