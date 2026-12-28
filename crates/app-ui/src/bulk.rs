//! Renombrar en bloque: los pasos arriba y, debajo, cada nombre y como quedaria. No cambia nada hasta que se acepta.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::SystemTime;

use chrono::NaiveDateTime;
use core_ops::Task;
use core_rename::{Case, Count, File, Part, Place, Row, Side, Step, What, When};
use core_vfs::{Entry, SortBy, View};
use egui::{self, pos2, vec2, Button, ComboBox, DragValue, Key, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit};
use serde::{Deserialize, Serialize};

use crate::app::{plural, App, Msg};
use crate::panels::RED;
use crate::view::{icon, line, sans, BG, BG2, DIM, HOVER, LINE, TEXT};

const ROW: f32 = 24.0;
/// Mas archivos que estos de una vez no caben en la cabeza de nadie, y seguramente sea un error.
const MAX: usize = 20_000;

pub struct Loaded {
    files: Vec<File>,
    there: HashMap<PathBuf, HashSet<String>>,
    note: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Order {
    List,
    Name,
    Date,
    Photo,
    Size,
}
const ORDERS: [(Order, &str); 5] = [(Order::List, "Como en la lista"), (Order::Name, "Nombre"), (Order::Date, "Fecha de modificación"), (Order::Photo, "Fecha de la foto"), (Order::Size, "Tamaño")];

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    #[serde(default)]
    combinacion: Vec<Preset>,
}
#[derive(Serialize, Deserialize, Clone)]
struct Preset {
    nombre: String,
    pasos: Vec<Step>,
}

pub struct Bulk {
    /// Lo que llegue de otra lectura no es para esta ventana.
    id: u64,
    src: Vec<PathBuf>,
    files: Vec<File>,
    there: HashMap<PathBuf, HashSet<String>>,
    /// Entrar en las carpetas elegidas y renombrar lo que llevan dentro.
    deep: bool,
    dirs: bool,
    loading: bool,
    /// Leyendo las fechas de las fotos.
    photos: bool,
    stop: Arc<AtomicBool>,
    steps: Vec<Step>,
    wrong: Vec<Option<String>>,
    /// Los pasos con los que se calculo `rows`.
    seen: Vec<Step>,
    stale: bool,
    rows: Vec<Row>,
    now: SystemTime,
    order: Order,
    back: bool,
    /// El nombre que se escribe a mano.
    edit: Option<(usize, String, bool)>,
    /// La fila que se arrastra.
    pull: Option<usize>,
    presets: Result<Vec<Preset>, String>,
    /// El nombre para guardar los pasos.
    naming: Option<(String, bool)>,
    note: Option<String>,
    fresh: bool,
}

impl Drop for Bulk {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

fn file(path: PathBuf, e: &Entry) -> Option<File> {
    let photo = (e.dir || core_remote::is_remote(&path)).then_some(None);
    Some(File { name: e.name.to_str()?.into(), dir: e.dir, size: e.size, modified: e.modified, photo, on: true, hand: None, path })
}

/// Lo elegido o, con `deep`, los archivos de dentro de las carpetas elegidas; y lo que ya hay en cada carpeta.
fn load(src: &[PathBuf], deep: bool, stop: &AtomicBool) -> Loaded {
    let view = |hidden| View { by: SortBy::Name, desc: false, hidden, dirs_first: false, dirs_az: false, days: core_vfs::Days::No };
    let (mut files, mut odd, mut failed, mut full) = (Vec::new(), 0, 0, false);
    let mut add = |files: &mut Vec<File>, p: PathBuf, e: &Entry| match file(p, e) {
        Some(f) => files.push(f),
        None => odd += 1,
    };
    for p in src {
        let Ok(e) = core_vfs::stat(p) else {
            failed += 1;
            continue;
        };
        if !(e.dir && deep) {
            add(&mut files, p.clone(), &e);
            continue;
        }
        let mut todo = vec![p.clone()];
        while let Some(d) = todo.pop() {
            let Ok(v) = core_vfs::list_dir(&d, view(false), stop) else {
                failed += 1;
                continue;
            };
            let mut sub = Vec::new();
            for e in v {
                let p = crate::tab::join(&d, &e.name);
                // Por un enlace se podria salir de la carpeta, o no acabar nunca.
                if e.dir && !e.link { sub.push(p) } else if !e.dir { add(&mut files, p, &e) }
            }
            todo.extend(sub.into_iter().rev());
            if files.len() > MAX {
                full = true;
                break;
            }
        }
    }
    files.truncate(MAX);
    // Lo mismo puede haber llegado por dos caminos.
    let mut seen = HashSet::new();
    files.retain(|f| seen.insert(f.path.clone()));
    let dirs: HashSet<PathBuf> = files.iter().filter_map(|f| f.path.parent().map(Path::to_path_buf)).collect();
    let there = dirs.into_iter().map(|d| {
        let v = core_vfs::list_dir(&d, view(true), stop).unwrap_or_default();
        (d, v.into_iter().filter_map(|e| e.name.into_string().ok()).collect())
    }).collect();
    let mut note = Vec::new();
    if full {
        note.push(format!("Solo se muestran los primeros {}", plural(MAX, "archivo", "archivos")));
    }
    if odd > 0 {
        note.push(format!("{} con un nombre ilegible: cámbialo antes con F2", plural(odd, "archivo", "archivos")));
    }
    if failed > 0 {
        note.push(format!("{} sin poder leerse", plural(failed, "elemento", "elementos")));
    }
    Loaded { files, there, note: (!note.is_empty()).then(|| note.join(". ")) }
}

/// En Windows y en las carpetas compartidas, «A» y «a» son el mismo nombre.
fn folds(p: &Path) -> bool {
    cfg!(windows) || core_remote::Addr::parse(p).is_some_and(|a| matches!(a.scheme, core_remote::Scheme::Smb | core_remote::Scheme::Mtp))
}

impl Bulk {
    fn refresh(&mut self) {
        if !self.stale && self.seen == self.steps {
            return;
        }
        self.stale = false;
        self.seen = self.steps.clone();
        self.wrong = core_rename::check(&self.steps);
        self.rows = core_rename::plan(&self.files, &self.steps, &self.there, folds, core_ops::valid_name, self.now);
    }
    fn count(&self) -> (usize, usize) {
        (self.rows.iter().filter(|r| matches!(r, Row::New(_))).count(), self.rows.iter().filter(|r| matches!(r, Row::Bad(..))).count())
    }
    /// Lo que impide renombrar.
    fn blocked(&self) -> Option<&'static str> {
        let (new, bad) = self.count();
        if self.loading {
            Some("Leyendo…")
        } else if self.wrong.iter().any(Option::is_some) {
            Some("Hay un paso mal escrito")
        } else if bad > 0 {
            Some("Hay nombres que no se pueden poner")
        } else if self.photos && self.steps.iter().any(Step::photo) {
            Some("Mirando la fecha de las fotos…")
        } else if new == 0 {
            Some("No cambia ningún nombre")
        } else {
            None
        }
    }
    fn sort(&mut self) {
        let o = self.order;
        match o {
            Order::List => {
                let at: HashMap<&Path, usize> = self.src.iter().enumerate().map(|(i, p)| (p.as_path(), i)).collect();
                self.files.sort_by(|a, b| {
                    let k = |f: &File| f.path.ancestors().find_map(|p| at.get(p).copied());
                    k(a).cmp(&k(b)).then_with(|| a.path.cmp(&b.path))
                });
            }
            Order::Name => self.files.sort_by(|a, b| core_vfs::natural(&a.name.to_lowercase(), &b.name.to_lowercase())),
            Order::Date => self.files.sort_by_key(|f| f.modified),
            // Las que no la llevan, al final.
            Order::Photo => self.files.sort_by_key(|f| (f.photo.flatten().is_none(), f.photo.flatten())),
            Order::Size => self.files.sort_by_key(|f| f.size),
        }
        if self.back {
            self.files.reverse();
        }
        self.edit = None;
        self.stale = true;
    }
}

fn presets(dir: Option<&PathBuf>) -> Result<Vec<Preset>, String> {
    let Some(d) = dir else { return Ok(Vec::new()) };
    match std::fs::read_to_string(d.join("renombrar.toml")) {
        Ok(s) => toml::from_str::<Saved>(&s).map(|s| s.combinacion).map_err(|e| format!("renombrar.toml tiene un error y no se toca: {}", e.message())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("renombrar.toml: {}", core_ops::explain(&e))),
    }
}

fn store(dir: Option<&PathBuf>, v: &[Preset]) -> Result<(), String> {
    let d = dir.ok_or("No hay dónde guardarlo")?;
    let s = toml::to_string(&Saved { combinacion: v.to_vec() }).map_err(|e| e.to_string())?;
    let tmp = d.join("renombrar.toml.tmp");
    std::fs::write(&tmp, format!("# Las combinaciones para renombrar en bloque.\n{s}")).and_then(|()| std::fs::rename(&tmp, d.join("renombrar.toml"))).map_err(|e| core_ops::explain(&e))
}

impl App {
    /// Abre la ventana con `src` o, si es uno o ninguno, con todos los archivos de la carpeta.
    pub fn rename_many(&mut self, src: Option<Vec<PathBuf>>) {
        let src = src.unwrap_or_else(|| {
            let c = self.tab().col();
            if c.sel.len() > 1 {
                return c.selected();
            }
            // Una sola carpeta elegida: lo que se ve a su lado es lo de dentro, pero se renombra lo de aqui.
            (0..c.entries.len()).filter(|i| !c.entries[*i].dir && crate::tab::depth(&c.entries[*i].name) == 0).filter_map(|i| c.path(i)).collect()
        });
        if src.is_empty() {
            return self.note("No hay archivos que renombrar");
        }
        if src.iter().any(|p| core_remote::arch::is_arch(p)) {
            return self.note(core_remote::READ_ONLY);
        }
        self.quick = false;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let steps = if self.bulk_steps.is_empty() { vec![Step::new(What::all()[0].clone())] } else { self.bulk_steps.clone() };
        self.bulk = Some(Bulk {
            id: NEXT.fetch_add(1, Relaxed), src, files: Vec::new(), there: HashMap::new(), deep: false, dirs: false, loading: false, photos: false, stop: Default::default(), steps, wrong: Vec::new(), seen: Vec::new(), stale: true,
            rows: Vec::new(), now: SystemTime::now(), order: Order::List, back: false, edit: None, pull: None, presets: presets(self.cfg.dir.as_ref()), naming: None, note: None, fresh: true,
        });
        self.bulk_load();
    }

    fn bulk_load(&mut self) {
        let Some(b) = &mut self.bulk else { return };
        b.stop.store(true, Relaxed);
        b.stop = Arc::default();
        (b.loading, b.photos) = (true, false);
        let (id, src, deep, stop, tx, ctx) = (b.id, b.src.clone(), b.deep, b.stop.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let l = load(&src, deep, &stop);
            if !stop.load(Relaxed) {
                let _ = tx.send(Msg::Bulk(id, l));
                ctx.request_repaint();
            }
        });
    }

    pub fn bulk_loaded(&mut self, id: u64, l: Loaded) {
        let Some(b) = self.bulk.as_mut().filter(|b| b.id == id) else { return };
        b.loading = false;
        b.dirs |= l.files.iter().any(|f| f.dir);
        (b.files, b.there, b.note) = (l.files, l.there, l.note);
        b.sort();
    }

    pub fn bulk_photos(&mut self, id: u64, v: Vec<(PathBuf, Option<NaiveDateTime>)>, last: bool) {
        let Some(b) = self.bulk.as_mut().filter(|b| b.id == id) else { return };
        let v: HashMap<_, _> = v.into_iter().collect();
        for f in &mut b.files {
            if let Some(d) = v.get(&f.path) {
                f.photo = Some(*d);
            }
        }
        b.stale = true;
        if last {
            b.photos = false;
            if b.order == Order::Photo {
                b.sort();
            }
        }
    }

    /// Las fechas de las fotos se leen solo si algun paso las usa.
    fn bulk_want_photos(&mut self) {
        let Some(b) = &mut self.bulk else { return };
        if b.photos || b.loading || !(b.order == Order::Photo || b.steps.iter().any(Step::photo)) {
            return;
        }
        let v: Vec<PathBuf> = b.files.iter().filter(|f| f.photo.is_none()).map(|f| f.path.clone()).collect();
        if v.is_empty() {
            return;
        }
        b.photos = true;
        let (id, stop, tx, ctx) = (b.id, b.stop.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let n = v.chunks(200).count();
            for (i, c) in v.chunks(200).enumerate() {
                let got = c.iter().map(|p| (p.clone(), if stop.load(Relaxed) { None } else { core_rename::taken(p) })).collect();
                if stop.load(Relaxed) || tx.send(Msg::Photos(id, got, i + 1 == n)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
    }

    fn bulk_go(&mut self) {
        let Some(b) = self.bulk.as_mut() else { return };
        // El nombre a medio escribir tambien cuenta.
        if let Some((i, s, _)) = b.edit.take() {
            b.files[i].hand = Some(s.trim().to_string()).filter(|s| !s.is_empty());
            b.stale = true;
        }
        b.refresh();
        if b.blocked().is_some() {
            return;
        }
        let v: Vec<(PathBuf, String)> = b.files.iter().zip(&b.rows).filter_map(|(f, r)| if let Row::New(n) = r { Some((f.path.clone(), n.clone())) } else { None }).collect();
        self.bulk_steps = b.steps.clone();
        self.bulk = None;
        // Lo que habia en la bandeja sigue siendo lo mismo, con otro nombre.
        let new: HashMap<&PathBuf, PathBuf> = v.iter().map(|(p, n)| (p, p.with_file_name(n))).collect();
        self.shelf.iter_mut().for_each(|p| {
            if let Some(n) = new.get(p) {
                *p = n.clone();
            }
        });
        self.queue.add(Task::RenameAll(v));
    }

    pub fn bulk_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        self.bulk_want_photos();
        let accent = self.cfg.accent;
        let dir = self.cfg.dir.clone();
        let Some(b) = &mut self.bulk else { return };
        // Un menu abierto se queda con la tecla de cerrar.
        let popup = egui::Popup::is_any_open(ui.ctx());
        let (mut go, mut close, mut reload) = (false, false, false);
        let r = Rect::from_center_size(main.center(), vec2((main.width() - 40.0).min(1180.0), main.height() - 30.0)).round();
        egui::Area::new(egui::Id::unique("renombrar en bloque")).order(egui::Order::Foreground).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            ui.painter().rect(r, 0.0, *BG2, Stroke::new(1.0, accent), StrokeKind::Outside);
            let inner = r.shrink(14.0);
            ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if b.loading { "Renombrar en bloque".into() } else { format!("Renombrar {}", plural(b.files.iter().filter(|f| f.on).count(), "elemento", "elementos")) }).size(14.0).color(*TEXT));
                    if b.dirs || b.deep {
                        ui.add_space(10.0);
                        let c = ui.checkbox(&mut b.deep, "Lo de dentro de las carpetas").on_hover_text("En vez de las carpetas elegidas, renombra los archivos que hay en ellas y en sus subcarpetas");
                        reload |= c.changed();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| presets_bar(ui, b, dir.as_ref()));
                });
                ui.add_space(2.0);
                let room = (inner.height() * 0.45).max(110.0);
                ScrollArea::vertical().id_salt("pasos").max_height(room).auto_shrink([false, true]).show(ui, |ui| steps(ui, b));
                ui.horizontal(|ui| {
                    ui.menu_button("Añadir paso  +", |ui| {
                        for w in What::all() {
                            if ui.button(w.title()).clicked() {
                                b.steps.push(Step::new(w));
                                ui.close();
                            }
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let rev = ui.selectable_label(b.back, "Al revés");
                        if rev.clicked() {
                            b.back ^= true;
                            b.sort();
                        }
                        let was = b.order;
                        pick(ui, "orden", &mut b.order, &ORDERS, 170.0);
                        if b.order != was {
                            b.sort();
                        }
                        ui.label(RichText::new("Orden:").size(12.0).color(*DIM));
                    });
                });
                b.refresh();
                let foot = 30.0;
                let list = Rect::from_min_max(pos2(inner.left(), ui.cursor().top()), pos2(inner.right(), inner.bottom() - foot - 4.0));
                names(ui, b, list, accent);
                ui.scope_builder(egui::UiBuilder::new().max_rect(inner.with_min_y(inner.bottom() - foot)).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                    let (new, bad) = b.count();
                    let why = b.blocked();
                    let ok = ui.add_enabled(why.is_none(), Button::new("Renombrar (Ctrl+Intro)").fill(if why.is_none() { accent.gamma_multiply(0.6) } else { *BG }));
                    go = ok.clicked();
                    if let Some(w) = why {
                        ok.on_disabled_hover_text(w);
                    }
                    close = ui.button("Cancelar (Esc)").clicked();
                    ui.add_space(8.0);
                    let same = b.files.iter().filter(|f| f.on).count() - new - bad;
                    ui.label(RichText::new(format!("{}, {} igual", if new == 1 { "1 cambia".into() } else { format!("{new} cambian") }, if same == 1 { "1 sigue".into() } else { format!("{same} siguen") })).size(12.5).color(*DIM));
                    if bad > 0 {
                        ui.label(RichText::new(format!("{bad} no {}", if bad == 1 { "se puede" } else { "se pueden" })).size(12.5).color(*RED));
                    }
                    if let Some(n) = b.note.as_ref().or(b.presets.as_ref().err()) {
                        ui.label(RichText::new(n).size(12.5).color(*RED));
                    }
                });
            });
        });
        b.fresh = false;
        ui.input(|i| {
            // Los de la propia tecla: cuando se dibuja, Ctrl puede estar ya suelto.
            go |= i.events.iter().any(|e| matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.ctrl));
            close |= i.key_pressed(Key::Escape) && !popup;
        });
        if close {
            // Primero, lo que se este escribiendo a mano.
            if b.edit.take().is_none() && b.naming.take().is_none() {
                self.bulk_steps = b.steps.clone();
                self.bulk = None;
            }
        } else if go {
            self.bulk_go();
        } else if reload {
            self.bulk_load();
        }
    }
}

fn presets_bar(ui: &mut egui::Ui, b: &mut Bulk, dir: Option<&PathBuf>) {
    if let Some((name, fresh)) = &mut b.naming {
        let mut save = ui.button("Guardar").clicked();
        let t = ui.add(TextEdit::singleline(name).desired_width(180.0).hint_text("Nombre de la combinación"));
        if std::mem::take(fresh) {
            t.request_focus();
        }
        save |= t.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.ctrl);
        let name = name.trim().to_string();
        if save && !name.is_empty() {
            b.naming = None;
            if let Ok(v) = &mut b.presets {
                let p = Preset { nombre: name, pasos: b.steps.clone() };
                match v.iter_mut().find(|x| x.nombre == p.nombre) {
                    Some(x) => *x = p,
                    None => v.push(p),
                }
                b.note = store(dir, v).err();
            }
        }
        return;
    }
    let Ok(v) = &mut b.presets else { return };
    if ui.add_enabled(!b.steps.is_empty(), Button::new("Guardar estos pasos…")).clicked() {
        b.naming = Some((String::new(), true));
    }
    if v.is_empty() {
        return;
    }
    let mut gone = None;
    ui.menu_button("Combinaciones", |ui| {
        for (i, p) in v.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button("×").on_hover_text("Olvidar esta combinación").clicked() {
                    gone = Some(i);
                }
                if ui.button(&p.nombre).clicked() {
                    b.steps = p.pasos.clone();
                    ui.close();
                }
            });
        }
    });
    if let Some(i) = gone {
        v.remove(i);
        b.note = store(dir, v).err();
    }
}

/// Una lista de opciones.
fn pick<T: Copy + PartialEq>(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, now: &mut T, all: &[(T, &str)], w: f32) {
    let text = all.iter().find(|a| a.0 == *now).map_or("", |a| a.1);
    ComboBox::from_id_salt(id).selected_text(text).width(w).show_ui(ui, |ui| {
        for (v, t) in all {
            ui.selectable_value(now, *v, *t);
        }
    });
}

fn text(ui: &mut egui::Ui, label: &str, s: &mut String, w: f32, hint: &str) -> egui::Response {
    ui.label(RichText::new(label).size(12.0).color(*DIM));
    ui.add(TextEdit::singleline(s).desired_width(w).hint_text(hint).margin(egui::Margin::symmetric(5, 3)))
}

fn number(ui: &mut egui::Ui, label: &str, d: DragValue) {
    ui.label(RichText::new(label).size(12.0).color(*DIM));
    ui.add(d.speed(0.1));
}

fn count(ui: &mut egui::Ui, c: &mut Count) {
    number(ui, "Empezar en", DragValue::new(&mut c.inicio));
    number(ui, "Sumar", DragValue::new(&mut c.salto).range(-10_000..=10_000));
    number(ui, "Cifras", DragValue::new(&mut c.cifras).range(1..=12));
    ui.checkbox(&mut c.por_carpeta, "Por carpeta").on_hover_text("Empieza de nuevo en cada carpeta");
}

const PLACES: [(Place, &str); 3] = [(Place::Delante, "Delante"), (Place::Detras, "Detrás"), (Place::Sustituye, "En lugar del nombre")];
const DATES: &str = "AAAA año, AA año corto, MM mes, MMM dic, MMMM diciembre, DD día, DDDD lunes\nhh hora, mm minutos, ss segundos\nPor ejemplo: AAAA-MM-DD hh.mm";
const WORDS: &str = "{nombre}  {ext}  {carpeta}\n{n}  {n:03} con tres cifras\n{fecha}  {modificado}  {foto}\n{fecha:AAAA-MM-DD} con el formato que quieras";

/// Un boton con una punta hacia arriba (-1) o hacia abajo (1): las letras del programa no la llevan.
fn arrow(ui: &mut egui::Ui, on: bool, d: f32) -> egui::Response {
    let r = ui.add_enabled(on, Button::new("").small().min_size(vec2(20.0, 16.0)));
    let c = r.rect.center();
    ui.painter().add(egui::Shape::line(vec![c + vec2(-4.0, -2.0 * d), c + vec2(0.0, 2.0 * d), c + vec2(4.0, -2.0 * d)], Stroke::new(1.5, if on { *TEXT } else { *LINE })));
    r
}

fn steps(ui: &mut egui::Ui, b: &mut Bulk) {
    let n = b.steps.len();
    let (mut up, mut gone) = (None, None);
    for (i, s) in b.steps.iter_mut().enumerate() {
        let fresh = b.fresh && i == 0;
        egui::Frame::NONE.fill(*HOVER).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
            // Un cuadro vacio tiene que verse.
            ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0, *LINE);
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.activo, "").on_hover_text("Tener en cuenta este paso");
                let (t, _) = ui.allocate_exact_size(vec2(158.0, 20.0), Sense::hover());
                line(ui.painter(), t.left_center(), s.what.title(), sans(13.0), if s.activo { *TEXT } else { *DIM }, t.width());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text("Quitar este paso").clicked() {
                        gone = Some(i);
                    }
                    if arrow(ui, i + 1 < n, 1.0).on_hover_text("Hacerlo después").clicked() {
                        up = Some(i + 1);
                    }
                    if arrow(ui, i > 0, -1.0).on_hover_text("Hacerlo antes").clicked() {
                        up = Some(i);
                    }
                    pick(ui, ("en", i), &mut s.en, &[(Part::Nombre, "Solo el nombre"), (Part::Extension, "Solo la extensión"), (Part::Todo, "Nombre y extensión")], 128.0);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                        ui.push_id(i, |ui| ui.horizontal_wrapped(|ui| fields(ui, &mut s.what, fresh)));
                    });
                });
            });
            if let Some(e) = b.wrong.get(i).and_then(Option::as_ref) {
                ui.label(RichText::new(e).size(12.0).color(*RED));
            }
        });
    }
    if let Some(i) = up {
        b.steps.swap(i, i - 1);
    }
    if let Some(i) = gone {
        b.steps.remove(i);
    }
}

fn fields(ui: &mut egui::Ui, w: &mut What, fresh: bool) {
    let first = match w {
        What::Reemplazar { buscar, poner, regex, distinguir } => {
            let r = text(ui, "Buscar", buscar, 150.0, "");
            text(ui, "Poner", poner, 150.0, "Nada: se quita");
            ui.checkbox(regex, "Expresión regular").on_hover_text("Lo que va entre paréntesis se pone con $1, $2…");
            ui.checkbox(distinguir, "Distinguir mayúsculas");
            Some(r)
        }
        What::Insertar { texto, posicion, desde } => {
            let r = text(ui, "Texto", texto, 180.0, "");
            number(ui, "Tras", DragValue::new(posicion).range(0..=255).custom_formatter(|n, _| if n == 1.0 { "1 letra".into() } else { format!("{n} letras") }).custom_parser(|s| s.split(' ').next()?.parse().ok()));
            pick(ui, "desde", desde, &[(Side::Principio, "desde el principio"), (Side::Final, "desde el final")], 124.0);
            Some(r)
        }
        What::Quitar { posicion, cuantos, desde } => {
            number(ui, "Letras", DragValue::new(cuantos).range(0..=255));
            number(ui, "Saltando", DragValue::new(posicion).range(0..=255));
            pick(ui, "desde", desde, &[(Side::Principio, "desde el principio"), (Side::Final, "desde el final")], 124.0);
            None
        }
        What::Numerar { cuenta, lugar, separador } => {
            count(ui, cuenta);
            pick(ui, "lugar", lugar, &PLACES, 124.0);
            if *lugar != Place::Sustituye {
                text(ui, "Separado con", separador, 36.0, "");
            }
            None
        }
        What::Fecha { cual, formato, lugar, separador } => {
            pick(ui, "cual", cual, &[(When::Hoy, "Hoy"), (When::Modificado, "De modificación"), (When::Foto, "De la foto")], 116.0);
            let r = text(ui, "Formato", formato, 130.0, core_rename::FORMAT).on_hover_text(DATES);
            pick(ui, "lugar", lugar, &PLACES, 124.0);
            if *lugar != Place::Sustituye {
                text(ui, "Separado con", separador, 36.0, "");
            }
            Some(r)
        }
        What::Letras { como } => {
            pick(ui, "como", como, &[(Case::Minusculas, "todo en minúsculas"), (Case::Mayusculas, "TODO EN MAYÚSCULAS"), (Case::Titulo, "Cada Palabra"), (Case::Frase, "Solo la primera")], 160.0);
            None
        }
        What::Plantilla { texto, cuenta } => {
            let r = text(ui, "Nombre nuevo", texto, 230.0, "{fecha} {nombre} {n:03}").on_hover_text(WORDS);
            count(ui, cuenta);
            Some(r)
        }
    };
    if let (true, Some(r)) = (fresh, first) {
        r.request_focus();
    }
}

fn names(ui: &mut egui::Ui, b: &mut Bulk, r: Rect, accent: egui::Color32) {
    let p = ui.painter().clone();
    p.rect(r, 0.0, *BG, Stroke::new(1.0, *LINE), StrokeKind::Inside);
    let head = r.with_max_y(r.top() + 22.0);
    let (x0, half) = (r.left() + 48.0, ((r.width() - 60.0) / 2.0).floor());
    line(&p, pos2(x0, head.center().y), "Nombre actual", sans(12.0), *DIM, half);
    line(&p, pos2(x0 + half, head.center().y), "Nombre nuevo", sans(12.0), *DIM, half);
    p.hline(r.x_range(), head.bottom(), Stroke::new(1.0, *LINE));
    let body = r.with_min_y(head.bottom() + 1.0).shrink2(vec2(1.0, 0.0));
    if b.loading {
        line(&p, body.left_top() + vec2(12.0, 16.0), "Leyendo…", sans(12.5), *DIM, 200.0);
        return;
    }
    // De varias carpetas, se dice de cual es cada uno.
    let several = b.there.len() > 1;
    let mut drop_at = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt("nombres").auto_shrink(false).show_rows(ui, ROW, b.files.len(), |ui, range| {
            for i in range {
                let (rr, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                let p = ui.painter().clone();
                let y = rr.center().y;
                if ui.rect_contains_pointer(rr) {
                    p.rect_filled(rr, 0.0, *HOVER);
                }
                // El asa, para cambiar el orden.
                let h = rr.with_max_x(rr.left() + 20.0);
                let hr = ui.interact(h, ui.scope_id().with(("asa", i)), Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
                for d in [-3.0, 0.0, 3.0] {
                    p.hline(h.center().x - 4.0..=h.center().x + 4.0, y + d, Stroke::new(1.0, if hr.hovered() || b.pull == Some(i) { *TEXT } else { *DIM }));
                }
                if hr.drag_started() {
                    b.pull = Some(i);
                    b.edit = None;
                }
                if let (Some(_), Some(at)) = (b.pull, ui.input(|i| i.pointer.latest_pos())) {
                    if rr.y_range().contains(at.y) {
                        let to = if at.y < y { i } else { i + 1 };
                        drop_at = Some(to);
                        p.hline(rr.x_range(), if to == i { rr.top() } else { rr.bottom() }, Stroke::new(2.0, accent));
                    }
                }
                let f = &mut b.files[i];
                let c = Rect::from_center_size(pos2(rr.left() + 32.0, y), vec2(18.0, 18.0));
                if ui.put(c, egui::Checkbox::without_text(&mut f.on)).changed() {
                    b.stale = true;
                }
                let color = if f.on { *TEXT } else { *DIM };
                let mut w = half - 12.0;
                let mut x = x0;
                if f.dir {
                    icon(&p, pos2(x + 7.0, y), true, accent);
                    (x, w) = (x + 20.0, w - 20.0);
                }
                let (got, _) = line(&p, pos2(x, y), &f.name, sans(13.0), color, w);
                if several && w - got > 60.0 {
                    let d = f.path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
                    line(&p, pos2(x + got + 10.0, y), &d, sans(11.5), *DIM, w - got - 10.0);
                }
                let x = x0 + half;
                let nr = Rect::from_min_max(pos2(x - 4.0, rr.top()), rr.right_bottom());
                if let Some((_, s, fresh)) = b.edit.as_mut().filter(|e| e.0 == i) {
                    let t = ui.put(nr.shrink2(vec2(0.0, 1.0)), TextEdit::singleline(s).font(sans(13.0)).margin(egui::Margin::symmetric(4, 2)));
                    if std::mem::take(fresh) {
                        t.request_focus();
                    } else if t.lost_focus() && !ui.input(|i| i.key_pressed(Key::Escape)) {
                        // En blanco, vuelve a mandar lo que digan los pasos.
                        f.hand = Some(s.trim().to_string()).filter(|s| !s.is_empty());
                        (b.edit, b.stale) = (None, true);
                    }
                    continue;
                }
                let (new, why, color) = match &b.rows.get(i) {
                    Some(Row::New(s)) => (s.as_str(), None, *TEXT),
                    Some(Row::Bad(s, e)) => (s.as_str(), Some(e.as_str()), *RED),
                    Some(Row::Same(e)) => (f.name.as_str(), *e, *DIM),
                    None => continue,
                };
                let mut max = nr.width() - 10.0;
                if let Some(e) = why {
                    let g = p.layout_no_wrap(e.into(), sans(12.0), color);
                    let left = (nr.right() - g.size().x - 10.0).max(nr.left() + 80.0);
                    p.galley(pos2(left, y - g.size().y / 2.0), g, color);
                    max = left - x - 12.0;
                } else if f.hand.is_some() {
                    let g = p.text(pos2(nr.right() - 8.0, y), egui::Align2::RIGHT_CENTER, "a mano", sans(11.5), *DIM);
                    max = g.left() - x - 12.0;
                }
                if color == *TEXT {
                    difference(&p, pos2(x, y), &f.name, new, max, accent);
                } else {
                    line(&p, pos2(x, y), new, sans(13.0), color, max);
                }
                let nresp = ui.interact(nr, ui.scope_id().with(("nuevo", i)), Sense::click()).on_hover_text(format!("{new}\nPulsa para escribirlo a mano"));
                if nresp.clicked() && f.on {
                    b.edit = Some((i, new.to_string(), true));
                }
            }
        });
    });
    if let Some(from) = b.pull {
        // Cerca de los bordes, la lista se mueve sola.
        if !ui.input(|i| i.pointer.any_down()) {
            b.pull = None;
            if let Some(to) = drop_at {
                let f = b.files.remove(from);
                b.files.insert(if to > from { to - 1 } else { to }, f);
                b.stale = true;
            }
        }
        ui.ctx().request_repaint();
    }
}

/// El nombre nuevo, con lo que cambia en otro color.
fn difference(p: &egui::Painter, at: egui::Pos2, old: &str, new: &str, max: f32, accent: egui::Color32) {
    let (a, z) = core_rename::changed(old, new);
    let mut job = egui::text::LayoutJob::default();
    let bright = crate::ink::bright(accent);
    for (s, c) in [(&new[..a], *TEXT), (&new[a..z], bright), (&new[z..], *TEXT)] {
        job.append(s, 0.0, egui::TextFormat::simple(sans(13.0), c));
    }
    job.wrap = egui::text::TextWrapping { max_width: max.max(0.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let g = p.layout_job(job);
    p.galley(pos2(at.x, (at.y - g.size().y / 2.0).round()), g, *TEXT);
}
