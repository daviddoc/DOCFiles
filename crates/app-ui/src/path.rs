//! La barra de la ruta de cada panel: ir a una carpeta, ver las de al lado, copiarla y escribirla.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use egui::{pos2, vec2, Align2, Key, Modifiers, Rect, Sense, Stroke, StrokeKind};

use crate::app::{App, Cmd, Edit, Msg};
use crate::config::Action;
use crate::icons::{Icon, Tool};
use crate::ink::{AMBER, BG2, DIM, HOVER, LINE, TEXT};
use crate::send::{inside, route, typed};
use crate::tab::name_of;
use crate::view::{line, sans};

/// Cuantas se proponen al escribir.
const MOST: usize = 10;
const ROW: f32 = 24.0;
const BUTTON: f32 = 26.0;

/// Las que empiezan por lo escrito. Las ocultas, solo si se empieza por el punto.
fn fits(all: &[PathBuf], start: &str) -> Vec<PathBuf> {
    let q = core_vfs::plain(start);
    // La primera es la propia carpeta.
    let v: Vec<PathBuf> = all.iter().skip(1).filter(|p| { let n = name_of(p); core_vfs::plain(&n).starts_with(&q) && (start.starts_with('.') || !n.starts_with('.')) }).cloned().collect();
    // Con una sola y ya escrita entera, no hay nada que proponer.
    if matches!(&v[..], [p] if name_of(p) == start) { Vec::new() } else { v }
}

impl App {
    /// Lo que se propone para lo escrito. Se lee en otro hilo.
    fn guesses(&self, e: &mut Edit) -> Vec<PathBuf> {
        let Some((dir, start)) = route(&e.text).filter(|_| e.touched) else { return Vec::new() };
        if e.inside.as_ref().is_none_or(|x| x.0 != dir) {
            let slot: std::sync::Arc<std::sync::Mutex<Option<Vec<PathBuf>>>> = Default::default();
            e.inside = Some((dir.clone(), slot.clone()));
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let v = inside(&dir);
                *slot.lock().unwrap() = Some(v);
                ctx.request_repaint();
            });
        }
        e.inside.as_ref().and_then(|x| x.1.lock().unwrap().as_ref().map(|v| fits(v, &start))).unwrap_or_default()
    }

    fn path_edit(&mut self, ui: &mut egui::Ui, side: usize, r: Rect) {
        let Some(mut e) = self.edit.take() else { return };
        let id = egui::Id::unique("ruta");
        let list = self.guesses(&mut e);
        let shown = list.len().min(MOST);
        e.pick = e.pick.filter(|i| *i < shown);
        let hit = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        // El tabulador nunca saca de aqui.
        let tab = hit(Key::Tab);
        if shown > 0 {
            if hit(Key::ArrowDown) {
                e.pick = Some(e.pick.map_or(0, |i| (i + 1) % shown));
            }
            if hit(Key::ArrowUp) {
                e.pick = Some(e.pick.map_or(shown - 1, |i| (i + shown - 1) % shown));
            }
        }
        let mut select = std::mem::take(&mut e.fresh).then_some(true);
        if let Some(p) = list.get(e.pick.unwrap_or(0)).filter(|_| tab) {
            (e.text, e.pick) = (typed(p), None);
            select = Some(false);
        }
        let resp = ui.put(r.shrink2(vec2(6.0, 2.0)), egui::TextEdit::singleline(&mut e.text).font(sans(13.0)).lock_focus(true).id(id));
        if resp.changed() {
            (e.touched, e.pick) = (true, None);
        }
        let first = select == Some(true);
        if let Some(all) = select {
            resp.request_focus();
            let n = egui::text::CCursor::new(e.text.chars().count());
            let mut st = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(if all { egui::text::CCursor::new(0) } else { n }, n)));
            st.store(ui.ctx(), id);
        }
        let mut go = None;
        let mut over = false;
        if shown > 0 {
            let more = list.len() - shown;
            let b = Rect::from_min_size(r.left_bottom() + vec2(6.0, 0.0), vec2((r.width() - 12.0).min(460.0), (shown + usize::from(more > 0)) as f32 * ROW + 2.0));
            over = ui.input(|i| i.pointer.interact_pos().is_some_and(|p| b.contains(p)));
            egui::Area::new(egui::Id::unique("rutas")).order(egui::Order::Foreground).fixed_pos(b.min).show(ui.ctx(), |ui| {
                ui.set_clip_rect(b.expand(1.0));
                ui.allocate_rect(b, Sense::click());
                let p = ui.painter().clone();
                p.rect(b, 0.0, *BG2, Stroke::new(1.0, self.cfg.accent), StrokeKind::Outside);
                for (i, d) in list.iter().take(shown).enumerate() {
                    let rr = Rect::from_min_size(b.min + vec2(0.0, 1.0 + i as f32 * ROW), vec2(b.width(), ROW));
                    let resp = ui.interact(rr, ui.scope_id().with(i), Sense::click());
                    if e.pick == Some(i) {
                        p.rect_filled(rr, 0.0, self.cfg.accent.gamma_multiply(0.45));
                    } else if resp.hovered() {
                        p.rect_filled(rr, 0.0, *HOVER);
                    }
                    self.icons.draw(&p, pos2(rr.left() + 16.0, rr.center().y), 16.0, Icon::Place(d.clone()), false);
                    line(&p, pos2(rr.left() + 32.0, rr.center().y), &name_of(d), sans(13.0), *TEXT, rr.width() - 40.0);
                    if resp.clicked() {
                        go = Some(d.display().to_string());
                    }
                }
                if more > 0 {
                    line(&p, pos2(b.left() + 32.0, b.bottom() - ROW / 2.0), &format!("y {more} más: sigue escribiendo"), sans(12.0), *DIM, b.width() - 40.0);
                }
            });
        }
        if go.is_none() && !first && ui.input(|i| i.key_pressed(Key::Enter)) {
            go = Some(e.pick.map_or_else(|| e.text.clone(), |i| list[i].display().to_string()));
        }
        if let Some(t) = go {
            return self.go_text(side, &t);
        }
        if first || !ui.input(|i| i.key_pressed(Key::Escape)) && (!resp.lost_focus() || over || tab) {
            if resp.lost_focus() {
                resp.request_focus();
            }
            self.edit = Some(e);
        }
    }

    pub fn path_bar(&mut self, ui: &mut egui::Ui, side: usize, r: Rect) {
        if self.focus == side && self.layout.is_split() {
            ui.painter().rect_filled(r, 0.0, self.cfg.accent.gamma_multiply(0.3));
        }
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, *LINE));
        if self.edit.as_ref().is_some_and(|e| e.side == side) {
            return self.path_edit(ui, side, r);
        }
        let bg = ui.interact(r, ui.scope_id().with(("ruta", side)), Sense::click());
        let p = ui.painter().with_clip_rect(r);
        let dir = self.layout.group(side).tab().dir().to_path_buf();
        let parts: Vec<PathBuf> = std::iter::successors(Some(dir), |d| core_vfs::up(d)).collect();
        // Copiarla y escribirla, al final de la barra.
        let mut end = r.right() - 4.0;
        for (tool, name, a) in [(Tool::Rename, "Escribir la dirección", Action::EditPath), (Tool::Copy, "Copiar la dirección", Action::CopyDir)] {
            let b = Rect::from_min_max(pos2(end - BUTTON, r.top()), pos2(end, r.bottom() - 1.0));
            let key = self.cfg.key_text(a);
            let hit = ui.interact(b, ui.scope_id().with((name, side)), Sense::click()).on_hover_text(if key.is_empty() { name.to_string() } else { format!("{name} ({key})") });
            if hit.hovered() {
                p.rect_filled(b, 0.0, *HOVER);
            }
            self.icons.draw(&p, b.center(), 16.0, Icon::Tool(tool), false);
            if hit.clicked() {
                self.focus = side;
                self.cmds.push(Cmd::Do(a));
            }
            end -= BUTTON;
        }
        // Dentro de un comprimido: cual es, y si ahi no se puede cambiar nada.
        let ark = crate::icons::arch(&parts[0]);
        // El trozo que es el archivo mismo.
        let root = parts.iter().rposition(|a| core_remote::arch::is_arch(a));
        if ark.is_some() {
            p.hline(r.x_range(), r.bottom() - 1.0, Stroke::new(2.0, AMBER.gamma_multiply(0.75)));
            let takes = core_remote::arch::split(&parts[0]).is_some_and(|x| core_remote::arch::takes(&x.0));
            let g = p.layout_no_wrap(if takes { "Comprimido" } else { "Solo lectura" }.into(), sans(12.0), *AMBER);
            // En un panel muy estrecho hace mas falta la ruta.
            if r.width() > 320.0 {
                let b = Rect::from_min_max(pos2(end - g.size().x - 16.0, r.top()), pos2(end, r.bottom() - 2.0));
                end = b.left();
                p.galley(pos2(b.left() + 8.0, (b.center().y - g.size().y / 2.0).round()), g, *AMBER);
                ui.interact(b, ui.scope_id().with(("lectura", side)), Sense::hover()).on_hover_text("Estás dentro de un archivo comprimido. Puedes ver, abrir y copiar fuera lo que tiene, pero no cambiarlo");
            }
        }
        let room = end - r.left() - 12.0;
        // De derecha a izquierda: si no cabe todo, se ven las ultimas carpetas.
        let widths: Vec<f32> = parts.iter().enumerate().map(|(i, a)| p.layout_no_wrap(name_of(a), sans(12.5), *DIM).size().x + if Some(i) == root { 40.0 } else { 20.0 }).collect();
        let mut shown = 0;
        let mut total = 6.0;
        while shown < parts.len() && (shown == 0 || total + widths[shown] < room) {
            total += widths[shown];
            shown += 1;
        }
        let mut x = r.left() + 6.0;
        if shown < parts.len() {
            let b = Rect::from_min_size(pos2(x, r.top()), vec2(18.0, r.height() - 1.0));
            let hit = ui.interact(b, ui.scope_id().with(("puntos", side)), Sense::click()).on_hover_text("Las carpetas que no caben");
            if hit.hovered() {
                p.rect_filled(b, 0.0, *HOVER);
            }
            p.text(b.center(), Align2::CENTER_CENTER, "…", sans(12.5), *TEXT);
            if hit.clicked() {
                self.focus = side;
                self.hidden_menu(side, parts[shown..].to_vec(), b.left_bottom());
            }
            x += 20.0;
        }
        for i in (0..shown).rev() {
            let sr = Rect::from_min_size(pos2(x, r.top()), vec2(widths[i] - if i > 0 { 14.0 } else { 0.0 }, r.height() - 1.0));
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
                // La flecha enseña las carpetas que hay ahi.
                let b = Rect::from_min_max(pos2(x - 14.0, r.top()), pos2(x, r.bottom() - 1.0));
                let hit = ui.interact(b, ui.scope_id().with(("flecha", side, i)), Sense::click());
                if hit.hovered() {
                    p.rect_filled(b, 0.0, *HOVER);
                }
                let (c, s) = (b.center(), Stroke::new(1.0, if hit.hovered() { *TEXT } else { *DIM }));
                p.line_segment([c + vec2(-1.5, -3.0), c + vec2(1.5, 0.0)], s);
                p.line_segment([c + vec2(1.5, 0.0), c + vec2(-1.5, 3.0)], s);
                if hit.clicked() {
                    self.focus = side;
                    self.ask_kids(side, parts[i].clone(), parts[i - 1].clone(), b.left_bottom());
                }
            }
            if resp.clicked() {
                self.cmds.push(Cmd::Go(side, parts[i].to_path_buf()));
            }
            if resp.secondary_clicked() {
                self.focus = side;
                self.part_menu(side, &parts[i], ui.input(|i| i.pointer.interact_pos()).unwrap_or(sr.left_bottom()));
            }
            self.targets.push((sr, parts[i].to_path_buf()));
        }
        if bg.clicked() {
            self.focus = side;
            self.cmds.push(Cmd::Do(Action::EditPath));
        }
    }

    /// Las carpetas de `dir`, para el menu de una flecha. Se leen en otro hilo: puede ser de un servidor.
    fn ask_kids(&self, side: usize, dir: PathBuf, now: PathBuf, at: egui::Pos2) {
        let (tx, ctx, view) = (self.tx.clone(), self.ctx.clone(), self.loader.view);
        std::thread::spawn(move || {
            let v = kids(&dir, view);
            let _ = tx.send(Msg::Kids(side, at, now, v));
            ctx.request_repaint();
        });
    }
}

fn kids(dir: &Path, view: core_vfs::View) -> Result<Vec<PathBuf>, String> {
    let all = core_vfs::list_dir(dir, view, &AtomicBool::new(false)).map_err(|e| core_ops::explain(&e))?;
    let mut v: Vec<PathBuf> = all.iter().filter(|e| e.dir).map(|e| crate::tab::join(dir, &e.name)).collect();
    v.sort_by(|a, b| core_vfs::natural(&name_of(a), &name_of(b)));
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_que_se_propone() {
        let all: Vec<PathBuf> = ["/a", "/a/Documentos", "/a/Docs", "/a/.docs", "/a/Música"].iter().map(PathBuf::from).collect();
        let go = |s: &str| fits(&all, s).iter().map(|p| name_of(p)).collect::<Vec<_>>();
        assert_eq!(go("doc"), ["Documentos", "Docs"]);
        assert_eq!(go("mus"), ["Música"]);
        assert_eq!(go(".d"), [".docs"]);
        assert_eq!(go("").len(), 3);
        assert!(go("Docs").is_empty() && go("x").is_empty());
    }
}
