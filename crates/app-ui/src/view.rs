//! El dibujo: barra lateral, pestanas, ruta, columnas y barra de estado.

use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::time::SystemTime;

use core_vfs::Entry;
use egui::scroll_area::ScrollSource;
use egui::{
    self, pos2, text::LayoutJob, text::TextWrapping, vec2, Align2, Color32, CursorIcon, FontId, Painter, PointerButton, Pos2, Rect, ScrollArea, Sense, Stroke,
    StrokeKind, UiBuilder,
};

use crate::app::{plural, App, Cmd};
use crate::config::Action;
use crate::panels::AMBER;
use crate::tab::{name_of, Column, Mode, PaneLayout, TabGroup};

const TAB_H: f32 = 30.0;
const BAR_H: f32 = 26.0;
const INFO_W: f32 = 280.0;
/// Los lados del visor, para pasar de archivo con el raton.
const GUTTER: f32 = 34.0;

pub use crate::ink::{BG, BG2, DIM, HOVER, LINE, ODD, TEXT, TRAIL};

pub fn style(ctx: &egui::Context, accent: Color32) {
    let light = crate::ink::light();
    let mut v = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.panel_fill = *BG;
    v.window_fill = *BG2;
    v.window_stroke = Stroke::new(1.0, *LINE);
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.override_text_color = Some(*TEXT);
    v.selection.bg_fill = accent.gamma_multiply(if light { 0.3 } else { 0.6 });
    v.extreme_bg_color = *BG;
    // Esquinas rectas y foco del color elegido, tambien en cuadros y botones.
    // Egui escribe con el lo que esta marcado: aclarado u oscurecido, para que se lea sobre su propio fondo.
    v.selection.stroke = Stroke::new(1.0, crate::ink::bright(accent));
    v.menu_corner_radius = 0.into();
    v.window_corner_radius = 0.into();
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = 0.into();
        w.expansion = 0.0;
    }
    // El elegido, y no el de Windows: si no, egui pone los botones y las casillas de su otro tema.
    // La barra del titulo de Windows, a juego. En KDE la pinta el escritorio con sus colores.
    #[cfg(windows)]
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if light { egui::SystemTheme::Light } else { egui::SystemTheme::Dark }));
    ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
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
    let s = Stroke::new(1.2, if dir { accent } else { *DIM });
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

/// Lo que se dice de una fecha en una lista: «Ahora mismo» y «Hace 7 minutos» durante la primera hora. Con ello, los segundos que
/// faltan para que cambie.
pub fn fresh(t: Option<SystemTime>) -> (String, Option<f32>) {
    let now = SystemTime::now();
    let Some(d) = t.and_then(|t| match now.duration_since(t) {
        Ok(d) => Some(d),
        // Un reloj que va unos segundos por delante.
        Err(e) => (e.duration().as_secs() < 60).then_some(std::time::Duration::ZERO),
    }) else { return (date(t), None) };
    let text = match d.as_secs() / 60 {
        0 => "Ahora mismo".into(),
        1 => "Hace 1 minuto".into(),
        n @ 2..60 => format!("Hace {n} minutos"),
        _ => return (date(t), None),
    };
    (text, Some(60.2 - (d.as_secs_f32() % 60.0)))
}

/// Lo menos que mide una pestaña: con menos no se lee el nombre. Si no caben, se corren.
const TAB_MIN: f32 = 130.0;

/// El sitio de cada pestaña con las sueltas corridas `off`, y donde se ven esas: las fijadas no se mueven.
/// Donde cae lo que se suelte encima de un comprimido.
pub fn into_arch(dir: &Path, name: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    core_remote::arch::takes(Path::new(name)).then(|| dir.join(name)).filter(|p| core_remote::arch::takes(p)).and_then(|p| core_remote::arch::enter(&p))
}

fn tab_rects(bar: Rect, g: &TabGroup, off: f32) -> (Vec<Rect>, Rect) {
    let pins = g.pins();
    let free = bar.width() - 30.0 - pins as f32 * 34.0;
    let w = (free / (g.tabs.len() - pins).max(1) as f32).clamp(TAB_MIN, 190.0);
    let view = bar.with_min_x((bar.left() + pins as f32 * 34.0).min(bar.right() - 30.0)).with_max_x(bar.right() - 30.0);
    let mut x = bar.left();
    let v = g
        .tabs
        .iter()
        .map(|t| {
            let w = if t.pinned { 34.0 } else { w };
            let r = Rect::from_min_size(pos2(if t.pinned { x } else { x - off }, bar.top()), vec2(w, bar.height() - 1.0));
            x += w;
            r
        })
        .collect();
    (v, view)
}

impl App {
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        let full = self.ctx.content_rect();
        ui.painter().rect_filled(full, 0.0, *BG);
        self.targets.clear();
        self.slots.clear();
        self.mark_rects.clear();
        self.menu_at = None;
        let foot = full.with_min_y(full.bottom() - self.pick_height());
        let status = foot.with_max_y(foot.top()).with_min_y(foot.top() - BAR_H);
        // Con una sola pestaña posible no hace falta su barra.
        if ui.data_mut(|d| d.remove_temp::<()>(crate::preview::bare())).is_some() {
            let t = "Ese PDF no tiene texto que copiar";
            if let Some(f) = &mut self.finder {
                f.said = Some(t.into());
            }
            self.note(t);
        }
        let tab_h = if self.picking() { 0.0 } else { TAB_H };
        let top = self.panels(ui, full.with_max_y(status.top()));
        let mut body = full.with_max_y(top);
        if self.prefs.barra_botones {
            let bar = body.with_max_y(body.top() + crate::side::BAR);
            body.min.y = bar.bottom();
            self.tool_bar(ui, bar);
        }
        let side = body.with_max_x(body.left() + if self.prefs.barra_lateral { self.prefs.ancho_lateral.min(body.width() * 0.5) } else { 0.0 });
        let mut main = body.with_min_x(side.right());
        // La vista previa comun va fuera de los dos paneles: asi las listas no cambian de ancho al pasar de uno a otro.
        let common = self.shared_look().then(|| {
            let r = main.with_min_x((main.right() - (main.width() * 0.3).clamp(220.0, 520.0)).round());
            main.max.x = r.left();
            r
        });

        let split = if let PaneLayout::Split { ratio, .. } = &self.layout { Some((main.left() + main.width() * ratio).round()) } else { None };
        let cols = match split {
            Some(x) => vec![main.with_max_x(x), main.with_min_x(x + 1.0)],
            None => vec![main],
        };
        let bars: Vec<Rect> = cols.iter().map(|c| Rect::from_min_size(c.min, vec2(c.width(), tab_h))).collect();
        self.panes = cols.iter().map(|c| c.with_min_y(c.top() + tab_h)).collect();
        // Pulsar en cualquier sitio de un panel es pasar a el, aunque lo pulsado ya estuviera elegido.
        let press = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
        if let Some(p) = press.filter(|p| ui.ctx().layer_id_at(*p).is_none_or(|l| l.order == egui::Order::Background)) {
            if let Some(s) = self.panes.iter().position(|r| r.contains(p)).filter(|s| *s != self.focus) {
                (self.focus, self.typing) = (s, None);
            }
        }
        for s in 0..cols.len() {
            let pane = self.panes[s];
            self.path_bar(ui, s, Rect::from_min_size(pane.min, vec2(pane.width(), BAR_H)));
            let body = pane.with_min_y(pane.top() + BAR_H);
            if self.layout.group(s).tab().mode == Mode::Columns { self.columns(ui, s, body) } else { self.flat(ui, s, body) }
            if !self.picking() {
                self.tab_bar(ui, s, bars[s]);
            }
            // El panel que no se usa, con menos fuerza.
            let spot = self.looks[s].spot.take();
            if split.is_some() && s != self.focus && self.prefs.apagar_panel {
                // Menos la vista previa: se tienen dos a la vez para compararlas.
                let v = spot.filter(|v| v.is_positive()).unwrap_or(Rect::from_min_size(pane.right_bottom(), vec2(0.0, 0.0)));
                let (l, r) = (pane.with_max_x(v.left()), pane.with_min_x(v.right()));
                let mid = Rect::from_x_y_ranges(v.x_range(), pane.y_range());
                for d in [l, r, mid.with_max_y(v.top()), mid.with_min_y(v.bottom())].into_iter().filter(|d| d.is_positive()) {
                    ui.painter().rect_filled(d, 0.0, BG.gamma_multiply(0.4));
                }
            }
        }
        if let Some(x) = split {
            let r = Rect::from_min_max(pos2(x - 3.0, main.top() + TAB_H), pos2(x + 4.0, main.bottom()));
            let d = ui.interact(r, ui.scope_id().with("divisor"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            ui.painter().vline(x + 0.5, main.y_range(), Stroke::new(1.0, if d.hovered() || d.dragged() { self.cfg.accent } else { *LINE }));
            if let (true, Some(p), PaneLayout::Split { ratio, .. }) = (d.dragged(), d.interact_pointer_pos(), &mut self.layout) {
                *ratio = ((p.x - main.left()) / main.width()).clamp(0.15, 0.85);
            }
        }
        if let Some(r) = common {
            self.common_look(ui, r);
        }
        if self.prefs.barra_lateral {
            self.sidebar(ui, side);
        }
        self.status_bar(ui, status);
        if self.picking() {
            let boxed = self.finder.is_some() || self.edit.is_some() || self.input.is_some() || self.connect.is_some() || self.settings.is_some() || self.tune.is_some() || self.mark_edit.is_some() || self.menu.is_some() || self.confirm.is_some() || self.unpack_to.is_some() || self.pack_box.is_some() || self.add_to.is_some() || self.quick || self.fonts.is_some();
            self.pick_panel(ui, foot, boxed);
        } else {
            self.tab_dragging(ui, main.with_min_y(main.top() + TAB_H), &bars);
        }
        // El destino del arrastre se marca encima de todo.
        if let Some((r, _)) = self.over.and_then(|o| self.slot(o)) {
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("destino")));
            p.hline(r.shrink(3.0).x_range(), r.center().y, Stroke::new(2.0, self.cfg.accent));
        } else if let Some(o) = self.over {
            if let Some((r, _)) = self.targets.iter().rev().find(|(r, _)| r.contains(o)) {
                let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("destino")));
                p.rect_stroke(r.shrink(1.0), 0.0, Stroke::new(1.5, self.cfg.accent), StrokeKind::Inside);
                if let Some(d) = &self.drag {
                    line(&p, o + vec2(16.0, 14.0), &plural(d.len(), "elemento", "elementos"), sans(12.5), *TEXT, 200.0);
                }
            }
        }
        if let (Some(o), Some(r)) = (self.over, self.shelf_rect) {
            if r.contains(o) {
                ui.painter().rect_stroke(r.shrink(1.0), 0.0, Stroke::new(1.5, self.cfg.accent), StrokeKind::Inside);
            }
        }
        self.minis.end(ui.ctx());
        if self.help.is_some() {
            self.help_box(ui);
        } else if self.props.is_some() {
            // Con otro cuadro debajo, los dos querrian el teclado.
            self.props_box(ui);
        } else if self.disk_box.is_some() {
            self.disk_props_box(ui);
        } else {
            self.clash_box(ui, main);
            self.quick_box(ui, main);
            self.drop_menu_box(ui);
            self.finder_box(ui, main);
            self.settings_box(ui, main);
            self.tune_box(ui, main);
            self.script_box(ui, main);
            self.about_box(ui, main);
            self.bar_box(ui, main);
            self.connect_box(ui, main);
            self.bulk_box(ui, main);
            // El informe va encima de los duplicados, que esperan debajo: el teclado solo puede ser de uno.
            if self.acts.show.is_some() {
                self.report_box(ui, main);
            } else {
                self.compare_box(ui, main);
                self.dupes_box(ui, main);
            }
            self.menu_box(ui);
            self.confirm_box(ui, main);
            self.unpack_box(ui);
            self.packing_box(ui);
            self.adding_box(ui);
        }
        if self.diagnostics {
            self.diagnostics_box(ui, main);
        }
        self.quit_box(ui, main);
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui, side: usize, r: Rect) {
        let p = ui.painter().with_clip_rect(r);
        let accent = self.cfg.accent;
        let focused = self.focus == side;
        p.rect_filled(r, 0.0, *BG2);
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, *LINE));
        let g = self.layout.group(side);
        let n = side.min(1);
        let (rects, view) = tab_rects(r, g, 0.0);
        let most = (rects.last().map_or(0.0, |l| l.right()) - view.right()).max(0.0);
        let mut off = self.tabs_off[n];
        // Al cambiar de pestaña, o de ancho, la activa se ve entera.
        let seen = (g.tabs[g.active].id, r.width() as u32);
        if std::mem::replace(&mut self.tabs_seen[n], seen) != seen && !g.tabs[g.active].pinned {
            let a = rects[g.active];
            let edge = |more: bool| if more { 22.0 } else { 0.0 };
            off = off.max(a.right() - view.right() + edge(g.active + 1 < rects.len())).min(a.left() - view.left() - edge(g.active > g.pins()));
        }
        if most > 0.0 && ui.rect_contains_pointer(r) {
            off -= ui.input(|i| i.smooth_scroll_delta().y + i.smooth_scroll_delta().x);
        }
        off = off.clamp(0.0, most);
        let (rects, _) = tab_rects(r, g, off);
        let bar = p;
        for (i, (t, tr)) in g.tabs.iter().zip(&rects).enumerate() {
            let seen = if t.pinned { r } else { view };
            let hit = tr.intersect(seen);
            if hit.width() < 1.0 {
                continue;
            }
            let p = bar.with_clip_rect(seen);
            let on = g.active == i;
            let id = ui.scope_id().with(("tab", t.id));
            let resp = ui.interact(hit, id, Sense::click_and_drag());
            if on {
                p.rect_filled(*tr, 0.0, *BG);
                p.hline(tr.x_range(), tr.top() + 1.0, Stroke::new(2.0, if focused { accent } else { *DIM }));
            } else if resp.hovered() {
                p.rect_filled(*tr, 0.0, *HOVER);
            }
            p.vline(tr.right() - 0.5, tr.y_range(), Stroke::new(1.0, *LINE));
            let title = t.title();
            let color = if on { *TEXT } else { *DIM };
            let ark = crate::icons::arch(t.dir());
            if t.pinned {
                let short: String = title.chars().filter(|c| c.is_alphanumeric()).take(2).collect();
                p.text(tr.center(), Align2::CENTER_CENTER, if short.is_empty() { "/" } else { &short }, sans(13.0), if ark.is_some() { *AMBER } else { color });
            } else {
                let mut x = 10.0;
                if let Some(i) = ark.filter(|_| tr.width() > 50.0) {
                    self.icons.draw(&p, pos2(tr.left() + 17.0, tr.center().y), 16.0, i, false);
                    x = 30.0;
                }
                line(&p, pos2(tr.left() + x, tr.center().y), &title, sans(13.0), color, tr.width() - x - 24.0);
                if tr.width() > 50.0 {
                    let cr = Rect::from_center_size(pos2(tr.right() - 14.0, tr.center().y), vec2(20.0, 20.0));
                    let c = ui.interact(cr.intersect(seen), id.with("cerrar"), Sense::click());
                    p.text(cr.center(), Align2::CENTER_CENTER, "×", sans(15.0), if c.hovered() { *TEXT } else { *DIM });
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
                if ui.button("Duplicar pestaña").clicked() {
                    self.cmds.push(Cmd::NewTab(side, t.dir().to_path_buf()));
                }
                if !t.pinned && ui.button("Cerrar").clicked() {
                    self.cmds.push(Cmd::Close(side, i));
                }
            });
            if self.tab_drag.is_none() {
                resp.on_hover_text(t.dir().display().to_string());
            }
            self.targets.push((hit, t.dir().to_path_buf()));
        }
        let p = bar;
        // Hay mas a ese lado.
        for (more, at, way) in [(off > 0.5, view.left(), -1.0), (off + 0.5 < most, view.right() - 20.0, 1.0)] {
            if !more {
                continue;
            }
            let b = Rect::from_min_size(pos2(at, r.top()), vec2(20.0, r.height() - 1.0));
            let resp = ui.interact(b, ui.scope_id().with(("mas pestañas", side, way > 0.0)), Sense::click());
            p.rect_filled(b, 0.0, if resp.hovered() { *HOVER } else { *BG2 });
            p.vline(if way > 0.0 { b.left() } else { b.right() }, b.y_range(), Stroke::new(1.0, *LINE));
            let (c, s) = (b.center(), Stroke::new(1.5, if resp.hovered() { *TEXT } else { *DIM }));
            p.line_segment([c + vec2(-2.0 * way, -4.0), c + vec2(2.0 * way, 0.0)], s);
            p.line_segment([c + vec2(2.0 * way, 0.0), c + vec2(-2.0 * way, 4.0)], s);
            if resp.clicked() {
                off += way * (view.width() - TAB_MIN).max(TAB_MIN);
                ui.ctx().request_repaint();
            }
        }
        self.tabs_off[n] = off;
        let x = rects.last().map_or(r.left(), |r| r.right()).min(r.right() - 30.0);
        let pr = Rect::from_min_size(pos2(x, r.top()), vec2(28.0, r.height()));
        let plus = ui.interact(pr, ui.scope_id().with(("mas", side)), Sense::click());
        p.text(pr.center(), Align2::CENTER_CENTER, "+", sans(16.0), if plus.hovered() { *TEXT } else { *DIM });
        if plus.clicked() {
            self.cmds.push(Cmd::NewTab(side, g.tabs[g.active].dir().to_path_buf()));
        }
    }

    fn path_bar(&mut self, ui: &mut egui::Ui, side: usize, r: Rect) {
        if self.focus == side && self.layout.is_split() {
            ui.painter().rect_filled(r, 0.0, self.cfg.accent.gamma_multiply(0.3));
        }
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, *LINE));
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
        // Dentro de un comprimido: cual es, y si ahi no se puede cambiar nada.
        let ark = crate::icons::arch(&parts[0]);
        // El trozo que es el archivo mismo.
        let root = parts.iter().rposition(|a| core_remote::arch::is_arch(a));
        let mut room = r.width() - 24.0;
        if ark.is_some() {
            p.hline(r.x_range(), r.bottom() - 1.0, Stroke::new(2.0, AMBER.gamma_multiply(0.75)));
            let g = p.layout_no_wrap(if core_remote::arch::split(&parts[0]).is_some_and(|x| core_remote::arch::takes(&x.0)) { "Comprimido" } else { "Solo lectura" }.into(), sans(12.0), *AMBER);
            // En un panel muy estrecho hace mas falta la ruta.
            if r.width() > 320.0 {
                let b = Rect::from_min_size(pos2(r.right() - g.size().x - 22.0, r.top()), vec2(g.size().x + 22.0, r.height() - 2.0));
                room -= b.width();
                p.galley(pos2(b.left() + 10.0, (b.center().y - g.size().y / 2.0).round()), g, *AMBER);
                ui.interact(b, ui.scope_id().with(("lectura", side)), Sense::hover()).on_hover_text("Estás dentro de un archivo comprimido. Puedes ver, abrir y copiar fuera lo que tiene, pero no cambiarlo");
            }
        }
        // De derecha a izquierda: si no cabe todo, se ven las ultimas carpetas.
        let widths: Vec<f32> = parts.iter().enumerate().map(|(i, a)| p.layout_no_wrap(name_of(a), sans(12.5), *DIM).size().x + if Some(i) == root { 36.0 } else { 16.0 }).collect();
        let mut shown = 0;
        let mut total = 6.0;
        while shown < parts.len() && (shown == 0 || total + widths[shown] < room) {
            total += widths[shown];
            shown += 1;
        }
        let mut x = r.left() + 6.0;
        if shown < parts.len() {
            line(&p, pos2(x + 2.0, r.center().y), "…", sans(12.5), *DIM, 20.0);
            x += 16.0;
        }
        for i in (0..shown).rev() {
            let sr = Rect::from_min_size(pos2(x, r.top()), vec2(widths[i], r.height() - 1.0));
            let resp = ui.interact(sr, ui.scope_id().with(("trozo", side, i)), Sense::click());
            let mut at = x + 4.0;
            let mut color = if i == 0 || resp.hovered() { *TEXT } else { *DIM };
            if let (true, Some(k)) = (Some(i) == root, &ark) {
                self.icons.draw(&p, pos2(at + 8.0, r.center().y), 16.0, k.clone(), false);
                (at, color) = (at + 20.0, *AMBER);
            }
            line(&p, pos2(at, r.center().y), &name_of(&parts[i]), sans(12.5), color, r.left() + 6.0 + room - at);
            x += widths[i];
            if i > 0 {
                let c = pos2(x - 5.0, r.center().y);
                p.line_segment([c + vec2(-1.5, -3.0), c + vec2(1.5, 0.0)], Stroke::new(1.0, *DIM));
                p.line_segment([c + vec2(1.5, 0.0), c + vec2(-1.5, 3.0)], Stroke::new(1.0, *DIM));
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
        let (accent, focused, col_w) = (self.cfg.accent, self.focus == side, self.widths[side.min(1)][3]);
        let measuring = focused && self.measure.is_some();
        let doomed = focused && self.confirm.is_some();
        let busy = self.over.is_some() || self.tab_drag.is_some() || self.menu.is_some() || self.drop_menu.is_some();
        let typing = self.typing;
        let icons = self.icons.clone();
        // Todo se mide por la letra elegida para los paneles.
        let fs = self.prefs.list();
        let font = FontId::new(fs, egui::FontFamily::Name(crate::paper::LIST.into()));
        let small = FontId::monospace(fs * 0.88);
        let pic = (fs * 1.25).round().max(16.0);
        let row_h = (fs * 1.55).max(pic + 4.0).round().max(22.0);
        let k = fs / 13.0;
        let shared = self.shared_look();
        let t = self.layout.group(side).tab();
        let look = self.looks[side].path().is_some_and(|p| {
            let c = &t.cols[t.active];
            self.last_col && !shared && c.sel.len() == 1 && c.sel.first().and_then(|i| c.path(*i)).as_deref() == Some(p) && c.sel.first().is_some_and(|i| !c.entries[*i].dir)
        });
        let info = !shared && !t.cols[t.active].sel.is_empty() && t.active + 1 == t.cols.len();
        let n = t.cols.len();
        // La vista previa aprovecha el hueco que dejan las columnas.
        let info_w = if look { (area.width() - n as f32 * col_w).clamp(180.0, 900.0) } else { INFO_W };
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
        if focused {
            self.menu_at = Some(area.min + vec2(40.0, 40.0));
        }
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
                        let on = typing == Some(col.id);
                        top_bars(ui, &mut list, area, side, c, col, on && focused && c == active, on, &mut self.input, &mut self.cmds, accent);
                        let clip = list.intersect(area);
                        self.targets.push((clip, col.dir.clone()));
                        bare(ui, clip, side, c, col, Sense::click(), &mut self.cmds, accent);
                        let dir = col.dir.clone();
                        let rows = col.entries.len();
                        let max_off = (rows as f32 * row_h - list.height()).max(0.0);
                        if c == active {
                            self.page = ((list.height() / row_h) as isize - 1).max(1);
                            if measuring {
                                col.off += 700.0;
                                if col.off >= max_off {
                                    col.off = 0.0;
                                }
                            }
                        }
                        if std::mem::take(&mut col.reveal) {
                            if let Some(i) = col.cursor {
                                let top = i as f32 * row_h;
                                col.off = col.off.max(top + row_h - list.height()).min(top);
                            }
                        }
                        col.off = col.off.clamp(0.0, max_off);
                        let (col_id, voff) = (col.id, col.off);
                        ui.scope_builder(UiBuilder::new().max_rect(list).id_salt(col_id), |ui| {
                            ui.set_clip_rect(clip);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let sa = ScrollArea::vertical().id_salt(col_id).auto_shrink(false).scroll_source(ScrollSource::MOUSE_WHEEL | ScrollSource::SCROLL_BAR).vertical_scroll_offset(voff);
                            let out = sa.show_rows(ui, row_h, rows, |ui, range| {
                                for i in range {
                                    let (rr, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                                    let e = &col.entries[i];
                                    let vis = rr.intersect(clip);
                                    let resp = ui.interact(vis, ui.scope_id().with(i), Sense::click_and_drag());
                                    let sel = col.sel.contains(&i);
                                    let p = ui.painter().with_clip_rect(clip);
                                    if sel {
                                        p.rect_filled(rr, 0.0, if doomed && c == active { crate::ink::RED.gamma_multiply(0.45) } else if focused && c == active { accent.gamma_multiply(0.45) } else { *TRAIL });
                                    } else if resp.hovered() && !busy {
                                        p.rect_filled(rr, 0.0, *HOVER);
                                    }
                                    if !self.shelf.is_empty() && self.shelf.contains(&crate::tab::join(&col.dir, &e.name)) {
                                        crate::ink::ticked(&p, rr);
                                    }
                                    if focused && c == active && col.cursor == Some(i) {
                                        self.menu_at = Some(rr.left_bottom() + vec2(36.0, 2.0));
                                    }
                                    if focused && c == active && col.cursor == Some(i) && col.sel.len() != 1 {
                                        p.rect_stroke(rr, 0.0, Stroke::new(1.0, accent), StrokeKind::Inside);
                                    }
                                    icons.draw(&p, pos2(rr.left() + 8.0 + pic / 2.0, rr.center().y), pic, crate::icons::of(&e.label(), e.dir), false);
                                    let x = rr.left() + pic + 15.0;
                                    let mut right = rr.right() - 12.0;
                                    if e.dir {
                                        let a = pos2(right - 2.0, rr.center().y);
                                        p.line_segment([a + vec2(-2.0, -3.5), a + vec2(1.5, 0.0)], Stroke::new(1.0, *DIM));
                                        p.line_segment([a + vec2(1.5, 0.0), a + vec2(-2.0, 3.5)], Stroke::new(1.0, *DIM));
                                        right -= 12.0;
                                    } else if rr.width() > 190.0 * k {
                                        p.text(pos2(right, rr.center().y), Align2::RIGHT_CENTER, size(e.size), small.clone(), *DIM);
                                        right -= 72.0 * k;
                                    }
                                    if rr.width() > 420.0 * k {
                                        p.text(pos2(right, rr.center().y), Align2::RIGHT_CENTER, date(e.modified), small.clone(), *DIM);
                                        right -= 130.0 * k;
                                    }
                                    let label = e.label();
                                    let path = || dir.join(&e.name);
                                    if self.input.as_ref().is_some_and(|x| x.col == col_id && x.from.as_ref() == Some(&e.name)) {
                                        p.rect_filled(rr, 0.0, *BG);
                                        input_box(ui, rr.with_min_x(x - 5.0).shrink2(vec2(0.0, 1.0)), &mut self.input, &mut self.cmds, "");
                                        continue;
                                    }
                                    let gone = !self.cut.is_empty() && self.cut.contains(&path());
                                    let (_, cut) = line(&p, pos2(x, rr.center().y), &label, font.clone(), if gone { DIM.gamma_multiply(0.7) } else { *TEXT }, right - x - 4.0);
                                    if e.dir {
                                        self.targets.push((vis, path()));
                                    } else if let Some(z) = into_arch(&col.dir, &e.name) {
                                        self.targets.push((vis, z));
                                    }
                                    acts(ui, &resp, side, c, i, col, sel, c == active, false, &mut self.cmds);
                                    if cut && !busy {
                                        resp.on_hover_text(label);
                                    }
                                }
                            });
                            col.off = out.state.clamped_offset().y;
                        });
                        // El borde derecho cambia el ancho de todas las columnas.
                        let er = Rect::from_min_max(pos2(r.right() - 3.0, r.top()), pos2(r.right() + 3.0, r.bottom())).intersect(area);
                        let d = ui.interact(er, ui.scope_id().with(("ancho", c)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
                        ui.painter().vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, if d.hovered() || d.dragged() { accent } else { *LINE }));
                        if let (true, Some(p)) = (d.dragged(), d.interact_pointer_pos()) {
                            width = ((p.x - origin.x) / (c + 1) as f32).clamp(120.0, 900.0);
                        }
                        // Doble clic: lo que pida el nombre mas largo.
                        if d.double_clicked() {
                            let char_w = ui.fonts_mut(|f| f.glyph_width(&font, 'n'));
                            let want = |right: f32| {
                                let n = col.entries.iter().map(|e| crate::views::cells(&e.label())).max().unwrap_or(0);
                                (n as f32 * char_w + pic + 31.0 + right).ceil() + 1.0
                            };
                            // Con sitio salen tambien el tamaño y la fecha, que ocupan lo suyo.
                            let w = [0.0, 72.0, 202.0].map(|r| want(r * k));
                            width = if w[0] <= 190.0 * k { w[0].max(120.0) } else if w[1] <= 420.0 * k { w[1] } else { w[2].max(420.0 * k + 1.0) }.clamp(120.0, 900.0);
                        }
                    }
                    if info {
                        let r = Rect::from_min_size(pos2(origin.x + n as f32 * col_w, area.top()), vec2(info_w, area.height()));
                        if look {
                            if r.left() < area.right() {
                                ui.scope_builder(UiBuilder::new().max_rect(r).id_salt("vista"), |ui| {
                                    ui.set_clip_rect(r.intersect(area));
                                    self.looks[side].draw(ui, r, "columna", accent);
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
        self.widths[side.min(1)][3] = width;
    }

    /// La unica vista previa de los dos paneles: lo elegido en el que se usa.
    fn common_look(&mut self, ui: &mut egui::Ui, r: Rect) {
        let (f, accent) = (self.focus, self.cfg.accent);
        ui.painter().rect_filled(r, 0.0, *BG);
        ui.painter().vline(r.left() + 0.5, r.y_range(), Stroke::new(1.0, *LINE));
        let r = r.with_min_x(r.left() + 1.0);
        let c = self.layout.group(f).tab().col();
        let one = c.sel.first().filter(|_| c.sel.len() == 1).copied().filter(|i| c.entries.get(*i).is_some_and(|e| !e.dir)).and_then(|i| c.path(i));
        if one.is_some() && self.looks[f].path() == one.as_deref() {
            ui.scope_builder(UiBuilder::new().max_rect(r).id_salt("vista comun"), |ui| {
                ui.set_clip_rect(r);
                self.looks[f].draw(ui, r, "columna", accent);
            });
        } else {
            let c = self.layout.group(f).tab().col();
            let sel: Vec<&Entry> = c.sel.iter().filter_map(|i| c.entries.get(*i)).collect();
            if !sel.is_empty() {
                info_card(ui, r, r, &sel, accent);
            }
        }
        self.looks[f].spot.take();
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
        let mut mark = None;
        let (what, zone) = if let Some(s) = bars.iter().position(|b| b.contains(pos)) {
            let pinned = self.layout.group(from).tabs[i].pinned;
            let g = self.layout.group(s);
            let (rects, view) = tab_rects(bars[s], g, self.tabs_off[s.min(1)]);
            // El hueco: antes de la primera pestaña cuyo centro quede a la derecha. Las fijadas van siempre delante.
            let k = rects.iter().filter(|r| pos.x > r.center().x).count();
            let k = if pinned { k.min(g.pins()) } else { k.max(g.pins()) };
            let x = rects.get(k).map(|r| r.left()).or_else(|| rects.last().map(|r| r.right())).unwrap_or(bars[s].left());
            mark = Some((x.clamp(if k < g.pins() { bars[s].left() } else { view.left() } + 1.0, view.right() - 1.0), bars[s].y_range()));
            // Al sacarla de delante, los huecos de despues se corren uno.
            (Do::Move(s, if s == from && i < k { k - 1 } else { k }), None)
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
        if let Some((x, y)) = mark {
            p.vline(x, y, Stroke::new(3.0, accent));
        }
        let gr = Rect::from_min_size(pos + vec2(12.0, 8.0), vec2(150.0, 26.0));
        p.rect(gr, 0.0, *BG2, Stroke::new(1.0, accent), StrokeKind::Inside);
        line(&p, pos2(gr.left() + 8.0, gr.center().y), &title, sans(13.0), *TEXT, gr.width() - 16.0);
        if !ui.input(|i| i.pointer.any_released()) {
            return;
        }
        self.tab_drag = None;
        match what {
            Do::Split(right) => {
                self.layout.split(i, right, &self.loader);
                if !right {
                    // El que estaba pasa a la derecha, con sus anchos.
                    self.widths.swap(0, 1);
                }
                self.focus = usize::from(right);
            }
            Do::Move(to, at) => {
                let t = self.layout.group(from).take(i);
                self.layout.group(to).insert(at, t);
                self.focus = if self.collapse() { 0 } else { to };
            }
            Do::Nothing => {}
        }
        self.ctx.request_repaint();
    }

    fn status_bar(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().with_clip_rect(r);
        p.rect_filled(r, 0.0, *BG2);
        p.hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, *LINE));
        let y = r.center().y;
        let mut right = r.right() - 10.0;
        let jobs = self.queue.jobs();
        if !jobs.is_empty() {
            let sum = |f: fn(&core_ops::Progress) -> u64| jobs.iter().map(|j| f(&j.progress)).sum::<u64>();
            let (done, total) = (sum(|p| p.done.load(Relaxed)), sum(|p| p.total.load(Relaxed)));
            let bar = Rect::from_min_size(pos2(right - 170.0, y - 4.0), vec2(170.0, 8.0));
            p.rect_filled(bar, 0.0, *LINE);
            p.rect_filled(bar.with_max_x(bar.left() + bar.width() * (done as f32 / total.max(1) as f32).min(1.0)), 0.0, self.cfg.accent);
            let paused = jobs.iter().any(|j| j.progress.pause.load(Relaxed));
            let rate = self.speed.values().map(|s| s.rate).sum::<f64>();
            // Lo que se esta haciendo ahora mismo, y si hay varios, cuantos.
            let short = |t: &str| {
                let s: String = t.chars().take(44).collect();
                if s.len() < t.len() { format!("{}…", s.trim_end()) } else { s }
            };
            let now = jobs.iter().filter(|j| !j.waiting).find_map(|j| j.progress.track.look().now.as_ref().map(|n| short(&name_of(&n.0))));
            let what = match (&jobs[..], now) {
                ([_], Some(n)) => n,
                ([j], None) => short(&j.title),
                (v, Some(n)) => format!("{}   {n}", plural(v.len(), "trabajo", "trabajos")),
                (v, None) => plural(v.len(), "trabajo", "trabajos"),
            };
            let what = if total > 0 { format!("{what}   {:.0} %", (done as f64 / total as f64).min(1.0) * 100.0) } else { what };
            let s = format!("{what}{}", if paused { ", en pausa".into() } else if rate > 0.0 { format!(", {}/s", size(rate as u64)) } else { String::new() });
            let g = p.text(pos2(bar.left() - 10.0, y), Align2::RIGHT_CENTER, s, sans(12.5), *TEXT);
            right = g.left() - 14.0;
            let b = ui.interact(r.with_min_x(right), ui.scope_id().with("trabajos"), Sense::click()).on_hover_text(format!("{}\nPulsa para ver cada elemento, pausar o cancelar", jobs.iter().map(|j| j.title.as_str()).take(6).collect::<Vec<_>>().join("\n")));
            if b.clicked() {
                self.acts_toggle();
            }
        } else {
            // El tamaño de los iconos, como en Dolphin.
            if let Some((at, n)) = self.zoom_at() {
                let b = Rect::from_center_size(pos2(right - 48.0, y), vec2(84.0, 16.0));
                let x = |i: usize| b.left() + 5.0 + (b.width() - 10.0) * i as f32 / (n - 1) as f32;
                p.hline(b.x_range(), y, Stroke::new(1.0, *TRAIL));
                let d = ui.interact(b, ui.scope_id().with("zoom"), Sense::click_and_drag()).on_hover_text("Tamaño de los iconos (Ctrl y la rueda)");
                p.circle_filled(pos2(x(at), y), 5.0, if d.hovered() || d.dragged() { *TEXT } else { *DIM });
                if let (true, Some(m)) = (d.is_pointer_button_down_on() || d.clicked(), d.interact_pointer_pos()) {
                    let to = (((m.x - x(0)) / (x(n - 1) - x(0))).clamp(0.0, 1.0) * (n - 1) as f32).round() as i32;
                    self.zoom(to - at as i32);
                }
                right = b.left() - 14.0;
            }
            let c = self.tab().col();
            let mut s = plural(c.total(), "elemento", "elementos");
            if !c.filter.is_empty() {
                s = format!("{} de {s}", c.entries.len());
            }
            if c.sel.len() > 1 {
                let bytes: u64 = c.sel.iter().filter_map(|i| c.entries.get(*i)).map(|e| e.size).sum();
                s = format!("{} de {}, {}", c.sel.len(), plural(c.entries.len(), "elemento", "elementos"), size(bytes));
            }
            let g = p.text(pos2(right, y), Align2::RIGHT_CENTER, s, sans(12.5), *DIM);
            right = g.left() - 14.0;
            if let Some((t, color, id)) = self.act_note() {
                let g = p.layout_no_wrap(t, sans(12.5), color);
                let b = Rect::from_min_max(pos2(right - g.size().x - 12.0, r.top() + 2.0), pos2(right, r.bottom() - 1.0));
                let hit = ui.interact(b, ui.scope_id().with("actividad"), Sense::click()).on_hover_text(if id.is_some() { "Cómo ha ido cada elemento" } else { "Lo que has copiado, movido y sincronizado desde que abriste DOCFiles" });
                if hit.hovered() || self.jobs_open {
                    p.rect_filled(b, 0.0, *HOVER);
                }
                p.galley(b.center() - g.size() / 2.0, g, color);
                if hit.clicked() {
                    match id {
                        Some(id) => self.act_show(id),
                        None => self.acts_toggle(),
                    }
                }
                right = b.left() - 8.0;
            }
        }
        right = self.update_bar(ui, r, right);
        let (_, cut) = line(&p, pos2(r.left() + 12.0, y), &self.status, sans(12.5), *DIM, right - r.left() - 12.0);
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
        let ticked = self.under_cursor().is_some_and(|f| self.shelf.contains(&f));
        egui::Area::new(egui::Id::unique("visor")).order(egui::Order::Foreground).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            let p = ui.painter().clone();
            p.rect_filled(r, 0.0, *BG);
            let foot = r.with_min_y(r.bottom() - 26.0);
            if self.look.path().is_some() {
                self.look.draw(ui, r.with_max_y(foot.top()).shrink2(vec2(GUTTER, 0.0)), "visor", accent);
            } else {
                p.text(r.center(), Align2::CENTER_CENTER, "No hay nada elegido", sans(13.0), *DIM);
            }
            let (at, of) = self.look_place();
            for (by, on) in [(-1, at > 1), (1, at < of)] {
                let b = Rect::from_x_y_ranges(if by < 0 { r.left()..=r.left() + GUTTER } else { r.right() - GUTTER..=r.right() }, r.top()..=foot.top());
                let resp = ui.interact(b, ui.scope_id().with(("pasar", by)), if on { Sense::click() } else { Sense::hover() });
                if on && resp.hovered() {
                    p.rect_filled(b, 0.0, *HOVER);
                }
                let (c, d) = (b.center(), by as f32 * 5.0);
                p.add(egui::Shape::line(vec![c + vec2(-d / 2.0, -9.0), c + vec2(d / 2.0 + d / 2.0, 0.0), c + vec2(-d / 2.0, 9.0)], Stroke::new(1.8, if !on { *LINE } else if resp.hovered() { *TEXT } else { *DIM })));
                if resp.on_hover_text(if by < 0 { "Archivo anterior (←)" } else { "Archivo siguiente (→)" }).clicked() {
                    go = by;
                }
            }
            p.rect_filled(foot, 0.0, *BG2);
            let count = if at > 0 { format!("{at} de {of}") } else { plural(of, "archivo", "archivos") };
            let g = p.text(pos2(foot.right() - 12.0, foot.center().y), Align2::RIGHT_CENTER, count, sans(12.5), *TEXT);
            line(&p, pos2(foot.left() + 12.0, foot.center().y), if self.look.playable() { "Esc: cerrar   Espacio: marcar   Flechas: otro archivo   Ctrl+Espacio: reproducir o parar   Ctrl y flechas: 5 s atrás o adelante   Intro: abrir" } else { "Esc: cerrar   Espacio: marcar   Flechas: otro archivo   Av/RePág: página   + y -: zoom   Intro: abrir" }, sans(12.0), *DIM, g.left() - foot.left() - 24.0);
            p.rect_stroke(r, 0.0, Stroke::new(1.0, accent), StrokeKind::Outside);
            // Marcado: el marco y un rotulo arriba.
            if ticked {
                p.rect_stroke(r, 0.0, Stroke::new(3.0, *AMBER), StrokeKind::Inside);
                let b = Rect::from_min_size(r.right_top() + vec2(-104.0, 10.0), vec2(92.0, 24.0));
                p.rect_filled(b, 0.0, *AMBER);
                p.text(b.center(), Align2::CENTER_CENTER, "Marcado", sans(13.0), egui::Color32::BLACK);
            }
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
            egui::Frame::new().fill(*BG2).stroke(Stroke::new(1.0, *LINE)).inner_margin(12.0).show(ui, |ui| {
                ui.set_width(270.0);
                let mb = |b: u64| format!("{:.0} MB", b as f64 / 1048576.0);
                ui.label(format!("DOCFiles {}{}", platform::update::text(), if self.cfg.portable { ", portable" } else { "" }));
                let dim = |s: String| egui::RichText::new(s).size(12.0).color(*DIM);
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

/// Lo que va encima de una lista: el cuadro para crear y el filtro. `on`: se esta escribiendo en el, `open`: hay que enseñarlo.
#[allow(clippy::too_many_arguments)]
pub fn top_bars(ui: &mut egui::Ui, list: &mut Rect, area: Rect, side: usize, c: usize, col: &Column, on: bool, open: bool, input: &mut Option<crate::app::Input>, cmds: &mut Vec<Cmd>, accent: Color32) {
    if input.as_ref().is_some_and(|i| i.col == col.id && i.from.is_none()) {
        let r = Rect::from_min_size(list.min, vec2(list.width(), 26.0));
        list.min.y = r.bottom();
        input_box(ui, r.shrink2(vec2(6.0, 1.0)), input, cmds, "archivo, o carpeta/");
    }
    if !col.filter.is_empty() || open {
        let r = Rect::from_min_size(list.min, vec2(list.width(), 26.0));
        list.min.y = r.bottom();
        if filter_bar(ui, r, area, col, on, accent) {
            cmds.push(Cmd::Unfilter(side, c));
        }
        if on {
            if let Some(t) = crate::find::hint_box(ui, r.left_bottom() + vec2(6.0, 2.0), &col.filter, accent) {
                cmds.push(Cmd::Refilter(side, t));
            }
        }
    }
}

/// El fondo de una lista, con su menu, y lo que se dice cuando no hay nada que enseñar.
#[allow(clippy::too_many_arguments)]
pub fn bare(ui: &mut egui::Ui, clip: Rect, side: usize, c: usize, col: &Column, sense: Sense, cmds: &mut Vec<Cmd>, accent: Color32) -> egui::Response {
    let bg = ui.interact(clip, ui.scope_id().with(("fondo", col.id)), sense);
    if bg.clicked() {
        cmds.push(Cmd::Column(side, c));
    }
    if bg.secondary_clicked() {
        cmds.push(Cmd::Column(side, c));
        cmds.push(Cmd::Menu(bg.interact_pointer_pos()));
    }
    let p = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
    if col.ask.is_some() && col.error.is_some() {
        let b = Rect::from_min_size(pos2(clip.left() + 12.0, clip.top() + 30.0), vec2(120.0, 24.0));
        let resp = ui.interact(b.intersect(clip), ui.scope_id().with(("entrar", col.id)), Sense::click());
        p.rect(b, 0.0, if resp.hovered() { *HOVER } else { *BG2 }, Stroke::new(1.0, accent), StrokeKind::Inside);
        p.text(b.center(), Align2::CENTER_CENTER, if matches!(col.ask, Some(crate::tab::Ask::Key(_))) { "Contraseña…" } else { "Identificarse…" }, sans(12.5), *TEXT);
        if resp.clicked() {
            cmds.push(Cmd::Login(col.dir.clone()));
        }
    }
    if col.entries.is_empty() {
        let msg = match (&col.error, col.loaded) {
            // Esto no es un fallo: dice lo que falta por hacer.
            (Some(e), _) if core_remote::phone::is(&col.dir) && *e == core_remote::phone::Locked.to_string() => format!("D{}.", &e[1..]),
            (Some(e), _) if e.starts_with("Sin conexión") => format!("{e}. En cuanto vuelva, la carpeta se abre sola."),
            (Some(e), _) => format!("No se puede leer: {e}"),
            (None, true) if !col.filter.is_empty() => "Nada coincide con el filtro".into(),
            (None, true) => "Carpeta vacía".into(),
            (None, false) if core_remote::phone::is(&col.dir) => {
                // El movil da los archivos de uno en uno: en una carpeta de miles, que se vea que avanza.
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                match core_remote::phone::count() {
                    n @ 50.. => format!("Leyendo el teléfono… {n}"),
                    _ => "Leyendo el teléfono…".into(),
                }
            }
            (None, false) if core_remote::on_net(&col.dir) => "Conectando…".into(),
            (None, false) if core_remote::arch::is_arch(&col.dir) => "Leyendo…".into(),
            (None, false) => String::new(),
        };
        if col.error.is_some() && col.ask.is_none() {
            // Suele decir que hacer: entero, en las lineas que hagan falta.
            let g = p.layout(msg, sans(12.5), *DIM, clip.width() - 20.0);
            let low = clip.top() + 9.0 + g.size().y + 10.0;
            p.galley(pos2(clip.left() + 12.0, clip.top() + 9.0), g, *DIM);
            if crate::units::spot(&col.dir).is_some() {
                let mut x = clip.left() + 12.0;
                for (t, cmd) in [("Reintentar", Cmd::Retry(side)), ("Cerrar", Cmd::Leave(side))] {
                    let g = p.layout_no_wrap(t.into(), sans(12.5), *TEXT);
                    let b = Rect::from_min_size(pos2(x, low), vec2(g.size().x + 24.0, 26.0));
                    let resp = ui.interact(b.intersect(clip), ui.scope_id().with((t, col.id)), Sense::click());
                    p.rect(b, 0.0, if resp.hovered() { *HOVER } else { *BG2 }, Stroke::new(1.0, if x < clip.left() + 13.0 { accent } else { *LINE }), StrokeKind::Inside);
                    p.galley(b.center() - g.size() / 2.0, g, *TEXT);
                    if resp.clicked() {
                        cmds.push(cmd);
                    }
                    x = b.right() + 8.0;
                }
            }
        } else {
            line(&p, pos2(clip.left() + 12.0, clip.top() + 16.0), &msg, sans(12.5), *DIM, clip.width() - 20.0);
        }
    }
    bg
}

/// Lo que se puede hacer con el raton sobre un elemento de una lista. `same`: la lista es la activa.
#[allow(clippy::too_many_arguments)]
pub fn acts(ui: &egui::Ui, resp: &egui::Response, side: usize, c: usize, i: usize, col: &Column, sel: bool, same: bool, flat: bool, cmds: &mut Vec<Cmd>) {
    let e = &col.entries[i];
    let path = || crate::tab::join(&col.dir, &e.name);
    let m = ui.input(|i| i.modifiers);
    let plain = !m.command && !m.shift;
    let click = |toggle, range| Cmd::Click { side, col: c, row: i, toggle, range };
    // Se elige al pulsar, sin esperar a soltar. Lo ya elegido no, para poder arrastrarlo entero.
    if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) && plain && !sel {
        cmds.push(click(false, false));
    // Sin elegir aun: pulsar y soltar cayeron en el mismo fotograma (un toque en el panel tactil).
    } else if resp.clicked() && (!plain || !sel || col.sel.len() > 1 || !same) {
        cmds.push(click(m.command, m.shift));
    }
    if resp.double_clicked() {
        if !e.dir {
            cmds.push(Cmd::Open(path()));
        } else if flat {
            cmds.push(Cmd::Go(side, path()));
        }
    }
    if resp.middle_clicked() && e.dir {
        cmds.push(Cmd::NewTab(side, path()));
    }
    if resp.drag_started_by(PointerButton::Primary) {
        cmds.push(Cmd::Drag(if sel { col.selected() } else { vec![path()] }));
    }
    if resp.secondary_clicked() {
        // En otra columna, aunque alli este elegido, el menu tiene que ser el suyo.
        if !sel || !same {
            cmds.push(click(false, false));
        }
        cmds.push(Cmd::Menu(resp.interact_pointer_pos()));
    }
}

/// El filtro de una columna, encima de su lista. Devuelve si se ha pulsado la cruz.
fn filter_bar(ui: &mut egui::Ui, r: Rect, area: Rect, col: &Column, typing: bool, accent: Color32) -> bool {
    let p = ui.painter().with_clip_rect(r.intersect(area));
    p.rect_filled(r, 0.0, *BG2);
    p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, if typing { accent } else { *LINE }));
    let y = r.center().y;
    let x = p.text(pos2(r.left() + 9.0, y), Align2::LEFT_CENTER, "Filtro:", sans(12.0), *DIM).right() + 6.0;
    let cr = Rect::from_center_size(pos2(r.right() - 14.0, y), vec2(20.0, 20.0));
    let close = ui.interact(cr.intersect(area), ui.scope_id().with(("quitar filtro", col.id)), Sense::click());
    p.text(cr.center(), Align2::CENTER_CENTER, "×", sans(15.0), if close.hovered() { *TEXT } else { *DIM });
    let (w, _) = line(&p, pos2(x, y), &col.filter, sans(13.0), *TEXT, cr.left() - x - 8.0);
    if typing {
        // Un espacio al final no cuenta en la anchura, pero se tiene que notar.
        let gap = col.filter.chars().rev().take_while(|c| *c == ' ').count() as f32 * 3.5;
        p.vline((x + w.max(0.0) + gap + 1.0).min(cr.left()), y - 8.0..=y + 8.0, Stroke::new(1.0, accent));
    }
    close.clicked()
}

/// El cuadro para renombrar o crear.
pub fn input_box(ui: &mut egui::Ui, r: Rect, input: &mut Option<crate::app::Input>, cmds: &mut Vec<Cmd>, hint: &str) {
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

pub fn info_card(ui: &mut egui::Ui, r: Rect, area: Rect, sel: &[&Entry], accent: Color32) {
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
    let mut job = LayoutJob::simple(title, sans(14.0), *TEXT, w);
    job.wrap.break_anywhere = true;
    let g = p.layout_job(job);
    let h = g.size().y;
    p.galley(pos2(x, y), g, *TEXT);
    y += h + 14.0;
    for (k, v) in rows {
        line(&p, pos2(x, y), k, sans(12.0), *DIM, 80.0);
        line(&p, pos2(x + 84.0, y), &v, FontId::monospace(11.5), *TEXT, w - 84.0);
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
