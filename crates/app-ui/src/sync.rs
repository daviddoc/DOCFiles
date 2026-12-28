//! Comparar las carpetas de los dos paneles y llevar los cambios de una a otra. Siempre con la lista delante, y sin borrar nada que no se confirme.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

use core_ops::{no_trash, Act, Diff, Op, Progress, Report, Side, State, Task};
use egui::{self, pos2, vec2, Align2, Button, Color32, FontId, Key, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind};

use crate::app::{plural, App, Msg};
use crate::panels::RED;
use crate::tab::name_of;
use crate::ink::{AMBER, GO, GO_HOT, GREEN};
use crate::view::{date, line, sans, size, BG, BG2, DIM, HOVER, LINE, TEXT};

const ROW: f32 = 24.0;

/// Los grupos de la lista: las tres cosas que se hacen, lo que se deja como esta y lo que no se ha comparado. Tachar uno de los que se hacen lo deja sin hacer.
static GROUPS: [(&str, &crate::ink::Ink); 5] = [("Copiar", &GREEN), ("Sustituir", &AMBER), ("Borrar", &RED), ("Se quedan", &DIM), ("Sin comparar", &DIM)];

pub struct Compare {
    id: u64,
    /// La carpeta del panel izquierdo y la del derecho.
    a: PathBuf,
    b: PathBuf,
    /// Hacia el derecho.
    to_b: bool,
    mirror: bool,
    content: bool,
    got: Option<Result<Report, String>>,
    /// Lo elegido de la lista.
    on: Vec<bool>,
    hide: [bool; 5],
    /// Las filas que se ven, y lo que suma cada grupo.
    rows: Vec<usize>,
    sums: [(usize, u64); 5],
    stale: bool,
    cursor: usize,
    reveal: bool,
    /// Preguntando, con ese boton elegido.
    ask: Option<usize>,
    p: Arc<Progress>,
    count: Arc<AtomicU64>,
}

impl Drop for Compare {
    fn drop(&mut self) {
        self.p.cancel.store(true, Relaxed);
    }
}

fn group(d: &Diff, a: Act) -> usize {
    match a {
        Act::New => 0,
        Act::Replace => 1,
        Act::Remove => 2,
        Act::Nothing if matches!(d.state, State::Skip(_)) => 4,
        Act::Nothing => 3,
    }
}

impl Compare {
    fn act(&self, d: &Diff) -> Act {
        d.act(self.to_b, self.mirror)
    }
    fn diffs(&self) -> &[Diff] {
        match &self.got {
            Some(Ok(r)) => &r.diffs,
            _ => &[],
        }
    }
    fn to(&self) -> &Path {
        if self.to_b { &self.b } else { &self.a }
    }
    fn from(&self) -> &Path {
        if self.to_b { &self.a } else { &self.b }
    }
    fn sides<'d>(&self, d: &'d Diff) -> (&'d Option<Side>, &'d Option<Side>) {
        if self.to_b { (&d.left, &d.right) } else { (&d.right, &d.left) }
    }

    fn refresh(&mut self) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let (mut rows, mut sums) = (Vec::new(), [(0, 0); 5]);
        for (i, d) in self.diffs().iter().enumerate() {
            let a = self.act(d);
            let g = group(d, a);
            if self.on[i] || g > 2 {
                sums[g].0 += 1;
                let (from, there) = self.sides(d);
                sums[g].1 += if a == Act::Remove { there } else { from }.as_ref().map_or(0, |s| s.size);
            }
            if !self.hide[g] {
                rows.push(i);
            }
        }
        (self.rows, self.sums) = (rows, sums);
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
    }

    /// Si se va a hacer: elegido, y sin tachar su grupo.
    fn does(&self, i: usize) -> bool {
        self.on[i] && !self.hide[group(&self.diffs()[i], self.act(&self.diffs()[i]))]
    }
    /// Lo que se hace de cada grupo.
    fn todo(&self) -> [(usize, u64); 3] {
        [0, 1, 2].map(|g| if self.hide[g] { (0, 0) } else { self.sums[g] })
    }

    /// Elige o quita una fila. Una carpeta arrastra lo que lleva dentro.
    fn toggle(&mut self, i: usize) {
        let d = &self.diffs()[i];
        let act = self.act(d);
        if act == Act::Nothing {
            return;
        }
        let to = !self.on[i];
        let path = d.a.clone();
        let end = i + 1 + self.diffs()[i + 1..].iter().take_while(|d| d.a.starts_with(&path)).count();
        // Si algo de dentro se queda, la carpeta tambien.
        let up: Vec<usize> = if act == Act::Remove { self.diffs()[..i].iter().enumerate().filter(|(_, d)| path.starts_with(&d.a)).map(|x| x.0).collect() } else { Vec::new() };
        self.on[i..end].fill(to);
        // De dentro afuera: vuelve cuando ha vuelto todo lo suyo.
        for i in up.into_iter().rev() {
            let dir = &self.diffs()[i].a;
            self.on[i] = to && self.diffs()[i + 1..].iter().zip(&self.on[i + 1..]).take_while(|(d, _)| d.a.starts_with(dir)).all(|x| *x.1);
        }
        self.stale = true;
    }

    /// Lo que hay que avisar antes de empezar. `true` en los que no tienen vuelta atras.
    fn warnings(&self) -> Vec<(bool, String)> {
        let mut v = Vec::new();
        let to = self.to();
        let bad = no_trash(to);
        let is = |x: Act| self.diffs().iter().enumerate().filter(move |(i, d)| self.act(d) == x && self.does(*i)).map(|x| x.1);
        let there = |d: &Diff| if self.to_b { d.right.clone() } else { d.left.clone() };
        let empty = matches!(&self.got, Some(Ok(r)) if r.empty[usize::from(!self.to_b)]);
        let [new, _, gone] = self.todo();
        if empty && gone.0 > 0 {
            v.push((true, format!("«{}» está vacía. Si es un disco o una carpeta de red, puede que no esté montada.", name_of(self.from()))));
        }
        let dirs = is(Act::Remove).filter(|d| there(d).is_some_and(|s| s.dir)).count();
        let files = is(Act::Remove).count() - dirs;
        if files + dirs > 0 {
            let what = match (files, dirs) {
                (0, d) => plural(d, "carpeta", "carpetas"),
                (f, 0) => plural(f, "archivo", "archivos"),
                (f, d) => format!("{} y {}", plural(f, "archivo", "archivos"), plural(d, "carpeta", "carpetas")),
            };
            let one = files + dirs == 1;
            v.push(if bad {
                (true, format!("{what} ({}) se {} del todo de «{}». Ahí no hay papelera: no se {} recuperar.", size(gone.1), if one { "borra" } else { "borran" }, name_of(to), if one { "podrá" } else { "podrán" }))
            } else {
                (false, format!("{what} ({}) {} a la papelera.", size(gone.1), if one { "va" } else { "van" }))
            });
        }
        // Lo que tiene otro nombre en el origen es una cosa que falta y otra que sobra.
        if gone.0 > 0 && new.0 == 0 && self.sums[0].0 > 0 {
            v.push((bad, format!("«Copiar» está tachado: {} al destino y no se {}. Si has cambiado algo de nombre, se borra el antiguo y no llega el nuevo.", if self.sums[0].0 == 1 { "1 cosa le falta".into() } else { format!("{} cosas le faltan", self.sums[0].0) }, if self.sums[0].0 == 1 { "copia" } else { "copian" })));
        }
        let n = is(Act::Replace).count();
        if bad && n > 0 {
            v.push((true, format!("{} de «{}» se {} sin guardar lo que había.", plural(n, "archivo", "archivos"), name_of(to), if n == 1 { "sustituye" } else { "sustituyen" })));
        }
        let newer = is(Act::Replace).filter(|d| d.state == if self.to_b { State::NewerB } else { State::NewerA }).count();
        if newer > 0 {
            v.push((bad, format!("{} de los que se sustituyen {} más nuevo que el que llega.", newer, if newer == 1 { "es" } else { "son" })));
        }
        v
    }
}

impl App {
    pub fn compare(&mut self) {
        if !self.layout.is_split() {
            return self.note(format!("Para comparar hacen falta dos paneles, cada uno en una carpeta ({})", self.cfg.key_text(crate::config::Action::Split)));
        }
        let [a, b] = [0, 1].map(|i| self.layout.group(i).tab().dir().to_path_buf());
        if let Some(p) = [&a, &b].into_iter().find(|p| core_remote::arch::is_arch(p)) {
            return self.note(format!("«{}» está dentro de un archivo comprimido: sácalo antes a una carpeta", name_of(p)));
        }
        self.quick = false;
        self.compare = Some(Compare {
            id: 0, a, b, to_b: self.focus == 0, mirror: false, content: false, got: None, on: Vec::new(), hide: [false; 5], rows: Vec::new(), sums: Default::default(), stale: true, cursor: 0, reveal: false, ask: None,
            p: Arc::default(), count: Arc::default(),
        });
        self.compare_again();
    }

    fn compare_again(&mut self) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let Some(c) = &mut self.compare else { return };
        c.p.cancel.store(true, Relaxed);
        (c.id, c.got, c.ask, c.p, c.count) = (NEXT.fetch_add(1, Relaxed), None, None, Arc::default(), Arc::default());
        c.on.clear();
        c.stale = true;
        let (id, a, b, content, p, n, tx, ctx) = (c.id, c.a.clone(), c.b.clone(), c.content, c.p.clone(), c.count.clone(), self.tx.clone(), self.ctx.clone());
        let going = self.dock.as_ref().map(|d| d.begin(crate::dock::Other::Compare(p.clone())));
        std::thread::spawn(move || {
            let r = core_ops::compare(&a, &b, content, &p, &n).map_err(|e| core_ops::explain(&e));
            if let Some(mut g) = going {
                g.bad = r.is_err();
            }
            if !p.cancel.load(Relaxed) {
                let _ = tx.send(Msg::Compared(id, r));
                ctx.request_repaint();
            }
        });
    }

    /// Una de sus dos carpetas estaba en algo que ya no esta.
    pub fn compare_gone(&mut self, gone: impl Fn(&Path) -> bool) {
        if self.compare.as_ref().is_some_and(|c| gone(&c.a) || gone(&c.b)) {
            self.compare = None;
        }
    }

    pub fn compared(&mut self, id: u64, r: Result<Report, String>) {
        let Some(c) = self.compare.as_mut().filter(|c| c.id == id) else { return };
        c.on = vec![true; r.as_ref().map_or(0, |r| r.diffs.len())];
        (c.got, c.stale, c.cursor) = (Some(r), true, 0);
    }

    /// `remove`: tambien lo que sobra.
    fn compare_go(&mut self, remove: bool) {
        let Some(c) = self.compare.take() else { return };
        let ops: Vec<Op> = c
            .diffs()
            .iter()
            .enumerate()
            .filter(|x| c.does(x.0))
            .map(|(_, d)| {
                let (from, there) = c.sides(d);
                let (src, dst) = if c.to_b { (&d.a, &d.b) } else { (&d.b, &d.a) };
                Op { act: c.act(d), src: src.clone(), dst: dst.clone(), from: from.clone(), there: there.clone() }
            })
            .filter(|o| o.act != Act::Nothing && (remove || o.act != Act::Remove))
            .collect();
        if !ops.is_empty() {
            let id = self.queue.send(Task::Sync { from: c.from().into(), to: c.to().into(), ops });
            self.act_show(id);
        }
    }

    pub fn compare_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        let accent = self.cfg.accent;
        let Some(c) = &mut self.compare else { return };
        // El teclado es de la ventana, no del ultimo boton que se haya pulsado.
        ui.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
        let (mut close, mut again, mut go) = (false, false, false);
        let mut done = None;
        c.refresh();
        let keys: Vec<(Key, bool)> = ui.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Key { key, pressed: true, modifiers, .. } = e { Some((*key, modifiers.ctrl || modifiers.command)) } else { None }).collect());
        let page = (((main.height() - 260.0) / ROW) as usize).max(1);
        let answers = c.ask.map(|_| match c.todo().map(|s| s.0 > 0) {
            [false, false, true] => vec!["Volver", "Borrar"],
            [_, _, true] => vec!["Volver", "Sin borrar nada", "Borrar y sincronizar"],
            _ => vec!["Volver", "Sincronizar"],
        });
        for (k, ctrl) in keys {
            if let (Some(n), Some(v)) = (c.ask, &answers) {
                match k {
                    Key::ArrowLeft => c.ask = Some(n.saturating_sub(1)),
                    Key::ArrowRight | Key::Tab => c.ask = Some((n + 1) % v.len()),
                    Key::Enter if !ctrl => done = Some(n),
                    Key::Escape => c.ask = None,
                    _ => {}
                }
                continue;
            }
            let last = c.rows.len().saturating_sub(1);
            let was = c.cursor;
            match k {
                Key::Escape => close = true,
                Key::F5 => again = true,
                Key::Enter if ctrl => go = true,
                Key::ArrowUp => c.cursor = c.cursor.saturating_sub(1),
                Key::ArrowDown => c.cursor = (c.cursor + 1).min(last),
                Key::PageUp => c.cursor = c.cursor.saturating_sub(page),
                Key::PageDown => c.cursor = (c.cursor + page).min(last),
                Key::Home => c.cursor = 0,
                Key::End => c.cursor = last,
                Key::ArrowLeft | Key::ArrowRight => {
                    c.to_b = k == Key::ArrowRight;
                    c.stale = true;
                }
                Key::E | Key::A => {
                    c.mirror = k == Key::E;
                    c.stale = true;
                }
                Key::Space => {
                    if let Some(i) = c.rows.get(c.cursor).copied() {
                        c.toggle(i);
                    }
                }
                _ => {}
            }
            c.reveal |= c.cursor != was;
            c.refresh();
        }
        let r = Rect::from_center_size(main.center(), vec2((main.width() - 40.0).min(1180.0), main.height() - 30.0)).round();
        egui::Area::new(egui::Id::unique("comparar")).order(egui::Order::Foreground).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            ui.painter().rect(r, 0.0, *BG2, Stroke::new(1.0, accent), StrokeKind::Outside);
            let inner = r.shrink(14.0);
            let p = ui.painter().clone();
            p.text(inner.left_top() + vec2(0.0, 8.0), Align2::LEFT_CENTER, "Comparar y sincronizar", sans(14.0), *TEXT);
            if inner.width() > 720.0 {
                p.text(inner.right_top() + vec2(0.0, 8.0), Align2::RIGHT_CENTER, "Espacio: poner o quitar   ← →: hacia dónde   A y E: actualizar o espejo   F5: otra vez", sans(12.0), *DIM);
            }
            // Las dos carpetas, y hacia donde se va.
            let y = inner.top() + 38.0;
            let mid = inner.center().x;
            let half = inner.width() / 2.0 - 42.0;
            for (left, dir) in [(true, &c.a), (false, &c.b)] {
                let to = left != c.to_b;
                let b = if left { Rect::from_min_size(pos2(inner.left(), y - 13.0), vec2(half, 26.0)) } else { Rect::from_min_size(pos2(inner.right() - half, y - 13.0), vec2(half, 26.0)) };
                p.rect(b, 0.0, *BG, Stroke::new(1.0, if to { accent } else { *LINE }), StrokeKind::Inside);
                let tag = if to { "cambia" } else { "no se toca" };
                let g = p.text(pos2(b.right() - 8.0, y), Align2::RIGHT_CENTER, tag, sans(11.5), if to { accent } else { *DIM });
                let (_, cut) = line(&p, pos2(b.left() + 8.0, y), &dir.display().to_string(), sans(13.0), *TEXT, g.left() - b.left() - 18.0);
                if cut {
                    ui.interact(b, ui.scope_id().with(("ruta", left)), Sense::hover()).on_hover_text(dir.display().to_string());
                }
            }
            let at = Rect::from_center_size(pos2(mid, y), vec2(68.0, 36.0)).round();
            let turn = ui.interact(at, ui.scope_id().with("sentido"), Sense::click()).on_hover_text("Cambiar el sentido").on_hover_cursor(egui::CursorIcon::PointingHand);
            arrow(&p, at, c.to_b, turn.hovered());
            if turn.clicked() {
                c.to_b ^= true;
                c.stale = true;
            }
            let opts = Rect::from_min_max(pos2(inner.left(), y + 20.0), pos2(inner.right(), y + 44.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(opts).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (m, t, h) in [(false, "Solo actualizar", "Copia lo que falta y lo que es más nuevo. No borra nada ni pisa lo que es más nuevo en el destino"), (true, "Espejo", "El destino queda igual que el origen: además, sustituye todo lo distinto y borra lo que sobra")] {
                    if ui.selectable_label(c.mirror == m, t).on_hover_text(h).clicked() {
                        c.mirror = m;
                        c.stale = true;
                    }
                }
                ui.add_space(12.0);
                again |= ui.checkbox(&mut c.content, "Comparar el contenido").on_hover_text("Lee enteros los archivos que ocupan lo mismo, en vez de fiarse de la fecha. En un servidor hay que traerlos").changed();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for g in (0..5).rev() {
                        if c.sums[g].0 == 0 && !c.hide[g] {
                            continue;
                        }
                        let (t, color) = GROUPS[g];
                        let mut w = RichText::new(format!("{t} {}", c.sums[g].0)).size(12.5).color(if c.hide[g] { DIM.gamma_multiply(0.6) } else { **color });
                        if c.hide[g] {
                            w = w.strikethrough();
                        }
                        let b = ui.add(Button::new(w).fill(if c.hide[g] { *BG } else { *LINE }));
                        if b.on_hover_text(match (g < 3, c.hide[g]) {
                            (true, false) => "Pulsa para no hacerlo: se tacha y sale de la lista",
                            (true, true) => "Tachado: no se hace. Pulsa para volver a ponerlo",
                            _ => "Enseñar o esconder en la lista",
                        }).clicked() {
                            c.hide[g] ^= true;
                            c.stale = true;
                        }
                    }
                });
            });
            c.refresh();
            let foot = inner.with_min_y(inner.bottom() - 30.0);
            list(ui, c, Rect::from_min_max(pos2(inner.left(), opts.bottom() + 8.0), pos2(inner.right(), foot.top() - 6.0)), accent);
            ui.scope_builder(egui::UiBuilder::new().max_rect(foot).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                let todo = c.todo();
                let n: usize = todo.iter().map(|s| s.0).sum();
                let ok = n > 0 && c.ask.is_none();
                go |= ui.add_enabled(ok, Button::new(format!("{} (Ctrl+Intro)", goes(todo.map(|s| s.0)))).fill(if ok { accent.gamma_multiply(0.6) } else { *BG })).clicked();
                close |= ui.button("Cerrar (Esc)").clicked();
                ui.add_space(8.0);
                if let Some(Ok(r)) = &c.got {
                    let same = format!("{} {}", plural(r.same as usize, "archivo", "archivos"), if r.same == 1 { "igual" } else { "iguales" });
                    let bytes = todo[0].1 + todo[1].1;
                    let s = if n == 0 { same } else if bytes == 0 { format!("{} {}.  {same}", if n == 1 { "Cambia" } else { "Cambian" }, plural(n, "cosa", "cosas")) } else { format!("Se {} {}.  {same}", if n == 1 { "cambia 1 cosa y se copian" } else { "cambian" }, if n == 1 { size(bytes) } else { format!("{n} cosas y se copian {}", size(bytes)) }) };
                    ui.label(RichText::new(s).size(12.5).color(*DIM));
                }
            });
            go &= c.todo().iter().any(|s| s.0 > 0) && c.ask.is_none();
            if let (Some(sel), Some(v)) = (c.ask, &answers) {
                if let Some(n) = question(ui, inner, &c.warnings(), v, sel, accent) {
                    done = Some(n);
                }
            }
        });
        c.reveal = false;
        if close {
            self.compare = None;
        } else if again {
            self.compare_again();
        } else if let (Some(n), Some(v)) = (done, answers) {
            match (n, v.len()) {
                (0, _) => c.ask = None,
                (n, k) => self.compare_go(k == 2 || n == 2),
            }
        } else if go {
            let w = c.warnings();
            if w.is_empty() {
                self.compare_go(true);
            } else {
                // Lo que no se puede recuperar no se acepta de un Intro sin querer.
                c.ask = Some(if w.iter().any(|w| w.0) { 0 } else if matches!(c.todo().map(|s| s.0), [a, b, d] if d > 0 && a + b > 0) { 2 } else { 1 });
            }
        }
    }
}

/// Lo que dice el boton: «Sincronizar: copiar 3, borrar 12».
fn goes(n: [usize; 3]) -> String {
    let v: Vec<_> = ["copiar", "sustituir", "borrar"].iter().zip(n).filter(|x| x.1 > 0).map(|(t, n)| format!("{t} {n}")).collect();
    if v.is_empty() { "Sincronizar".into() } else { format!("Sincronizar: {}", v.join(", ")) }
}

/// Hacia donde se copia: una flecha que casi llena su boton.
fn arrow(p: &egui::Painter, r: Rect, right: bool, hot: bool) {
    p.rect_filled(r, 0.0, if hot { *GO_HOT } else { *GO });
    let c = r.center();
    let x = |d: f32| c.x + if right { d } else { -d };
    let (tip, neck, tail) = (x(27.0), x(6.0), x(-27.0));
    let white = Color32::WHITE;
    p.rect_filled(Rect::from_two_pos(pos2(tail, c.y - 5.0), pos2(neck, c.y + 5.0)), 0.0, white);
    p.add(egui::Shape::convex_polygon(vec![pos2(neck, c.y - 14.0), pos2(tip, c.y), pos2(neck, c.y + 14.0)], white, Stroke::NONE));
}

/// La pregunta, encima de la lista. Devuelve el boton pulsado.
pub fn question(ui: &mut egui::Ui, inner: Rect, w: &[(bool, String)], answers: &[&str], sel: usize, accent: Color32) -> Option<usize> {
    let p = ui.painter().clone();
    let width = (inner.width() - 40.0).min(660.0);
    let texts: Vec<_> = w.iter().map(|(bad, t)| p.layout(t.clone(), sans(13.5), if *bad { *RED } else { *TEXT }, width - 36.0)).collect();
    let h = texts.iter().map(|t| t.size().y + 10.0).sum::<f32>() + 66.0;
    let b = Rect::from_center_size(inner.center(), vec2(width, h)).round();
    // Lo de debajo no se puede pulsar mientras.
    ui.interact(inner, ui.scope_id().with("tapa"), Sense::click_and_drag());
    p.rect_filled(inner, 0.0, Color32::from_black_alpha(150));
    p.rect(b, 0.0, *BG2, Stroke::new(1.0, if w.iter().any(|w| w.0) { *RED } else { accent }), StrokeKind::Outside);
    let mut y = b.top() + 16.0;
    for t in texts {
        let step = t.size().y + 10.0;
        p.galley(pos2(b.left() + 18.0, y), t, *TEXT);
        y += step;
    }
    let mut got = None;
    let mut x = b.right() - 18.0;
    for (i, a) in answers.iter().enumerate().rev() {
        let g = p.layout_no_wrap(a.to_string(), sans(13.0), *TEXT);
        let r = Rect::from_min_max(pos2(x - g.size().x - 24.0, b.bottom() - 42.0), pos2(x, b.bottom() - 14.0));
        let resp = ui.interact(r, ui.scope_id().with(("respuesta", i)), Sense::click());
        p.rect(r, 0.0, if i == sel { accent.gamma_multiply(0.45) } else if resp.hovered() { *HOVER } else { *BG }, Stroke::new(1.0, if i == sel { accent } else { *LINE }), StrokeKind::Inside);
        p.galley(r.center() - g.size() / 2.0, g, *TEXT);
        if resp.clicked() {
            got = Some(i);
        }
        x = r.left() - 8.0;
    }
    got
}

fn list(ui: &mut egui::Ui, c: &mut Compare, r: Rect, accent: Color32) {
    let p = ui.painter().clone();
    p.rect(r, 0.0, *BG, Stroke::new(1.0, *LINE), StrokeKind::Inside);
    let say = |t: &str, color| line(&p, r.left_top() + vec2(14.0, 20.0), t, sans(13.0), color, r.width() - 28.0);
    match &c.got {
        None => {
            let (done, total) = (c.p.done.load(Relaxed), c.p.total.load(Relaxed));
            say(&format!("Comparando… {} mirados{}", plural(c.count.load(Relaxed) as usize, "elemento", "elementos"), if total > 0 { format!(", leídos {} de {}", size(done), size(total)) } else { String::new() }), *DIM);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        Some(Err(e)) => {
            say(&format!("No se puede comparar: {e}"), *RED);
            return;
        }
        Some(Ok(d)) if d.diffs.is_empty() => {
            say("Las dos carpetas son iguales", *TEXT);
            return;
        }
        Some(Ok(_)) if c.rows.is_empty() => {
            say("Todo está tachado: pulsa arriba en lo que quieras hacer o ver", *DIM);
            return;
        }
        _ => {}
    }
    // Las fechas, si caben.
    let mono = FontId::monospace(11.5);
    let dates = r.width() > 820.0;
    let sw = if dates { 208.0 } else { 76.0 };
    let aw = 104.0;
    let head = r.with_max_y(r.top() + 23.0);
    let end = r.right() - 14.0;
    // De derecha a izquierda: lo que hay en el derecho, lo que se hace, lo que hay en el izquierdo.
    let (xb, xa) = (end - sw, end - sw - aw);
    let xl = xa - sw;
    for (x, t) in [(r.left() + 36.0, "Nombre"), (xl, "Panel izquierdo"), (xa + 8.0, "Qué se hace"), (xb, "Panel derecho")] {
        line(&p, pos2(x, head.center().y), t, sans(12.0), *DIM, 120.0);
    }
    p.hline(r.x_range(), head.bottom(), Stroke::new(1.0, *LINE));
    let body = r.with_min_y(head.bottom() + 1.0).shrink2(vec2(1.0, 0.0));
    let mut toggled = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut sa = ScrollArea::vertical().id_salt("diferencias").auto_shrink(false);
        if c.reveal {
            // Solo lo justo para que se vea.
            let id = ui.make_persistent_id("comparar-off");
            let off: f32 = ui.data(|d| d.get_temp(id).unwrap_or(0.0));
            let top = c.cursor as f32 * ROW;
            sa = sa.vertical_scroll_offset(off.max(top + ROW - body.height()).min(top));
        }
        let out = sa.show_rows(ui, ROW, c.rows.len(), |ui, range| {
            for n in range {
                let i = c.rows[n];
                let d = &c.diffs()[i];
                let act = c.act(d);
                let on = c.on[i] && act != Act::Nothing;
                let (rr, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                let p = ui.painter().clone();
                let y = rr.center().y;
                let resp = ui.interact(rr, ui.scope_id().with(("fila", i)), Sense::click());
                if n == c.cursor {
                    p.rect_filled(rr, 0.0, accent.gamma_multiply(0.28));
                } else if resp.hovered() {
                    p.rect_filled(rr, 0.0, *HOVER);
                }
                if resp.clicked() {
                    toggled = Some((n, i));
                }
                if act != Act::Nothing {
                    let b = Rect::from_center_size(pos2(rr.left() + 18.0, y), vec2(14.0, 14.0));
                    p.rect(b, 0.0, if on { accent } else { *BG }, Stroke::new(1.0, if on { accent } else { *DIM }), StrokeKind::Inside);
                    if on {
                        p.add(egui::Shape::line(vec![b.center() + vec2(-3.5, 0.0), b.center() + vec2(-1.0, 3.0), b.center() + vec2(4.0, -3.0)], Stroke::new(1.6, Color32::WHITE)));
                    }
                }
                // Lo de la carpeta, mas apagado que el nombre.
                let (root, path) = if d.left.is_some() || d.right.is_none() { (&c.a, &d.a) } else { (&c.b, &d.b) };
                let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
                let folder = d.left.as_ref().or(d.right.as_ref()).is_some_and(|s| s.dir);
                let cut = rel.rfind(['/', '\\']).map_or(0, |i| i + 1);
                let mut job = egui::text::LayoutJob::default();
                let color = if on { *TEXT } else { *DIM };
                job.append(&rel[..cut], 0.0, egui::TextFormat::simple(sans(13.0), *DIM));
                job.append(&format!("{}{}", &rel[cut..], if folder { "/" } else { "" }), 0.0, egui::TextFormat::simple(sans(13.0), color));
                job.wrap = egui::text::TextWrapping { max_width: (xl - rr.left() - 46.0).max(40.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
                let g = p.layout_job(job);
                let short = g.elided;
                p.galley(pos2(rr.left() + 35.0, (y - g.size().y / 2.0).round()), g, *TEXT);
                let newer = |left: bool| d.state == if left { State::NewerA } else { State::NewerB };
                for (x, s, left) in [(xl, &d.left, true), (xb, &d.right, false)] {
                    let Some(s) = s else { continue };
                    if s.dir {
                        continue;
                    }
                    p.text(pos2(x + 62.0, y), Align2::RIGHT_CENTER, size(s.size), mono.clone(), *DIM);
                    if dates {
                        p.text(pos2(x + 74.0, y), Align2::LEFT_CENTER, date(s.modified), mono.clone(), if newer(left) { *TEXT } else { *DIM });
                    }
                }
                let side = |t: &str| if c.to_b { format!("{t} →") } else { format!("← {t}") };
                let (t, color) = match act {
                    Act::New => (side("Copiar"), *GREEN),
                    Act::Replace => (side("Sustituir"), *AMBER),
                    Act::Remove => ("Borrar".into(), *RED),
                    Act::Nothing if matches!(d.state, State::Skip(_)) => ("No se toca".into(), *DIM),
                    Act::Nothing => ("Se queda".into(), *DIM),
                };
                line(&p, pos2(xa + 8.0, y), &t, sans(12.5), if on || act == Act::Nothing { color } else { DIM.gamma_multiply(0.6) }, aw - 8.0);
                let why = match &d.state {
                    State::Skip(e) => Some(e.clone()),
                    State::NewerA => Some("Es más nuevo en el panel izquierdo".into()),
                    State::NewerB => Some("Es más nuevo en el panel derecho".into()),
                    State::Other => Some("Es distinto, y la fecha no dice cuál es más nuevo".into()),
                    _ => None,
                };
                if short || why.is_some() {
                    resp.on_hover_text(match (short, why) {
                        (true, Some(w)) => format!("{rel}\n{w}"),
                        (true, None) => rel.to_string(),
                        (_, w) => w.unwrap(),
                    });
                }
            }
        });
        let id = ui.make_persistent_id("comparar-off");
        ui.data_mut(|d| d.insert_temp(id, out.state.clamped_offset().y));
    });
    if let Some((n, i)) = toggled {
        c.cursor = n;
        c.toggle(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(p: &str, dir: bool, state: State) -> Diff {
        let s = Some(Side { dir, link: false, size: 10, modified: None });
        let (left, right) = match state {
            State::OnlyA => (s, None),
            State::OnlyB => (None, s),
            _ => (s.clone(), s),
        };
        Diff { a: Path::new("/a").join(p), b: Path::new("/b").join(p), left, right, state }
    }
    fn some() -> Compare {
        let diffs = vec![d("n", true, State::OnlyA), d("n/x", false, State::OnlyA), d("s", true, State::OnlyB), d("s/y", false, State::OnlyB), d("v", false, State::NewerB), d("z", false, State::Skip("x".into()))];
        Compare {
            id: 1, a: "/a".into(), b: "/b".into(), to_b: true, mirror: true, content: false, on: vec![true; diffs.len()], got: Some(Ok(Report { diffs, same: 3, empty: [false; 2] })), hide: [false; 5], rows: Vec::new(), sums: Default::default(),
            stale: true, cursor: 0, reveal: false, ask: None, p: Arc::default(), count: Arc::default(),
        }
    }
    #[test]
    fn cuentas_y_avisos() {
        let mut c = some();
        c.refresh();
        assert_eq!(c.sums.map(|s| s.0), [2, 1, 2, 0, 1]);
        assert_eq!(c.warnings().iter().map(|w| w.0).collect::<Vec<_>>(), [false, false]);
        // En un servidor, lo borrado y lo sustituido no vuelve.
        c.b = "ftp://nas/b".into();
        assert_eq!(c.warnings().iter().map(|w| w.0).collect::<Vec<_>>(), [true, true, true]);
        (c.mirror, c.stale) = (false, true);
        c.refresh();
        assert_eq!((c.sums.map(|s| s.0), c.warnings().len()), ([2, 0, 0, 3, 1], 0));
        (c.to_b, c.stale) = (false, true);
        c.refresh();
        assert_eq!(c.sums.map(|s| s.0), [2, 1, 0, 2, 1]);
    }
    #[test]
    fn elegir_por_carpetas() {
        let mut c = some();
        c.toggle(0);
        assert_eq!(c.on, [false, false, true, true, true, true]);
        // Lo que se salva de borrar salva a su carpeta.
        c.toggle(3);
        assert_eq!(c.on, [false, false, false, false, true, true]);
        c.toggle(3);
        assert_eq!(c.on, [false, false, true, true, true, true]);
        c.toggle(5);
        assert_eq!(c.on, [false, false, true, true, true, true]);
        (c.hide[2], c.stale) = (true, true);
        c.refresh();
        assert_eq!(c.rows, [0, 1, 4, 5]);
    }
    #[test]
    fn lo_tachado_no_se_hace() {
        let mut c = some();
        c.b = "ftp://nas/b".into();
        let does = |c: &Compare| (0..6).filter(|i| c.does(*i)).collect::<Vec<_>>();
        c.refresh();
        assert_eq!(goes(c.todo().map(|s| s.0)), "Sincronizar: copiar 2, sustituir 1, borrar 2");
        // Solo los borrados: ni se copia ni se sustituye, y se avisa de lo que no llega.
        (c.hide, c.stale) = ([true, true, false, false, false], true);
        c.refresh();
        assert_eq!((does(&c), goes(c.todo().map(|s| s.0))), (vec![2, 3, 5], "Sincronizar: borrar 2".into()));
        assert!(c.warnings().len() == 2 && c.warnings()[1].1.starts_with("«Copiar» está tachado: 2 cosas le faltan"));
        // Sin borrar ni sustituir no hay nada que preguntar.
        (c.hide, c.stale) = ([false, true, true, false, false], true);
        c.refresh();
        assert_eq!((does(&c), c.warnings().len()), (vec![0, 1, 5], 0));
    }
}
