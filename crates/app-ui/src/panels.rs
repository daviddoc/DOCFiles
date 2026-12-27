//! Lo que aparece bajo las columnas cuando hace falta: bandeja, trabajos, nombres repetidos y la confirmacion de borrado. Y el menu de
//! soltar. Nada de ventanas que tapen: las columnas se encogen y se puede seguir trabajando.

use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Instant, SystemTime};

use core_ops::{Choice, Conflict, Kind};
use egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, UiBuilder};

use crate::app::{plural, App, Cmd};
use crate::preview::Look;
use crate::tab::name_of;
pub use crate::ink::{AMBER, RED};
use crate::view::{date, line, sans, size, BG, BG2, DIM, HOVER, LINE, TEXT};


#[derive(Clone, Copy, Default)]
pub struct Meta {
    pub dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl Meta {
    pub fn of(p: &std::path::Path) -> Self {
        core_vfs::stat(p).map_or_else(|_| Self::default(), |e| Self { dir: e.dir, size: e.size, modified: e.modified })
    }
}

/// Un nombre repetido que espera respuesta, con lo que se enseña de cada lado.
pub struct Clash {
    pub c: Conflict,
    pub src: Meta,
    pub dst: Meta,
}

/// Lo que va copiando un trabajo por segundo, suavizado para que se pueda leer.
pub struct Speed {
    at: Instant,
    done: u64,
    pub rate: f64,
}

/// «quedan 3 min»
fn left(s: f64) -> String {
    match s.ceil() as u64 {
        s @ 0..60 => format!("quedan {s} s"),
        s @ 60..3600 => format!("quedan {} min", s.div_ceil(60)),
        s => format!("quedan {} h {} min", s / 3600, s % 3600 / 60),
    }
}

pub struct DropMenu {
    pub at: egui::Pos2,
    pub files: Vec<PathBuf>,
    pub dest: PathBuf,
    /// Si se ha soltado en un lugar de la barra, el puesto de detras.
    pub slot: Option<usize>,
}

const CLASH_H: f32 = 132.0;
/// Lo que crece ese panel con las miniaturas.
const PIC_H: f32 = 74.0;
const SHELF_H: f32 = 70.0;
const JOB_H: f32 = 28.0;

impl App {
    /// Dibuja los paneles que toquen encima de `bottom` y devuelve donde empieza el de mas arriba.
    pub fn panels(&mut self, ui: &mut egui::Ui, area: Rect) -> f32 {
        let mut y = area.bottom();
        let mut take = |h: f32| {
            y -= h;
            Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), h))
        };
        let jobs = self.queue.jobs();
        self.speed.retain(|id, _| jobs.iter().any(|j| j.id == *id));
        for j in jobs.iter().filter(|j| !j.waiting) {
            let done = j.progress.done.load(Relaxed);
            let v = self.speed.entry(j.id).or_insert(Speed { at: Instant::now(), done, rate: 0.0 });
            let t = v.at.elapsed().as_secs_f64();
            if t >= 0.5 {
                let now = done.saturating_sub(v.done) as f64 / t;
                v.rate = if v.rate == 0.0 { now } else { v.rate * 0.6 + now * 0.4 };
                (v.at, v.done) = (Instant::now(), done);
            }
        }
        // La lista se abre sola con una sincronizacion que dure algo.
        if let Some(t) = self.syncing {
            if t.elapsed().as_millis() > 400 {
                (self.syncing, self.jobs_open) = (None, true);
            } else if !jobs.is_empty() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if jobs.is_empty() {
            (self.jobs_open, self.syncing) = (false, None);
        }
        if self.confirm.is_some() {
            let r = take(36.0);
            self.confirm_bar(ui, r);
        }
        if self.jobs_open {
            let r = take(JOB_H * jobs.len().min(6) as f32 + 8.0);
            self.job_list(ui, r, &jobs);
        }
        if !self.clashes.is_empty() {
            let pic = self.clash_pics();
            let r = take(CLASH_H + if pic { PIC_H } else { 0.0 });
            self.clash_panel(ui, r, pic);
        } else {
            self.clash_look = None;
        }
        if self.shelf_auto && self.shelf.is_empty() {
            (self.shelf_open, self.shelf_auto) = (false, false);
        }
        self.shelf_rect = None;
        if self.shelf_open {
            let r = take(SHELF_H);
            self.shelf_rect = Some(r);
            self.shelf_panel(ui, r);
        }
        y
    }

    fn panel(ui: &mut egui::Ui, r: Rect, id: &str, f: impl FnOnce(&mut egui::Ui)) {
        ui.painter().rect_filled(r, 0.0, *BG2);
        ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, *LINE));
        // Un clic en un hueco del panel no llega a las columnas.
        ui.interact(r, ui.scope_id().with((id, "fondo")), Sense::click_and_drag());
        ui.scope_builder(UiBuilder::new().max_rect(r.shrink2(vec2(12.0, 7.0))).id_salt(id), |ui| {
            ui.set_clip_rect(r);
            f(ui)
        });
    }

    fn confirm_bar(&mut self, ui: &mut egui::Ui, r: Rect) {
        let v = self.confirm.as_ref().unwrap();
        let what = if let [p] = &v[..] { format!("«{}»", name_of(p)) } else { plural(v.len(), "elemento", "elementos") };
        Self::panel(ui, r, "confirmar", |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("¿Borrar {what} para siempre? {}", if v.iter().any(|p| core_ops::no_trash(p)) { "Ahí no hay papelera." } else { "No irá a la papelera." })).color(*RED));
                if ui.button("Borrar (Intro)").clicked() {
                    self.cmds.push(Cmd::Confirm(true));
                }
                if ui.button("Cancelar (Esc)").clicked() {
                    self.cmds.push(Cmd::Confirm(false));
                }
            });
        });
    }

    fn job_list(&mut self, ui: &mut egui::Ui, r: Rect, jobs: &[core_ops::Info]) {
        let accent = self.cfg.accent;
        Self::panel(ui, r, "trabajos", |_| {});
        for (i, j) in jobs.iter().take(6).enumerate() {
            let row = Rect::from_min_size(pos2(r.left() + 12.0, r.top() + 4.0 + i as f32 * JOB_H), vec2(r.width() - 24.0, JOB_H));
            let y = row.center().y;
            let mut x = row.right();
            let mut button = |ui: &mut egui::Ui, text: &str, w: f32| {
                let b = Rect::from_min_max(pos2(x - w, row.top() + 3.0), pos2(x, row.bottom() - 3.0));
                x -= w + 6.0;
                let resp = ui.interact(b, ui.scope_id().with((j.id, w as u32)), Sense::click());
                ui.painter().text(b.center(), Align2::CENTER_CENTER, text, sans(12.5), if resp.hovered() { *TEXT } else { *DIM });
                resp.clicked()
            };
            if button(ui, "Cancelar", 60.0) {
                self.queue.cancel(j.id);
            }
            let p = &j.progress;
            if !j.waiting {
                let paused = p.pause.load(Relaxed);
                if button(ui, if paused { "Seguir" } else { "Pausar" }, 50.0) {
                    p.pause.store(!paused, Relaxed);
                }
            }
            let (done, total) = (p.done.load(Relaxed), p.total.load(Relaxed));
            let mut state = if j.waiting {
                "En espera".into()
            } else if total > 0 {
                let mut s = format!("{} de {}", size(done), size(total));
                if let Some(v) = self.speed.get(&j.id).filter(|v| v.rate > 0.0) {
                    s = format!("{}/s   {s}   {}", size(v.rate as u64), left((total.saturating_sub(done)) as f64 / v.rate));
                }
                s
            } else {
                String::new()
            };
            let q = ui.painter();
            let part = done as f32 / total.max(1) as f32;
            if !j.waiting && total > 0 {
                state = format!("{:.0} %   {state}", part.min(1.0) * 100.0);
            }
            let g = q.text(pos2(x - 6.0, y), Align2::RIGHT_CENTER, state, FontId::monospace(11.5), *DIM);
            if !j.waiting && total > 0 {
                let b = Rect::from_min_size(pos2(g.left() - 170.0, y - 4.0), vec2(160.0, 8.0));
                q.rect_filled(b, 0.0, *LINE);
                q.rect_filled(b.with_max_x(b.left() + b.width() * part.min(1.0)), 0.0, accent);
            }
            line(q, pos2(row.left(), y), &j.title, sans(12.5), *TEXT, g.left() - 186.0 - row.left());
        }
    }

    /// Prepara las miniaturas del primer nombre repetido, si son imagenes.
    fn clash_pics(&mut self) -> bool {
        let c = &self.clashes[0];
        let ext = c.c.dst.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase());
        if c.src.dir || c.dst.dir || !["png", "jpg", "jpeg", "webp", "gif", "bmp"].contains(&ext.as_str()) {
            self.clash_look = None;
            return false;
        }
        let both = [c.c.dst.clone(), c.c.src.clone()];
        let (ctx, dir, view) = (&self.ctx, self.cfg.dir.as_ref(), self.loader.view);
        let l = self.clash_look.get_or_insert_with(|| [Look::new(ctx, dir), Look::new(ctx, dir)]);
        for (l, p) in l.iter_mut().zip(both) {
            l.want(Some((p, false)), view);
        }
        true
    }

    fn clash_panel(&mut self, ui: &mut egui::Ui, r: Rect, pic: bool) {
        let n = self.clashes.len();
        let c = &self.clashes[0];
        let (kind, name, dir) = (c.c.kind, name_of(&c.c.dst), core_vfs::up(&c.c.dst).map_or(String::new(), |d| d.display().to_string()));
        let mine = self.opened.iter().any(|o| o.local == c.c.src);
        let (src, dst) = (c.src, c.dst);
        Self::panel(ui, r, "repetidos", |ui| {
            let w = ui.available_width();
            let o = ui.min_rect().min;
            let p = ui.painter().clone();
            let (_, cut) = line(&p, pos2(o.x, o.y + 9.0), &if mine { format!("Has cambiado «{name}». ¿Lo subo a {dir}?") } else { format!("«{name}» ya existe en {dir}") }, sans(13.5), *TEXT, w - 90.0);
            if cut {
                ui.interact(Rect::from_min_size(o, vec2(w - 90.0, 18.0)), ui.scope_id().with("nombre"), Sense::hover()).on_hover_text(c.c.dst.display().to_string());
            }
            if n > 1 {
                p.text(pos2(o.x + w, o.y + 9.0), Align2::RIGHT_CENTER, format!("1 de {n}"), sans(12.5), *DIM);
            }
            let half = (w / 2.0).min(420.0);
            for (i, (title, me, other)) in [("Ya estaba", dst, src), (if mine { "El que has cambiado" } else if kind == Kind::Copy { "El que se copia" } else { "El que se mueve" }, src, dst)].into_iter().enumerate() {
                let mut x = o.x + i as f32 * half;
                if pic {
                    let b = Rect::from_min_size(pos2(x, o.y + 24.0), vec2(130.0, PIC_H + 30.0));
                    if let Some((t, s)) = self.clash_look.as_mut().and_then(|l| l[i].image()) {
                        let s = s * (b.width() / s.x).min(b.height() / s.y).min(1.0);
                        p.image(t, Rect::from_center_size(b.center(), s), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    x += 142.0;
                }
                let half = if pic { half - 142.0 } else { half };
                line(&p, pos2(x, o.y + 32.0), title, sans(12.0), *DIM, half - 12.0);
                let s = if me.dir { "Carpeta".into() } else { size(me.size) };
                let (w1, _) = line(&p, pos2(x, o.y + 51.0), &format!("{s:>9}   {}", date(me.modified)), FontId::monospace(12.0), *TEXT, half - 12.0);
                if me.modified > other.modified {
                    line(&p, pos2(x + w1 + 10.0, o.y + 51.0), "más nuevo", sans(12.0), self.cfg.accent, 80.0);
                }
            }
            ui.add_space(if pic { 70.0 + PIC_H } else { 70.0 });
            ui.horizontal(|ui| {
                for (t, h) in [("Conservar los dos", Choice::KeepBoth), ("Sobrescribir si es más nuevo", Choice::Newer), ("Sobrescribir", Choice::Replace), ("Omitir", Choice::Skip)] {
                    if ui.button(t).clicked() {
                        self.cmds.push(Cmd::Resolve(h));
                    }
                }
                if n > 1 {
                    ui.checkbox(&mut self.clash_all, format!("Aplicar a los {n}"));
                }
            });
            ui.label(RichText::new(if core_ops::no_trash(&c.c.dst) { "Ahí no hay papelera: lo que se sobrescribe no se puede recuperar." } else { "Lo que se sobrescribe va a la papelera." }).size(12.0).color(*DIM));
        });
    }

    fn shelf_panel(&mut self, ui: &mut egui::Ui, r: Rect) {
        let accent = self.cfg.accent;
        let shelf = &self.shelf;
        let cmds = &mut self.cmds;
        // Fuera de la lista, que se desplaza por debajo.
        let (x, r) = (Rect::from_min_size(pos2(r.right() - 30.0, r.top() + 6.0), vec2(22.0, 22.0)), r);
        let mut close = false;
        Self::panel(ui, r, "bandeja", |ui| {
            let hit = ui.interact(x, ui.scope_id().with("cerrar"), Sense::click()).on_hover_text("Ocultar la bandeja. Lo que tenga se queda");
            ui.painter().text(x.center(), Align2::CENTER_CENTER, "×", sans(16.0), if hit.hovered() { *TEXT } else { *DIM });
            close = hit.clicked();
            ui.horizontal(|ui| {
                let t = ui.add(egui::Label::new(RichText::new(if shelf.is_empty() { "Bandeja".into() } else { format!("Bandeja: {}", plural(shelf.len(), "elemento", "elementos")) }).size(12.5)).sense(Sense::drag()));
                if shelf.is_empty() {
                    ui.label(RichText::new("Arrastra aquí archivos de distintas carpetas para copiarlos o moverlos juntos.").size(12.5).color(*DIM));
                    return;
                }
                if t.drag_started() {
                    cmds.push(Cmd::Drag(shelf.clone()));
                }
                t.on_hover_text("Arrastra desde aquí para llevarlos todos");
                if ui.button("Copiar aquí").clicked() {
                    cmds.push(Cmd::Unload(Kind::Copy));
                }
                if ui.button("Mover aquí").clicked() {
                    cmds.push(Cmd::Unload(Kind::Move));
                }
                if ui.button("Renombrar…").clicked() {
                    cmds.push(Cmd::RenameShelf);
                }
                if ui.button("Vaciar").clicked() {
                    cmds.push(Cmd::Unshelve(None));
                }
            });
            ui.add_space(4.0);
            egui::ScrollArea::horizontal().id_salt("bandeja-lista").auto_shrink(false).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (i, f) in shelf.iter().enumerate() {
                        let g = ui.painter().layout_no_wrap(name_of(f), sans(12.5), *TEXT);
                        let w = g.size().x.min(220.0);
                        let (b, _) = ui.allocate_exact_size(vec2(w + 32.0, 22.0), Sense::hover());
                        let resp = ui.interact(b.with_max_x(b.right() - 20.0), ui.scope_id().with(("ficha", i)), Sense::click_and_drag());
                        let x = ui.interact(b.with_min_x(b.right() - 20.0), ui.scope_id().with(("quitar", i)), Sense::click());
                        let p = ui.painter();
                        p.rect(b, 0.0, if resp.hovered() { *HOVER } else { *BG }, Stroke::new(1.0, if resp.dragged() { accent } else { *LINE }), egui::StrokeKind::Inside);
                        line(p, pos2(b.left() + 8.0, b.center().y), &name_of(f), sans(12.5), *TEXT, w);
                        p.text(pos2(b.right() - 11.0, b.center().y), Align2::CENTER_CENTER, "×", sans(14.0), if x.hovered() { *TEXT } else { *DIM });
                        if x.clicked() {
                            cmds.push(Cmd::Unshelve(Some(i)));
                        }
                        if resp.drag_started() {
                            cmds.push(Cmd::Drag(vec![f.clone()]));
                        }
                        resp.on_hover_text(f.display().to_string());
                    }
                });
            });
        });
        if close {
            self.cmds.push(Cmd::Do(crate::config::Action::Shelf));
        }
    }

    /// «Mover aqui» o «Copiar aqui», donde se ha soltado.
    pub fn drop_menu_box(&mut self, ui: &mut egui::Ui) {
        let Some(m) = &self.drop_menu else { return };
        let (screen, dest) = (self.ctx.content_rect(), m.dest.display().to_string());
        let n = plural(m.files.len(), "elemento", "elementos");
        let at = pos2(m.at.x.min(screen.right() - 230.0), m.at.y.min(screen.bottom() - 160.0));
        let (mut pick, mut beside) = (None, false);
        let r = egui::Area::new(egui::Id::unique("soltar")).order(egui::Order::Foreground).fixed_pos(at).show(ui.ctx(), |ui| {
            egui::Frame::new().fill(*BG2).stroke(Stroke::new(1.0, self.cfg.accent)).inner_margin(8.0).show(ui, |ui| {
                ui.set_width(200.0);
                ui.label(RichText::new(format!("{n} a {}", name_of(&m.dest))).size(12.0).color(*DIM)).on_hover_text(dest);
                for (t, k) in [("Mover aquí   (M)", Some(Kind::Move)), ("Copiar aquí   (C)", Some(Kind::Copy)), ("Cancelar   (Esc)", None)] {
                    if ui.add(egui::Button::new(t).min_size(vec2(200.0, 24.0))).clicked() {
                        pick = Some(k);
                    }
                }
                if m.slot.is_some() && ui.add(egui::Button::new("Añadirlo a Lugares   (L)").min_size(vec2(200.0, 24.0))).clicked() {
                    beside = true;
                }
            });
        });
        let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.response.rect.contains(p)));
        if beside {
            self.cmds.push(Cmd::Beside);
        } else if let Some(k) = pick {
            self.cmds.push(Cmd::Drop(k));
        } else if outside {
            self.cmds.push(Cmd::Drop(None));
        }
    }
}
