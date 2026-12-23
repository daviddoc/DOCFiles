//! El dibujo: barra lateral, pestanas, ruta, columnas y barra de estado.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::SystemTime;

use core_vfs::{Entry, SortBy};
use eframe::egui::scroll_area::ScrollSource;
use eframe::egui::{
    self, pos2, text::LayoutJob, text::TextWrapping, vec2, Align2, Color32, CursorIcon, FontId, Painter, PointerButton, Pos2, Rect, ScrollArea, Sense, Stroke,
    StrokeKind, UiBuilder,
};

use crate::app::{plural, App, Cmd};
use crate::config::Action;
use crate::tab::{name_of, PaneLayout, TabGroup};

pub const BG: Color32 = Color32::from_rgb(0x12, 0x12, 0x14);
pub const BG2: Color32 = Color32::from_rgb(0x18, 0x18, 0x1B);
pub const LINE: Color32 = Color32::from_rgb(0x27, 0x27, 0x2A);
pub const HOVER: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x22);
const TRAIL: Color32 = Color32::from_rgb(0x2C, 0x2C, 0x31);
pub const TEXT: Color32 = Color32::from_rgb(0xE4, 0xE4, 0xE7);
pub const DIM: Color32 = Color32::from_rgb(0xA1, 0xA1, 0xAA);
const TAB_H: f32 = 30.0;
const BAR_H: f32 = 26.0;
const ROW_H: f32 = 22.0;
const SIDE_W: f32 = 200.0;
const INFO_W: f32 = 280.0;
/// Los lados del visor, para pasar de archivo con el raton.
const GUTTER: f32 = 34.0;

pub fn style(ctx: &egui::Context, accent: Color32) {
    ctx.set_fonts(crate::paper::fonts());
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG2;
    v.window_stroke = Stroke::new(1.0, LINE);
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = accent.gamma_multiply(0.6);
    v.extreme_bg_color = BG;
    // Esquinas rectas y foco del color elegido, tambien en cuadros y botones.
    v.selection.stroke = Stroke::new(1.0, accent);
    v.menu_corner_radius = 0.into();
    v.window_corner_radius = 0.into();
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = 0.into();
        w.expansion = 0.0;
    }
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
}

pub fn sans(n: f32) -> FontId {
    FontId::proportional(n)
}

/// Una linea centrada en vertical en `at`, con puntos suspensivos si no cabe. Devuelve si se ha cortado.
pub fn line(p: &Painter, at: Pos2, s: &str, font: FontId, color: Color32, max: f32) -> (f32, bool) {
    let mut job = LayoutJob::simple_singleline(s.into(), font, color);
    job.wrap = TextWrapping { max_width: max.max(0.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let g = p.layout_job(job);
    let (w, cut) = (g.size().x, g.elided);
    p.galley(pos2(at.x, (at.y - g.size().y / 2.0).round()), g, color);
    (w, cut)
}

pub fn icon(p: &Painter, c: Pos2, dir: bool, accent: Color32) {
    let s = Stroke::new(1.2, if dir { accent } else { DIM });
    if dir {
        p.rect_stroke(Rect::from_center_size(c + vec2(0.0, 1.0), vec2(14.0, 10.0)), 0.0, s, StrokeKind::Inside);
        p.hline(c.x - 7.0..=c.x - 1.0, c.y - 5.0, s);
    } else {
        p.rect_stroke(Rect::from_center_size(c, vec2(10.0, 13.0)), 0.0, s, StrokeKind::Inside);
    }
}

pub fn size(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut v, mut u) = (n as f64, 0);
    while v >= 999.5 && u < 4 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{n} B") } else { format!("{v:.1} {}", U[u]).replace('.', ",") }
}

pub fn date(t: Option<SystemTime>) -> String {
    t.map_or("—".into(), |t| chrono::DateTime::<chrono::Local>::from(t).format("%d/%m/%Y %H:%M").to_string())
}

fn tab_rects(bar: Rect, g: &TabGroup) -> Vec<Rect> {
    let pins = g.pins();
    let free = bar.width() - 30.0 - pins as f32 * 34.0;
    let w = (free / (g.tabs.len() - pins).max(1) as f32).clamp(24.0, 190.0);
    let mut x = bar.left();
    g.tabs
        .iter()
        .map(|t| {
            let w = if t.pinned { 34.0 } else { w };
            let r = Rect::from_min_size(pos2(x, bar.top()), vec2(w, bar.height() - 1.0));
            x += w;
            r
        })
        .collect()
}

impl App {
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        let full = self.ctx.content_rect();
        ui.painter().rect_filled(full, 0.0, BG);
        self.targets.clear();
        let status = full.with_min_y(full.bottom() - BAR_H);
        let top = self.panels(ui, full.with_max_y(status.top()));
        let body = full.with_max_y(top);
        let side = body.with_max_x(body.left() + SIDE_W);
        let main = body.with_min_x(side.right());

        let split = if let PaneLayout::Split { ratio, .. } = &self.layout { Some((main.left() + main.width() * ratio).round()) } else { None };
        let cols = match split {
            Some(x) => vec![main.with_max_x(x), main.with_min_x(x + 1.0)],
            None => vec![main],
        };
        let bars: Vec<Rect> = cols.iter().map(|c| Rect::from_min_size(c.min, vec2(c.width(), TAB_H))).collect();
        self.panes = cols.iter().map(|c| c.with_min_y(c.top() + TAB_H)).collect();
        for s in 0..cols.len() {
            let pane = self.panes[s];
            self.path_bar(ui, s, Rect::from_min_size(pane.min, vec2(pane.width(), BAR_H)));
            self.columns(ui, s, pane.with_min_y(pane.top() + BAR_H));
            self.tab_bar(ui, s, bars[s]);
        }
        if let Some(x) = split {
            let r = Rect::from_min_max(pos2(x - 3.0, main.top() + TAB_H), pos2(x + 4.0, main.bottom()));
            let d = ui.interact(r, ui.scope_id().with("divisor"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            ui.painter().vline(x + 0.5, main.y_range(), Stroke::new(1.0, if d.hovered() || d.dragged() { self.cfg.accent } else { LINE }));
            if let (true, Some(p), PaneLayout::Split { ratio, .. }) = (d.dragged(), d.interact_pointer_pos(), &mut self.layout) {
                *ratio = ((p.x - main.left()) / main.width()).clamp(0.15, 0.85);
            }
        }
        self.sidebar(ui, side);
        self.status_bar(ui, status);
        self.tab_dragging(ui, main.with_min_y(main.top() + TAB_H), &bars);
        // El destino del arrastre se marca encima de todo.
        if let Some(o) = self.over {
            if let Some((r, _)) = self.targets.iter().rev().find(|(r, _)| r.contains(o)) {
                let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("destino")));
                p.rect_stroke(r.shrink(1.0), 0.0, Stroke::new(1.5, self.cfg.accent), StrokeKind::Inside);
                if let Some(d) = &self.drag {
                    line(&p, o + vec2(16.0, 14.0), &plural(d.len(), "elemento", "elementos"), sans(12.5), TEXT, 200.0);
                }
            }
        }
        if let (Some(o), Some(r)) = (self.over, self.shelf_rect) {
            if r.contains(o) {
                ui.painter().rect_stroke(r.shrink(1.0), 0.0, Stroke::new(1.5, self.cfg.accent), StrokeKind::Inside);
            }
        }
        self.quick_box(ui, main);
        self.drop_menu_box(ui);
        self.finder_box(ui, main);
        self.settings_box(ui, main);
        self.connect_box(ui, main);
        self.bulk_box(ui, main);
        if self.diagnostics {
            self.diagnostics_box(ui, main);
        }
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui, side: usize, r: Rect) {
        let p = ui.painter().with_clip_rect(r);
        let accent = self.cfg.accent;
        let focused = self.focus == side;
        p.rect_filled(r, 0.0, BG2);
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, LINE));
        let g = self.layout.group(side);
        let rects = tab_rects(r, g);
        for (i, (t, tr)) in g.tabs.iter().zip(&rects).enumerate() {
            let on = g.active == i;
            let id = ui.scope_id().with(("tab", t.id));
            let resp = ui.interact(*tr, id, Sense::click_and_drag());
            if on {
                p.rect_filled(*tr, 0.0, BG);
                p.hline(tr.x_range(), tr.top() + 1.0, Stroke::new(2.0, if focused { accent } else { DIM }));
            } else if resp.hovered() {
                p.rect_filled(*tr, 0.0, HOVER);
            }
            p.vline(tr.right() - 0.5, tr.y_range(), Stroke::new(1.0, LINE));
            let title = t.title();
            let color = if on { TEXT } else { DIM };
            if t.pinned {
                let short: String = title.chars().filter(|c| c.is_alphanumeric()).take(2).collect();
                p.text(tr.center(), Align2::CENTER_CENTER, if short.is_empty() { "/" } else { &short }, sans(13.0), color);
            } else {
                line(&p, pos2(tr.left() + 10.0, tr.center().y), &title, sans(13.0), color, tr.width() - 34.0);
                if tr.width() > 50.0 {
                    let cr = Rect::from_center_size(pos2(tr.right() - 14.0, tr.center().y), vec2(20.0, 20.0));
                    let c = ui.interact(cr, id.with("cerrar"), Sense::click());
                    p.text(cr.center(), Align2::CENTER_CENTER, "×", sans(15.0), if c.hovered() { TEXT } else { DIM });
                    if c.clicked() {
                        self.cmds.push(Cmd::Close(side, i));
                    }
                }
            }
            if resp.clicked() {
                self.cmds.push(Cmd::Tab(side, i));
            }
            if resp.middle_clicked() {
                self.cmds.push(Cmd::Close(side, i));
            }
            if resp.drag_started_by(PointerButton::Primary) {
                self.tab_drag = Some((side, i));
            }
            resp.context_menu(|ui| {
                if ui.button(if t.pinned { "Soltar pestaña" } else { "Fijar pestaña" }).clicked() {
                    self.cmds.push(Cmd::Pin(side, i));
                }
                if ui.button("Duplicar").clicked() {
                    self.cmds.push(Cmd::NewTab(side, t.dir().to_path_buf()));
                }
                if !t.pinned && ui.button("Cerrar").clicked() {
                    self.cmds.push(Cmd::Close(side, i));
                }
            });
            if self.tab_drag.is_none() {
                resp.on_hover_text(t.dir().display().to_string());
            }
            self.targets.push((*tr, t.dir().to_path_buf()));
        }
        let x = rects.last().map_or(r.left(), |r| r.right());
        let pr = Rect::from_min_size(pos2(x, r.top()), vec2(28.0, r.height()));
        let plus = ui.interact(pr, ui.scope_id().with(("mas", side)), Sense::click());
        p.text(pr.center(), Align2::CENTER_CENTER, "+", sans(16.0), if plus.hovered() { TEXT } else { DIM });
        if plus.clicked() {
            self.cmds.push(Cmd::NewTab(side, g.tabs[g.active].dir().to_path_buf()));
        }
    }

    fn path_bar(&mut self, ui: &mut egui::Ui, side: usize, r: Rect) {
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, LINE));
        if self.edit.as_ref().is_some_and(|e| e.side == side) {
            let mut e = self.edit.take().unwrap();
            let resp = ui.put(r.shrink2(vec2(6.0, 2.0)), egui::TextEdit::singleline(&mut e.text).font(sans(13.0)).id(egui::Id::unique("ruta")));
            if std::mem::take(&mut e.fresh) {
                resp.request_focus();
                let mut st = egui::TextEdit::load_state(ui.ctx(), resp.id).unwrap_or_default();
                let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(e.text.chars().count()));
                st.cursor.set_char_range(Some(all));
                st.store(ui.ctx(), resp.id);
                self.edit = Some(e);
            } else if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.go_text(side, &e.text);
            } else if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && !resp.lost_focus() {
                self.edit = Some(e);
            }
            return;
        }
        let bg = ui.interact(r, ui.scope_id().with(("ruta", side)), Sense::click());
        let p = ui.painter().with_clip_rect(r);
        let dir = self.layout.group(side).tab().dir().to_path_buf();
        let parts: Vec<std::path::PathBuf> = std::iter::successors(Some(dir), |d| core_vfs::up(d)).collect();
        // De derecha a izquierda: si no cabe todo, se ven las ultimas carpetas.
        let widths: Vec<f32> = parts.iter().map(|a| p.layout_no_wrap(name_of(a), sans(12.5), DIM).size().x + 16.0).collect();
        let mut shown = 0;
        let mut total = 6.0;
        while shown < parts.len() && (shown == 0 || total + widths[shown] < r.width() - 24.0) {
            total += widths[shown];
            shown += 1;
        }
        let mut x = r.left() + 6.0;
        if shown < parts.len() {
            line(&p, pos2(x + 2.0, r.center().y), "…", sans(12.5), DIM, 20.0);
            x += 16.0;
        }
        for i in (0..shown).rev() {
            let sr = Rect::from_min_size(pos2(x, r.top()), vec2(widths[i], r.height() - 1.0));
            let resp = ui.interact(sr, ui.scope_id().with(("trozo", side, i)), Sense::click());
            line(&p, pos2(x + 4.0, r.center().y), &name_of(&parts[i]), sans(12.5), if i == 0 || resp.hovered() { TEXT } else { DIM }, r.right() - x);
            x += widths[i];
            if i > 0 {
                let c = pos2(x - 5.0, r.center().y);
                p.line_segment([c + vec2(-1.5, -3.0), c + vec2(1.5, 0.0)], Stroke::new(1.0, DIM));
                p.line_segment([c + vec2(1.5, 0.0), c + vec2(-1.5, 3.0)], Stroke::new(1.0, DIM));
            }
            if resp.clicked() {
                self.cmds.push(Cmd::Go(side, parts[i].to_path_buf()));
            }
            self.targets.push((sr, parts[i].to_path_buf()));
        }
        if bg.clicked() {
            self.focus = side;
            self.cmds.push(Cmd::Do(Action::EditPath));
        }
    }

    fn columns(&mut self, ui: &mut egui::Ui, side: usize, area: Rect) {
        let (accent, focused, col_w) = (self.cfg.accent, self.focus == side, self.col_w);
        let view = self.loader.view;
        let measuring = focused && self.measure.is_some();
        let busy = self.over.is_some() || self.tab_drag.is_some();
        let typing = self.typing;
        let t = self.layout.group(side).tab();
        let look = self.look.path().is_some_and(|p| {
            let c = &t.cols[t.active];
            self.last_col && c.sel.len() == 1 && c.sel.first().and_then(|i| c.path(*i)).as_deref() == Some(p) && c.sel.first().is_some_and(|i| !c.entries[*i].dir)
        });
        let info = !t.cols[t.active].sel.is_empty() && t.active + 1 == t.cols.len();
        let n = t.cols.len();
        // La vista previa aprovecha el hueco que dejan las columnas.
        let info_w = if look { (area.width() - n as f32 * col_w).clamp(INFO_W, 900.0) } else { INFO_W };
        let total = n as f32 * col_w + if info { info_w } else { 0.0 };
        if std::mem::take(&mut t.reveal) {
            // La columna activa y, si la hay, la de su derecha. La ficha de un archivo no: moveria la lista bajo el raton entre los dos
            // toques de un doble clic.
            let left = t.active as f32 * col_w;
            let right = (left + 2.0 * col_w).min(n as f32 * col_w);
            t.off = t.off.max(right - area.width()).min(left).max(0.0);
        }
        // Lo que se suelte fuera de las columnas va a la carpeta en la que se esta.
        self.targets.push((area, t.dir().to_path_buf()));
        let (tab_id, active, off) = (t.id, t.active, t.off);
        let mut width = col_w;
        ui.scope_builder(UiBuilder::new().max_rect(area).id_salt(("panel", side)), |ui| {
            ui.set_clip_rect(area);
            let out = ScrollArea::horizontal()
                .id_salt(tab_id)
                .auto_shrink(false)
                .scroll_source(ScrollSource::MOUSE_WHEEL | ScrollSource::SCROLL_BAR)
                .horizontal_scroll_offset(off)
                .show_viewport(ui, |ui, _| {
                    let origin = ui.max_rect().min;
                    ui.set_min_size(vec2(total.max(area.width()), area.height()));
                    for c in 0..n {
                        let r = Rect::from_min_size(pos2(origin.x + c as f32 * col_w, area.top()), vec2(col_w, area.height()));
                        if r.right() < area.left() || r.left() > area.right() {
                            continue;
                        }
                        let col = &mut t.cols[c];
                        let mut list = r.with_max_x(r.right() - 1.0);
                        // Crear: el cuadro va encima de la lista.
                        if self.input.as_ref().is_some_and(|i| i.col == col.id && i.from.is_none()) {
                            let r = Rect::from_min_size(list.min, vec2(list.width(), ROW_H + 4.0));
                            list.min.y = r.bottom();
                            input_box(ui, r.shrink2(vec2(6.0, 1.0)), &mut self.input, &mut self.cmds, "archivo, o carpeta/");
                        }
                        if !col.filter.is_empty() || typing == Some(col.id) {
                            let r = Rect::from_min_size(list.min, vec2(list.width(), ROW_H + 4.0));
                            list.min.y = r.bottom();
                            if filter_bar(ui, r, area, col, typing == Some(col.id) && focused && c == active, accent) {
                                self.cmds.push(Cmd::Unfilter(side, c));
                            }
                        }
                        let clip = list.intersect(area);
                        self.targets.push((clip, col.dir.clone()));
                        let bg = ui.interact(clip, ui.scope_id().with(("fondo", col.id)), Sense::click());
                        if bg.clicked() {
                            self.cmds.push(Cmd::Column(side, c));
                        }
                        let dir = col.dir.clone();
                        bg.context_menu(|ui| {
                            for (by, name) in [(SortBy::Name, "Ordenar por nombre"), (SortBy::Size, "Ordenar por tamaño"), (SortBy::Date, "Ordenar por fecha")] {
                                if ui.selectable_label(view.by == by, name).clicked() {
                                    self.cmds.push(Cmd::Sort(by));
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if ui.selectable_label(view.hidden, "Mostrar archivos ocultos").clicked() {
                                self.cmds.push(Cmd::Do(Action::Hidden));
                                ui.close();
                            }
                            if ui.button("Pegar").clicked() {
                                self.cmds.push(Cmd::Column(side, c));
                                self.cmds.push(Cmd::Do(Action::Paste));
                            }
                            if ui.button("Crear…").clicked() {
                                self.cmds.push(Cmd::Column(side, c));
                                self.cmds.push(Cmd::Do(Action::New));
                            }
                            if ui.button("Actualizar").clicked() {
                                self.cmds.push(Cmd::Do(Action::Reload));
                            }
                            if ui.button("Añadir esta carpeta a Favoritos").clicked() {
                                self.cmds.push(Cmd::Favorite(dir.clone()));
                            }
                        });
                        if col.ask.is_some() && col.error.is_some() {
                            let b = Rect::from_min_size(pos2(list.left() + 12.0, list.top() + 30.0), vec2(120.0, 24.0));
                            let resp = ui.interact(b.intersect(clip), ui.scope_id().with(("entrar", col.id)), Sense::click());
                            let p = ui.painter().with_clip_rect(clip);
                            p.rect(b, 0.0, if resp.hovered() { HOVER } else { BG2 }, Stroke::new(1.0, accent), StrokeKind::Inside);
                            p.text(b.center(), Align2::CENTER_CENTER, if matches!(col.ask, Some(crate::tab::Ask::Key(_))) { "Contraseña…" } else { "Identificarse…" }, sans(12.5), TEXT);
                            if resp.clicked() {
                                self.cmds.push(Cmd::Login(col.dir.clone()));
                            }
                        }
                        if col.entries.is_empty() {
                            let msg = match (&col.error, col.loaded) {
                                (Some(e), _) => format!("No se puede leer: {e}"),
                                (None, true) if !col.filter.is_empty() => "Nada coincide con el filtro".into(),
                                (None, true) => "Carpeta vacía".into(),
                                (None, false) if core_remote::on_net(&col.dir) => "Conectando…".into(),
                                (None, false) if core_remote::arch::is_arch(&col.dir) => "Leyendo…".into(),
                                (None, false) => String::new(),
                            };
                            line(&ui.painter().with_clip_rect(clip), pos2(list.left() + 12.0, list.top() + 16.0), &msg, sans(12.5), DIM, list.width() - 20.0);
                        }
                        let rows = col.entries.len();
                        let max_off = (rows as f32 * ROW_H - list.height()).max(0.0);
                        if c == active {
                            self.page = ((list.height() / ROW_H) as isize - 1).max(1);
                            if measuring {
                                col.off += 700.0;
                                if col.off >= max_off {
                                    col.off = 0.0;
                                }
                            }
                        }
                        if std::mem::take(&mut col.reveal) {
                            if let Some(i) = col.cursor {
                                let top = i as f32 * ROW_H;
                                col.off = col.off.max(top + ROW_H - list.height()).min(top);
                            }
                        }
                        col.off = col.off.clamp(0.0, max_off);
                        let (col_id, voff) = (col.id, col.off);
                        ui.scope_builder(UiBuilder::new().max_rect(list).id_salt(col_id), |ui| {
                            ui.set_clip_rect(clip);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let sa = ScrollArea::vertical().id_salt(col_id).auto_shrink(false).scroll_source(ScrollSource::MOUSE_WHEEL | ScrollSource::SCROLL_BAR).vertical_scroll_offset(voff);
                            let out = sa.show_rows(ui, ROW_H, rows, |ui, range| {
                                for i in range {
                                    let (rr, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
                                    let e = &col.entries[i];
                                    let vis = rr.intersect(clip);
                                    let resp = ui.interact(vis, ui.scope_id().with(i), Sense::click_and_drag());
                                    let sel = col.sel.contains(&i);
                                    let p = ui.painter().with_clip_rect(clip);
                                    if sel {
                                        p.rect_filled(rr, 0.0, if focused && c == active { accent.gamma_multiply(0.45) } else { TRAIL });
                                    } else if resp.hovered() && !busy {
                                        p.rect_filled(rr, 0.0, HOVER);
                                    }
                                    if focused && c == active && col.cursor == Some(i) && col.sel.len() != 1 {
                                        p.rect_stroke(rr, 0.0, Stroke::new(1.0, accent), StrokeKind::Inside);
                                    }
                                    icon(&p, pos2(rr.left() + 16.0, rr.center().y), e.dir, accent);
                                    let mut right = rr.right() - 12.0;
                                    if e.dir {
                                        let a = pos2(right - 2.0, rr.center().y);
                                        p.line_segment([a + vec2(-2.0, -3.5), a + vec2(1.5, 0.0)], Stroke::new(1.0, DIM));
                                        p.line_segment([a + vec2(1.5, 0.0), a + vec2(-2.0, 3.5)], Stroke::new(1.0, DIM));
                                        right -= 12.0;
                                    } else if rr.width() > 190.0 {
                                        p.text(pos2(right, rr.center().y), Align2::RIGHT_CENTER, size(e.size), FontId::monospace(11.5), DIM);
                                        right -= 72.0;
                                    }
                                    if rr.width() > 420.0 {
                                        p.text(pos2(right, rr.center().y), Align2::RIGHT_CENTER, date(e.modified), FontId::monospace(11.5), DIM);
                                        right -= 130.0;
                                    }
                                    let label = e.label();
                                    let path = || dir.join(&e.name);
                                    if self.input.as_ref().is_some_and(|x| x.col == col_id && x.from.as_ref() == Some(&e.name)) {
                                        p.rect_filled(rr, 0.0, BG);
                                        input_box(ui, rr.with_min_x(rr.left() + 27.0).shrink2(vec2(0.0, 1.0)), &mut self.input, &mut self.cmds, "");
                                        continue;
                                    }
                                    let gone = !self.cut.is_empty() && self.cut.contains(&path());
                                    let (_, cut) = line(&p, pos2(rr.left() + 32.0, rr.center().y), &label, sans(13.0), if gone { DIM.gamma_multiply(0.7) } else { TEXT }, right - rr.left() - 36.0);
                                    if e.dir {
                                        self.targets.push((vis, path()));
                                    }
                                    let m = ui.input(|i| i.modifiers);
                                    let plain = !m.command && !m.shift;
                                    let click = |toggle, range| Cmd::Click { side, col: c, row: i, toggle, range };
                                    // Se elige al pulsar, sin esperar a soltar. Lo ya elegido no, para poder arrastrarlo entero.
                                    if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) && plain && !sel {
                                        self.cmds.push(click(false, false));
                                    // Sin elegir aun: pulsar y soltar cayeron en el mismo fotograma (un toque en el panel tactil).
                                    } else if resp.clicked() && (!plain || !sel || col.sel.len() > 1 || c != active) {
                                        self.cmds.push(click(m.command, m.shift));
                                    }
                                    if resp.double_clicked() && !e.dir {
                                        self.cmds.push(Cmd::Open(path()));
                                    }
                                    if resp.middle_clicked() && e.dir {
                                        self.cmds.push(Cmd::NewTab(side, path()));
                                    }
                                    if resp.drag_started_by(PointerButton::Primary) {
                                        self.cmds.push(Cmd::Drag(if sel { col.selected() } else { vec![path()] }));
                                    }
                                    if resp.secondary_clicked() && !sel {
                                        self.cmds.push(click(false, false));
                                    }
                                    resp.context_menu(|ui| {
                                        if e.dir {
                                            if ui.button("Abrir en otra pestaña").clicked() {
                                                self.cmds.push(Cmd::NewTab(side, path()));
                                            }
                                            if ui.button("Abrir en el otro panel").clicked() {
                                                self.cmds.push(Cmd::GoOther(side, path()));
                                            }
                                            if ui.button("Añadir a Favoritos").clicked() {
                                                self.cmds.push(Cmd::Favorite(path()));
                                            }
                                        }
                                        let inside = (!e.dir).then(|| core_remote::arch::enter(&path())).flatten();
                                        if let Some(z) = &inside {
                                            if ui.button("Entrar").clicked() {
                                                self.cmds.push(Cmd::Open(path()));
                                            }
                                            if ui.button("Abrir en otra pestaña").clicked() {
                                                self.cmds.push(Cmd::NewTab(side, z.clone()));
                                            }
                                        }
                                        for (t, a) in [("Cortar", Action::Cut), ("Copiar", Action::Copy), ("Pegar", Action::Paste), ("Renombrar", Action::Rename), ("Renombrar en bloque…", Action::RenameMany), ("Copiar la ruta", Action::CopyPath), ("Añadir a la bandeja", Action::ToShelf), ("Llevar a la papelera", Action::Trash)] {
                                            if ui.button(t).clicked() {
                                                self.cmds.push(Cmd::Do(a));
                                            }
                                        }
                                        ui.separator();
                                        if ui.button(if e.dir || inside.is_some() { "Abrir con el programa del sistema" } else { "Abrir" }).clicked() {
                                            self.cmds.push(Cmd::OpenOut(path()));
                                        }
                                    });
                                    if cut && !busy {
                                        resp.on_hover_text(label);
                                    }
                                }
                            });
                            col.off = out.state.clamped_offset().y;
                        });
                        // El borde derecho cambia el ancho de todas las columnas.
                        let er = Rect::from_min_max(pos2(r.right() - 3.0, r.top()), pos2(r.right() + 3.0, r.bottom())).intersect(area);
                        let d = ui.interact(er, ui.scope_id().with(("ancho", c)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
                        ui.painter().vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, if d.hovered() || d.dragged() { accent } else { LINE }));
                        if let (true, Some(p)) = (d.dragged(), d.interact_pointer_pos()) {
                            width = ((p.x - origin.x) / (c + 1) as f32).clamp(120.0, 900.0);
                        }
                    }
                    if info {
                        let r = Rect::from_min_size(pos2(origin.x + n as f32 * col_w, area.top()), vec2(info_w, area.height()));
                        if look && focused {
                            if r.left() < area.right() {
                                ui.scope_builder(UiBuilder::new().max_rect(r).id_salt("vista"), |ui| {
                                    ui.set_clip_rect(r.intersect(area));
                                    self.look.draw(ui, r, "columna", accent);
                                });
                            }
                            return;
                        }
                        let col = &t.cols[active];
                        let sel: Vec<&Entry> = col.sel.iter().filter_map(|i| col.entries.get(*i)).collect();
                        info_card(ui, r, area, &sel, accent);
                    }
                });
            t.off = out.state.clamped_offset().x;
        });
        self.col_w = width;
    }

    /// Mientras se arrastra una pestana: la zona translucida, y al soltar, lo que toque.
    fn tab_dragging(&mut self, ui: &mut egui::Ui, area: Rect, bars: &[Rect]) {
        let Some((from, i)) = self.tab_drag else { return };
        if self.layout.group(from).tabs.len() <= i {
            self.tab_drag = None;
            return;
        }
        let accent = self.cfg.accent;
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let pos = ui.input(|i| i.pointer.interact_pos()).unwrap_or(Pos2::ZERO);
        let title = self.layout.group(from).tabs[i].title();
        let split = self.layout.is_split();
        enum Do {
            Split(bool),
            Move(usize, usize),
            Nothing,
        }
        let edge = (area.width() * 0.25).min(260.0);
        let (what, zone) = if let Some(s) = bars.iter().position(|b| b.contains(pos)) {
            let at = tab_rects(bars[s], self.layout.group(s)).iter().position(|r| pos.x < r.right()).unwrap_or(usize::MAX);
            (Do::Move(s, at), None)
        } else if !area.contains(pos) {
            (Do::Nothing, None)
        } else if !split && pos.x < area.left() + edge {
            (Do::Split(false), Some(area.with_max_x(area.center().x)))
        } else if !split && pos.x > area.right() - edge {
            (Do::Split(true), Some(area.with_min_x(area.center().x)))
        } else {
            match self.panes.iter().position(|r| r.contains(pos)) {
                Some(s) if s != from => (Do::Move(s, usize::MAX), Some(self.panes[s])),
                _ => (Do::Nothing, None),
            }
        };
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("arrastre-pestana")));
        if let Some(z) = zone {
            p.rect(z.shrink(4.0), 0.0, accent.gamma_multiply(0.22), Stroke::new(1.0, accent), StrokeKind::Inside);
        }
        let gr = Rect::from_min_size(pos + vec2(12.0, 8.0), vec2(150.0, 26.0));
        p.rect(gr, 0.0, BG2, Stroke::new(1.0, accent), StrokeKind::Inside);
        line(&p, pos2(gr.left() + 8.0, gr.center().y), &title, sans(13.0), TEXT, gr.width() - 16.0);
        if !ui.input(|i| i.pointer.any_released()) {
            return;
        }
        self.tab_drag = None;
        match what {
            Do::Split(right) => {
                self.layout.split(i, right, &self.loader);
                self.focus = usize::from(right);
            }
            Do::Move(to, at) => {
                let t = self.layout.group(from).take(i);
                self.layout.group(to).insert(at, t);
                self.focus = if self.layout.collapse() { 0 } else { to };
            }
            Do::Nothing => {}
        }
        self.ctx.request_repaint();
    }

    fn sidebar(&mut self, ui: &mut egui::Ui, r: Rect) {
        ui.painter().rect_filled(r, 0.0, BG2);
        ui.painter().vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, LINE));
        let accent = self.cfg.accent;
        let (focus, here) = (self.focus, self.tab().dir().to_path_buf());
        let area = r.with_max_x(r.right() - 1.0);
        ui.scope_builder(UiBuilder::new().max_rect(area).id_salt("lateral"), |ui| {
            ui.set_clip_rect(area);
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let title = |ui: &mut egui::Ui, s: &str| {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                    line(ui.painter(), pos2(r.left() + 12.0, r.center().y + 3.0), s, sans(11.5), DIM, r.width() - 16.0);
                };
                let mut row = |ui: &mut egui::Ui, name: &str, path: &PathBuf, fav: bool, used: Option<(u64, u64)>| {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if used.is_some() { 38.0 } else { 24.0 }), Sense::click());
                    let p = ui.painter();
                    if here == *path {
                        p.rect_filled(r, 0.0, TRAIL);
                    } else if resp.hovered() {
                        p.rect_filled(r, 0.0, HOVER);
                    }
                    line(p, pos2(r.left() + 12.0, r.top() + 12.0), name, sans(13.0), TEXT, r.width() - 20.0);
                    if let Some((free, total)) = used.filter(|u| u.1 > 0) {
                        let b = Rect::from_min_size(pos2(r.left() + 12.0, r.top() + 24.0), vec2(r.width() - 24.0, 3.0));
                        p.rect_filled(b, 0.0, LINE);
                        let f = 1.0 - free as f32 / total as f32;
                        p.rect_filled(b.with_max_x(b.left() + b.width() * f), 0.0, if f > 0.9 { Color32::from_rgb(0xF8, 0x71, 0x71) } else { accent });
                    }
                    if resp.clicked() {
                        self.cmds.push(Cmd::Go(focus, path.clone()));
                    }
                    if resp.middle_clicked() {
                        self.cmds.push(Cmd::NewTab(focus, path.clone()));
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Abrir en otra pestaña").clicked() {
                            self.cmds.push(Cmd::NewTab(focus, path.clone()));
                        }
                        if self.servers.contains(path) {
                            if ui.button("Cambiar de usuario…").clicked() {
                                self.cmds.push(Cmd::Login(path.clone()));
                            }
                            if ui.button("Quitar y olvidar la contraseña").clicked() {
                                self.cmds.push(Cmd::ForgetServer(path.clone()));
                            }
                        }
                        if fav && ui.button("Quitar de Favoritos").clicked() {
                            self.cmds.push(Cmd::Unfavorite(path.clone()));
                        }
                    });
                    self.targets.push((r.intersect(area), path.clone()));
                    let tip = match used {
                        Some((free, total)) if total > 0 => format!("{}\n{} libres de {}", path.display(), size(free), size(total)),
                        _ => path.display().to_string(),
                    };
                    resp.on_hover_text(tip);
                };
                if !self.favorites.is_empty() {
                    title(ui, "Favoritos");
                    self.favorites.iter().for_each(|f| row(ui, &name_of(f), f, true, None));
                }
                title(ui, "Lugares");
                self.places.iter().for_each(|p| row(ui, &p.name, &p.path, false, None));
                title(ui, "Discos");
                self.drives.iter().for_each(|d| row(ui, &d.name, &d.path, false, Some((d.free, d.total))));
                title(ui, "Red");
                self.servers.iter().for_each(|s| row(ui, &crate::net::title(s), s, false, None));
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                line(ui.painter(), pos2(r.left() + 12.0, r.center().y), "Conectar…", sans(13.0), if resp.hovered() { TEXT } else { DIM }, r.width() - 20.0);
                if resp.clicked() {
                    self.cmds.push(Cmd::Do(Action::Connect));
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().with_clip_rect(r);
        p.rect_filled(r, 0.0, BG2);
        p.hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, LINE));
        let y = r.center().y;
        let mut right = r.right() - 10.0;
        let jobs = self.queue.jobs();
        if !jobs.is_empty() {
            let sum = |f: fn(&core_ops::Progress) -> u64| jobs.iter().map(|j| f(&j.progress)).sum::<u64>();
            let (done, total) = (sum(|p| p.done.load(Relaxed)), sum(|p| p.total.load(Relaxed)));
            let bar = Rect::from_min_size(pos2(right - 120.0, y - 2.0), vec2(120.0, 4.0));
            p.rect_filled(bar, 0.0, LINE);
            p.rect_filled(bar.with_max_x(bar.left() + bar.width() * (done as f32 / total.max(1) as f32).min(1.0)), 0.0, self.cfg.accent);
            let paused = jobs.iter().any(|j| j.progress.pause.load(Relaxed));
            let rate = self.speed.values().map(|s| s.rate).sum::<f64>();
            let s = format!("{}{}", plural(jobs.len(), "trabajo", "trabajos"), if paused { ", en pausa".into() } else if rate > 0.0 { format!(", {}/s", size(rate as u64)) } else { String::new() });
            let g = p.text(pos2(bar.left() - 10.0, y), Align2::RIGHT_CENTER, s, sans(12.5), TEXT);
            right = g.left() - 14.0;
            let b = ui.interact(r.with_min_x(right), ui.scope_id().with("trabajos"), Sense::click()).on_hover_text("Ver, pausar o cancelar");
            if b.clicked() {
                self.jobs_open ^= true;
            }
        } else {
            let c = self.tab().col();
            let mut s = plural(c.total(), "elemento", "elementos");
            if !c.filter.is_empty() {
                s = format!("{} de {s}", c.entries.len());
            }
            if c.sel.len() > 1 {
                let bytes: u64 = c.sel.iter().filter_map(|i| c.entries.get(*i)).map(|e| e.size).sum();
                s = format!("{} de {}, {}", c.sel.len(), plural(c.entries.len(), "elemento", "elementos"), size(bytes));
            }
            let g = p.text(pos2(right, y), Align2::RIGHT_CENTER, s, sans(12.5), DIM);
            right = g.left() - 14.0;
        }
        let (_, cut) = line(&p, pos2(r.left() + 12.0, y), &self.status, sans(12.5), DIM, right - r.left() - 12.0);
        if cut {
            ui.interact(r.with_max_x(right), ui.scope_id().with("estado"), Sense::hover()).on_hover_text(&self.status);
        }
    }

    /// El visor rapido, encima de todo. Las flechas siguen moviendo la lista de debajo.
    fn quick_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        if !self.quick || self.finder.is_some() {
            return;
        }
        let mut go = 0;
        let accent = self.cfg.accent;
        let r = Rect::from_center_size(main.center(), vec2((main.width() - 60.0).min(1200.0), main.height() - 50.0)).round();
        egui::Area::new(egui::Id::unique("visor")).order(egui::Order::Foreground).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            let p = ui.painter().clone();
            p.rect_filled(r, 0.0, BG);
            let foot = r.with_min_y(r.bottom() - 26.0);
            if self.look.path().is_some() {
                self.look.draw(ui, r.with_max_y(foot.top()).shrink2(vec2(GUTTER, 0.0)), "visor", accent);
            } else {
                p.text(r.center(), Align2::CENTER_CENTER, "No hay nada elegido", sans(13.0), DIM);
            }
            let (at, of) = self.look_place();
            for (by, on) in [(-1, at > 1), (1, at < of)] {
                let b = Rect::from_x_y_ranges(if by < 0 { r.left()..=r.left() + GUTTER } else { r.right() - GUTTER..=r.right() }, r.top()..=foot.top());
                let resp = ui.interact(b, ui.scope_id().with(("pasar", by)), if on { Sense::click() } else { Sense::hover() });
                if on && resp.hovered() {
                    p.rect_filled(b, 0.0, HOVER);
                }
                let (c, d) = (b.center(), by as f32 * 5.0);
                p.add(egui::Shape::line(vec![c + vec2(-d / 2.0, -9.0), c + vec2(d / 2.0 + d / 2.0, 0.0), c + vec2(-d / 2.0, 9.0)], Stroke::new(1.8, if !on { LINE } else if resp.hovered() { TEXT } else { DIM })));
                if resp.on_hover_text(if by < 0 { "Archivo anterior (←)" } else { "Archivo siguiente (→)" }).clicked() {
                    go = by;
                }
            }
            p.rect_filled(foot, 0.0, BG2);
            let count = if at > 0 { format!("{at} de {of}") } else { plural(of, "archivo", "archivos") };
            let g = p.text(pos2(foot.right() - 12.0, foot.center().y), Align2::RIGHT_CENTER, count, sans(12.5), TEXT);
            line(&p, pos2(foot.left() + 12.0, foot.center().y), if self.look.playable() { "Espacio: cerrar   Flechas: otro archivo   Ctrl+Espacio: reproducir o parar   Ctrl y flechas: 5 s atrás o adelante   Intro: abrir" } else { "Espacio: cerrar   Flechas: otro archivo   Av/RePág: página   + y -: zoom   Intro: abrir" }, sans(12.0), DIM, g.left() - foot.left() - 24.0);
            p.rect_stroke(r, 0.0, Stroke::new(1.0, accent), StrokeKind::Outside);
        });
        if go != 0 {
            self.look_next(go);
        }
        if ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p))) {
            self.quick = false;
        }
    }

    fn diagnostics_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        egui::Area::new(egui::Id::unique("diagnostico")).order(egui::Order::Foreground).fixed_pos(pos2(main.right() - 310.0, main.bottom() - 200.0)).show(ui.ctx(), |ui| {
            egui::Frame::new().fill(BG2).stroke(Stroke::new(1.0, LINE)).inner_margin(12.0).show(ui, |ui| {
                ui.set_width(270.0);
                let mb = |b: u64| format!("{:.0} MB", b as f64 / 1048576.0);
                ui.label(format!("DOCFiles {}{}", env!("CARGO_PKG_VERSION"), if self.cfg.portable { ", portable" } else { "" }));
                let dim = |s: String| egui::RichText::new(s).size(12.0).color(DIM);
                ui.label(dim(format!("Primer fotograma: {:.0} ms", self.first_ms.unwrap_or(0.0))));
                ui.label(dim(format!("Memoria privada: {}", self.memory.map_or("?".into(), mb))));
                if let Some(e) = self.dnd.error() {
                    ui.label(dim(format!("Sin arrastre con otras aplicaciones: {e}")));
                }
                ui.label(dim(match self.measured {
                    Some((fps, ms, n)) => format!("{}: {fps:.0} FPS, {ms:.2} ms de CPU", plural(n, "elemento", "elementos")),
                    None if self.measure.is_some() => "Midiendo…".into(),
                    None => "Abre una carpeta grande y mide.".into(),
                }));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Medir desplazamiento").clicked() {
                        self.cmds.push(Cmd::Measure);
                    }
                    if ui.button("Guardar informe").clicked() {
                        self.cmds.push(Cmd::Report);
                    }
                });
            });
        });
    }
}

/// El filtro de una columna, encima de su lista. Devuelve si se ha pulsado la cruz.
fn filter_bar(ui: &mut egui::Ui, r: Rect, area: Rect, col: &crate::tab::Column, typing: bool, accent: Color32) -> bool {
    let p = ui.painter().with_clip_rect(r.intersect(area));
    p.rect_filled(r, 0.0, BG2);
    p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, if typing { accent } else { LINE }));
    let y = r.center().y;
    let x = p.text(pos2(r.left() + 9.0, y), Align2::LEFT_CENTER, "Filtro:", sans(12.0), DIM).right() + 6.0;
    let cr = Rect::from_center_size(pos2(r.right() - 14.0, y), vec2(20.0, 20.0));
    let close = ui.interact(cr.intersect(area), ui.scope_id().with(("quitar filtro", col.id)), Sense::click());
    p.text(cr.center(), Align2::CENTER_CENTER, "×", sans(15.0), if close.hovered() { TEXT } else { DIM });
    let (w, _) = line(&p, pos2(x, y), &col.filter, sans(13.0), TEXT, cr.left() - x - 8.0);
    if typing {
        // Un espacio al final no cuenta en la anchura, pero se tiene que notar.
        let gap = col.filter.chars().rev().take_while(|c| *c == ' ').count() as f32 * 3.5;
        p.vline((x + w.max(0.0) + gap + 1.0).min(cr.left()), y - 8.0..=y + 8.0, Stroke::new(1.0, accent));
    }
    close.clicked()
}

/// El cuadro para renombrar o crear.
fn input_box(ui: &mut egui::Ui, r: Rect, input: &mut Option<crate::app::Input>, cmds: &mut Vec<Cmd>, hint: &str) {
    let Some(i) = input else { return };
    let resp = ui.put(r, egui::TextEdit::singleline(&mut i.text).font(sans(13.0)).hint_text(hint).margin(egui::Margin::symmetric(4, 3)).id(egui::Id::unique("nombre")));
    if std::mem::take(&mut i.fresh) {
        resp.request_focus();
        // Al renombrar se elige el nombre sin la extension.
        let n = i.text.chars().count();
        let end = if i.dir { n } else { i.text.rfind('.').filter(|p| *p > 0).map_or(n, |p| i.text[..p].chars().count()) };
        let mut st = egui::TextEdit::load_state(ui.ctx(), resp.id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(end))));
        st.store(ui.ctx(), resp.id);
        return;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        cmds.push(Cmd::Name(false));
    } else if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        cmds.push(Cmd::Name(true));
    } else if resp.lost_focus() {
        // Pulsar en otro sitio acepta el nombre nuevo; crear, en cambio, se deja.
        cmds.push(Cmd::Name(i.from.is_some()));
    }
}

fn info_card(ui: &mut egui::Ui, r: Rect, area: Rect, sel: &[&Entry], accent: Color32) {
    let p = ui.painter().with_clip_rect(r.intersect(area));
    let x = r.left() + 16.0;
    let mut y = r.top() + 16.0;
    let w = r.width() - 32.0;
    let (title, rows) = if let [e] = sel {
        let ext = Path::new(&e.name).extension().map(|x| x.to_string_lossy().to_uppercase());
        let kind = if e.dir { "Carpeta".into() } else { ext.map_or("Archivo".into(), |x| format!("Archivo {x}")) };
        let mut v = vec![("Tipo", if e.link { format!("{kind} (enlace)") } else { kind })];
        if !e.dir {
            v.push(("Tamaño", size(e.size)));
        }
        v.push(("Modificado", date(e.modified)));
        (e.label().into_owned(), v)
    } else {
        let dirs = sel.iter().filter(|e| e.dir).count();
        let mut v = vec![("Archivos", (sel.len() - dirs).to_string())];
        if dirs > 0 {
            v.push(("Carpetas", dirs.to_string()));
        }
        v.push(("Tamaño", size(sel.iter().map(|e| e.size).sum())));
        (plural(sel.len(), "elemento elegido", "elementos elegidos"), v)
    };
    icon(&p, pos2(x + 7.0, y + 8.0), sel.len() == 1 && sel[0].dir, accent);
    y += 26.0;
    let mut job = LayoutJob::simple(title, sans(14.0), TEXT, w);
    job.wrap.break_anywhere = true;
    let g = p.layout_job(job);
    let h = g.size().y;
    p.galley(pos2(x, y), g, TEXT);
    y += h + 14.0;
    for (k, v) in rows {
        line(&p, pos2(x, y), k, sans(12.0), DIM, 80.0);
        line(&p, pos2(x + 84.0, y), &v, FontId::monospace(11.5), TEXT, w - 84.0);
        y += 20.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tamanos() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1536), "1,5 KB");
        assert_eq!(size(1 << 30), "1,0 GB");
    }
}
