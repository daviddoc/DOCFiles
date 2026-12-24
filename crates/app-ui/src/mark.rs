//! Elegir texto con el raton en las vistas previas. Solo se dibuja lo que se ve, asi que lo elegido se guarda por su sitio en el
//! documento, y el texto se saca de este al copiar.

use std::sync::Arc;

use core_preview::pdftext::Word;
use core_preview::{Block, Preview, Span, What};
use eframe::egui::text::LayoutJob;
use eframe::egui::{self, pos2, vec2, Color32, CursorIcon, Galley, Painter, Pos2, Rect, Response, Sense, Vec2};

use crate::view::TEXT;

/// El trozo, lo que va dentro de el, y la letra. En una hoja, la fila y la columna.
pub type Pos = (usize, usize, usize);

enum Kind {
    Text(Arc<Galley>),
    /// Una palabra de un PDF, que esta dibujada en la imagen: sus letras se reparten a partes iguales.
    Word(String),
    Cell,
}

struct Piece {
    key: (usize, usize),
    r: Rect,
    kind: Kind,
}

#[derive(Default)]
pub struct Sel {
    from: Pos,
    to: Pos,
    on: bool,
    drag: bool,
    /// Lo dibujado en este fotograma.
    seen: Vec<Piece>,
    pub color: Color32,
}

/// Una palabra, o los signos o los espacios que haya: desde donde y hasta donde.
fn word(c: &[char], i: usize) -> (usize, usize) {
    let kind = |c: char| if c.is_alphanumeric() || c == '_' { 0 } else if c.is_whitespace() { 1 } else { 2 };
    let i = i.min(c.len().saturating_sub(1));
    let Some(k) = c.get(i).map(|c| kind(*c)) else { return (0, 0) };
    let a = c[..i].iter().rposition(|c| kind(*c) != k).map_or(0, |j| j + 1);
    let b = c[i..].iter().position(|c| kind(*c) != k).map_or(c.len(), |j| i + j);
    (a, b)
}

fn row(c: &[char], i: usize) -> (usize, usize) {
    let i = i.min(c.len());
    (c[..i].iter().rposition(|c| *c == '\n').map_or(0, |j| j + 1), c[i..].iter().position(|c| *c == '\n').map_or(c.len(), |j| i + j))
}

impl Piece {
    fn chars(&self) -> Vec<char> {
        match &self.kind {
            Kind::Text(g) => g.text().chars().collect(),
            Kind::Word(t) => t.chars().collect(),
            Kind::Cell => Vec::new(),
        }
    }
    fn at(&self, p: Pos2) -> usize {
        match &self.kind {
            Kind::Text(g) => g.cursor_from_pos(p - self.r.min).index.0,
            Kind::Word(t) => ((p.x - self.r.left()) / self.r.width().max(1.0) * t.chars().count() as f32).round().clamp(0.0, t.chars().count() as f32) as usize,
            Kind::Cell => 0,
        }
    }
}

impl Sel {
    pub fn on(&self) -> bool {
        self.on && self.from != self.to
    }
    pub fn clear(&mut self) -> bool {
        std::mem::take(&mut self.on)
    }
    pub fn all(&mut self) {
        (self.from, self.to, self.on) = ((0, 0, 0), (usize::MAX, usize::MAX, usize::MAX), true);
    }
    pub fn range(&self) -> (Pos, Pos) {
        (self.from.min(self.to), self.from.max(self.to))
    }
    /// En una hoja: filas y columnas, las dos incluidas.
    pub fn cells(&self) -> Option<[usize; 4]> {
        let (a, b) = (self.from, self.to);
        self.on.then_some([a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)])
    }
    fn part(&self, key: (usize, usize)) -> Option<(usize, usize)> {
        let (a, b) = self.range();
        if !self.on() || key < (a.0, a.1) || key > (b.0, b.1) {
            return None;
        }
        let (x, y) = (if key == (a.0, a.1) { a.2 } else { 0 }, if key == (b.0, b.1) { b.2 } else { usize::MAX });
        (x < y).then_some((x, y))
    }
    fn fill(&self) -> Color32 {
        self.color.gamma_multiply(0.45)
    }

    /// Dibuja un texto que se puede elegir.
    pub fn text(&mut self, p: &Painter, at: Pos2, g: Arc<Galley>, key: (usize, usize)) {
        if let Some((a, b)) = self.part(key) {
            let mut i = 0;
            for r in &g.rows {
                let n = r.row.glyphs.len();
                let end = i + n;
                if a < end + usize::from(r.ends_with_newline) && b > i {
                    let rr = r.rect().translate(at.to_vec2());
                    let x = |k: usize| if k <= i { rr.left() } else { r.row.glyphs.get(k - i).map_or(rr.right(), |g| rr.left() + g.pos.x) };
                    // Un salto de linea elegido se ve como un hueco al final.
                    let more = if b > end && r.ends_with_newline { 5.0 } else { 0.0 };
                    p.rect_filled(Rect::from_x_y_ranges(x(a)..=x(b.min(end)) + more, rr.y_range()), 0.0, self.fill());
                }
                i = end + usize::from(r.ends_with_newline);
            }
        }
        p.galley(at, g.clone(), TEXT);
        self.seen.push(Piece { key, r: Rect::from_min_size(at, g.size()), kind: Kind::Text(g) });
    }
    /// Las palabras de una pagina, encima de su imagen.
    pub fn page(&mut self, p: &Painter, page: Rect, i: usize, words: &[Word]) {
        let at = |w: &Word| Rect::from_min_max(page.min + vec2(w.at[0], w.at[1]) * page.size(), page.min + vec2(w.at[2], w.at[3]) * page.size());
        for (j, w) in words.iter().enumerate() {
            let r = at(w);
            if let Some((a, b)) = self.part((i, j)) {
                let n = w.text.chars().count().max(1);
                let x = |k: usize| r.left() + r.width() * k.min(n) as f32 / n as f32;
                // Hasta la palabra siguiente, si es de la misma linea y tambien esta elegida.
                let next = words.get(j + 1).filter(|_| w.after == core_preview::pdftext::After::Space && self.part((i, j + 1)).is_some()).map(|w| at(w).left()).filter(|l| *l > r.right() && b >= n);
                p.rect_filled(Rect::from_x_y_ranges(x(a)..=next.unwrap_or(x(b)), r.y_range()), 0.0, self.fill());
            }
            self.seen.push(Piece { key: (i, j), r, kind: Kind::Word(w.text.clone()) });
        }
    }
    pub fn cell(&mut self, r: Rect, row: usize, col: usize) {
        self.seen.push(Piece { key: (row, col), r, kind: Kind::Cell });
    }

    /// El sitio del texto mas cercano a ese punto. Primero la linea, y dentro de ella la letra.
    fn near(&self, p: Pos2) -> Option<&Piece> {
        let far = |v: f32, r: egui::Rangef| (r.min - v).max(v - r.max).max(0.0);
        self.seen.iter().min_by(|a, b| {
            let d = |x: &Piece| far(p.y, x.r.y_range()) * 1000.0 + far(p.x, x.r.x_range());
            d(a).total_cmp(&d(b))
        })
    }

    /// El texto que hay justo en ese punto, y en que letra.
    pub fn under(&self, p: Pos2) -> Option<(String, usize)> {
        self.seen.iter().find(|x| x.r.contains(p)).map(|x| (x.chars().iter().collect(), x.at(p)))
    }

    /// Antes de dibujar lo de dentro, para que las barras de desplazamiento queden encima.
    pub fn begin(&mut self, ui: &mut egui::Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug, color: Color32) -> Response {
        self.seen.clear();
        self.color = color;
        ui.interact(r, ui.scope_id().with((id, "elegir")), Sense::click_and_drag())
    }

    /// Despues, con lo dibujado. Devuelve cuanto hay que desplazarse, por arrastrar fuera.
    pub fn end(&mut self, ui: &egui::Ui, r: Rect, resp: &Response) -> Vec2 {
        let (press, shift, now) = ui.input(|i| (i.pointer.any_pressed(), i.modifiers.shift, i.pointer.interact_pos()));
        // Pulsar en otra cosa de la misma ventana lo quita; en un menu, no.
        if press && now.is_some_and(|p| !r.contains(p) && ui.ctx().layer_id_at(p) == Some(ui.layer_id())) {
            self.clear();
        }
        if resp.hovered() && ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| self.seen.iter().any(|x| !matches!(x.kind, Kind::Cell) && x.r.contains(p))) {
            ui.ctx().set_cursor_icon(CursorIcon::Text);
        }
        let first = ui.input(|i| i.pointer.primary_pressed());
        let Some(p) = now else { return Vec2::ZERO };
        if resp.is_pointer_button_down_on() && first {
            if let Some((k, i, cell)) = self.near(p).map(|x| (x.key, x.at(p), matches!(x.kind, Kind::Cell))) {
                let at = (k.0, k.1, i);
                if !(shift && self.on) {
                    self.from = at;
                }
                // En una hoja, una casilla ya es algo.
                (self.to, self.on, self.drag) = (at, true, true);
                if cell {
                    self.to.2 = 1;
                }
                ui.ctx().request_repaint();
            }
        }
        if resp.double_clicked() || resp.triple_clicked() {
            if let Some(x) = self.near(p).filter(|x| !matches!(x.kind, Kind::Cell)) {
                let (c, i) = (x.chars(), x.at(p));
                // El texto va en trozos de muchas lineas.
                let (a, b) = if matches!(x.kind, Kind::Word(_)) { (0, c.len()) } else if resp.triple_clicked() { row(&c, i) } else { word(&c, i) };
                let k = x.key;
                (self.from, self.to, self.on, self.drag) = ((k.0, k.1, a), (k.0, k.1, b), true, false);
                ui.ctx().request_repaint();
            }
            return Vec2::ZERO;
        }
        if !self.drag {
            return Vec2::ZERO;
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.drag = false;
            return Vec2::ZERO;
        }
        if resp.dragged() {
            if let Some((k, i, cell)) = self.near(p.clamp(r.min, r.max)).map(|x| (x.key, x.at(p), matches!(x.kind, Kind::Cell))) {
                let to = (k.0, k.1, if cell { 1 } else { i });
                if to != self.to {
                    self.to = to;
                    ui.ctx().request_repaint();
                }
            }
            let out = |v: f32, a: egui::Rangef| if v < a.min { v - a.min } else if v > a.max { v - a.max } else { 0.0 };
            let by = vec2(out(p.x, r.x_range()), out(p.y, r.y_range()));
            if by != Vec2::ZERO {
                ui.ctx().request_repaint();
                return by * ui.input(|i| i.stable_dt).min(0.05) * 10.0;
            }
        }
        Vec2::ZERO
    }

    /// Lo elegido, sacado del documento. De un PDF hay que leerlo aparte.
    pub fn copy(&self, v: &Preview, sheet: usize) -> Option<String> {
        if !self.on {
            return None;
        }
        let (a, b) = self.range();
        let s = match &v.what {
            What::Text { text, parts, .. } => {
                let at = |p: Pos| match parts.get(p.0) {
                    Some(r) => text[r.clone()].char_indices().nth(p.2).map_or(r.end, |x| r.start + x.0),
                    None => text.len(),
                };
                text[at(a)..at(b)].to_string()
            }
            What::Doc(d) => {
                let mut out = String::new();
                for (i, block) in d.blocks.iter().enumerate().skip(a.0).take_while(|x| x.0 <= b.0) {
                    let mut v = Vec::new();
                    texts(block, "\n\n", &mut v);
                    for (j, (t, after)) in v.into_iter().enumerate() {
                        if let Some((x, y)) = self.part((i, j)) {
                            out.extend(t.chars().take(y).skip(x));
                            out.push_str(after);
                        }
                    }
                }
                out.trim_end().into()
            }
            What::Sheets(h) => {
                let [r0, c0, r1, c1] = self.cells()?;
                let h = h.get(sheet)?;
                let last = c1.min(h.widths.len().saturating_sub(1));
                h.rows.iter().take(r1.saturating_add(1)).skip(r0).map(|r| (c0..=last).map(|c| r.get(c).map_or("", String::as_str)).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\n")
            }
            _ => return None,
        };
        (!s.is_empty()).then_some(s)
    }
}

/// Los textos de un bloque, en el orden en que los dibuja `paper::block`, y lo que va detras de cada uno.
fn texts(b: &Block, after: &'static str, out: &mut Vec<(String, &'static str)>) {
    let line = |v: &[Span]| v.iter().map(|s| s.text.as_str()).collect::<String>();
    match b {
        Block::Heading(_, v) | Block::Para(v) => out.push((line(v), after)),
        Block::List { items, .. } => {
            items.iter().flatten().for_each(|b| texts(b, "\n", out));
            if let Some(l) = out.last_mut() {
                l.1 = after;
            }
        }
        Block::Code(c) => out.push((c.clone(), after)),
        Block::Quote(q) => q.iter().for_each(|b| texts(b, after, out)),
        Block::Table { rows, .. } => {
            for r in rows {
                for (i, c) in r.iter().enumerate() {
                    out.push((line(c), if i + 1 < r.len() { "\t" } else { "\n" }));
                }
            }
            if let Some(l) = out.last_mut() {
                l.1 = after;
            }
        }
        Block::Rule | Block::Image(_) => {}
    }
}

/// Para dibujar un bloque: por que trozo va, y cual es el siguiente texto.
pub struct Pen<'a> {
    pub sel: &'a mut Sel,
    pub piece: usize,
    pub next: usize,
}

impl Pen<'_> {
    pub fn draw(&mut self, p: &Painter, at: Pos2, g: Arc<Galley>) {
        self.sel.text(p, at, g, (self.piece, self.next));
        self.next += 1;
    }
    /// En el sitio que toque.
    pub fn put(&mut self, ui: &mut egui::Ui, j: LayoutJob) {
        let g = ui.painter().layout_job(j);
        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
        self.draw(ui.painter(), pos2(r.left(), r.top()), g);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn palabras_y_lineas() {
        let c = chars("año_1, dos\ntres");
        assert_eq!((word(&c, 2), word(&c, 5), word(&c, 8), word(&c, 99)), ((0, 5), (5, 6), (7, 10), (11, 15)));
        assert_eq!((row(&c, 3), row(&c, 12), word(&[], 0), row(&[], 0)), ((0, 10), (11, 15), (0, 0), (0, 0)));
    }

    #[test]
    fn copiar_de_un_documento() {
        let p = |t: &str| Block::Para(vec![Span::plain(t)]);
        let cell = |t: &str| vec![Span::plain(t)];
        let d = core_preview::Document {
            blocks: vec![p("Hola, añadido"), Block::List { ordered: false, start: 1, items: vec![vec![p("uno")], vec![p("dos")]] }, Block::Table { rows: vec![vec![cell("a"), cell("b")], vec![cell("c"), cell("d")]], header: true }, p("fin")],
            ..Default::default()
        };
        let what = |what| Preview { path: "x".into(), file: "x".into(), dir: false, size: 0, modified: None, extra: String::new(), code: false, video: false, what };
        let v = what(What::Doc(Arc::new(d)));
        // Al reves tambien: se puede arrastrar hacia arriba.
        let mut s = Sel { from: (2, 2, 1), to: (0, 0, 6), on: true, ..Sel::default() };
        assert_eq!(s.copy(&v, 0).as_deref(), Some("añadido\n\nuno\ndos\n\na\tb\nc"));
        s.all();
        assert!(s.copy(&v, 0).unwrap().ends_with("c\td\n\nfin"));
        s.clear();
        assert_eq!(s.copy(&v, 0), None);
        let t = "uno\ndós\ntres\n";
        let v = what(What::Text { text: t.into(), parts: vec![0..9, 9..t.len()], tint: Vec::new(), cut: false });
        s = Sel { from: (0, 0, 5), to: (1, 0, 2), on: true, ..Sel::default() };
        assert_eq!(s.copy(&v, 0).as_deref(), Some("ós\ntr"));
        s.all();
        assert_eq!(s.copy(&v, 0).as_deref(), Some(t));
    }
}
