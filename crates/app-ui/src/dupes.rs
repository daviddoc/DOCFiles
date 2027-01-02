//! La ventana de los archivos duplicados: donde se busca, por donde va, y los grupos con lo que se queda y lo que sobra.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Instant;

use core_ops::{no_trash, Hunt, Spare, Task, Twin, Twins, Watch};
use core_search::Filter;
use core_vfs::Entry;
use egui::{self, pos2, vec2, Align, Align2, Button, Color32, ComboBox, FontId, Key, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, UiBuilder};

use crate::app::{plural, App, Cmd, Msg};
use crate::ink::{AMBER, RED};
use crate::sync::question;
use crate::tab::name_of;
use crate::view::{date, line, sans, size, BG, BG2, DIM, HOVER, LINE, TEXT};

const ROW: f32 = 24.0;
/// Buscando algo entre los grupos.
const FIND: &str = "duplicados-filtro";

enum Now {
    Ready,
    Busy,
    Got(Twins),
    Bad(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Line {
    Head(usize),
    File(usize, usize),
}

#[derive(Clone, Copy)]
enum Mark {
    Oldest,
    Newest,
    Side(bool),
    None,
}

pub struct Dupes {
    id: u64,
    a: PathBuf,
    b: Option<PathBuf>,
    deep: bool,
    inside: bool,
    now: Now,
    /// Lo que sobra, como los grupos.
    on: Vec<Vec<bool>>,
    text: String,
    rows: Vec<Line>,
    /// De lo que se ve: cuantos se van y lo que ocupan, y lo que sobra en total.
    out: (usize, u64),
    extra: (usize, u64),
    stale: bool,
    cursor: usize,
    reveal: bool,
    look: bool,
    ask: Option<usize>,
    say: Option<&'static str>,
    w: Arc<Watch>,
    /// Cuando se empezo a leer.
    since: Option<Instant>,
    /// Se ha ido a ver una carpeta: al volver a la ventana, sigue como estaba.
    back: bool,
    /// Se ha quitado algo de lo encontrado.
    cleaned: bool,
}

impl Drop for Dupes {
    fn drop(&mut self) {
        self.w.p.cancel.store(true, Relaxed);
    }
}

impl Dupes {
    fn new(a: PathBuf, b: Option<PathBuf>) -> Self {
        Self {
            id: 0, a, b, deep: true, inside: false, now: Now::Ready, on: Vec::new(), text: String::new(), rows: Vec::new(), out: (0, 0), extra: (0, 0), stale: true, cursor: 0, reveal: false, look: false, ask: None, say: None,
            w: Arc::default(), since: None, back: false, cleaned: false,
        }
    }
    fn groups(&self) -> &[Vec<Twin>] {
        if let Now::Got(t) = &self.now { &t.groups } else { &[] }
    }
    fn root(&self, t: &Twin) -> &Path {
        self.b.as_deref().filter(|_| t.second).unwrap_or(&self.a)
    }

    fn refresh(&mut self) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let at = self.rows.get(self.cursor).copied();
        let f = Filter::new(&self.text);
        let (mut rows, mut out, mut extra) = (Vec::new(), (0, 0), (0, 0));
        for (g, v) in self.groups().iter().enumerate() {
            let fits = |t: &Twin| f.takes(&Entry { name: name_of(&t.path).into(), dir: false, link: false, size: t.side.size, modified: t.side.modified, taken: None });
            if !f.is_empty() && !v.iter().any(fits) {
                continue;
            }
            rows.push(Line::Head(g));
            rows.extend((0..v.len()).map(|i| Line::File(g, i)));
            let (n, one) = (self.on[g].iter().filter(|x| **x).count(), v[0].side.size);
            out = (out.0 + n, out.1 + one * n as u64);
            extra = (extra.0 + v.len() - 1, extra.1 + one * (v.len() as u64 - 1));
        }
        (self.rows, self.out, self.extra) = (rows, out, extra);
        self.cursor = at.and_then(|l| self.rows.iter().position(|r| *r == l)).unwrap_or(self.cursor).min(self.rows.len().saturating_sub(1));
        self.step(0);
    }

    /// Mueve el cursor, que solo se para en los archivos.
    fn step(&mut self, by: isize) {
        let last = self.rows.len().saturating_sub(1);
        let was = self.cursor;
        self.cursor = self.cursor.saturating_add_signed(by).min(last);
        if let Some(Line::Head(_)) = self.rows.get(self.cursor) {
            self.cursor = if by < 0 && self.cursor > 0 { self.cursor - 1 } else { self.cursor + 1 };
        }
        self.reveal |= self.cursor != was;
    }
    fn under(&self) -> Option<&Twin> {
        if let Line::File(g, i) = *self.rows.get(self.cursor)? { self.groups().get(g)?.get(i) } else { None }
    }
    pub fn preview(&self) -> Option<PathBuf> {
        self.under().filter(|_| self.look).map(|t| t.path.clone())
    }

    fn toggle(&mut self, g: usize, i: usize) {
        self.say = None;
        let v = &mut self.on[g];
        if !v[i] && v.iter().filter(|x| !**x).count() < 2 {
            self.say = Some("De cada grupo tiene que quedarse al menos una copia");
            return;
        }
        v[i] ^= true;
        self.stale = true;
    }

    /// Marca de una vez en los grupos que se ven.
    fn mark(&mut self, m: Mark) {
        let seen: Vec<usize> = self.rows.iter().filter_map(|r| if let Line::Head(g) = r { Some(*g) } else { None }).collect();
        for g in seen {
            let on = marks(&self.groups()[g], m);
            // Sin ninguna en ese lado, no se sabe cual dejar: ese grupo se queda como estaba.
            if let Some(on) = on {
                self.on[g] = on;
            }
        }
        (self.say, self.stale) = (None, true);
    }

    /// Lo que se va a quitar de lo que se ve, con lo que se queda.
    fn spare(&self) -> Vec<Spare> {
        let one = |t: &Twin| (t.path.clone(), t.side.clone());
        self.rows.iter().filter_map(|r| if let Line::Head(g) = r { Some(*g) } else { None }).filter_map(|g| {
            let (v, on) = (&self.groups()[g], &self.on[g]);
            let pick = |x: bool| v.iter().zip(on).filter(|t| *t.1 == x).map(|t| one(t.0)).collect::<Vec<_>>();
            Some((pick(false), pick(true))).filter(|s| !s.0.is_empty() && !s.1.is_empty())
        }).collect()
    }

    /// Fuera lo que ya se ha mandado quitar.
    fn drop_spared(&mut self) {
        let seen: Vec<usize> = self.rows.iter().filter_map(|r| if let Line::Head(g) = r { Some(*g) } else { None }).collect();
        let Now::Got(t) = &mut self.now else { return };
        for g in seen {
            let mut on = self.on[g].iter();
            t.groups[g].retain(|_| !on.next().unwrap());
            self.on[g].retain(|x| !x);
        }
        // Los que ya no sirven: uno solo o, buscando en las dos, los que quedan en una.
        let both = self.b.is_some() && !self.inside;
        let mut left = t.groups.iter().map(|g| g.len() > 1 && (!both || g.iter().any(|t| t.second) && g.iter().any(|t| !t.second))).collect::<Vec<_>>().into_iter();
        let mut also = left.clone();
        t.groups.retain(|_| left.next().unwrap());
        self.on.retain(|_| also.next().unwrap());
        self.stale = true;
    }

    fn warnings(&self) -> Vec<(bool, String)> {
        let v = self.spare();
        let gone = v.iter().flat_map(|g| &g.1).filter(|x| no_trash(&x.0)).count();
        let n = self.out.0;
        let mut w = vec![if gone == 0 {
            (false, format!("{} ({}) {} a la papelera. De cada grupo se queda al menos una copia.", plural(n, "archivo", "archivos"), size(self.out.1), if n == 1 { "va" } else { "van" }))
        } else if gone == n {
            (true, format!("{} ({}) se {} del todo. Ahí no hay papelera: no se {} recuperar.", plural(n, "archivo", "archivos"), size(self.out.1), if n == 1 { "borra" } else { "borran" }, if n == 1 { "podrá" } else { "podrán" }))
        } else {
            (true, format!("{} ({}). Los que están en un servidor ({gone}) se borran del todo y no se podrán recuperar. Los demás van a la papelera.", plural(n, "archivo", "archivos"), size(self.out.1)))
        }];
        // El mismo archivo por dos direcciones del mismo servidor parece una copia, y no lo es.
        if gone > 0 && self.b.as_ref().is_some_and(|b| no_trash(b) && no_trash(&self.a)) {
            w.push((true, "Comprueba que las dos pestañas no llevan a la misma carpeta por dos caminos (por ejemplo, el nombre del equipo y su dirección). Si fuera así, se perdería el archivo.".into()));
        }
        w
    }
}

fn marks(v: &[Twin], m: Mark) -> Option<Vec<bool>> {
    let by = |new: bool| {
        // Sin fecha, no se sabe.
        let mut best: Option<usize> = None;
        for (i, t) in v.iter().enumerate() {
            let d = t.side.modified?;
            if best.is_none_or(|b| { let o = v[b].side.modified.unwrap(); if new { d > o } else { d < o } }) {
                best = Some(i);
            }
        }
        Some((0..v.len()).map(|i| Some(i) != best).collect::<Vec<_>>())
    };
    match m {
        Mark::Oldest => by(false),
        Mark::Newest => by(true),
        Mark::Side(s) => v.iter().any(|t| t.second == s).then(|| v.iter().map(|t| t.second != s).collect()),
        Mark::None => Some(vec![false; v.len()]),
    }
}

/// Con sus puntos.
fn num(n: usize) -> String {
    plural(n, "", "").trim_end().into()
}

/// Lo que falta, para leerlo de un vistazo.
fn left(secs: f64) -> String {
    match secs as u64 {
        0..=9 => "unos segundos".into(),
        s @ 10..=59 => format!("unos {} s", s.div_ceil(10) * 10),
        s @ 60..=5399 => format!("unos {} min", s.div_ceil(60)),
        s => format!("unas {} h", (s + 1800) / 3600),
    }
}

impl App {
    /// Una de sus carpetas estaba en algo que ya no esta.
    pub fn dupes_gone(&mut self, gone: impl Fn(&Path) -> bool) {
        let bad = |d: &Dupes| gone(&d.a) || d.b.as_deref().is_some_and(&gone);
        if self.dupes.as_ref().is_some_and(bad) {
            self.dupes = None;
        }
        if self.dupes_kept.as_ref().is_some_and(bad) {
            self.dupes_kept = None;
        }
    }

    /// Las carpetas de las pestañas abiertas, sin repetir. Primero la que se esta viendo.
    fn open_dirs(&mut self) -> Vec<PathBuf> {
        let mut v = vec![self.tab().dir().to_path_buf()];
        let split = self.layout.is_split();
        if split {
            v.push(self.layout.group(1 - self.focus).tab().dir().to_path_buf());
        }
        for g in self.layout.groups() {
            v.extend(g.tabs.iter().map(|t| t.dir().to_path_buf()));
        }
        let mut seen = std::collections::HashSet::new();
        v.retain(|d| !core_remote::arch::is_arch(d) && seen.insert(d.clone()));
        v
    }

    pub fn dupes(&mut self) {
        self.quick = false;
        if let Some(mut d) = self.dupes_kept.take().filter(|d| d.back) {
            d.back = false;
            self.dupes = Some(d);
            return;
        }
        let here = self.tab().dir().to_path_buf();
        if core_remote::arch::is_arch(&here) {
            return self.note(format!("«{}» está dentro de un archivo comprimido: ahí no se buscan duplicados", name_of(&here)));
        }
        let b = self.layout.is_split().then(|| self.layout.group(1 - self.focus).tab().dir().to_path_buf()).filter(|b| *b != here && !core_remote::arch::is_arch(b));
        self.dupes = Some(Dupes::new(here, b));
    }

    fn dupes_go(&mut self) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let hidden = self.loader.view.hidden;
        let Some(d) = &mut self.dupes else { return };
        d.w.p.cancel.store(true, Relaxed);
        (d.id, d.now, d.w, d.since, d.ask, d.say, d.stale) = (NEXT.fetch_add(1, Relaxed), Now::Busy, Arc::default(), None, None, None, true);
        d.on.clear();
        d.cleaned = false;
        let hunt = Hunt { dirs: std::iter::once(d.a.clone()).chain(d.b.clone()).collect(), deep: d.deep, inside: d.inside, hidden };
        let (id, w, tx, ctx) = (d.id, d.w.clone(), self.tx.clone(), self.ctx.clone());
        let going = self.dock.as_ref().map(|d| d.begin(crate::dock::Other::Hunt(w.clone())));
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| core_ops::twins(&hunt, &w))).unwrap_or_else(|_| Err(std::io::Error::other("ha fallado al leer"))).map_err(|e| core_ops::explain(&e));
            if let Some(mut g) = going {
                g.bad = r.is_err();
            }
            if !w.p.cancel.load(Relaxed) {
                let _ = tx.send(Msg::Dupes(id, r));
                ctx.request_repaint();
            }
        });
    }

    pub fn dupes_found(&mut self, id: u64, r: Result<Twins, String>) {
        // Mientras se busca se puede haber ido a otra parte.
        let Some(d) = self.dupes.as_mut().filter(|d| d.id == id) else { return };
        d.on = r.as_ref().map_or(Vec::new(), |t| t.groups.iter().map(|g| vec![false; g.len()]).collect());
        d.now = match r {
            Ok(t) => Now::Got(t),
            Err(e) => Now::Bad(e),
        };
        (d.rows, d.cursor, d.stale, d.reveal) = (Vec::new(), 0, true, true);
    }

    pub fn dupes_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        if self.dupes.is_none() {
            return;
        }
        let accent = self.cfg.accent;
        let tabs = self.open_dirs();
        let filter = egui::Id::unique(FIND);
        let mut d = self.dupes.take().unwrap();
        // El teclado es de la ventana, salvo escribiendo en el filtro.
        let typing = ui.memory(|m| m.focused()) == Some(filter);
        let popup = egui::Popup::is_any_open(ui.ctx());
        ui.memory_mut(|m| if let Some(f) = m.focused().filter(|f| *f != filter && !popup) { m.surrender_focus(f) });
        let (mut close, mut go, mut stop, mut wipe) = (false, false, false, false);
        // Del filtro se sale despues de dibujarlo: en el mismo fotograma puede haber letras delante.
        let mut leave = false;
        let (mut done, mut show) = (None, None);
        d.refresh();
        let got = !d.groups().is_empty();
        let page = (((main.height() - 260.0) / ROW) as isize).max(1);
        let keys: Vec<(Key, bool, bool)> = ui.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Key { key, pressed: true, modifiers, .. } = e { Some((*key, modifiers.ctrl || modifiers.command, modifiers.shift)) } else { None }).collect());
        const ANSWERS: [&str; 2] = ["Volver", "Quitar los marcados"];
        for (k, ctrl, shift) in keys {
            if popup {
                break;
            }
            if let Some(n) = d.ask {
                match k {
                    Key::ArrowLeft | Key::ArrowRight | Key::Tab => d.ask = Some(1 - n),
                    Key::Enter if !ctrl => done = Some(n),
                    Key::Escape => d.ask = None,
                    _ => {}
                }
                continue;
            }
            if typing {
                if matches!(k, Key::Escape | Key::Enter | Key::ArrowDown | Key::Tab) {
                    leave = true;
                }
                continue;
            }
            match k {
                Key::Escape if d.look => d.look = false,
                Key::Escape if matches!(d.now, Now::Busy) => stop = true,
                Key::Escape => close = true,
                Key::F5 => go = true,
                Key::Enter if ctrl => wipe = true,
                Key::Enter if !got => go |= !matches!(d.now, Now::Busy),
                Key::Enter | Key::Insert => {
                    if let Some(Line::File(g, i)) = d.rows.get(d.cursor).copied() {
                        d.toggle(g, i);
                    }
                }
                Key::Space if shift => d.look ^= got,
                Key::Space => {
                    if let Some(Line::File(g, i)) = d.rows.get(d.cursor).copied() {
                        d.toggle(g, i);
                        d.step(1);
                    }
                }
                Key::ArrowUp => d.step(-1),
                Key::ArrowDown => d.step(1),
                Key::PageUp => d.step(-page),
                Key::PageDown => d.step(page),
                Key::Home => d.step(isize::MIN / 2),
                Key::End => d.step(isize::MAX / 2),
                _ => {}
            }
            d.refresh();
        }
        // Escribir filtra, como en las listas. La barra solo lleva al filtro, y el espacio es de las marcas.
        if got && !typing && !popup && d.ask.is_none() {
            let new = ui.input_mut(|i| {
                let mut t = String::new();
                i.events.retain(|e| if let egui::Event::Text(x) = e { t += x; false } else { true });
                t
            });
            let add = new.trim();
            if !add.is_empty() {
                d.text += add.strip_prefix('/').unwrap_or(add);
                d.stale = true;
                let mut st = TextEdit::load_state(ui.ctx(), filter).unwrap_or_default();
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(d.text.chars().count()))));
                st.store(ui.ctx(), filter);
                ui.memory_mut(|m| m.request_focus(filter));
            }
        }
        let r = Rect::from_center_size(main.center(), vec2((main.width() - 40.0).min(1180.0), main.height() - 30.0)).round();
        egui::Area::new(egui::Id::unique("duplicados")).order(egui::Order::Foreground).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            ui.painter().rect(r, 0.0, *BG2, Stroke::new(1.0, accent), StrokeKind::Outside);
            let inner = r.shrink(14.0);
            let p = ui.painter().clone();
            p.text(inner.left_top() + vec2(0.0, 8.0), Align2::LEFT_CENTER, "Archivos duplicados", sans(14.0), *TEXT);
            if inner.width() > 720.0 {
                let t = if got { "Espacio o Intro: marcar   Mayús+Espacio: vista previa   Escribe para filtrar   F5: otra vez" } else if matches!(d.now, Now::Busy) { "Esc: cancelar" } else { "Intro: buscar   Esc: cerrar" };
                p.text(inner.right_top() + vec2(0.0, 8.0), Align2::RIGHT_CENTER, t, sans(12.0), *DIM);
            }
            let busy = matches!(d.now, Now::Busy);
            let mut again = false;
            // Donde.
            let y = inner.top() + 38.0;
            let half = inner.width() / 2.0 - 8.0;
            let mut pick = |ui: &mut egui::Ui, first: bool, d: &mut Dupes| {
                let x = if first { inner.left() } else { inner.right() - half };
                let area = Rect::from_min_size(pos2(x, y - 13.0), vec2(half, 26.0));
                ui.scope_builder(UiBuilder::new().max_rect(area).layout(Layout::left_to_right(Align::Center)).id_salt(first), |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        let now = if first { d.a.display().to_string() } else { d.b.as_ref().map_or("Solo en esa carpeta".into(), |b| b.display().to_string()) };
                        ui.label(RichText::new(if first { "Buscar en" } else { "y en" }).size(12.5).color(*DIM));
                        let w = ui.available_width() - 4.0;
                        ComboBox::from_id_salt(("donde", first)).width(w).truncate().selected_text(now).show_ui(ui, |ui| {
                            if !first && ui.selectable_label(d.b.is_none(), "Solo en esa carpeta").clicked() {
                                again |= d.b.take().is_some();
                            }
                            let other = if first { d.b.clone() } else { Some(d.a.clone()) };
                            for t in tabs.iter().filter(|t| other.as_ref() != Some(t)) {
                                let on = if first { d.a == *t } else { d.b.as_ref() == Some(t) };
                                if ui.selectable_label(on, t.display().to_string()).clicked() && !on {
                                    if first { d.a = t.clone() } else { d.b = Some(t.clone()) }
                                    again = true;
                                }
                            }
                            if tabs.len() < 2 {
                                ui.label(RichText::new("Para buscar en dos, abre la otra en una pestaña").size(12.5).color(*DIM));
                            }
                        });
                    });
                });
            };
            pick(ui, true, &mut d);
            pick(ui, false, &mut d);
            let opts = Rect::from_min_max(pos2(inner.left(), y + 20.0), pos2(inner.right(), y + 44.0));
            ui.scope_builder(UiBuilder::new().max_rect(opts).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add_enabled_ui(!busy, |ui| {
                    again |= ui.checkbox(&mut d.deep, "Con las subcarpetas").changed();
                    if d.b.is_some() {
                        again |= ui.checkbox(&mut d.inside, "También los repetidos dentro de cada una").on_hover_text("Sin marcar, salen solo los que están en las dos").changed();
                    }
                });
                if got {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let hint = RichText::new("Filtrar: >10mb  :foto  informe").color(DIM.gamma_multiply(0.8));
                        if ui.add(TextEdit::singleline(&mut d.text).id(filter).desired_width(230.0).hint_text(hint)).changed() {
                            d.stale = true;
                        }
                        ui.menu_button("Marcar…", |ui| {
                            let mut m = None;
                            for (t, k) in [("Dejar el más antiguo de cada grupo", Mark::Oldest), ("Dejar el más reciente de cada grupo", Mark::Newest)] {
                                if ui.button(t).clicked() {
                                    m = Some(k);
                                }
                            }
                            if let Some(b) = &d.b {
                                for (s, dir) in [(false, &d.a), (true, b)] {
                                    if ui.button(format!("Dejar los de {}", dir.display())).clicked() {
                                        m = Some(Mark::Side(s));
                                    }
                                }
                            }
                            ui.separator();
                            if ui.button("Quitar todas las marcas").clicked() {
                                m = Some(Mark::None);
                            }
                            if let Some(m) = m {
                                d.mark(m);
                                ui.close();
                            }
                        });
                    });
                }
            });
            if again {
                // Lo encontrado ya no es de lo que se pide.
                (d.now, d.stale) = (Now::Ready, true);
                d.on.clear();
            }
            d.refresh();
            let foot = inner.with_min_y(inner.bottom() - 30.0);
            let mut body = Rect::from_min_max(pos2(inner.left(), opts.bottom() + 8.0), pos2(inner.right(), foot.top() - 6.0));
            if d.look && d.preview().is_some() && body.width() > 560.0 {
                let right = body.with_min_x((body.left() + body.width() * 0.6).round());
                body.max.x = right.left() - 6.0;
                p.rect(right, 0.0, *BG, Stroke::new(1.0, *LINE), StrokeKind::Inside);
                self.look.draw(ui, right.shrink(1.0), "duplicados", accent);
            }
            show = list(ui, &mut d, body, accent);
            ui.scope_builder(UiBuilder::new().max_rect(foot).layout(Layout::left_to_right(Align::Center)), |ui| {
                match &d.now {
                    Now::Busy => stop |= ui.button("Cancelar la búsqueda (Esc)").clicked(),
                    Now::Got(t) if !t.groups.is_empty() => {
                        let ok = d.out.0 > 0 && d.ask.is_none();
                        wipe |= ui.add_enabled(ok, Button::new("Quitar los marcados (Ctrl+Intro)").fill(if ok { accent.gamma_multiply(0.6) } else { *BG })).clicked();
                        go |= ui.button("Buscar otra vez").clicked();
                    }
                    _ => go |= ui.add(Button::new("Buscar (Intro)").fill(accent.gamma_multiply(0.6))).clicked(),
                }
                close |= ui.button(if busy { "Cerrar" } else { "Cerrar (Esc)" }).clicked();
                ui.add_space(8.0);
                if let Some(s) = d.say {
                    ui.label(RichText::new(s).size(12.5).color(*AMBER));
                } else if let (Now::Got(t), true) = (&d.now, got || !matches!(&d.now, Now::Got(t) if t.failed.is_empty() && t.cloud == 0)) {
                    let mut s = if d.out.0 > 0 {
                        format!("{} de {}: {}", plural(d.out.0, "marcado", "marcados"), plural(d.extra.0, "de más", "de más"), size(d.out.1))
                    } else if got {
                        format!("{} de más, que ocupan {}", num(d.extra.0), size(d.extra.1))
                    } else {
                        String::new()
                    };
                    if t.cloud > 0 {
                        s += &format!("{}Sin mirar {}, que {} solo en la nube", if got { ".  " } else { "" }, plural(t.cloud as usize, "archivo", "archivos"), if t.cloud == 1 { "está" } else { "están" });
                    }
                    ui.label(RichText::new(s).size(12.5).color(*DIM));
                    if !t.failed.is_empty() {
                        let n = t.failed.len();
                        let more = if n > 12 { format!("\n… y {} más", n - 12) } else { String::new() };
                        ui.label(RichText::new(format!("{} sin poder leer", n)).size(12.5).color(*AMBER)).on_hover_text(t.failed.iter().take(12).cloned().collect::<Vec<_>>().join("\n") + &more);
                    }
                }
            });
            if let Some(sel) = d.ask {
                if let Some(n) = question(ui, inner, &d.warnings(), &ANSWERS, sel, accent) {
                    done = Some(n);
                }
            }
        });
        d.reveal = false;
        if leave {
            ui.memory_mut(|m| m.surrender_focus(filter));
        }
        if let Some(path) = show {
            d.back = true;
            self.dupes_kept = Some(d);
            self.note(format!("Los duplicados siguen ahí: vuelve a ellos {}", match self.cfg.key_text(crate::config::Action::Dupes) { k if k.is_empty() => "con su botón o desde las órdenes".into(), k => format!("con {k}") }));
            self.cmds.push(Cmd::Visit { side: self.focus, path, dir: false, show: true });
            return;
        }
        if close {
            drop(d);
            core_search::give_back();
            return;
        }
        if stop {
            d.w.p.cancel.store(true, Relaxed);
            (d.now, d.stale) = (Now::Ready, true);
        }
        match done {
            Some(0) => d.ask = None,
            Some(_) => {
                let id = self.queue.send(Task::Spare(d.spare()));
                self.act_show(id);
                d.ask = None;
                d.drop_spared();
                d.cleaned = true;
            }
            None if wipe && d.out.0 > 0 && d.ask.is_none() => {
                // Lo que no se puede recuperar no se acepta de un Intro sin querer.
                d.ask = Some(usize::from(!d.warnings().iter().any(|w| w.0)));
            }
            None => {}
        }
        self.dupes = Some(d);
        if go {
            self.dupes_go();
        }
    }
}

/// Por donde va la busqueda.
fn progress(ui: &mut egui::Ui, d: &mut Dupes, r: Rect, accent: Color32) {
    let p = ui.painter().clone();
    let w = &d.w;
    let files = plural(w.files.load(Relaxed) as usize, "archivo", "archivos");
    let (done, total) = (w.p.done.load(Relaxed), w.p.total.load(Relaxed));
    let (title, part, more) = match w.stage.load(Relaxed) {
        0 => ("1 de 3: recorriendo las carpetas", None, format!("{files} hasta ahora")),
        1 => {
            let (a, b) = (w.step.load(Relaxed), w.steps.load(Relaxed));
            ("2 de 3: descartando los que no pueden ser iguales", Some(a as f32 / b.max(1) as f32), format!("{} de {}, con el mismo tamaño que otro", num(a as usize), num(b as usize)))
        }
        _ => {
            let since = *d.since.get_or_insert_with(Instant::now);
            let secs = since.elapsed().as_secs_f64();
            let rate = done as f64 / secs.max(0.1);
            let eta = if secs > 1.5 && done > 0 { format!(", a {}/s. Faltan {}", size(rate as u64), left(total.saturating_sub(done) as f64 / rate)) } else { String::new() };
            ("3 de 3: leyendo los que pueden ser iguales", Some(done as f32 / total.max(1) as f32), format!("{} de {}{eta}", size(done), size(total)))
        }
    };
    let (x, y) = (r.left() + 24.0, r.top() + 34.0);
    line(&p, pos2(x, y), title, sans(13.5), *TEXT, r.width() - 48.0);
    let bar = Rect::from_min_size(pos2(x, y + 18.0), vec2((r.width() - 48.0).min(520.0), 6.0));
    p.rect_filled(bar, 0.0, *LINE);
    match part {
        Some(f) => {
            p.rect_filled(bar.with_max_x(bar.left() + bar.width() * f.clamp(0.0, 1.0)), 0.0, accent);
            p.text(pos2(bar.right() + 10.0, bar.center().y), Align2::LEFT_CENTER, format!("{} %", (f.clamp(0.0, 1.0) * 100.0) as u32), sans(12.5), *DIM);
        }
        None => {
            // Aun no se sabe cuantos hay: un trozo que va y viene.
            let t = (ui.input(|i| i.time) * 0.6).rem_euclid(2.0) as f32;
            let at = bar.left() + bar.width() * 0.75 * if t > 1.0 { 2.0 - t } else { t };
            p.rect_filled(Rect::from_min_size(pos2(at, bar.top()), vec2(bar.width() * 0.25, bar.height())), 0.0, accent);
        }
    }
    line(&p, pos2(x, bar.bottom() + 18.0), &more, sans(12.5), *DIM, r.width() - 48.0);
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(if part.is_none() { 33 } else { 100 }));
}

/// Devuelve el que se quiere ver en su carpeta.
fn list(ui: &mut egui::Ui, d: &mut Dupes, r: Rect, accent: Color32) -> Option<PathBuf> {
    let p = ui.painter().clone();
    p.rect(r, 0.0, *BG, Stroke::new(1.0, *LINE), StrokeKind::Inside);
    let say = |n: usize, t: &str, color| {
        line(&p, r.left_top() + vec2(14.0, 20.0 + 22.0 * n as f32), t, sans(13.0), color, r.width() - 28.0);
    };
    match &d.now {
        Now::Ready => {
            say(0, if d.b.is_some() { "Busca los archivos que tienen exactamente lo mismo dentro, aunque se llamen distinto." } else { "Busca los archivos de esta carpeta que tienen exactamente lo mismo dentro, aunque se llamen distinto." }, *TEXT);
            say(1, "No cambia nada: al terminar, tú marcas los que sobran.", *DIM);
            if no_trash(&d.a) || d.b.as_deref().is_some_and(no_trash) {
                say(2, "En un servidor hay que traer enteros los que ocupan lo mismo, y puede tardar.", *AMBER);
            }
            return None;
        }
        Now::Busy => {
            progress(ui, d, r, accent);
            return None;
        }
        Now::Bad(e) => {
            say(0, &format!("No se puede buscar: {e}"), *RED);
            return None;
        }
        Now::Got(t) if t.groups.is_empty() => {
            say(0, &if d.cleaned { "Ya no queda ningún duplicado".into() } else { format!("No hay duplicados entre {}", plural(t.files as usize, "archivo", "archivos")) }, *TEXT);
            return None;
        }
        Now::Got(_) if d.rows.is_empty() => {
            say(0, "Ningún grupo pasa el filtro", *DIM);
            return None;
        }
        Now::Got(_) => {}
    }
    let mono = FontId::monospace(11.5);
    let dates = r.width() > 560.0;
    // El nombre de cada pestaña, si son dos; si se llaman igual, su numero.
    let who: Option<[String; 2]> = d.b.as_ref().map(|b| {
        let v = [name_of(&d.a), name_of(b)];
        if v[0] == v[1] { ["primera".into(), "segunda".into()] } else { v }
    });
    let (mut toggled, mut show) = (None, None);
    let body = r.shrink(1.0);
    ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let id = ui.make_persistent_id("duplicados-off");
        let mut sa = ScrollArea::vertical().id_salt("duplicados").auto_shrink(false);
        if d.reveal {
            let off: f32 = ui.data(|d| d.get_temp(id).unwrap_or(0.0));
            let top = d.cursor as f32 * ROW;
            // Con la cabecera del grupo, si es el primero.
            let up = if matches!(d.rows.get(d.cursor.wrapping_sub(1)), Some(Line::Head(_))) { top - ROW } else { top };
            sa = sa.vertical_scroll_offset(off.max(top + ROW - body.height()).min(up));
        }
        let out = sa.show_rows(ui, ROW, d.rows.len(), |ui, range| {
            for n in range {
                let (rr, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                let p = ui.painter().clone();
                let y = rr.center().y;
                let (g, i) = match d.rows[n] {
                    Line::Head(g) => {
                        let v = &d.groups()[g];
                        p.rect_filled(rr, 0.0, *BG2);
                        let more = v[0].side.size * (v.len() as u64 - 1);
                        let t = p.text(pos2(rr.right() - 14.0, y), Align2::RIGHT_CENTER, format!("{} de más", size(more)), sans(12.5), *DIM);
                        line(&p, pos2(rr.left() + 12.0, y), &format!("{} copias de {}", v.len(), size(v[0].side.size)), sans(12.5), *TEXT, t.left() - rr.left() - 30.0);
                        continue;
                    }
                    Line::File(g, i) => (g, i),
                };
                let t = &d.groups()[g][i];
                let on = d.on[g][i];
                let resp = ui.interact(rr, ui.scope_id().with(("copia", g, i)), Sense::click());
                if n == d.cursor {
                    p.rect_filled(rr, 0.0, accent.gamma_multiply(0.28));
                } else if resp.hovered() {
                    p.rect_filled(rr, 0.0, *HOVER);
                }
                let b = Rect::from_center_size(pos2(rr.left() + 24.0, y), vec2(14.0, 14.0));
                p.rect(b, 0.0, if on { accent } else { *BG }, Stroke::new(1.0, if on { accent } else { *DIM }), StrokeKind::Inside);
                if on {
                    p.add(egui::Shape::line(vec![b.center() + vec2(-3.5, 0.0), b.center() + vec2(-1.0, 3.0), b.center() + vec2(4.0, -3.0)], Stroke::new(1.6, Color32::WHITE)));
                }
                let mut end = rr.right() - 14.0;
                let fate = if !on { ("se queda", *DIM) } else if no_trash(&t.path) { ("se borra", *RED) } else { ("a la papelera", *AMBER) };
                p.text(pos2(end - 84.0, y), Align2::LEFT_CENTER, fate.0, sans(12.5), fate.1);
                end -= 96.0;
                if dates {
                    p.text(pos2(end, y), Align2::RIGHT_CENTER, date(t.side.modified), mono.clone(), *DIM);
                    end -= 132.0;
                }
                if let Some(w) = &who {
                    let room = (rr.width() * 0.16).clamp(50.0, 150.0);
                    line(&p, pos2(end - room, y), &w[usize::from(t.second)], sans(12.5), *DIM, room);
                    end -= room + 10.0;
                }
                let rel = t.path.strip_prefix(d.root(t)).unwrap_or(&t.path).to_string_lossy();
                let cut = rel.rfind(['/', '\\']).map_or(0, |i| i + 1);
                let mut job = egui::text::LayoutJob::default();
                job.append(&rel[..cut], 0.0, egui::TextFormat::simple(sans(13.0), *DIM));
                job.append(&rel[cut..], 0.0, egui::TextFormat::simple(sans(13.0), *TEXT));
                job.wrap = egui::text::TextWrapping { max_width: (end - rr.left() - 48.0).max(40.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
                let gal = p.layout_job(job);
                let short = gal.elided;
                p.galley(pos2(rr.left() + 40.0, (y - gal.size().y / 2.0).round()), gal, *TEXT);
                if resp.clicked() {
                    toggled = Some((n, resp.interact_pointer_pos().is_some_and(|q| q.x < rr.left() + 38.0).then_some((g, i))));
                }
                let path = t.path.clone();
                resp.context_menu(|ui| {
                    if ui.button("Enseñar en su carpeta").clicked() {
                        show = Some(path.clone());
                        ui.close();
                    }
                    if ui.button("Copiar la ruta").clicked() {
                        ui.ctx().copy_text(path.display().to_string());
                        ui.close();
                    }
                });
                if short {
                    resp.on_hover_text(t.path.display().to_string());
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(id, out.state.clamped_offset().y));
    });
    if let Some((n, t)) = toggled {
        d.cursor = n;
        if let Some((g, i)) = t {
            d.toggle(g, i);
        }
    }
    show
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_ops::Side;
    use std::time::{Duration, UNIX_EPOCH};

    fn t(p: &str, second: bool, day: u64) -> Twin {
        Twin { path: p.into(), second, side: Side { dir: false, link: false, size: 10 << 20, modified: Some(UNIX_EPOCH + Duration::from_secs(day * 86400)) } }
    }
    fn some() -> Dupes {
        let groups = vec![vec![t("/a/uno.jpg", false, 3), t("/a/dos.jpg", false, 1), t("/b/uno.jpg", true, 2)], vec![t("/a/x.txt", false, 1), t("/a/y.txt", false, 1)]];
        let mut d = Dupes::new("/a".into(), Some("/b".into()));
        d.on = groups.iter().map(|g| vec![false; g.len()]).collect();
        d.now = Now::Got(Twins { groups, files: 9, failed: Vec::new(), cloud: 0 });
        d.refresh();
        d
    }

    #[test]
    fn siempre_queda_una() {
        let mut d = some();
        assert_eq!((d.rows.len(), d.cursor, d.extra.0), (7, 1, 3));
        for i in 0..3 {
            d.toggle(0, i);
        }
        assert_eq!(d.on[0], [true, true, false]);
        assert!(d.say.is_some());
        for (m, want) in [(Mark::Oldest, [true, false, true]), (Mark::Newest, [false, true, true]), (Mark::Side(false), [false, false, true]), (Mark::Side(true), [true, true, false]), (Mark::None, [false; 3])] {
            d.mark(m);
            d.refresh();
            assert_eq!(d.on[0], want);
            assert!(d.on.iter().all(|g| g.iter().any(|x| !x)));
        }
    }

    #[test]
    fn solo_se_quita_lo_que_se_ve() {
        let mut d = some();
        d.inside = true;
        d.mark(Mark::Oldest);
        d.text = ":foto".into();
        d.stale = true;
        d.refresh();
        assert_eq!((d.rows.len(), d.out.0), (4, 2));
        let s = d.spare();
        assert_eq!((s.len(), s[0].0.len(), s[0].1.len()), (1, 1, 2));
        d.drop_spared();
        d.text.clear();
        d.stale = true;
        d.refresh();
        // El otro grupo sigue, con su marca.
        assert_eq!((d.groups().len(), d.on.len(), d.out.0), (1, 1, 1));
        // Buscando en las dos, lo que queda en una sola ya no es de aqui.
        let mut d = some();
        d.toggle(0, 2);
        d.refresh();
        d.drop_spared();
        assert!(d.groups().is_empty());
    }

    #[test]
    fn avisa_en_un_servidor() {
        let mut d = Dupes::new("smb://nas/a".into(), Some("smb://10.0.0.2/a".into()));
        let g = vec![vec![t("smb://nas/a/x", false, 1), t("smb://10.0.0.2/a/x", true, 1)]];
        d.on = vec![vec![false, true]];
        d.now = Now::Got(Twins { groups: g, files: 2, failed: Vec::new(), cloud: 0 });
        d.refresh();
        assert_eq!(d.warnings().iter().map(|w| w.0).collect::<Vec<_>>(), [true, true]);
    }
}
