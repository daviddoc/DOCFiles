//! Las vistas de una sola carpeta: detallada, lista e iconos. La de columnas esta en `view.rs`.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::path::PathBuf;

use core_preview::thumb::{has, Thumbs, Want};
use core_vfs::{Entry, SortBy};
use egui::{
    self, pos2, scroll_area::ScrollSource, text::LayoutJob, vec2, Align, Align2, Color32, CursorIcon, FontId, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextureHandle,
    UiBuilder, Vec2,
};

use crate::app::{App, Cmd};
use crate::ink::RED;
use crate::tab::{depth, join, Column, Mode};
use crate::view::{acts, bare, fresh, info_card, input_box, line, sans, size, top_bars, BG, BG2, DIM, HOVER, LINE, TEXT, TRAIL};

/// Los tamaños de los iconos en cada vista.
pub const SMALL: [u32; 5] = [16, 22, 32, 48, 64];
pub const BIG: [u32; 8] = [48, 64, 80, 96, 128, 160, 192, 256];

/// Las miniaturas de lo que se ve, y de una pantalla antes y otra despues. Las demas se sueltan.
pub struct Minis {
    engine: Option<Thumbs>,
    map: HashMap<PathBuf, Mini>,
    turn: u64,
    /// Lo que falta, con lo que esta a la vista delante.
    need: Vec<(bool, Want)>,
    told: Vec<Want>,
    dirs: Vec<PathBuf>,
}

struct Mini {
    want: Want,
    done: bool,
    tex: Option<TextureHandle>,
    turn: u64,
}

impl Minis {
    pub fn new(dirs: Vec<PathBuf>) -> Self {
        Self { engine: None, map: HashMap::new(), turn: 0, need: Vec::new(), told: Vec::new(), dirs }
    }
    /// Al empezar el fotograma.
    pub fn collect(&mut self, ctx: &egui::Context) {
        self.turn += 1;
        for t in self.engine.iter().flat_map(Thumbs::take) {
            let Some(m) = self.map.get_mut(&t.want.path).filter(|m| m.want == t.want) else { continue };
            m.done = true;
            m.tex = t.image.map(|(size, b)| ctx.load_texture("miniatura", egui::ColorImage::from_rgba_unmultiplied(size, &b), egui::TextureOptions::LINEAR));
        }
    }
    /// La de ese archivo, si ya esta. `seen`: se ve, y no solo esta cerca.
    fn get(&mut self, w: Want, seen: bool) -> Option<&TextureHandle> {
        let turn = self.turn;
        let m = self.map.entry(w.path.clone()).or_insert_with(|| Mini { want: w.clone(), done: false, tex: None, turn });
        m.turn = turn;
        if m.want != w {
            // Ha cambiado el archivo o el tamaño: hasta que llegue la nueva se ve la de antes.
            (m.want, m.done) = (w, false);
        }
        if !m.done {
            self.need.push((!seen, m.want.clone()));
        }
        m.tex.as_ref()
    }
    /// Al terminarlo.
    pub fn end(&mut self, ctx: &egui::Context) {
        let turn = self.turn;
        self.map.retain(|_, m| m.turn == turn);
        let mut need = std::mem::take(&mut self.need);
        need.sort_by_key(|n| n.0);
        let need: Vec<Want> = need.into_iter().map(|n| n.1).collect();
        if self.map.is_empty() {
            if self.engine.take().is_some() {
                // Cuando la ventana haya soltado las imagenes.
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    core_search::give_back();
                });
            }
            self.told.clear();
        } else if need != self.told {
            if !need.is_empty() || self.engine.is_some() {
                let dirs = &self.dirs;
                self.engine
                    .get_or_insert_with(|| {
                        let c = ctx.clone();
                        Thumbs::new(dirs.clone(), move || c.request_repaint())
                    })
                    .want(need.clone());
            }
            self.told = need;
        }
    }
}

/// Un recuadro para elegir varios: en que lista, desde donde y lo que ya estaba elegido.
pub struct Band {
    col: u64,
    from: Pos2,
    base: BTreeSet<usize>,
}

/// Lo que hay que desplazarse para que se vea lo que va de `a` a `b`.
fn reveal(off: f32, a: f32, b: f32, room: f32) -> f32 {
    off.max(b - room).min(a)
}

/// Una lista larga de la que solo se dibuja lo que se ve. Devuelve donde se ha quedado.
fn scroll(ui: &mut egui::Ui, id: (u64, Mode), r: Rect, across: bool, content: f32, off: f32, add: impl FnOnce(&mut egui::Ui, Pos2)) -> f32 {
    let mut end = off;
    ui.scope_builder(UiBuilder::new().max_rect(r).id_salt(id), |ui| {
        ui.set_clip_rect(r.intersect(ui.clip_rect()));
        // Con la rueda de siempre tambien se va hacia los lados, si no hay otra direccion.
        ui.style_mut().always_scroll_the_only_direction = true;
        let sa = if across { ScrollArea::horizontal().horizontal_scroll_offset(off) } else { ScrollArea::vertical().vertical_scroll_offset(off) };
        let out = sa.id_salt("lista").auto_shrink(false).scroll_source(ScrollSource::MOUSE_WHEEL | ScrollSource::SCROLL_BAR).show_viewport(ui, |ui, _| {
            let o = ui.max_rect().min;
            ui.set_min_size(if across { vec2(content, r.height()) } else { vec2(r.width(), content) });
            add(ui, o);
        });
        let o = out.state.clamped_offset();
        end = if across { o.x } else { o.y };
    });
    end
}

/// Letras que ocupa en una fuente de ancho fijo. Las chinas y los emojis, el doble.
pub fn cells(s: &str) -> usize {
    s.chars().map(|c| 1 + usize::from(c as u32 >= 0x1100 && !(0x2000..0x2E80).contains(&(c as u32)))).sum()
}

/// Lo que pide una columna de la vista detallada para que no se corte nada: 0 tamaño, 1 fecha, 2 tipo.
fn fit(ui: &egui::Ui, col: &Column, i: usize, small: &FontId, plain: &FontId) -> f32 {
    let char_w = ui.fonts_mut(|f| f.glyph_width(small, '0'));
    let most = |v: &mut dyn Iterator<Item = String>| v.map(|s| cells(&s)).max().unwrap_or(0) as f32 * char_w;
    match i {
        0 => most(&mut col.entries.iter().filter(|e| !e.dir).map(|e| size(e.size))) + 22.0,
        1 => most(&mut col.entries.iter().map(|e| fresh(e.date()).0)) + 26.0,
        _ => {
            // Muchos archivos, pocos tipos: se mide cada uno una vez.
            let kinds: std::collections::HashSet<String> = col.entries.iter().map(|e| e.kind().to_string()).collect();
            kinds.into_iter().map(|t| ui.fonts_mut(|f| f.layout_no_wrap(t, plain.clone(), *DIM).size().x)).fold(0.0, f32::max) + 26.0
        }
    }
}

/// Los elementos de cada columna de la lista, segun lo largos que son sus nombres. Cada grupo empieza columna.
fn widths(col: &mut Column, per: usize, char_w: f32, extra: f32, most: f32) {
    let key = (col.stamp, per, (char_w * 64.0) as u32 ^ (extra as u32) << 16);
    if col.widths.0 != key || col.widths.1.is_empty() {
        let n = col.entries.len();
        let ends = col.heads.iter().skip(1).map(|h| h.0).chain([n]);
        let mut from = 0;
        let mut w = Vec::new();
        // Con titulos, que quepa «La semana pasada».
        let least = if col.heads.is_empty() { 90.0 } else { 170.0f32.min(most) };
        for to in ends {
            w.extend(col.entries[from..to].chunks(per).map(|c| {
                let n = c.iter().map(|e| e.label().chars().count()).max().unwrap_or(0);
                (n as f32 * char_w + extra).clamp(least, most).round()
            }));
            from = to;
        }
        col.widths = (key, w);
    }
}

/// Donde va cada elemento de una vista, con los titulos de los grupos por fecha si los hay.
struct Plan {
    across: bool,
    span: usize,
    cell: Vec2,
    /// El alto de un titulo; cero, sin grupos.
    head: f32,
    pad: Vec2,
    n: usize,
    /// De cada grupo, su primer elemento y su primera linea.
    groups: Vec<(usize, usize)>,
    /// En la lista, donde empieza cada columna y con que elemento.
    starts: Vec<f32>,
    firsts: Vec<usize>,
}

impl Plan {
    fn new(across: bool, span: usize, cell: Vec2, head: f32, pad: Vec2, n: usize, heads: &[usize], widths: &[f32]) -> Self {
        let mut groups = Vec::with_capacity(heads.len().max(1));
        let mut firsts = Vec::new();
        let mut line = 0;
        for (g, from) in heads.iter().copied().chain(heads.is_empty().then_some(0)).enumerate() {
            let to = heads.get(g + 1).copied().unwrap_or(n);
            groups.push((from, line));
            line += (to - from).div_ceil(span);
            if across {
                firsts.extend((from..to).step_by(span));
            }
        }
        let starts = if across { std::iter::once(0.0).chain(widths.iter().scan(0.0, |x, w| { *x += w; Some(*x) })).collect() } else { Vec::new() };
        Self { across, span, cell, head: if heads.is_empty() { 0.0 } else { head }, pad, n, groups, starts, firsts }
    }
    fn end(&self, g: usize) -> usize {
        self.groups.get(g + 1).map_or(self.n, |x| x.0)
    }
    /// Donde empieza un grupo, con su titulo.
    fn top(&self, g: usize) -> f32 {
        self.pad.y + self.groups[g].1 as f32 * self.cell.y + g as f32 * self.head
    }
    fn place(&self, i: usize) -> Rect {
        let g = self.groups.partition_point(|x| x.0 <= i) - 1;
        let (a, b) = ((i - self.groups[g].0) / self.span, (i - self.groups[g].0) % self.span);
        if self.across {
            let a = self.groups[g].1 + a;
            return Rect::from_min_size(pos2(self.starts[a], self.head + b as f32 * self.cell.y), vec2(self.starts[a + 1] - self.starts[a], self.cell.y));
        }
        Rect::from_min_size(pos2(self.pad.x + b as f32 * self.cell.x, self.top(g) + self.head + a as f32 * self.cell.y), self.cell)
    }
    /// El titulo de un grupo.
    fn title(&self, g: usize, width: f32) -> Rect {
        if self.across {
            let z = self.groups.get(g + 1).map_or(self.starts.last().copied().unwrap_or(0.0), |x| self.starts[x.1]);
            return Rect::from_min_max(pos2(self.starts[self.groups[g].1], 0.0), pos2(z, self.head));
        }
        Rect::from_min_size(pos2(0.0, self.top(g)), vec2(width, self.head))
    }
    /// Lo que ocupa todo.
    fn content(&self) -> f32 {
        if self.across {
            return self.starts.last().copied().unwrap_or(0.0);
        }
        let g = self.groups.len() - 1;
        self.top(g) + self.head + (self.n - self.groups[g].0).div_ceil(self.span) as f32 * self.cell.y + self.pad.y
    }
    /// Los que hay entre dos puntos del recorrido.
    fn within(&self, a: f32, b: f32) -> Range<usize> {
        if self.n == 0 || b <= a {
            return 0..0;
        }
        if self.across {
            let at = |c: usize| self.firsts.get(c).copied().unwrap_or(self.n);
            return at(self.starts.partition_point(|x| *x <= a).saturating_sub(1))..at(self.starts.partition_point(|x| *x < b));
        }
        // El ultimo grupo que empieza antes de ese punto.
        let last = |y: f32, ok: fn(f32, f32) -> bool| {
            let (mut lo, mut hi) = (0, self.groups.len());
            while lo < hi {
                let m = (lo + hi) / 2;
                if ok(self.top(m), y) { lo = m + 1 } else { hi = m }
            }
            lo.saturating_sub(1)
        };
        let item = |g: usize, line: f32| (self.groups[g].0 + (line.max(0.0) as usize).saturating_mul(self.span)).min(self.end(g));
        let (g, h) = (last(a, |t, y| t <= y), last(b, |t, y| t < y));
        let from = item(g, ((a - self.top(g) - self.head) / self.cell.y).floor());
        from..item(h, ((b - self.top(h) - self.head) / self.cell.y).ceil()).max(from)
    }
}

impl App {
    /// Agranda o encoge los iconos de la vista en la que se esta.
    pub fn zoom(&mut self, by: i32) {
        let m = self.tab().mode;
        let (v, all): (&mut u32, &[u32]) = match m {
            Mode::Columns => return,
            Mode::Detail => (&mut self.prefs.iconos_detallada, &SMALL),
            Mode::List => (&mut self.prefs.iconos_lista, &SMALL),
            Mode::Icons => (&mut self.prefs.iconos_iconos, &BIG),
        };
        let i = all.iter().position(|n| n >= v).unwrap_or(0) as i32;
        let new = all[(i + by).clamp(0, all.len() as i32 - 1) as usize];
        if *v != new {
            *v = new;
            self.icons.trim();
            self.tab().col().reveal = true;
        }
    }
    /// En que punto esta ese tamaño, de cero a uno, y cuantos hay.
    pub fn zoom_at(&mut self) -> Option<(usize, usize)> {
        let p = &self.prefs;
        let (v, all): (u32, &[u32]) = match self.layout.groups()[self.focus].tabs[self.layout.groups()[self.focus].active].mode {
            Mode::Columns => return None,
            Mode::Detail => (p.iconos_detallada, &SMALL),
            Mode::List => (p.iconos_lista, &SMALL),
            Mode::Icons => (p.iconos_iconos, &BIG),
        };
        Some((all.iter().position(|n| *n >= v).unwrap_or(0), all.len()))
    }

    pub fn flat(&mut self, ui: &mut egui::Ui, side: usize, mut area: Rect) {
        let (accent, focused) = (self.cfg.accent, self.focus == side);
        let busy = self.over.is_some() || self.tab_drag.is_some() || self.menu.is_some() || self.drop_menu.is_some();
        let measuring = focused && self.measure.is_some();
        let (typing, icons) = (self.typing, self.icons.clone());
        let view = self.loader.view_of(self.layout.group(side).tab().dir());
        // Lo que se pregunta si borrar para siempre.
        let doomed = focused && self.confirm.is_some();
        let mut soon: Option<f32> = None;
        let fs = self.prefs.list();
        let font = FontId::new(fs, egui::FontFamily::Name(crate::paper::LIST.into()));
        let small = FontId::monospace(fs * 0.88);
        let k = fs / 13.0;
        let ppp = ui.ctx().pixels_per_point();

        // La vista previa, a un lado y siempre del mismo ancho: si apareciera y se fuera, la lista no pararia quieta.
        if self.prefs.vista_previa_lado && !self.shared_look() {
            // En un panel estrecho, debajo.
            let r = if area.width() > 520.0 {
                let r = area.with_min_x((area.right() - (area.width() * 0.36).clamp(240.0, 520.0)).round());
                area.max.x = r.left();
                ui.painter().vline(r.left() + 0.5, r.y_range(), Stroke::new(1.0, *LINE));
                r.with_min_x(r.left() + 1.0)
            } else {
                let r = area.with_min_y((area.bottom() - area.height() * 0.42).round());
                area.max.y = r.top();
                ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, *LINE));
                r.with_min_y(r.top() + 1.0)
            };
            let c = self.layout.group(side).tab().col();
            let one = c.sel.first().filter(|_| c.sel.len() == 1).copied().filter(|i| c.entries.get(*i).is_some_and(|e| !e.dir)).and_then(|i| c.path(i));
            if one.is_some() && self.looks[side].path() == one.as_deref() {
                ui.scope_builder(UiBuilder::new().max_rect(r).id_salt("vista"), |ui| {
                    ui.set_clip_rect(r);
                    self.looks[side].draw(ui, r, "columna", accent);
                });
            } else {
                let c = self.layout.group(side).tab().col();
                let sel: Vec<&Entry> = c.sel.iter().filter_map(|i| c.entries.get(*i)).collect();
                if !sel.is_empty() {
                    info_card(ui, r, r, &sel, accent);
                }
            }
        }

        let t = self.layout.group(side).tab();
        let mode = t.mode;
        let col = &mut t.cols[0];
        let col_id = col.id;
        // Con la fecha de las fotos no es «Modificado».
        let dated = if self.loader.views.by_photo(&col.dir) { "Fecha" } else { "Modificado" };
        self.targets.push((area, col.dir.clone()));
        if focused {
            self.menu_at = Some(area.min + vec2(40.0, 60.0));
        }
        let mut list = area;
        top_bars(ui, &mut list, area, side, 0, col, typing == Some(col_id) && focused, typing == Some(col_id), &mut self.input, &mut self.cmds, accent);
        let pic = match mode {
            Mode::Icons => self.prefs.iconos_iconos,
            Mode::List => self.prefs.iconos_lista,
            _ => self.prefs.iconos_detallada,
        } as f32;
        let row_h = (fs * 1.55).max(pic + 4.0).round().max(22.0);

        // La cabecera, que tambien ordena.
        let mut wide = [0.0f32; 3];
        if mode == Mode::Detail {
            let h = Rect::from_min_size(list.min, vec2(list.width(), (fs * 1.7).round().max(23.0)));
            list.min.y = h.bottom();
            let all = [0, 1, 2].map(|i| (self.widths[side.min(1)][i] * k).round());
            // Si no caben, sobra antes el tipo que la fecha, y la fecha que el tamaño.
            for (i, w) in all.iter().enumerate() {
                if wide.iter().sum::<f32>() + w + 200.0 * k > h.width() {
                    break;
                }
                wide[i] = *w;
            }
            let p = ui.painter().with_clip_rect(h);
            p.rect_filled(h, 0.0, *BG2);
            p.hline(h.x_range(), h.bottom() - 0.5, Stroke::new(1.0, *LINE));
            let mut x = h.right() - wide.iter().sum::<f32>();
            let mut parts = vec![(Rect::from_min_max(h.min, pos2(x, h.bottom())), SortBy::Name, "Nombre", None)];
            for (i, (by, name)) in [(SortBy::Size, "Tamaño"), (SortBy::Date, dated), (SortBy::Type, "Tipo")].into_iter().enumerate().filter(|(i, _)| wide[*i] > 0.0) {
                parts.push((Rect::from_min_max(pos2(x, h.top()), pos2(x + wide[i], h.bottom())), by, name, Some(i)));
                x += wide[i];
            }
            for (r, by, name, i) in parts {
                let resp = ui.interact(r, ui.scope_id().with(("cabecera", side, name)), Sense::click());
                if resp.hovered() {
                    p.rect_filled(r.with_max_y(r.bottom() - 1.0), 0.0, *HOVER);
                }
                let on = view.by == by;
                let (w, _) = line(&p, pos2(r.left() + 10.0, r.center().y), name, sans(12.0), if on { *TEXT } else { *DIM }, r.width() - 26.0);
                if on {
                    let (c, d) = (pos2(r.left() + 19.0 + w, r.center().y), if view.desc { 1.0 } else { -1.0 });
                    p.add(Shape::line(vec![c + vec2(-3.5, -1.8 * d), c + vec2(0.0, 1.8 * d), c + vec2(3.5, -1.8 * d)], Stroke::new(1.3, accent)));
                }
                if resp.clicked() {
                    self.cmds.push(Cmd::Sort(by));
                }
                // Con la carpeta llena no hay hueco donde sacar este menu.
                if resp.secondary_clicked() {
                    self.cmds.extend([Cmd::Column(side, 0), Cmd::Menu(resp.interact_pointer_pos())]);
                }
                let Some(i) = i else { continue };
                p.vline(r.left() + 0.5, r.y_range(), Stroke::new(1.0, *LINE));
                let edge = Rect::from_min_max(pos2(r.left() - 3.0, r.top()), pos2(r.left() + 3.0, r.bottom()));
                let d = ui.interact(edge, ui.scope_id().with(("ancho", side, name)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
                if d.dragged() {
                    let w = &mut self.widths[side.min(1)][i];
                    *w = (*w - d.drag_delta().x / k).clamp(50.0, 400.0);
                }
                // Doble clic: justo lo que ocupa lo mas largo, y el titulo con su flecha.
                if d.double_clicked() {
                    let need = fit(ui, col, i, &small, &sans(fs * 0.92)).max(ui.fonts_mut(|f| f.layout_no_wrap(name.into(), sans(12.0), *DIM).size().x) + 30.0);
                    self.widths[side.min(1)][i] = ((need / k).ceil() + 1.0).clamp(50.0, 400.0);
                }
            }
        }

        let bg = bare(ui, list, side, 0, col, Sense::click_and_drag(), &mut self.cmds, accent);
        let n = col.entries.len();

        // Las medidas de cada vista: cuantos por linea, y donde va cada uno.
        let line_h = (fs * 1.25).ceil();
        let char_w = if mode == Mode::List { ui.fonts_mut(|f| f.glyph_width(&font, 'n')) } else { 0.0 };
        let head = if col.heads.is_empty() { 0.0 } else { (fs * 2.0).round().max(26.0) };
        let (span, cell) = match mode {
            Mode::List => ((((list.height() - 10.0 - head) / row_h) as usize).max(1), vec2(0.0, row_h)),
            Mode::Icons => {
                let w = (pic + 36.0 * k).max(112.0 * k);
                let cols = (((list.width() - 10.0) / w) as usize).max(1);
                (cols, vec2(((list.width() - 10.0) / cols as f32).floor(), pic + 12.0 + 3.0 * line_h + 6.0))
            }
            _ => (1, vec2(list.width(), row_h)),
        };
        if mode == Mode::List {
            widths(col, span, char_w, pic + 26.0, (360.0 * k).min(list.width()));
        }
        let across = mode == Mode::List;
        let firsts: Vec<usize> = col.heads.iter().map(|h| h.0).collect();
        let plan = Plan::new(across, span, cell, head, if mode == Mode::Icons { vec2(5.0, 4.0) } else { Vec2::ZERO }, n, &firsts, &col.widths.1);
        let place = |i: usize| plan.place(i);
        let within = |a: f32, b: f32| plan.within(a, b);
        let (room, content) = (if across { list.width() } else { list.height() }, plan.content());
        t.span = span;
        let max_off = (content - room).max(0.0);
        if focused {
            self.page = match mode {
                Mode::List => (within(col.off, col.off + room).len() as isize - span as isize).max(span as isize),
                _ => (((room / cell.y) as isize - 1).max(1)) * span as isize,
            };
            if measuring {
                col.off += 700.0;
                if col.off >= max_off {
                    col.off = 0.0;
                }
            }
        }
        if std::mem::take(&mut col.reveal) {
            if let Some(i) = col.cursor.filter(|i| *i < n) {
                let r = place(i);
                // El primero de un grupo, con su titulo.
                let up = if plan.groups.iter().any(|g| i >= g.0 && i < g.0 + span) { plan.head } else { 0.0 };
                col.off = if across { reveal(col.off, r.left(), r.right(), room) } else { reveal(col.off, r.top() - 4.0 - up, r.bottom() + 2.0, room) };
            }
        }
        col.off = col.off.clamp(0.0, max_off);

        // El recuadro para elegir varios. Lo que empieza en una fila de la detallada se sabe al dibujarla, mas abajo.
        let origin = if across { list.min - vec2(col.off, 0.0) } else { list.min - vec2(0.0, col.off) };
        let mut band = None;
        if bg.drag_started_by(egui::PointerButton::Primary) {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                let base = if ui.input(|i| i.modifiers.command) { col.sel.clone() } else { BTreeSet::new() };
                self.band = Some(Band { col: col_id, from: p - origin.to_vec2(), base });
            }
        }
        if let Some(b) = self.band.as_ref().filter(|b| b.col == col_id) {
            if !ui.input(|i| i.pointer.primary_down()) {
                self.band = None;
            } else if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                let r = Rect::from_two_pos(b.from, p - origin.to_vec2());
                let hit = if across { within(r.left(), r.right()) } else { within(r.top(), r.bottom()) };
                let sel: BTreeSet<usize> = hit.filter(|i| place(*i).shrink(3.0).intersects(r)).chain(b.base.iter().copied()).collect();
                if sel != col.sel {
                    self.cmds.push(Cmd::Band(side, sel));
                }
                band = Some(r);
                // Al llegar al borde, la lista sigue.
                let (at, a, z) = if across { (p.x, list.left(), list.right()) } else { (p.y, list.top(), list.bottom()) };
                let by = (at - z).max(0.0) - (a - at).max(0.0);
                if by != 0.0 {
                    col.off = (col.off + by.clamp(-40.0, 40.0) * 0.5).clamp(0.0, max_off);
                    ui.ctx().request_repaint();
                }
            }
        }

        // Las miniaturas: lo que se ve, y una pantalla a cada lado.
        let mini = mode == Mode::Icons && self.prefs.miniaturas && (self.prefs.miniaturas_red || core_remote::phone::is(&col.dir) || !core_remote::on_net(&col.dir) || core_remote::arch::is_arch(&col.dir)) && !measuring;
        let mini = mini && !core_remote::arch::is_arch(&col.dir);
        let want = |e: &Entry, dir: &std::path::Path| Want { path: join(dir, &e.name), size: e.size, modified: e.modified, px: (pic * ppp).round() as u32 };
        let seen = within(col.off, col.off + room);
        if mini {
            for i in within(col.off - room, col.off + 2.0 * room).filter(|i| !seen.contains(i)) {
                let e = &col.entries[i];
                if !e.dir && has(e.name.as_ref()) {
                    self.minis.get(want(e, &col.dir), false);
                }
            }
        }

        let clip = list.intersect(area);
        let mut rename = None;
        let mut begin = None;
        let mut pics = Vec::new();
        let view_to = col.off + room;
        col.off = scroll(ui, (col_id, mode), list, across, content, col.off, |ui, o| {
            for (g, (from, name, count)) in col.heads.iter().enumerate() {
                let t = plan.title(g, list.width());
                let (a, z) = if across { (t.left(), t.right()) } else { (t.top(), t.bottom()) };
                if z < view_to - room || a > view_to {
                    continue;
                }
                let t = t.translate(o.to_vec2());
                let resp = ui.interact(t.intersect(clip), ui.scope_id().with(("grupo", g)), Sense::click());
                let p = ui.painter().with_clip_rect(clip);
                p.rect_filled(t, 0.0, *BG);
                let y = t.bottom() - plan.head * 0.42;
                let (w, _) = line(&p, pos2(t.left() + 10.0, y), name, sans(fs * 0.95), if resp.hovered() { *TEXT } else { crate::ink::bright(accent) }, t.width() - 60.0);
                line(&p, pos2(t.left() + 18.0 + w, y), &count.to_string(), sans(fs * 0.85), *DIM, 40.0);
                p.hline(t.x_range().shrink(if across { 6.0 } else { 0.0 }), t.bottom() - 0.5, Stroke::new(1.0, *LINE));
                if resp.secondary_clicked() {
                    self.cmds.extend([Cmd::Column(side, 0), Cmd::Menu(resp.interact_pointer_pos())]);
                }
                if resp.clicked() {
                    self.cmds.push(Cmd::Band(side, (*from..plan.end(g)).collect()));
                }
            }
            for i in seen {
                let rr = place(i).translate(o.to_vec2());
                let vis = rr.intersect(clip);
                if vis.is_negative() {
                    continue;
                }
                let e = &col.entries[i];
                let resp = ui.interact(vis, ui.scope_id().with(i), Sense::click_and_drag());
                let sel = col.sel.contains(&i);
                let p = ui.painter().with_clip_rect(clip);
                let back = if mode == Mode::Icons { rr.shrink(2.0) } else { rr };
                if mode == Mode::Detail && self.prefs.filas_alternas && i % 2 == 1 {
                    p.rect_filled(rr, 0.0, *crate::view::ODD);
                }
                if sel {
                    p.rect_filled(back, 0.0, if doomed { RED.gamma_multiply(0.45) } else if focused { accent.gamma_multiply(0.45) } else { *TRAIL });
                } else if resp.hovered() && !busy {
                    p.rect_filled(back, 0.0, *HOVER);
                }
                if !self.shelf.is_empty() && self.shelf.contains(&join(&col.dir, &e.name)) {
                    crate::ink::ticked(&p, back);
                }
                if focused && col.cursor == Some(i) {
                    self.menu_at = Some(if mode == Mode::Icons { rr.center() } else { rr.left_bottom() + vec2(36.0, 2.0) });
                }
                if focused && col.cursor == Some(i) && col.sel.len() != 1 {
                    p.rect_stroke(back, 0.0, Stroke::new(1.0, accent), StrokeKind::Inside);
                }
                let label = e.label();
                let path = join(&col.dir, &e.name);
                let gone = !self.cut.is_empty() && self.cut.contains(&path);
                let color = if gone { DIM.gamma_multiply(0.7) } else { *TEXT };
                let editing = self.input.as_ref().is_some_and(|x| x.col == col_id && x.from.as_ref() == Some(&e.name));
                let mut cut = false;
                // Hasta donde llega lo que se arrastra: el icono y el nombre.
                let mut grip = rr.right();
                if mode == Mode::Icons {
                    let c = pos2(rr.center().x, rr.top() + 6.0 + pic / 2.0);
                    let tex = if mini && !e.dir && has(e.name.as_ref()) { self.minis.get(want(e, &col.dir), true) } else { None };
                    match tex {
                        Some(t) => {
                            let s = t.resolution_vec2() / ppp;
                            // Mientras cambia de tamaño se estira la de antes.
                            let s = s * (pic / s.max_elem()).min(if s.max_elem() * 1.3 < pic { 1.0 } else { 1.3 });
                            let snap = |v: f32| (v * ppp).round() / ppp;
                            let r = Rect::from_min_size(pos2(snap(c.x - s.x / 2.0), snap(c.y - s.y / 2.0)), s);
                            p.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), if gone { Color32::from_white_alpha(90) } else { Color32::WHITE });
                        }
                        None => pics.push((crate::icons::of(&label, e.dir), c, gone)),
                    }
                    let tr = Rect::from_min_max(pos2(rr.left() + 5.0, c.y + pic / 2.0 + 4.0), pos2(rr.right() - 5.0, rr.bottom()));
                    if editing {
                        rename = Some(Rect::from_center_size(pos2(tr.center().x, tr.top() + 12.0), vec2(tr.width().max(170.0), 24.0)));
                    } else {
                        let mut job = LayoutJob::simple(label.to_string(), font.clone(), color, tr.width());
                        job.wrap.max_rows = 3;
                        job.halign = Align::Center;
                        let g = p.layout_job(job);
                        cut = g.elided;
                        p.galley(pos2(tr.center().x, tr.top()), g, color);
                    }
                } else {
                    let mut x = rr.left() + 6.0;
                    if mode == Mode::Detail {
                        x += depth(&e.name) as f32 * 18.0 * k;
                        let b = Rect::from_min_size(pos2(x, rr.top()), vec2(16.0 * k, rr.height()));
                        if e.dir {
                            let hit = ui.interact(b.intersect(clip), ui.scope_id().with(("desplegar", i)), Sense::click());
                            let (c, s) = (b.center(), Stroke::new(1.4, if hit.hovered() { *TEXT } else { *DIM }));
                            let v = if col.is_open(i) { [vec2(-4.0, -2.0), vec2(0.0, 2.5), vec2(4.0, -2.0)] } else { [vec2(-2.0, -4.0), vec2(2.5, 0.0), vec2(-2.0, 4.0)] };
                            p.add(Shape::line(v.iter().map(|v| c + *v * k).collect(), s));
                            if hit.clicked() {
                                self.cmds.push(Cmd::Unfold(side, i));
                            }
                        }
                        x = b.right() + 3.0;
                    }
                    pics.push((crate::icons::of(&label, e.dir), pos2(x + pic / 2.0, rr.center().y), gone));
                    x += pic + 7.0;
                    let end = rr.right() - wide.iter().sum::<f32>();
                    let y = rr.center().y;
                    if editing {
                        rename = Some(Rect::from_min_max(pos2(x - 5.0, rr.top() + 1.0), pos2(end.max(x + 170.0), rr.top() + 1.0)).with_max_y(rr.bottom() - 1.0));
                    } else {
                        let (w, short) = line(&p, pos2(x, y), &label, font.clone(), color, end - x - 8.0);
                        cut = short;
                        if mode == Mode::Detail {
                            grip = x + w + 6.0;
                        }
                    }
                    if mode == Mode::Detail {
                        let mut a = end;
                        if wide[0] > 0.0 {
                            if !e.dir {
                                p.text(pos2(a + wide[0] - 12.0, y), Align2::RIGHT_CENTER, size(e.size), small.clone(), *DIM);
                            }
                            a += wide[0];
                        }
                        if wide[1] > 0.0 {
                            let (t, next) = fresh(e.date());
                            line(&p, pos2(a + 10.0, y), &t, small.clone(), if next.is_some() { *TEXT } else { *DIM }, wide[1] - 14.0);
                            soon = next.into_iter().chain(soon).min_by(f32::total_cmp);
                            a += wide[1];
                        }
                        if wide[2] > 0.0 {
                            line(&p, pos2(a + 10.0, y), &e.kind(), sans(fs * 0.92), *DIM, wide[2] - 14.0);
                        }
                    }
                }
                if e.dir {
                    self.targets.push((vis, path));
                } else if let Some(z) = crate::view::into_arch(&col.dir, &e.name) {
                    self.targets.push((vis, z));
                }
                // Desde lo vacio de la fila no se arrastra el archivo: se eligen varios, como en Dolphin.
                let from = ui.input(|i| i.pointer.press_origin()).filter(|p| p.x > grip && resp.drag_started_by(egui::PointerButton::Primary));
                if from.is_some() {
                    begin = from;
                } else {
                    acts(ui, &resp, side, 0, i, col, sel, true, true, &mut self.cmds);
                }
                if cut && !busy {
                    resp.on_hover_text(label);
                }
            }
            // Los iconos, al final y los iguales seguidos: cada cambio de imagen le cuesta a la tarjeta grafica.
            pics.sort_by(|a, b| a.0.cmp(&b.0));
            let p = ui.painter().with_clip_rect(clip);
            for (i, at, gone) in pics {
                icons.draw(&p, at, pic, i, gone);
            }
            if let Some(r) = rename {
                ui.painter().rect_filled(r, 0.0, *BG);
                input_box(ui, r, &mut self.input, &mut self.cmds, "");
            }
            if let Some(b) = band {
                ui.painter().with_clip_rect(clip).rect(b.translate(o.to_vec2()), 0.0, accent.gamma_multiply(0.15), Stroke::new(1.0, accent), StrokeKind::Inside);
            }
        });

        if let Some(s) = soon {
            // «Ahora mismo» no puede quedarse puesto.
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32(s));
        }
        if let Some(p) = begin {
            let base = if ui.input(|i| i.modifiers.command) { col.sel.clone() } else { BTreeSet::new() };
            self.band = Some(Band { col: col_id, from: p - origin.to_vec2(), base });
            ui.ctx().request_repaint();
        }

        // Ctrl y la rueda.
        let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| list.contains(p));
        if over && !self.quick && self.finder.is_none() && self.bulk.is_none() && self.compare.is_none() && self.dupes.is_none() && self.settings.is_none() {
            let z = ui.input(|i| i.zoom_delta()).ln();
            self.wheel = if z == 0.0 { self.wheel } else { self.wheel + z };
            if self.wheel.abs() >= STEP {
                let by = self.wheel.signum() as i32;
                self.wheel = 0.0;
                self.focus = side;
                self.zoom(by);
                ui.ctx().request_repaint();
            }
        }
    }
}

/// Lo que hay que girar la rueda para pasar al tamaño siguiente.
const STEP: f32 = 0.15;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grupos_en_su_sitio() {
        // Tres grupos de 5, 1 y 4, de tres en tres.
        for across in [false, true] {
            let w = [100.0, 110.0, 90.0, 120.0, 130.0];
            let p = Plan::new(across, 3, vec2(50.0, 20.0), 30.0, vec2(5.0, 4.0), 10, &[0, 5, 6], &w);
            // Ninguno pisa a otro ni a un titulo.
            let all: Vec<Rect> = (0..10).map(|i| p.place(i)).chain((0..3).map(|g| p.title(g, 200.0))).collect();
            for (i, a) in all.iter().enumerate() {
                assert!(all[i + 1..].iter().all(|b| !a.shrink(0.5).intersects(b.shrink(0.5))), "{across} {i}");
            }
            // Lo que se ve es justo lo que toca ese trozo.
            for from in (0..p.content() as i32).step_by(7) {
                let (a, b) = (from as f32, from as f32 + 60.0);
                let seen = p.within(a, b);
                for (i, r) in all[..10].iter().enumerate() {
                    let (x, y) = if across { (r.left(), r.right()) } else { (r.top(), r.bottom()) };
                    assert!(y <= a || x >= b || seen.contains(&i), "{across} {from} {i} {seen:?}");
                }
            }
        }
        let p = Plan::new(false, 1, vec2(200.0, 20.0), 30.0, Vec2::ZERO, 0, &[], &[]);
        assert_eq!((p.within(0.0, 100.0), p.content()), (0..0, 0.0));
        let p = Plan::new(false, 1, vec2(200.0, 20.0), 30.0, Vec2::ZERO, 9, &[], &[]);
        assert_eq!((p.within(20.0, 60.0), p.place(3).top(), p.content()), (1..3, 60.0, 180.0));
    }
    #[test]
    fn llevar_a_la_vista() {
        assert_eq!([reveal(0.0, 10.0, 20.0, 100.0), reveal(0.0, 150.0, 170.0, 100.0), reveal(300.0, 150.0, 170.0, 100.0)], [0.0, 70.0, 150.0]);
    }
}
