//! El hueco de abajo, que es de la bandeja o de la actividad, y la bandeja: baja, con una ficha por archivo, o desplegada en lista.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use core_ops::Kind;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Rect, ScrollArea, Sense, Stroke, StrokeKind, UiBuilder};

use crate::app::{home, plural, App, Cmd};
use crate::config::Action;
use crate::icons::{Icon, Icons, Tool};
use crate::ink::{AMBER, BG, BG2, DIM, HOVER, LINE, TEXT};
use crate::panels::RED;
use crate::tab::name_of;
use crate::view::{line, sans, size};

const HEAD: f32 = 36.0;
const CHIP: f32 = 38.0;
const ROW: f32 = 24.0;
/// Lo que mide plegada.
const LOW: f32 = HEAD + CHIP + 10.0;
const LEAST: f32 = 110.0;
/// Cada cuanto se vuelve a mirar lo que ocupa cada cosa.
const AGAIN: Duration = Duration::from_secs(5);

/// Si es una carpeta y lo que ocupa. `None`: no se ha podido saber.
type Fact = Option<(bool, u64)>;

/// Lo que se sabe de lo que hay en la bandeja. Se mira en otro hilo.
#[derive(Default)]
pub struct Facts {
    map: HashMap<PathBuf, Fact>,
    came: Arc<Mutex<Option<HashMap<PathBuf, Fact>>>>,
    asked: Option<Instant>,
    busy: bool,
}

impl Facts {
    fn look(&mut self, files: &[PathBuf], ctx: &egui::Context) {
        if let Some(m) = self.came.lock().unwrap().take() {
            (self.map, self.busy) = (m, false);
        }
        let old = self.asked.is_none_or(|a| a.elapsed() > AGAIN);
        if self.busy || !old && files.iter().all(|f| self.map.contains_key(f)) {
            return;
        }
        (self.busy, self.asked) = (true, Some(Instant::now()));
        let (files, to, ctx, was) = (files.to_vec(), self.came.clone(), ctx.clone(), self.map.clone());
        std::thread::spawn(move || {
            let m: HashMap<PathBuf, Fact> = files.into_iter().map(|f| { let s = core_vfs::stat(&f).ok().map(|e| (e.dir, e.size)); (f, s) }).collect();
            let new = m != was;
            *to.lock().unwrap() = Some(m);
            if new {
                ctx.request_repaint();
            }
        });
    }
    fn of(&self, f: &Path) -> Fact {
        self.map.get(f).copied().flatten()
    }
    /// «5 elementos, 8,2 MB». Una carpeta no dice lo que lleva dentro.
    fn sum(&self, files: &[PathBuf]) -> String {
        let all: Vec<_> = files.iter().filter_map(|f| self.of(f)).collect();
        let n = all.iter().filter(|x| !x.0).count();
        let t = plural(files.len(), "elemento", "elementos");
        match all.len() - n {
            _ if n == 0 => t,
            0 => format!("{t}, {}", size(all.iter().map(|x| x.1).sum())),
            _ => format!("{t}, {} sin contar las carpetas", size(all.iter().filter(|x| !x.0).map(|x| x.1).sum())),
        }
    }
}

/// La carpeta de cada cosa, como se escribe a mano.
fn near(d: &Path) -> String {
    d.strip_prefix(home()).ok().filter(|r| !r.as_os_str().is_empty()).map_or_else(|| d.display().to_string(), |r| r.display().to_string())
}

/// Lo de una misma carpeta, junto, en el orden en que se marco.
fn groups(files: &[PathBuf]) -> Vec<(PathBuf, Vec<usize>)> {
    let mut v: Vec<(PathBuf, Vec<usize>)> = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let d = core_vfs::up(f).unwrap_or_default();
        match v.iter_mut().find(|g| g.0 == d) {
            Some(g) => g.1.push(i),
            None => v.push((d, vec![i])),
        }
    }
    v
}

enum Row {
    Dir(PathBuf, Vec<usize>),
    File(usize),
}

/// Un boton con su icono. `full`: con su nombre; si no, lo dice al pasar por encima.
struct Press<'a> {
    icon: Tool,
    text: &'a str,
    tip: String,
    main: bool,
    red: bool,
}

fn wide(ui: &egui::Ui, t: &str) -> f32 {
    ui.painter().layout_no_wrap(t.into(), sans(12.5), *TEXT).size().x
}

fn press(ui: &mut egui::Ui, icons: &Icons, at: egui::Pos2, b: &Press, full: bool, accent: Color32) -> (f32, bool) {
    let w = if full { wide(ui, b.text) + 40.0 } else { 30.0 };
    let r = Rect::from_min_size(at, vec2(w, 24.0));
    let hit = ui.interact(r, ui.scope_id().with(b.text), Sense::click());
    let p = ui.painter();
    let fill = if b.main { accent.lerp_to_gamma(Color32::BLACK, if hit.hovered() { 0.15 } else { 0.3 }) } else if hit.hovered() { *HOVER } else { *BG };
    p.rect(r, 0.0, fill, Stroke::new(1.0, if b.main { accent } else { *LINE }), StrokeKind::Inside);
    let at = pos2(r.left() + 15.0, r.center().y);
    if b.main {
        // Sobre el azul, blanco tambien con el tema claro.
        for d in [vec2(1.5, 1.5), vec2(-1.5, -1.5)] {
            p.rect(Rect::from_center_size(at + d, vec2(8.0, 10.0)), 0.0, fill, Stroke::new(1.2, Color32::WHITE), StrokeKind::Middle);
        }
    } else {
        icons.draw(p, at, 16.0, Icon::Tool(b.icon), false);
    }
    if full {
        let color = if b.red { *RED } else if b.main { Color32::WHITE } else { *TEXT };
        p.text(pos2(r.left() + 29.0, r.center().y), Align2::LEFT_CENTER, b.text, sans(12.5), color);
    }
    let tip = match (full, b.tip.is_empty()) {
        (true, _) => b.tip.clone(),
        (_, true) => b.text.to_string(),
        _ => format!("{}. {}", b.text, b.tip),
    };
    let on = hit.clicked();
    if !tip.is_empty() {
        hit.on_hover_text(tip);
    }
    (r.right() + 6.0, on)
}

/// Una × o una flecha, a la derecha. Devuelve si se ha pulsado.
fn small(ui: &egui::Ui, c: egui::Pos2, id: impl egui::AsIdSalt, tip: &str, draw: impl FnOnce(&egui::Painter, Color32)) -> bool {
    let b = Rect::from_center_size(c, vec2(22.0, 22.0));
    let hit = ui.interact(b, ui.scope_id().with(id), Sense::click());
    if hit.hovered() {
        ui.painter().rect_filled(b, 0.0, *HOVER);
    }
    draw(ui.painter(), if hit.hovered() { *TEXT } else { *DIM });
    let on = hit.clicked();
    hit.on_hover_text(tip);
    on
}
fn cross(p: &egui::Painter, c: egui::Pos2, color: Color32) {
    for s in [1.0, -1.0] {
        p.line_segment([c + vec2(-3.5, -3.5 * s), c + vec2(3.5, 3.5 * s)], Stroke::new(1.2, color));
    }
}

impl App {
    /// Lo alto del hueco desplegado: lo que pida lo que hay, o lo que se haya dejado arrastrando.
    pub fn low_height(&self, want: f32, room: f32) -> f32 {
        let most = (room * 0.7).max(LEAST);
        if self.prefs.alto_abajo > 0.0 { self.prefs.alto_abajo.clamp(LEAST, most) } else { want.clamp(LEAST, (room * 0.5).max(LEAST)) }.round()
    }

    /// El borde de arriba se arrastra; dos clics lo devuelven a su sitio.
    pub fn low_edge(&mut self, ui: &mut egui::Ui, r: Rect) {
        // Hacia dentro: lo de encima lo tapan las columnas.
        let b = Rect::from_min_max(pos2(r.left(), r.top() - 3.0), pos2(r.right(), r.top() + 6.0));
        let d = ui.interact(b, ui.scope_id().with("borde de abajo"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeVertical);
        if d.hovered() || d.dragged() {
            ui.painter().hline(r.x_range(), r.top() + 1.0, Stroke::new(2.0, self.cfg.accent));
        }
        if let (true, Some(m)) = (d.dragged(), d.interact_pointer_pos()) {
            self.prefs.alto_abajo = (r.bottom() - m.y).max(LEAST).round();
        }
        if d.double_clicked() {
            self.prefs.alto_abajo = 0.0;
        }
    }

    pub fn tray_height(&self, room: f32) -> f32 {
        if !self.prefs.bandeja_lista || self.shelf.is_empty() {
            return LOW;
        }
        let rows = self.shelf.len() + groups(&self.shelf).len();
        self.low_height(HEAD + rows as f32 * ROW + 8.0, room)
    }

    pub fn tray_panel(&mut self, ui: &mut egui::Ui, r: Rect) {
        let accent = self.cfg.accent;
        ui.painter().rect_filled(r, 0.0, *BG2);
        ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, *LINE));
        // Un clic en un hueco no llega a las columnas.
        ui.interact(r, ui.scope_id().with("bandeja fondo"), Sense::click_and_drag());
        let icons = self.icons.clone();
        let y = r.top() + HEAD / 2.0;
        if small(ui, pos2(r.right() - 18.0, y), "bandeja cerrar", "Ocultar la bandeja. Lo que tenga se queda", |p, c| cross(p, pos2(r.right() - 18.0, y), c)) {
            self.cmds.push(Cmd::Do(Action::Shelf));
        }
        icons.draw(ui.painter(), pos2(r.left() + 20.0, y), 16.0, Icon::Tool(Tool::Tray), false);
        let x = r.left() + 34.0;
        if self.shelf.is_empty() {
            let (w, _) = line(ui.painter(), pos2(x, y), "Bandeja", sans(13.0), *TEXT, 100.0);
            let key = self.cfg.key_text(Action::Tick);
            line(ui.painter(), pos2(x + w + 12.0, y), "Está vacía", sans(12.5), *DIM, 200.0);
            line(ui.painter(), pos2(r.left() + 14.0, r.top() + HEAD + CHIP / 2.0), &format!("Marca archivos con {key}, o arrástralos aquí, para copiarlos, moverlos o borrarlos juntos aunque sean de varias carpetas."), sans(12.5), *DIM, r.width() - 28.0);
            return;
        }
        self.facts.look(&self.shelf, ui.ctx());
        let list = self.prefs.bandeja_lista;
        let c = pos2(r.right() - 44.0, y);
        if small(ui, c, "bandeja lista", if list { "Plegar" } else { "Desplegar en lista" }, |p, color| {
            let s = if list { 1.0 } else { -1.0 };
            p.add(egui::Shape::line(vec![c + vec2(-4.5, -2.0 * s), c + vec2(0.0, 2.5 * s), c + vec2(4.5, -2.0 * s)], Stroke::new(1.5, color)));
        }) {
            self.cmds.push(Cmd::Do(Action::ShelfList));
        }
        // El nombre se arrastra para llevarselo todo.
        let sum = self.facts.sum(&self.shelf);
        let (w, _) = line(ui.painter(), pos2(x, y), "Bandeja", sans(13.0), *TEXT, 100.0);
        let all = [
            Press { icon: Tool::Copy, text: "Copiar aquí", tip: self.tip(Action::ShelfCopy), main: true, red: false },
            Press { icon: Tool::Forward, text: "Mover aquí", tip: self.tip(Action::ShelfMove), main: false, red: false },
            Press { icon: Tool::Shelf, text: "Comprimir…", tip: self.tip(Action::ShelfPack), main: false, red: false },
            Press { icon: Tool::Rename, text: "Renombrar…", tip: String::new(), main: false, red: false },
            Press { icon: Tool::Bin, text: "Papelera…", tip: self.tip(Action::ShelfBin), main: false, red: true },
            Press { icon: Tool::Clear, text: "Vaciar", tip: "Quita las marcas, sin tocar los archivos".into(), main: false, red: false },
        ];
        // Si no cabe, primero se quita lo que ocupan; despues, los nombres de los botones, de atras adelante.
        const KEEP: f32 = 104.0;
        let room = r.right() - 62.0 - KEEP - (x + w + 14.0);
        let full: Vec<f32> = all.iter().map(|b| wide(ui, b.text) + 46.0).collect();
        let need: f32 = full.iter().sum();
        let sw = wide(ui, &sum) + 14.0;
        let mut from = x + w + 10.0;
        if need + sw < room {
            line(ui.painter(), pos2(from, y), &sum, sans(12.5), *DIM, sw);
            from += sw;
        }
        let head = Rect::from_min_max(pos2(r.left() + 8.0, r.top() + 4.0), pos2(from - 4.0, r.top() + HEAD - 4.0));
        let t = ui.interact(head, ui.scope_id().with("bandeja todo"), Sense::drag()).on_hover_text(format!("{sum}. Arrastra desde aquí para llevarlos todos"));
        if t.drag_started() {
            self.cmds.push(Cmd::Drag(self.shelf.clone()));
        }
        let mut names = all.len();
        let mut now = need;
        while now > room && names > 0 {
            names -= 1;
            now -= full[names] - 36.0;
        }
        let mut at = from;
        for (i, b) in all.iter().enumerate() {
            let (next, hit) = press(ui, &icons, pos2(at, y - 12.0), b, i < names, accent);
            at = next;
            if hit {
                self.cmds.push(match i {
                    0 => Cmd::Unload(Kind::Copy),
                    1 => Cmd::Unload(Kind::Move),
                    2 => Cmd::ShelfPack,
                    3 => Cmd::RenameShelf,
                    4 => Cmd::ShelfBin,
                    _ => Cmd::Unshelve(None),
                });
            }
        }
        ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_size(pos2(at + 4.0, y - 12.0), vec2(KEEP, 24.0))).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.checkbox(&mut self.keep_shelf, "Conservar").on_hover_text("Que no se vacíe al terminar, para copiar a varios sitios");
        });
        let body = Rect::from_min_max(pos2(r.left() + 8.0, r.top() + HEAD), pos2(r.right() - 4.0, r.bottom() - 4.0));
        if list {
            self.tray_list(ui, body, &icons);
            self.low_edge(ui, r);
        } else {
            self.tray_chips(ui, body, &icons);
        }
    }

    fn tip(&self, a: Action) -> String {
        self.cfg.key_text(a)
    }

    /// Lo comun de una ficha y de una fila: arrastrar, y un clic para verlo en su carpeta.
    fn tray_item(&mut self, resp: egui::Response, i: usize) {
        let f = self.shelf[i].clone();
        if resp.drag_started() {
            self.cmds.push(Cmd::Drag(vec![f.clone()]));
        }
        if resp.clicked() {
            self.cmds.push(Cmd::Visit { side: self.focus, path: f.clone(), dir: false, show: true });
        }
        let (fact, s) = (self.facts.of(&f), f.display().to_string());
        resp.on_hover_text(match fact {
            Some((false, n)) => format!("{s}\n{}. Pulsa para verlo en su carpeta", size(n)),
            _ => format!("{s}\nPulsa para verlo en su carpeta"),
        });
    }
    fn tray_icon(&self, f: &Path) -> Icon {
        crate::icons::of(&name_of(f), self.facts.of(f).is_some_and(|x| x.0))
    }

    fn tray_chips(&mut self, ui: &mut egui::Ui, body: Rect, icons: &Icons) {
        let accent = self.cfg.accent;
        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
            ui.set_clip_rect(body);
            ScrollArea::horizontal().id_salt("bandeja-fichas").auto_shrink(false).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for i in 0..self.shelf.len() {
                        let f = self.shelf[i].clone();
                        let (name, dir) = (name_of(&f), core_vfs::up(&f).map_or(String::new(), |d| name_of(&d)));
                        let small_w = ui.painter().layout_no_wrap(dir.clone(), sans(11.0), *DIM).size().x;
                        let w = wide(ui, &name).max(small_w).min(220.0);
                        let (b, _) = ui.allocate_exact_size(vec2(w + 60.0, CHIP), Sense::hover());
                        if !ui.is_rect_visible(b) {
                            continue;
                        }
                        let resp = ui.interact(b.with_max_x(b.right() - 24.0), ui.scope_id().with(("ficha", i)), Sense::click_and_drag());
                        let p = ui.painter();
                        p.rect(b, 0.0, if resp.hovered() { *HOVER } else { *BG }, Stroke::new(1.0, if resp.dragged() { accent } else { *LINE }), StrokeKind::Inside);
                        icons.draw(p, pos2(b.left() + 18.0, b.center().y), 20.0, self.tray_icon(&f), false);
                        line(p, pos2(b.left() + 34.0, b.top() + 12.0), &name, sans(12.5), *TEXT, w);
                        line(p, pos2(b.left() + 34.0, b.top() + 27.0), &dir, sans(11.0), *DIM, w);
                        let c = pos2(b.right() - 13.0, b.center().y);
                        if small(ui, c, ("quitar", i), "Quitarle la marca", |p, color| cross(p, c, color)) {
                            self.cmds.push(Cmd::Unshelve(Some(i)));
                        }
                        self.tray_item(resp, i);
                    }
                });
            });
        });
    }

    fn tray_list(&mut self, ui: &mut egui::Ui, body: Rect, icons: &Icons) {
        let mut rows = Vec::new();
        for (d, v) in groups(&self.shelf) {
            rows.push(Row::Dir(d, v.clone()));
            rows.extend(v.into_iter().map(Row::File));
        }
        ui.painter().hline(body.x_range(), body.top(), Stroke::new(1.0, *LINE));
        ui.scope_builder(UiBuilder::new().max_rect(body.with_min_y(body.top() + 2.0)), |ui| {
            ui.set_clip_rect(body);
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().id_salt("bandeja-lista").auto_shrink(false).show_rows(ui, ROW, rows.len(), |ui, range| {
                for n in range {
                    let (rr, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                    let y = rr.center().y;
                    let x = pos2(rr.right() - 18.0, y);
                    match &rows[n] {
                        Row::Dir(d, v) => {
                            let resp = ui.interact(rr.with_max_x(x.x - 12.0), ui.scope_id().with(("carpeta", n)), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(rr, 0.0, *HOVER);
                            }
                            icons.draw(ui.painter(), pos2(rr.left() + 12.0, y), 16.0, if crate::side::far(d) { Icon::Server } else { crate::icons::arch(d).unwrap_or_else(|| Icon::Place(d.clone())) }, false);
                            let (w, _) = line(ui.painter(), pos2(rr.left() + 28.0, y), &near(d), sans(12.5), *DIM, rr.width() - 120.0);
                            line(ui.painter(), pos2(rr.left() + 38.0 + w, y), &v.len().to_string(), sans(12.5), *AMBER, 40.0);
                            if small(ui, x, ("quitar carpeta", n), "Quitar la marca a los de esta carpeta", |p, c| cross(p, x, c)) {
                                self.cmds.extend(v.iter().rev().map(|i| Cmd::Unshelve(Some(*i))));
                            }
                            if resp.on_hover_text(format!("{}\nPulsa para ir a ella", d.display())).clicked() {
                                self.cmds.push(Cmd::Go(self.focus, d.clone()));
                            }
                        }
                        Row::File(i) => {
                            let f = self.shelf[*i].clone();
                            let resp = ui.interact(rr.with_max_x(x.x - 12.0), ui.scope_id().with(("fila", n)), Sense::click_and_drag());
                            if resp.hovered() || resp.dragged() {
                                ui.painter().rect_filled(rr, 0.0, *HOVER);
                            }
                            icons.draw(ui.painter(), pos2(rr.left() + 36.0, y), 16.0, self.tray_icon(&f), false);
                            line(ui.painter(), pos2(rr.left() + 52.0, y), &name_of(&f), sans(13.0), *TEXT, rr.width() - 180.0);
                            let s = match self.facts.of(&f) {
                                Some((true, _)) => "Carpeta".into(),
                                Some((_, n)) => size(n),
                                None => String::new(),
                            };
                            ui.painter().text(pos2(x.x - 18.0, y), Align2::RIGHT_CENTER, s, sans(12.5), *DIM);
                            if small(ui, x, ("quitar", n), "Quitarle la marca", |p, c| cross(p, x, c)) {
                                self.cmds.push(Cmd::Unshelve(Some(*i)));
                            }
                            self.tray_item(resp, *i);
                        }
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn por_carpetas() {
        let v: Vec<PathBuf> = ["/a/1", "/b/2", "/a/3"].iter().map(PathBuf::from).collect();
        assert_eq!(groups(&v), [("/a".into(), vec![0, 2]), ("/b".into(), vec![1])]);
        let mut f = Facts::default();
        assert_eq!(f.sum(&v), "3 elementos");
        f.map = [(v[0].clone(), Some((false, 1024))), (v[1].clone(), Some((false, 1024))), (v[2].clone(), None)].into();
        assert_eq!(f.sum(&v), "3 elementos, 2,0 KB");
        f.map.insert(v[2].clone(), Some((true, 4096)));
        assert_eq!(f.sum(&v), "3 elementos, 2,0 KB sin contar las carpetas");
    }
}
