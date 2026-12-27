//! La ayuda, dentro del programa. Sale de `docs/ayuda/ayuda.md`, igual que `docs/ayuda.html`, pero con los atajos que tenga puestos el usuario.

use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;

use core_preview::{Block, Document, Image, Preview, Span, What};
use egui::{self, pos2, vec2, Align, Color32, Key, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, TextureHandle};

use crate::app::App;
use crate::config::{Action, Config, ACTIONS};
use crate::find::Mode;
use crate::mark::{Pen, Sel};
use crate::view::{line, sans, BG, BG2, DIM, HOVER, LINE, TEXT};

const TEXT_Z: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ayuda"));
macro_rules! shots {
    ($($n:literal),*) => { [$(($n, include_bytes!(concat!("../../../docs/ayuda/", $n, ".webp")) as &[u8])),*] };
}
pub const SHOTS: [(&str, &[u8]); 12] = shots!("barra", "bloque", "buscar", "comparar", "comprimido", "conectar", "guardar", "iconos", "programas", "propiedades", "script", "ventana");

/// Las acciones con atajo que solo hay en el otro sistema, y que la ayuda nombra igual.
const OTHER: [(&str, &str); 1] = [("ir_desde_cuadro", "Ctrl+G")];

/// Un apartado.
struct Part {
    chapter: usize,
    title: String,
    /// Su titulo, en el documento del capitulo.
    block: usize,
    /// Para buscar.
    text: String,
}

struct Chapter {
    title: String,
    doc: Arc<Document>,
}

pub struct Help {
    /// Lo que pone arriba. Con las novedades de una version, no es la ayuda.
    head: String,
    news: bool,
    /// Recien abierta: el clic que la ha abierto no cuenta como uno fuera.
    fresh: bool,
    chapters: Vec<Chapter>,
    parts: Vec<Part>,
    query: String,
    /// Los que casan con lo escrito; sin nada escrito, todos.
    found: Vec<usize>,
    at: usize,
    /// Hay que ir a `at`: en el texto, y en la lista.
    go: bool,
    show: bool,
    sel: Sel,
    pics: HashMap<String, Option<TextureHandle>>,
}

fn text() -> String {
    let mut s = String::new();
    let _ = flate2::read::DeflateDecoder::new(TEXT_Z).read_to_string(&mut s);
    s
}

fn code(t: impl Into<String>) -> Span {
    Span { text: t.into(), code: true, ..Default::default() }
}

fn keys(cfg: &Config, a: Action) -> Vec<Span> {
    let v: Vec<Span> = cfg.keys_of(a).into_iter().map(|k| code(format!(" {} ", crate::config::shown(k)))).collect();
    if v.is_empty() {
        return vec![Span { italic: true, ..Span::plain("sin atajo") }];
    }
    let mut out = Vec::new();
    for (i, s) in v.into_iter().enumerate() {
        if i > 0 {
            out.push(Span::plain(" o "));
        }
        out.push(s);
    }
    out
}

/// Lo que puede haber dentro de una frase: `codigo`, [[tecla]], {{accion}} y **negrita**. «Otro apartado», detras de «mira», es un enlace.
fn spans(t: &str, cfg: &Config, titles: &[String]) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let (mut rest, mut bold) = (t, false);
    let put = |s: &str, bold: bool, out: &mut Vec<Span>| {
        if !s.is_empty() {
            out.push(Span { bold, ..Span::plain(s) });
        }
    };
    while !rest.is_empty() {
        let marks = ["`", "[[", "{{", "**", "ira «"];
        let Some((i, m)) = marks.iter().filter_map(|m| rest.find(m).map(|i| (i, *m))).min_by_key(|x| x.0) else { break };
        let tail = &rest[i + m.len()..];
        let end = match m { "`" => "`", "[[" => "]]", "{{" => "}}", "**" => "", _ => "»" };
        put(&rest[..i], bold, &mut out);
        if m == "**" {
            (bold, rest) = (!bold, tail);
            continue;
        }
        let Some(j) = tail.find(end) else { rest = &rest[i..]; break };
        let inner = &tail[..j];
        match m {
            "`" => out.push(code(inner)),
            "[[" => out.push(code(format!(" {inner} "))),
            "{{" => match ACTIONS.iter().find(|a| a.1 == inner) {
                Some(a) => out.extend(keys(cfg, a.0)),
                // Una del otro sistema: el de fabrica.
                None => out.extend(OTHER.iter().find(|o| o.0 == inner).map(|o| code(format!(" {} ", o.1)))),
            },
            _ => {
                put("ira ", bold, &mut out);
                out.push(Span { link: titles.iter().any(|t| t == inner).then(|| inner.to_string()), ..Span::plain(format!("«{inner}»")) });
            }
        }
        rest = &tail[j + end.len()..];
    }
    put(rest, bold, &mut out);
    out
}

/// Las notas de una release, escritas como la ayuda. Lo que alli tiene un significado especial, aqui es texto.
fn news(version: &str, about: &str, notes: &str) -> String {
    let mut out = format!("# DOCFiles {version}\n\n## Esta versión\n\n{about}\n");
    let mut full = false;
    for l in notes.lines() {
        let l = l.replace("{{", "{ {").replace("[[", "[ [");
        let t = l.trim();
        full |= !t.is_empty();
        if t.starts_with('#') {
            out += &format!("\n## {}\n", t.trim_start_matches('#').trim());
        } else if let Some(i) = t.strip_prefix("- ").or(t.strip_prefix("* ")) {
            out += &format!("\n- {i}");
        } else if l.starts_with(' ') && !t.is_empty() && !out.ends_with('\n') {
            // Sigue lo de la linea de antes.
            out += &format!(" {t}");
        } else if t.is_empty() {
            out += "\n";
        } else {
            let t = t.trim_start_matches(['|', '@', '!']);
            out += &format!("\n{}", if t.starts_with('{') { format!(" {t}") } else { t.into() });
        }
    }
    if !full {
        out += "\nEsta versión no trae notas.\n";
    }
    out
}

fn plain_text(b: &Block, out: &mut String) {
    let mut add = |v: &[Span]| {
        v.iter().for_each(|s| out.push_str(&s.text));
        out.push(' ');
    };
    match b {
        Block::Heading(_, v) | Block::Para(v) => add(v),
        Block::Table { rows, .. } => rows.iter().flatten().for_each(|c| add(c)),
        Block::List { items, .. } => items.iter().flatten().for_each(|b| plain_text(b, out)),
        Block::Image(i) => out.push_str(&i.alt),
        _ => {}
    }
}

/// Las medidas de un WebP con perdidas.
fn sides(b: &[u8]) -> (u32, u32) {
    let n = |i: usize| u32::from(u16::from_le_bytes([b[i], b[i + 1]]) & 0x3FFF);
    (n(26), n(28))
}

fn read(src: &str, cfg: &Config) -> (Vec<Chapter>, Vec<Part>) {
    let titles: Vec<String> = src.lines().filter_map(|l| l.strip_prefix("## ").or(l.strip_prefix("# "))).map(String::from).collect();
    let sp = |t: &str| spans(t, cfg, &titles);
    let mut chapters: Vec<(String, Vec<Block>)> = Vec::new();
    let mut parts: Vec<Part> = Vec::new();
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        i += 1;
        if let Some(t) = l.strip_prefix("# ") {
            chapters.push((t.into(), vec![Block::Heading(1, vec![Span::plain(t)])]));
            continue;
        }
        let chapter = chapters.len().saturating_sub(1);
        let Some((_, out)) = chapters.last_mut() else { continue };
        // Las lineas seguidas de la misma clase, desde esta.
        let run = |like: &dyn Fn(&str) -> bool| lines[i - 1..].iter().take_while(|l| like(l)).count();
        let number = |l: &str| l.split_once(". ").filter(|x| x.0.parse::<u32>().is_ok()).map(|x| x.1.to_string());
        if let Some(t) = l.strip_prefix("## ") {
            parts.push(Part { chapter, title: t.into(), block: out.len(), text: String::new() });
            out.push(Block::Heading(2, vec![Span::plain(t)]));
        } else if let Some(t) = l.strip_prefix("@ ") {
            let rows = t.split(' ').filter_map(|id| ACTIONS.iter().find(|a| a.1 == id)).map(|a| vec![vec![Span::plain(a.3)], keys(cfg, a.0)]).collect();
            out.push(Block::Table { rows, header: false });
        } else if l.starts_with('|') {
            let n = run(&|l| l.starts_with('|'));
            let rows: Vec<Vec<Vec<Span>>> = lines[i - 1..i - 1 + n].iter().enumerate().filter(|x| x.0 != 1).map(|(_, l)| l.trim().trim_matches('|').replace("\\|", "\u{1}").split('|').map(|c| sp(&c.trim().replace('\u{1}', "|"))).collect()).collect();
            out.push(Block::Table { rows, header: true });
            i += n - 1;
        } else if l.starts_with("- ") {
            let n = run(&|l| l.starts_with("- "));
            out.push(Block::List { ordered: false, start: 1, items: lines[i - 1..i - 1 + n].iter().map(|l| vec![Block::Para(sp(&l[2..]))]).collect() });
            i += n - 1;
        } else if number(l).is_some() {
            let n = run(&|l| number(l).is_some());
            out.push(Block::List { ordered: true, start: 1, items: lines[i - 1..i - 1 + n].iter().filter_map(|l| number(l)).map(|t| vec![Block::Para(sp(&t))]).collect() });
            i += n - 1;
        } else if let Some((alt, name)) = l.strip_prefix("![").and_then(|t| t.strip_suffix(')')).and_then(|t| t.split_once("](")) {
            let (width, height) = SHOTS.iter().find(|s| s.0 == name).map_or((1, 1), |s| sides(s.1));
            out.push(Block::Image(Image { data: name.as_bytes().to_vec(), ext: "webp", width, height, alt: alt.into() }));
            out.push(Block::Para(vec![Span { italic: true, ..Span::plain(alt) }]));
        } else if l == "{menu}" {
            for (on, t) in [(true, "Vienen puestos"), (false, "Vienen quitados")] {
                let names: Vec<&str> = crate::menu::ITEMS.iter().filter(|x| x.3 == on).map(|x| x.1.trim_end_matches('…')).collect();
                out.push(Block::Para(vec![Span { bold: true, ..Span::plain(format!("{t}: ")) }, Span::plain(names.join(" · "))]));
            }
        } else if l == "{atajos}" {
            let head = ["Acción", "Atajo", "En config.toml"].map(|t| vec![Span::plain(t)]).to_vec();
            let rows = std::iter::once(head).chain(ACTIONS.iter().map(|a| vec![vec![Span::plain(a.3)], keys(cfg, a.0), vec![code(a.1)]])).collect();
            out.push(Block::Table { rows, header: true });
        } else if !l.trim().is_empty() {
            out.push(Block::Para(sp(l)));
        }
    }
    for k in 0..parts.len() {
        let end = parts.get(k + 1).filter(|n| n.chapter == parts[k].chapter).map_or(usize::MAX, |n| n.block);
        let blocks = &chapters[parts[k].chapter].1;
        let mut t = String::new();
        blocks[parts[k].block..end.min(blocks.len())].iter().for_each(|b| plain_text(b, &mut t));
        parts[k].text = core_vfs::plain(&t);
    }
    (chapters.into_iter().map(|(title, blocks)| Chapter { doc: Arc::new(Document { title: title.clone(), blocks, ..Default::default() }), title }).collect(), parts)
}

impl Help {
    pub fn new(cfg: &Config) -> Self {
        Self::from(&text(), cfg, concat!("Ayuda de DOCFiles ", env!("CARGO_PKG_VERSION")).into(), false)
    }
    fn from(src: &str, cfg: &Config, head: String, news: bool) -> Self {
        let (chapters, parts) = read(src, cfg);
        Self { head, news, fresh: true, found: (0..parts.len()).collect(), chapters, parts, query: String::new(), at: 0, go: true, show: true, sel: Sel::default(), pics: HashMap::new() }
    }
    fn find(&self, title: &str) -> Option<usize> {
        // El titulo de un capitulo lleva a su primer apartado.
        self.parts.iter().position(|p| p.title == title).or_else(|| self.parts.iter().position(|p| self.chapters[p.chapter].title == title))
    }
    pub fn open(&mut self, title: &str) {
        if let Some(i) = self.find(title) {
            self.query.clear();
            self.search();
            self.to(i);
        }
    }
    fn to(&mut self, i: usize) {
        if self.parts[i].chapter != self.parts[self.at].chapter {
            self.sel.clear();
            // Las capturas ocupan: solo se tienen las del capitulo que se lee.
            self.pics.clear();
        }
        (self.at, self.go, self.show) = (i, true, true);
    }
    /// Los que llevan todas las palabras; delante, los que las tienen en el titulo.
    fn search(&mut self) {
        let q = core_vfs::plain(&self.query);
        let words: Vec<&str> = q.split_whitespace().collect();
        let mut v: Vec<(usize, usize)> = self.parts.iter().enumerate().filter_map(|(i, p)| {
            let title = core_vfs::plain(&p.title);
            words.iter().all(|w| p.text.contains(w)).then(|| (words.iter().filter(|w| !title.contains(**w)).count(), i))
        }).collect();
        v.sort_unstable();
        self.found = v.into_iter().map(|x| x.1).collect();
    }
    fn step(&mut self, d: isize) {
        let n = self.found.iter().position(|i| *i == self.at).map_or(0, |k| k.saturating_add_signed(d).min(self.found.len().saturating_sub(1)));
        if let Some(i) = self.found.get(n) {
            self.to(*i);
        }
    }
    #[cfg(windows)]
    pub fn pictures_lost(&mut self) {
        self.pics.clear();
    }
    fn pic(&mut self, ctx: &egui::Context, name: &str) -> Option<egui::TextureId> {
        self.pics.entry(name.into()).or_insert_with(|| {
            let (size, rgba) = core_preview::decode(SHOTS.iter().find(|s| s.0 == name)?.1)?;
            Some(ctx.load_texture("ayuda", egui::ColorImage::from_rgba_unmultiplied(size, &rgba), egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear))))
        }).as_ref().map(TextureHandle::id)
    }

    /// Los capitulos, con los apartados del que se esta viendo; al buscar, los que se han encontrado.
    fn index(&mut self, ui: &mut egui::Ui, r: Rect, accent: Color32) {
        let searching = !self.query.trim().is_empty();
        let mut rows: Vec<(bool, usize, String)> = Vec::new();
        if searching {
            rows.extend(self.found.iter().map(|i| (false, *i, self.parts[*i].title.clone())));
        } else {
            for (c, ch) in self.chapters.iter().enumerate() {
                let Some(first) = self.parts.iter().position(|p| p.chapter == c) else { continue };
                rows.push((true, first, ch.title.clone()));
                if c == self.parts[self.at].chapter {
                    rows.extend(self.parts.iter().enumerate().filter(|x| x.1.chapter == c).map(|(i, p)| (false, i, p.title.clone())));
                }
            }
        }
        let (show, mut go) = (std::mem::take(&mut self.show), None);
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
            ui.set_clip_rect(r);
            ScrollArea::vertical().id_salt("ayuda-indice").auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if rows.is_empty() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(egui::RichText::new("Nada coincide. Prueba con menos palabras.").font(sans(13.0)).color(*DIM));
                    });
                }
                for (head, i, t) in rows {
                    let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if searching { 40.0 } else { 25.0 }), Sense::click());
                    let on = !head && i == self.at;
                    if on || resp.hovered() {
                        ui.painter().rect_filled(rr, 0.0, if on { accent.gamma_multiply(0.45) } else { *HOVER });
                    }
                    if on && show {
                        ui.scroll_to_rect(rr.expand2(vec2(0.0, 50.0)), None);
                    }
                    let x = if head || searching { 12.0 } else { 26.0 };
                    // «Cómo funciona» no dice de qué: debajo, su capitulo.
                    let y = if searching { rr.top() + 13.0 } else { rr.center().y };
                    if searching {
                        line(ui.painter(), pos2(rr.left() + x, rr.top() + 29.0), &self.chapters[self.parts[i].chapter].title, sans(11.5), *DIM, rr.width() - x - 10.0);
                    }
                    line(ui.painter(), pos2(rr.left() + x, y), &t, sans(13.5), if head || on || searching { *TEXT } else { *DIM }, rr.width() - x - 10.0);
                    if resp.clicked() {
                        go = Some(i);
                    }
                }
            });
        });
        if let Some(i) = go {
            self.to(i);
        }
    }

    /// El capitulo entero, para poder leerlo de corrido.
    fn page(&mut self, ui: &mut egui::Ui, r: Rect, accent: Color32, scroll: f32) {
        let doc = self.chapters[self.parts[self.at].chapter].doc.clone();
        let mut sel = std::mem::take(&mut self.sel);
        let (goal, mut seen) = (std::mem::take(&mut self.go).then(|| self.parts[self.at].block), Vec::new());
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
            ui.set_clip_rect(r);
            let resp = sel.begin(ui, r, "ayuda", accent);
            ScrollArea::vertical().id_salt("ayuda-texto").auto_shrink(false).show(ui, |ui| {
                let w = (r.width() - 48.0).clamp(80.0, 720.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    ui.add_space(24.0);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        for (i, b) in doc.blocks.iter().enumerate() {
                            if matches!(b, Block::Heading(2, _)) {
                                ui.add_space(12.0);
                                let top = Rect::from_min_size(ui.cursor().min, vec2(1.0, 1.0));
                                seen.push((i, top.top()));
                                if goal == Some(i) {
                                    // El primero, con el titulo del capitulo encima.
                                    let up = if i == 1 { 80.0 } else { 0.0 };
                                    ui.scroll_to_rect_animation(top.translate(vec2(0.0, -up)), Some(Align::TOP), egui::style::ScrollAnimation::none());
                                }
                            }
                            let Block::Image(p) = b else {
                                crate::paper::block(ui, b, w, 1.0, &mut Default::default(), &mut Pen { sel: &mut sel, piece: i, next: 0 });
                                continue;
                            };
                            // A su tamaño, si cabe: las letras de una captura encogida no se leen.
                            let s = vec2(p.width as f32, p.height as f32);
                            let (rr, _) = ui.allocate_exact_size(s * (w / s.x).min(1.0), Sense::hover());
                            if ui.is_rect_visible(rr) {
                                if let Some(t) = self.pic(ui.ctx(), &String::from_utf8_lossy(&p.data)) {
                                    ui.painter().image(t, rr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                                }
                                ui.painter().rect_stroke(rr, 0.0, Stroke::new(1.0, *LINE), StrokeKind::Inside);
                            }
                            ui.add_space(6.0);
                        }
                        // Para que el ultimo apartado tambien pueda quedar arriba.
                        ui.add_space((r.height() - 120.0).max(0.0));
                    });
                });
                if scroll != 0.0 {
                    ui.scroll_with_delta_animation(vec2(0.0, -scroll), egui::style::ScrollAnimation::none());
                }
            });
            let link = |p| sel.under(p).and_then(|(t, i)| linked(&t, i)).and_then(|t| self.find(&t));
            let to = ui.input(|i| i.pointer.hover_pos()).filter(|p| r.contains(*p)).and_then(link);
            let by = sel.end(ui, r, &resp);
            if by.y != 0.0 {
                ui.scroll_with_delta(-by);
            }
            if let Some(i) = to {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if resp.clicked() {
                    sel.clear();
                    self.query.clear();
                    self.search();
                    self.to(i);
                }
            }
        });
        self.sel = sel;
        // Al desplazarse, la lista sigue a lo que se lee.
        if goal.is_none() && !self.go {
            let c = self.parts[self.at].chapter;
            let now = seen.iter().rev().find(|s| s.1 <= r.top() + 60.0).or(seen.first()).and_then(|s| self.parts.iter().position(|p| p.chapter == c && p.block == s.0));
            if let Some(i) = now.filter(|i| *i != self.at && self.query.is_empty()) {
                (self.at, self.show) = (i, true);
            }
        }
    }
}

/// El apartado que se nombra en «…» en ese sitio, detras de «mira».
fn linked(t: &str, i: usize) -> Option<String> {
    let c: Vec<char> = t.chars().collect();
    let i = i.min(c.len());
    let a = c[..i].iter().rposition(|c| *c == '«')?;
    let b = a + c[a..].iter().position(|c| *c == '»')?;
    (b + 1 >= i && c[..a].ends_with(&['i', 'r', 'a', ' '])).then(|| c[a + 1..b].iter().collect())
}

impl App {
    /// La ayuda de lo que se esta haciendo.
    fn topic(&self) -> Option<&'static str> {
        Some(if self.bulk.is_some() {
            "Cómo funciona"
        } else if self.compare.is_some() {
            "Comparar dos carpetas"
        } else if self.dupes.is_some() {
            "Buscar archivos duplicados"
        } else if self.connect.is_some() {
            "Conectar"
        } else if self.editor.is_some() {
            "Tus scripts"
        } else if self.bar_edit.is_some() {
            "La barra de botones"
        } else if self.props.is_some() {
            "Propiedades"
        } else if self.settings.is_some() {
            "Los ajustes"
        } else if let Some(f) = &self.finder {
            match f.mode {
                Mode::Search => "Buscar en las subcarpetas",
                Mode::Places => "Buscar en otro sitio",
                Mode::Commands => return None,
                Mode::Jump => "Ir a lo que más usas",
            }
        } else if self.quick {
            "El visor rápido"
        } else {
            return None;
        })
    }
    pub fn toggle_help(&mut self) {
        if self.help.is_some() {
            return self.close_help();
        }
        let t = self.topic().map(String::from).or_else(|| self.help_at.clone());
        self.help_on(t);
    }
    /// Por ese apartado o, si no se dice, por el primero.
    pub fn help_on(&mut self, title: Option<String>) {
        let mut h = Help::new(&self.cfg);
        crate::paper::bold(&self.ctx);
        if let Some(t) = title {
            h.open(&t);
        }
        self.help = Some(h);
    }
    /// Las notas de una version, con la misma ventana que la ayuda.
    pub fn open_news(&mut self, version: &str, about: &str, notes: &str) {
        crate::paper::bold(&self.ctx);
        self.help = Some(Help::from(&news(version, about, notes), &self.cfg, format!("Novedades de DOCFiles {version}"), true));
    }
    fn close_help(&mut self) {
        if let Some(h) = self.help.take() {
            // La proxima vez, por donde iba.
            if !h.news {
                self.help_at = Some(h.parts[h.at].title.clone());
            }
            // egui suelta sus textos y las capturas unos fotogramas despues: entonces se le devuelve la memoria al sistema.
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                for _ in 0..4 {
                    ctx.request_repaint();
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
                core_search::give_back();
            });
        }
    }

    pub fn help_box(&mut self, ui: &mut egui::Ui) {
        let Some(mut h) = self.help.take() else { return };
        let (accent, all) = (self.cfg.accent, self.ctx.content_rect());
        let r = Rect::from_center_size(all.center(), vec2((all.width() - 32.0).min(1080.0), all.height() - 32.0)).round();
        let side = (r.width() * 0.34).min(270.0).round();
        let body = r.with_min_y(r.top() + 40.0);
        let (list, page) = (body.with_max_x(r.left() + side), body.with_min_x(r.left() + side + 1.0));
        let (mut close, mut scroll, mut copy) = (false, 0.0, None);
        ui.input_mut(|i| {
            let mut k = |k| i.count_and_consume_key(egui::Modifiers::NONE, k) as isize;
            let d = k(Key::ArrowDown) - k(Key::ArrowUp);
            if d != 0 {
                h.step(d);
            }
            scroll = (k(Key::PageDown) - k(Key::PageUp)) as f32 * (page.height() - 40.0);
            if k(Key::Escape) > 0 {
                close = h.query.is_empty();
                h.query.clear();
                h.search();
                h.show = true;
            }
            if h.sel.on() && i.events.iter().any(|e| matches!(e, egui::Event::Copy)) {
                i.events.retain(|e| !matches!(e, egui::Event::Copy));
                let c = &h.chapters[h.parts[h.at].chapter];
                let v = Preview { path: "ayuda".into(), file: "ayuda".into(), dir: false, size: 0, modified: None, extra: String::new(), code: false, video: false, what: What::Doc(c.doc.clone()) };
                copy = h.sel.copy(&v, 0);
            }
            close |= !std::mem::take(&mut h.fresh) && i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p));
        });
        if let Some(t) = copy {
            ui.ctx().copy_text(t);
        }
        egui::Area::new(egui::Id::unique("ayuda")).order(egui::Order::Foreground).fixed_pos(r.min).constrain(false).show(ui.ctx(), |ui| {
            ui.set_clip_rect(all);
            ui.allocate_rect(r, Sense::click_and_drag());
            let p = ui.painter().clone();
            p.rect_filled(all, 0.0, Color32::from_black_alpha(120));
            p.rect(r, 0.0, *BG, Stroke::new(1.0, accent), StrokeKind::Outside);
            p.rect_filled(list, 0.0, *BG2);
            p.hline(r.x_range(), body.top(), Stroke::new(1.0, *LINE));
            p.vline(list.right(), body.y_range(), Stroke::new(1.0, *LINE));
            let f = Rect::from_min_max(r.min + vec2(7.0, 7.0), pos2(list.right() - 7.0, body.top() - 7.0));
            let t = ui.put(f, TextEdit::singleline(&mut h.query).id(egui::Id::unique("ayuda-buscar")).font(sans(13.5)).hint_text(if h.news { "Buscar en las novedades" } else { "Buscar en la ayuda" }).margin(egui::Margin::symmetric(6, 4)).background_color(*BG));
            if t.changed() {
                h.search();
                if let Some(i) = h.found.first().copied().filter(|_| !h.query.trim().is_empty()) {
                    h.to(i);
                }
                h.show = true;
            }
            if !t.has_focus() {
                t.request_focus();
            }
            line(&p, pos2(page.left() + 24.0, f.center().y), &h.head, sans(13.5), *TEXT, page.width() * 0.5);
            if page.width() > 560.0 {
                p.text(pos2(r.right() - 44.0, f.center().y), egui::Align2::RIGHT_CENTER, "↑ ↓ apartado   AvPág bajar   Esc cerrar", sans(12.0), *DIM);
            }
            let x = Rect::from_center_size(pos2(r.right() - 20.0, f.center().y), vec2(26.0, 26.0));
            let resp = ui.interact(x, ui.scope_id().with("cerrar"), Sense::click());
            if resp.hovered() {
                p.rect_filled(x, 0.0, *HOVER);
            }
            for d in [vec2(4.0, 4.0), vec2(4.0, -4.0)] {
                p.line_segment([x.center() - d, x.center() + d], Stroke::new(1.4, if resp.hovered() { *TEXT } else { *DIM }));
            }
            close |= resp.clicked();
            h.index(ui, list.shrink2(vec2(0.0, 6.0)), accent);
            h.page(ui, page, accent, scroll);
        });
        self.help = Some(h);
        if close {
            self.close_help();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_ayuda_se_lee_entera() {
        let cfg = Config::from_dir(None, false);
        let mut h = Help::new(&cfg);
        assert!(h.chapters.len() > 10 && h.parts.len() > 80, "{} {}", h.chapters.len(), h.parts.len());
        for c in &h.chapters {
            for b in &c.doc.blocks {
                let mut t = String::new();
                plain_text(b, &mut t);
                assert!(!["{{", "[[", "**", "| --"].iter().any(|m| t.contains(m)), "sin convertir: {t}");
                if let Block::Image(i) = b {
                    let s = SHOTS.iter().find(|s| s.0.as_bytes() == i.data).expect("falta una captura");
                    let (size, _) = core_preview::decode(s.1).expect("captura dañada");
                    assert_eq!((size[0] as u32, size[1] as u32), (i.width, i.height));
                }
            }
        }
        // Ninguna accion sin nombre: las que no esten aqui son del otro sistema.
        let src = text();
        for id in src.split("{{").skip(1).filter_map(|t| t.split_once("}}")).map(|t| t.0) {
            assert!(ACTIONS.iter().any(|a| a.1 == id) || OTHER.iter().any(|o| o.0 == id), "{id}");
        }
        // Lo que se abre segun lo que se este haciendo.
        for t in ["Cómo funciona", "Comparar dos carpetas", "Conectar", "Tus scripts", "La barra de botones", "Los ajustes", "Buscar en las subcarpetas", "Buscar en otro sitio", "Ir a lo que más usas", "El visor rápido", "Propiedades"] {
            assert!(h.find(t).is_some(), "{t}");
        }
        h.query = "raton pestana".into();
        h.search();
        assert_eq!(h.parts[h.found[0]].title, "Pestañas");
        h.query = "xyzzy".into();
        h.search();
        h.step(1);
        assert!(h.found.is_empty());
    }

    #[test]
    fn las_novedades() {
        let cfg = Config::from_dir(None, false);
        let n = "### Mejoras\n\n- **Una** cosa con `código`\n  que sigue abajo.\n- Otra con {{buscar}} y <b>html</b>\n\n### Correcciones de errores\n\n| raro |\n{menu}\nTexto.";
        let h = Help::from(&news("9.0.0", "26 de diciembre", n), &cfg, String::new(), true);
        assert_eq!(h.parts.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Esta versión", "Mejoras", "Correcciones de errores"]);
        let blocks = &h.chapters[0].doc.blocks;
        let list: Vec<_> = blocks.iter().filter_map(|b| if let Block::List { items, .. } = b { Some(items) } else { None }).collect();
        assert!(list.len() == 1 && list[0].len() == 2 && !blocks.iter().any(|b| matches!(b, Block::Table { .. })), "{}", list.len());
        let mut t = String::new();
        blocks.iter().for_each(|b| plain_text(b, &mut t));
        assert!(t.contains("Una cosa con código que sigue abajo.") && t.contains("{ {buscar}}") && t.contains("<b>html</b>") && t.contains("{menu}"), "{t}");
        for n in ["", "\n\n", "@ buscar", "###"] {
            assert!(!Help::from(&news("9.0.0", "", n), &cfg, String::new(), true).parts.is_empty());
        }
    }

    #[test]
    fn enlaces_y_teclas() {
        let cfg = Config::from_dir(None, false);
        let v = spans("Mira «Tus scripts» o pulsa {{buscar}}, **ya**.", &cfg, &["Tus scripts".into()]);
        assert_eq!(v.iter().map(|s| s.text.as_str()).collect::<String>(), "Mira «Tus scripts» o pulsa  Ctrl+F , ya.");
        assert!(v.iter().any(|s| s.link.is_some()) && v.iter().any(|s| s.bold && s.text == "ya"));
        assert_eq!(linked("Mira «Tus scripts» o", 8).as_deref(), Some("Tus scripts"));
        assert!(linked("Mira «Tus scripts» o", 20).is_none() && linked("El botón «Tus scripts»", 14).is_none() && linked("Mira", 2).is_none());
    }
}
