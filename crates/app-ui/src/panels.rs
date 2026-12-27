//! Lo que aparece bajo las columnas cuando hace falta: bandeja, trabajos, nombres repetidos y la confirmacion de borrado. Y el menu de
//! soltar. Y las preguntas que hay que contestar, que salen en el centro para que se vean.

use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Instant, SystemTime};

use core_ops::{Choice, Conflict, Kind};
use egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, StrokeKind, UiBuilder};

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

/// Una pregunta que no se puede pasar por alto: en el centro de `at`, con lo demas apagado. La ultima respuesta es la que hace algo.
#[allow(clippy::too_many_arguments)]
pub fn modal(ctx: &egui::Context, at: Rect, id: &str, bad: bool, title: &str, names: &[String], why: &str, answers: &[&str]) -> Option<usize> {
    let full = ctx.content_rect();
    let mut got = None;
    egui::Area::new(egui::Id::unique(("pregunta", id))).order(egui::Order::Foreground).fixed_pos(full.min).show(ctx, |ui| {
        ui.set_clip_rect(full);
        // Lo de debajo no se puede pulsar mientras.
        ui.allocate_rect(full, Sense::click_and_drag());
        let p = ui.painter().clone();
        p.rect_filled(full, 0.0, Color32::from_black_alpha(if crate::ink::light() { 70 } else { 120 }));
        let width = (at.width() - 32.0).clamp(260.0, 500.0);
        let left = if bad { 58.0 } else { 20.0 };
        let room = width - left - 20.0;
        let head = p.layout(title.into(), sans(17.0), *TEXT, room);
        let foot = p.layout(why.into(), sans(13.5), *DIM, room);
        const LINE_H: f32 = 21.0;
        let h = 18.0 + head.size().y + 10.0 + names.len() as f32 * LINE_H + 8.0 + foot.size().y + 18.0 + 32.0 + 16.0;
        let c = Rect::from_center_size(at.center(), vec2(width, h));
        // Que no se salga de la ventana.
        let c = c.translate(vec2((full.left() + 8.0 - c.left()).max(0.0) - (c.right() + 8.0 - full.right()).max(0.0), 0.0)).round();
        let edge = if bad { *RED } else { *AMBER };
        p.rect(c, 0.0, *BG2, Stroke::new(1.5, edge), StrokeKind::Outside);
        let mut y = c.top() + 18.0;
        if bad {
            // Un triangulo con su admiracion.
            let o = pos2(c.left() + 31.0, y + 11.0);
            p.add(egui::Shape::closed_line(vec![o + vec2(0.0, -11.0), o + vec2(12.5, 10.5), o + vec2(-12.5, 10.5)], Stroke::new(2.0, *RED)));
            p.line_segment([o + vec2(0.0, -3.5), o + vec2(0.0, 3.5)], Stroke::new(2.0, *RED));
            p.circle_filled(o + vec2(0.0, 7.0), 1.4, *RED);
        }
        let x = c.left() + left;
        let (hh, fh) = (head.size().y, foot.size().y);
        p.galley(pos2(x, y), head, *TEXT);
        y += hh + 10.0;
        for n in names {
            line(&p, pos2(x, y + LINE_H / 2.0), n, FontId::monospace(13.0), *TEXT, room);
            y += LINE_H;
        }
        y += 8.0;
        p.galley(pos2(x, y), foot, *DIM);
        y += fh + 18.0;
        let mut right = c.right() - 18.0;
        for (i, a) in answers.iter().enumerate().rev() {
            let main = i + 1 == answers.len();
            let ink = if main { Color32::WHITE } else { *TEXT };
            let g = p.layout_no_wrap(a.to_string(), sans(13.5), ink);
            let r = Rect::from_min_max(pos2(right - g.size().x - 28.0, y), pos2(right, y + 32.0));
            let resp = ui.interact(r, ui.scope_id().with(i), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            // Los dos llevan letra blanca, en claro y en oscuro.
            let back = if !main { if resp.hovered() { *HOVER } else { *BG } } else if bad { Color32::from_rgb(0xB9, 0x1C, 0x1C) } else { Color32::from_rgb(0x92, 0x5A, 0x07) };
            p.rect(r, 0.0, back, Stroke::new(1.0, if main || resp.hovered() { edge } else { *LINE }), StrokeKind::Inside);
            p.galley((r.center() - g.size() / 2.0).round(), g, ink);
            if resp.clicked() {
                got = Some(i);
            }
            right = r.left() - 10.0;
        }
    });
    got
}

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
        if self.jobs_open {
            let r = take(JOB_H * jobs.len().min(6) as f32 + 8.0);
            self.job_list(ui, r, &jobs);
        }
        if self.clashes.is_empty() {
            self.clash_look = None;
        } else if self.clash_mine() {
            // Sale sola, al guardar en otro programa: abajo, para no cortar lo que se este haciendo.
            let pic = self.clash_pics();
            let r = take(CLASH_H + if pic { PIC_H } else { 0.0 });
            self.clash_panel(ui, r, pic);
            ui.painter().rect_stroke(r, 0.0, Stroke::new(2.0, *AMBER), StrokeKind::Inside);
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

    /// La pregunta antes de borrar para siempre, en el centro del panel donde esta lo que se borra.
    pub fn confirm_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        let Some(v) = &self.confirm else { return };
        const MOST: usize = 6;
        let title = if v.len() == 1 { "¿Borrar para siempre?".into() } else { format!("¿Borrar {} para siempre?", plural(v.len(), "elemento", "elementos")) };
        let mut names: Vec<String> = v.iter().take(if v.len() > MOST + 1 { MOST } else { MOST + 1 }).map(|p| name_of(p)).collect();
        if v.len() > names.len() {
            names.push(format!("… y {} más", v.len() - names.len()));
        }
        let why = if v.iter().any(|p| core_ops::no_trash(p)) { "Ahí no hay papelera." } else { "No irá a la papelera." };
        let why = &format!("{why} No se {} recuperar.", if v.len() == 1 { "podrá" } else { "podrán" });
        let at = self.panes.get(self.focus).copied().filter(|p| p.width() > 380.0).unwrap_or(main);
        if let Some(n) = modal(ui.ctx(), at, "borrar", true, &title, &names, why, &["Cancelar (Esc)", "Borrar (Intro)"]) {
            self.cmds.push(Cmd::Confirm(n == 1));
        }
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

    /// Lo repetido es un archivo de un servidor que se ha cambiado aqui.
    fn clash_mine(&self) -> bool {
        self.clashes.first().is_some_and(|c| self.opened.iter().any(|o| o.local == c.c.src))
    }

    /// Los nombres repetidos al copiar o mover, en el centro. Lo de alrededor se puede seguir usando: puede salir a mitad de una copia larga.
    pub fn clash_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        if self.clashes.is_empty() || self.clash_mine() {
            return;
        }
        let pic = self.clash_pics();
        let r = Rect::from_center_size(main.center(), vec2((main.width() - 32.0).min(860.0), CLASH_H + 8.0 + if pic { PIC_H } else { 0.0 })).round();
        egui::Area::new(egui::Id::unique("pregunta repetidos")).order(egui::Order::Middle).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(3.0));
            ui.allocate_rect(r, Sense::hover());
            self.clash_panel(ui, r, pic);
            ui.painter().rect_stroke(r, 0.0, Stroke::new(1.5, *AMBER), StrokeKind::Outside);
        });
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
            let (_, cut) = line(&p, pos2(o.x, o.y + 9.0), &if mine { format!("Has cambiado «{name}». ¿Lo subo a {dir}?") } else { format!("«{name}» ya existe en {dir}") }, sans(15.0), *TEXT, w - 90.0);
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
