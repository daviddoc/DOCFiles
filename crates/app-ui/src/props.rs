//! El cuadro de propiedades: lo que se sabe de un archivo o de varios, sus permisos, sus datos y sus huellas.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use core_meta::{Change, Clean, Field, Meta};
use core_ops::{Bits, Progress, Set, Sums, Task};
use core_preview::{Details, Sum, KINDS};
use eframe::egui::{self, pos2, vec2, Button, Color32, Key, Modifiers, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit};
use platform::apps::Program;
use platform::stat::Stat;

use crate::app::{plural, App};
use crate::icons::Icon;
use crate::panels::RED;
use crate::tab::name_of;
use crate::view::{date, line, sans, size, BG2, DIM, LINE, TEXT};

const GREEN: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
const LABEL: f32 = 168.0;
const MANY: &str = "varios valores";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    General,
    Modes,
    Details,
    Check,
    /// Los programas que abren ese tipo de archivo.
    Open,
}

impl Tab {
    fn name(self) -> &'static str {
        match self {
            Tab::General => "General",
            Tab::Modes => "Permisos",
            Tab::Details => "Detalles",
            Tab::Check => "Comprobación",
            Tab::Open => "Se abre con",
        }
    }
}

/// Uno de los elegidos.
#[derive(Clone, Default)]
struct One {
    dir: bool,
    link: Option<PathBuf>,
    size: u64,
    modified: Option<SystemTime>,
    accessed: Option<SystemTime>,
    created: Option<SystemTime>,
    /// Los permisos; en Windows, los atributos.
    bits: u32,
    error: Option<String>,
}

/// Lo que se va leyendo en otro hilo.
#[derive(Default)]
struct Load {
    ones: Vec<One>,
    stat: Stat,
    sum: Option<Sum>,
    details: Details,
    metas: Vec<(PathBuf, Meta)>,
    /// Aun se estan mirando los datos.
    busy: bool,
}

pub struct Props {
    items: Vec<PathBuf>,
    remote: bool,
    tab: Tab,
    load: Arc<Mutex<Load>>,
    stop: Arc<AtomicBool>,
    name: String,
    fresh: bool,
    bits: Bits,
    dirs: Bits,
    deep: bool,
    /// Lo escrito, de los datos que se han tocado.
    fields: Vec<(Field, String)>,
    clean: Option<Clean>,
    programs: Vec<Program>,
    /// Como llama el sistema a ese tipo.
    mime: String,
    /// Los que habia al abrir el cuadro.
    was: Vec<Program>,
    #[cfg(target_os = "linux")]
    pick: Pick,
    sums: Arc<Mutex<Option<Result<Sums, String>>>>,
    asked: bool,
    p: Arc<Progress>,
    paste: String,
    /// Lo que no se ha podido abrir.
    said: String,
}

/// La lista de programas: lo elegido en ella y lo que se busca para añadir.
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Pick {
    sel: usize,
    /// Todos los instalados, cuando hacen falta.
    all: Option<Vec<Program>>,
    text: String,
    console: bool,
    /// Volver a lo del sistema.
    reset: bool,
}

impl Drop for Props {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        self.p.cancel.store(true, Relaxed);
    }
}

fn look(p: &Path) -> One {
    if core_remote::is_remote(p) {
        return match core_remote::stat(p) {
            Ok(i) => One { dir: i.dir, size: i.size, modified: i.modified, ..Default::default() },
            Err(e) => One { error: Some(core_ops::explain(&e)), ..Default::default() },
        };
    }
    let own = std::fs::symlink_metadata(p);
    let link = own.as_ref().ok().filter(|m| m.file_type().is_symlink()).and_then(|_| std::fs::read_link(p).ok());
    match std::fs::metadata(p).or(own) {
        Ok(m) => {
            #[cfg(unix)]
            let bits = std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o7777;
            #[cfg(windows)]
            let bits = std::os::windows::fs::MetadataExt::file_attributes(&m);
            One { dir: m.is_dir(), link, size: m.len(), modified: m.modified().ok(), accessed: m.accessed().ok(), created: m.created().ok(), bits, error: None }
        }
        Err(e) => One { error: Some(core_ops::explain(&e)), ..Default::default() },
    }
}

fn add(a: &mut Sum, b: &Sum) {
    a.bytes += b.bytes;
    a.disk += b.disk;
    a.files += b.files;
    a.dirs += b.dirs;
    a.empty += b.empty;
    a.hidden += b.hidden;
    a.kinds.iter_mut().zip(b.kinds).for_each(|(x, y)| (x.0, x.1) = (x.0 + y.0, x.1 + y.1));
}

/// Lo rapido primero, y lo que tarda segun va estando.
fn read(items: &[PathBuf], dirs: &[PathBuf], load: &Mutex<Load>, old: &dyn Fn() -> bool, wake: &dyn Fn()) {
    let ones: Vec<One> = items.iter().take_while(|_| !old()).map(|p| look(p)).collect();
    let far = items.iter().any(|p| core_remote::is_remote(p));
    let stat = if far { Stat::default() } else { platform::stat::stat(&items[0]) };
    {
        let mut l = load.lock().unwrap();
        (l.ones, l.stat, l.busy) = (ones.clone(), stat, true);
    }
    wake();
    if let ([p], false) = (items, far) {
        let mut d = core_preview::details(p, dirs, old);
        let mut l = load.lock().unwrap();
        l.metas.extend(d.meta.take().map(|m| (p.clone(), m)));
        l.details = d;
    } else if !far {
        for p in items.iter().zip(&ones).filter(|x| !x.1.dir).map(|x| x.0) {
            if old() {
                return;
            }
            // Un archivo estropeado no deja sin los demas.
            let m = std::panic::catch_unwind(|| core_meta::read(p)).ok().and_then(Result::ok).flatten();
            if let Some(m) = m {
                load.lock().unwrap().metas.push((p.clone(), m));
            }
        }
    }
    load.lock().unwrap().busy = false;
    wake();
    let mut total = Sum::default();
    for (p, _) in items.iter().zip(&ones).filter(|x| x.1.dir) {
        core_preview::weigh(p, old, &mut |s| {
            let mut t = total.clone();
            add(&mut t, &s);
            t.busy = true;
            if !s.busy {
                total = t.clone();
            }
            load.lock().unwrap().sum = Some(t);
            wake();
        });
        if old() {
            return;
        }
    }
    if let Some(s) = &mut load.lock().unwrap().sum {
        s.busy = false;
    }
    wake();
}

/// Un permiso entre varios archivos: puesto en todos, en ninguno, o segun.
fn shared(ones: &[One], more: impl Fn(&One) -> Bits, bit: u32) -> Option<bool> {
    let mut v = ones.iter().map(|o| more(o).over(o.bits) & bit != 0);
    let first = v.next()?;
    v.all(|x| x == first).then_some(first)
}

fn set(b: &mut Bits, bit: u32, on: bool) {
    if on {
        (b.on, b.off) = (b.on | bit, b.off & !bit);
    } else {
        (b.on, b.off) = (b.on & !bit, b.off | bit);
    }
}

/// `rwxr-xr-x`
#[cfg_attr(windows, allow(dead_code))]
fn letters(m: u32) -> String {
    (0..9).map(|i| if m & (0o400 >> i) != 0 { ['r', 'w', 'x'][i % 3] } else { '-' }).collect()
}

impl Props {
    fn with(&self, o: &One) -> Bits {
        if o.dir { Bits { on: self.bits.on & !self.dirs.off | self.dirs.on, off: self.bits.off & !self.dirs.on | self.dirs.off } } else { self.bits }
    }
    fn tabs(&self) -> Vec<Tab> {
        let mut v = vec![Tab::General];
        let l = self.load.lock().unwrap();
        if !self.remote {
            v.extend((cfg!(target_os = "linux") && !self.mime.is_empty()).then_some(Tab::Open));
            v.push(Tab::Modes);
            if !l.metas.is_empty() || !l.details.rows.is_empty() {
                v.push(Tab::Details);
            }
        }
        if self.items.len() == 1 && l.ones.first().is_some_and(|o| !o.dir && o.error.is_none()) {
            v.push(Tab::Check);
        }
        v
    }
    /// Se ha cambiado con que se abre.
    fn moved(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self.pick.reset {
            return true;
        }
        self.programs != self.was
    }
    /// Lo que se ha cambiado.
    fn set(&self) -> Set {
        let l = self.load.lock().unwrap();
        let (mut bits, mut dirs) = (self.bits, self.dirs);
        if self.deep && cfg!(unix) {
            // A lo de dentro va todo lo que se ve en el cuadro, aunque no se haya tocado.
            let of = |bit| shared(&l.ones, |o| self.with(o), bit);
            for i in 0..9 {
                let bit = 1 << i;
                if let Some(on) = of(bit) {
                    // El de entrar es solo de las carpetas.
                    set(if i % 3 == 0 { &mut dirs } else { &mut bits }, bit, on);
                }
            }
        }
        // A cada uno, lo que admite y no tenia ya.
        let meta: Vec<(PathBuf, Change)> = l.metas.iter().filter_map(|(p, m)| {
            let c = Change { fields: self.fields.iter().filter(|f| m.fields.iter().any(|x| x.0 == f.0 && x.1 != f.1)).cloned().collect(), clean: self.clean.filter(|c| m.clean.contains(c)) };
            (!c.is_empty()).then(|| (p.clone(), c))
        }).collect();
        let name = Some(self.name.clone()).filter(|n| self.items.len() == 1 && !self.remote && *n != name_of(&self.items[0]));
        Set { bits, dirs, deep: self.deep, meta, name }
    }
}

fn row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(LABEL, 18.0), Sense::hover());
        line(ui.painter(), pos2(r.left(), r.top() + 9.0), label, sans(13.0), DIM, LABEL - 10.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            add(ui);
        });
    });
}

/// Un valor, que se puede elegir con el raton y copiar.
fn told(ui: &mut egui::Ui, t: impl Into<String>) {
    ui.add(egui::Label::new(RichText::new(t).font(sans(13.0)).color(TEXT)).wrap().selectable(true));
}

fn value(ui: &mut egui::Ui, label: &str, t: impl Into<String>) {
    row(ui, label, |ui| told(ui, t));
}

fn small(ui: &mut egui::Ui, t: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(RichText::new(t).font(sans(12.0)).color(color)).wrap());
}

fn head(ui: &mut egui::Ui, t: &str) {
    ui.add_space(6.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, LINE));
    ui.add_space(2.0);
    if !t.is_empty() {
        small(ui, t, DIM);
    }
}

fn exact(n: u64) -> String {
    let t = n.to_string();
    let mut out = String::new();
    for (i, c) in t.chars().enumerate() {
        if i > 0 && (t.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    if n < 1000 { size(n) } else { format!("{} ({out} bytes)", size(n)) }
}

/// Una casilla que puede estar a medias.
fn tick(ui: &mut egui::Ui, on: bool, now: Option<bool>, label: &str) -> Option<bool> {
    let mut b = now.unwrap_or(false);
    ui.add_enabled(on, egui::Checkbox::new(&mut b, label).indeterminate(now.is_none())).clicked().then(|| now != Some(true))
}

impl App {
    pub fn open_props(&mut self, items: Vec<PathBuf>) {
        if items.is_empty() {
            return;
        }
        let remote = items.iter().any(|p| core_remote::is_remote(p));
        let load = Arc::new(Mutex::new(Load { busy: true, ..Default::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        let (l, s, v, ctx, dirs) = (load.clone(), stop.clone(), items.clone(), self.ctx.clone(), crate::preview::Look::dirs(self.cfg.dir.as_ref()));
        // El nombre del hilo dice que un archivo estropeado no es un fallo del programa.
        let _ = std::thread::Builder::new().name(core_preview::THREAD.into()).stack_size(16 << 20).spawn(move || read(&v, &dirs, &l, &|| s.load(Relaxed), &|| ctx.request_repaint()));
        let one = (items.len() == 1 && !remote && !items[0].is_dir()).then(|| items[0].clone());
        let programs = one.as_deref().map(platform::apps::programs).unwrap_or_default();
        self.props = Some(Props {
            name: if items.len() == 1 { name_of(&items[0]) } else { String::new() },
            was: programs.clone(),
            programs,
            #[cfg(target_os = "linux")]
            pick: Pick::default(),
            #[cfg(target_os = "linux")]
            mime: one.as_deref().map(platform::apps::mime).unwrap_or_default(),
            #[cfg(not(target_os = "linux"))]
            mime: String::new(),
            items, remote, tab: Tab::General, load, stop, fresh: true, bits: Bits::default(), dirs: Bits::default(), deep: false, fields: Vec::new(), clean: None, sums: Default::default(), asked: false, p: Default::default(), paste: String::new(), said: String::new(),
        });
    }

    fn apply_props(&mut self) {
        let Some(p) = self.props.take() else { return };
        #[cfg(target_os = "linux")]
        if p.moved() {
            let gone: Vec<Program> = p.was.iter().filter(|a| !p.programs.iter().any(|b| b.id == a.id)).cloned().collect();
            let r = if p.pick.reset && p.programs == p.was { platform::apps::reset_programs(&p.items[0]) } else { platform::apps::set_programs(&p.items[0], &p.programs, &gone) };
            match r {
                Ok(()) => {
                    let now = platform::apps::programs(&p.items[0]);
                    self.note(now.first().map_or("Los archivos como este se quedan sin programa".into(), |a| format!("Los archivos como este se abren con {}", a.name)));
                }
                Err(e) => self.note(format!("No se ha podido cambiar el programa: {e}")),
            }
        }
        let s = p.set();
        if !s.is_empty() {
            self.queue.add(Task::Props { items: p.items.clone(), set: s });
        }
    }

    pub fn props_box(&mut self, ui: &mut egui::Ui) {
        let Some(mut p) = self.props.take() else { return };
        let (accent, all) = (self.cfg.accent, self.ctx.content_rect());
        let r = Rect::from_center_size(all.center(), vec2((all.width() - 24.0).min(640.0), (all.height() - 24.0).min(620.0))).round();
        let popup = egui::Popup::is_any_open(ui.ctx());
        let (mut close, mut go, mut turn) = (false, false, 0isize);
        let tabs = p.tabs();
        if !tabs.contains(&p.tab) {
            p.tab = Tab::General;
        }
        ui.input_mut(|i| {
            if !popup {
                close = i.consume_key(Modifiers::NONE, Key::Escape);
            }
            go = i.consume_key(Modifiers::CTRL, Key::Enter);
            turn = isize::from(i.consume_key(Modifiers::CTRL, Key::PageDown) || i.consume_key(Modifiers::CTRL, Key::Tab)) - isize::from(i.consume_key(Modifiers::CTRL, Key::PageUp) || i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab));
        });
        let at = tabs.iter().position(|t| *t == p.tab).unwrap_or(0) as isize;
        p.tab = tabs[(at + turn).rem_euclid(tabs.len() as isize) as usize];
        let icons = self.icons.clone();
        let mut copy: Option<Vec<PathBuf>> = None;
        egui::Area::new(egui::Id::unique("propiedades")).order(egui::Order::Foreground).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            let q = ui.painter().clone();
            q.rect(r, 0.0, BG2, Stroke::new(1.0, accent), StrokeKind::Outside);
            let one = p.load.lock().unwrap().ones.first().cloned();
            let (first, many) = (p.items[0].clone(), p.items.len() > 1);
            let dir = one.as_ref().map_or_else(|| first.extension().is_none(), |o| o.dir);
            let icon = if dir { Icon::Folder } else { Icon::File(first.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()) };
            icons.draw(&q, pos2(r.left() + 30.0, r.top() + 28.0), 32.0, icon, false);
            let title = if many { plural(p.items.len(), "elemento", "elementos") } else { name_of(&first) };
            line(&q, pos2(r.left() + 58.0, r.top() + 28.0), &title, sans(15.0), TEXT, r.width() - 76.0);
            // Las pestañas.
            let bar = Rect::from_min_size(pos2(r.left(), r.top() + 54.0), vec2(r.width(), 30.0));
            q.hline(bar.x_range(), bar.bottom(), Stroke::new(1.0, LINE));
            let mut x = bar.left() + 14.0;
            for t in &tabs {
                let g = q.layout_no_wrap(t.name().into(), sans(13.5), if *t == p.tab { TEXT } else { DIM });
                let tr = Rect::from_min_size(pos2(x, bar.top()), vec2(g.size().x + 20.0, bar.height()));
                let resp = ui.interact(tr, ui.scope_id().with(t.name()), Sense::click());
                if resp.clicked() {
                    p.tab = *t;
                }
                if *t == p.tab || resp.hovered() {
                    q.hline(tr.x_range(), bar.bottom() - 1.0, Stroke::new(2.0, if *t == p.tab { accent } else { DIM }));
                }
                q.galley(tr.center() - g.size() / 2.0, g, TEXT);
                x = tr.right();
            }
            let body = Rect::from_min_max(pos2(r.left() + 18.0, bar.bottom() + 10.0), pos2(r.right() - 6.0, r.bottom() - 48.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                ui.set_clip_rect(body);
                ScrollArea::vertical().id_salt(("propiedades", p.tab.name())).auto_shrink(false).show(ui, |ui| {
                    ui.set_width(body.width() - 14.0);
                    ui.spacing_mut().item_spacing = vec2(6.0, 7.0);
                    match p.tab {
                        Tab::General => general(ui, &mut p, &mut copy),
                        Tab::Modes => modes(ui, &mut p),
                        Tab::Details => details(ui, &mut p),
                        Tab::Check => check(ui, &mut p),
                        #[cfg(target_os = "linux")]
                        Tab::Open => opens(ui, &mut p, &icons, accent),
                        #[cfg(not(target_os = "linux"))]
                        Tab::Open => {}
                    }
                    ui.add_space(8.0);
                });
            });
            let foot = Rect::from_min_max(pos2(r.left(), r.bottom() - 42.0), r.max).shrink2(vec2(18.0, 8.0));
            q.hline(r.x_range(), r.bottom() - 42.0, Stroke::new(1.0, LINE));
            let bad = if many || p.remote { None } else { core_ops::valid_name(&p.name).err().filter(|_| p.name != name_of(&first)) };
            let any = (!p.set().is_empty() || p.moved()) && bad.is_none();
            ui.scope_builder(egui::UiBuilder::new().max_rect(foot), |ui| {
                ui.horizontal_centered(|ui| {
                    go &= any;
                    go |= ui.add_enabled(any, Button::new("Aplicar (Ctrl+Intro)")).clicked();
                    close |= ui.button("Cerrar (Esc)").clicked();
                    if !p.said.is_empty() {
                        small(ui, &p.said, RED);
                    }
                    if let Some(b) = bad {
                        small(ui, b, RED);
                    }
                });
            });
        });
        if let Some(v) = copy {
            self.clip_paths(&v);
        }
        if close {
            return;
        }
        self.props = Some(p);
        if go {
            self.apply_props();
        }
    }
}

fn general(ui: &mut egui::Ui, p: &mut Props, copy: &mut Option<Vec<PathBuf>>) {
    let load = p.load.clone();
    let l = load.lock().unwrap();
    let (first, many) = (p.items[0].clone(), p.items.len() > 1);
    let (files, dirs) = (l.ones.iter().filter(|o| !o.dir).count(), l.ones.iter().filter(|o| o.dir).count());
    let one = l.ones.first().cloned();
    if let (Some(e), false) = (one.as_ref().and_then(|o| o.error.clone()), many) {
        small(ui, format!("No se puede leer: {e}"), RED);
    }
    if many {
        let v: Vec<String> = [(files, "archivo", "archivos"), (dirs, "carpeta", "carpetas")].into_iter().filter(|x| x.0 > 0).map(|x| plural(x.0, x.1, x.2)).collect();
        value(ui, "Elegidos", v.join(" y "));
    } else {
        // La raiz de un disco no tiene nombre que cambiar.
        let fixed = p.remote || first.file_name().is_none();
        row(ui, "Nombre", |ui| {
            if fixed {
                return told(ui, name_of(&first));
            }
            let t = ui.add(TextEdit::singleline(&mut p.name).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(6, 4)));
            if std::mem::take(&mut p.fresh) {
                t.request_focus();
            }
        });
        if let Some(o) = &one {
            let k = core_vfs::described(&name_of(&first), o.dir);
            let k = if o.link.is_some() { format!("Enlace a: {}", k.to_lowercase()) } else { k };
            value(ui, "Tipo", if p.mime.is_empty() || o.dir { k } else { format!("{k}   ({})", p.mime) });
        }
    }
    let up = core_vfs::up(&first).unwrap_or_else(|| first.clone());
    let together = p.items.iter().all(|i| core_vfs::up(i).as_deref() == Some(&up));
    row(ui, "Está en", |ui| {
        told(ui, if together || !many { up.display().to_string() } else { "varias carpetas".into() });
        if ui.small_button(if many { "Copiar las rutas" } else { "Copiar la ruta" }).clicked() {
            *copy = Some(p.items.clone());
        }
    });
    if let Some(to) = one.as_ref().filter(|_| !many).and_then(|o| o.link.clone()) {
        row(ui, "Apunta a", |ui| {
            told(ui, to.display().to_string());
            if !first.exists() {
                small(ui, "No existe: el enlace está roto", RED);
            }
        });
    }
    head(ui, "");
    let bytes: u64 = l.ones.iter().filter(|o| !o.dir).map(|o| o.size).sum();
    let sum = l.sum.clone().unwrap_or_default();
    let busy = dirs > 0 && l.sum.as_ref().is_none_or(|s| s.busy);
    value(ui, "Tamaño", format!("{}{}", exact(bytes + sum.bytes), if busy { "   contando…" } else { "" }));
    if let Some(d) = l.stat.disk.filter(|_| !many) {
        let d = if dirs == 0 { Some(d) } else { Some(sum.disk).filter(|d| *d > 0) };
        if let Some(d) = d {
            value(ui, "Ocupa en el disco", size(d));
        }
    }
    if dirs > 0 {
        let mut v = vec![format!("{} y {}", plural(files + sum.files, "archivo", "archivos"), plural(sum.dirs + if many { dirs } else { 0 }, "carpeta", "carpetas"))];
        v.extend((sum.hidden > 0).then(|| plural(sum.hidden, "oculto", "ocultos")));
        v.extend((sum.empty > 0).then(|| plural(sum.empty, "carpeta vacía", "carpetas vacías")));
        value(ui, "Contiene", v.join(", "));
        let mut k: Vec<(usize, (usize, u64))> = sum.kinds.iter().copied().enumerate().filter(|k| k.1 .0 > 0).collect();
        k.sort_by_key(|k| std::cmp::Reverse(k.1 .1));
        for (i, (n, b)) in k {
            value(ui, &format!("    {}", KINDS[i]), format!("{}   {}", size(b), plural(n, "archivo", "archivos")));
        }
    }
    if let (Some(o), false) = (&one, many) {
        head(ui, "");
        for (n, t) in [("Modificado", o.modified), ("Creado", o.created), ("Último acceso", o.accessed)] {
            if t.is_some() {
                value(ui, n, date(t));
            }
        }
        if l.stat.links > 1 {
            value(ui, "Otros nombres", format!("El mismo archivo está con {} nombres (enlaces duros)", l.stat.links));
        }
    }
    if let Some(v) = &l.stat.volume {
        value(ui, "Disco", format!("{} ({}): {} libres de {}", v.root.display(), v.kind, size(v.free), size(v.total)));
    }
    if many || dirs > 0 || p.remote {
        return;
    }
    head(ui, "");
    row(ui, "Se abre con", |ui| {
        ui.horizontal(|ui| {
            if cfg!(windows) {
                // Windows solo deja elegirlo en su cuadro.
                #[cfg(windows)]
                {
                    told(ui, p.programs.first().map_or("Ninguno".to_string(), |a| a.name.clone()));
                    if ui.small_button("Cambiar…").clicked() {
                        let _ = platform::apps::choose(&first);
                    }
                }
            } else {
                let mut now = 0;
                if p.programs.is_empty() {
                    told(ui, "Ningún programa");
                } else {
                    egui::ComboBox::from_id_salt("programa").selected_text(p.programs[0].name.clone()).width(260.0).show_ui(ui, |ui| {
                        for (i, a) in p.programs.iter().enumerate() {
                            ui.selectable_value(&mut now, i, &a.name);
                        }
                    });
                }
                if now > 0 {
                    let a = p.programs.remove(now);
                    p.programs.insert(0, a);
                }
                if ui.button("Otro programa…").clicked() {
                    p.tab = Tab::Open;
                }
            }
        });
    });
    #[cfg(unix)]
    {
        let on = l.stat.mine && l.stat.volume.as_ref().is_none_or(|v| v.modes);
        let now = shared(&l.ones, |o| p.with(o), 0o100);
        let mut to = None;
        row(ui, "", |ui| to = tick(ui, on, now, "Se puede ejecutar como programa"));
        if let Some(to) = to {
            // A quien lo pueda leer.
            let m = l.ones[0].bits;
            for bit in [0o100, 0o010, 0o001].into_iter().filter(|b| !to || m & (b << 2) != 0) {
                set(&mut p.bits, bit, to);
            }
        }
    }
}

/// Con que se abre ese tipo de archivo: una lista por orden, en la que manda el primero.
#[cfg(target_os = "linux")]
fn opens(ui: &mut egui::Ui, p: &mut Props, icons: &crate::icons::Icons, accent: Color32) {
    use egui::{Align2, FontId};
    const ROW: f32 = 28.0;
    const MOST: usize = 6;
    let kind = core_vfs::described(&name_of(&p.items[0]), false);
    small(ui, format!("Para todos los archivos de tipo {kind} ({}). Manda el primero; los demás salen en «Abrir con» en este orden.", p.mime), DIM);
    let face = |a: &Program| if a.icon.is_empty() { Icon::Tool(crate::icons::Tool::Run) } else { Icon::Named(a.icon.clone()) };
    // Una fila: icono, nombre y algo a la derecha.
    let one = |ui: &mut egui::Ui, a: &Program, on: bool, right: &str| {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        let q = ui.painter();
        if on || resp.hovered() {
            q.rect_filled(r, 0.0, if on { accent.gamma_multiply(0.45) } else { LINE });
        }
        icons.draw(q, pos2(r.left() + 18.0, r.center().y), 18.0, face(a), false);
        line(q, pos2(r.left() + 36.0, r.center().y), &a.name, sans(13.0), TEXT, r.width() - 190.0);
        q.text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, right, FontId::proportional(12.0), DIM);
        resp
    };
    let n = p.programs.len();
    p.pick.sel = p.pick.sel.min(n.saturating_sub(1));
    // Con las teclas, salvo que se este escribiendo.
    let (mut step, mut first, mut drop_it, mut walk) = (0isize, false, false, 0isize);
    if !ui.ctx().egui_wants_keyboard_input() {
        ui.input_mut(|i| {
            step = isize::from(i.consume_key(Modifiers::ALT, Key::ArrowDown)) - isize::from(i.consume_key(Modifiers::ALT, Key::ArrowUp));
            walk = isize::from(i.consume_key(Modifiers::NONE, Key::ArrowDown)) - isize::from(i.consume_key(Modifiers::NONE, Key::ArrowUp));
            drop_it = i.consume_key(Modifiers::NONE, Key::Delete);
            first = i.consume_key(Modifiers::NONE, Key::Enter);
        });
    }
    p.pick.sel = p.pick.sel.saturating_add_signed(walk).min(n.saturating_sub(1));
    egui::Frame::new().stroke(Stroke::new(1.0, LINE)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.set_width(ui.available_width());
        if n == 0 {
            ui.add_space(6.0);
            small(ui, "   Ningún programa", DIM);
            ui.add_space(6.0);
        }
        for i in 0..n {
            let resp = one(ui, &p.programs[i], i == p.pick.sel, if i == 0 { "Predeterminado" } else { "" });
            if resp.clicked() {
                p.pick.sel = i;
                resp.surrender_focus();
            }
            if resp.double_clicked() {
                (p.pick.sel, first) = (i, true);
            }
        }
    });
    let sel = p.pick.sel;
    // Tras pulsar un boton, las teclas siguen siendo de la lista.
    let mut back = false;
    ui.horizontal(|ui| {
        first |= ui.add_enabled(n > 0 && sel > 0, Button::new("Predeterminado (Intro)")).clicked();
        step -= isize::from(ui.add_enabled(sel > 0, Button::new("Subir (Alt+↑)")).clicked());
        step += isize::from(ui.add_enabled(sel + 1 < n, Button::new("Bajar (Alt+↓)")).clicked());
        drop_it |= ui.add_enabled(n > 0, Button::new("Quitar (Supr)")).clicked();
    });
    if n > 0 {
        back = drop_it || first || step != 0;
        let to = if first { 0 } else { sel.saturating_add_signed(step).min(n - 1) };
        if drop_it {
            p.programs.remove(sel);
        } else if to != sel {
            let a = p.programs.remove(sel);
            p.programs.insert(to, a);
            p.pick.sel = to;
        }
    }
    head(ui, "");
    row(ui, "Añadir", |ui| {
        ui.add(TextEdit::singleline(&mut p.pick.text).hint_text("Busca un programa, o escribe una orden: gimp -n %f").desired_width(f32::INFINITY).margin(egui::Margin::symmetric(6, 4)));
    });
    let all = p.pick.all.get_or_insert_with(platform::apps::every);
    let q = core_vfs::plain(p.pick.text.trim());
    let mut fits: Vec<(i32, &Program)> = all.iter().filter(|a| !p.programs.iter().any(|b| b.id == a.id)).filter_map(|a| Some((core_search::fuzzy(&q, &core_vfs::plain(&a.name))?, a))).collect();
    fits.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut add = None;
    for (_, a) in fits.iter().take(MOST) {
        if one(ui, a, false, "Añadir").clicked() {
            add = Some((*a).clone());
        }
    }
    if fits.len() > MOST {
        small(ui, format!("y {} más: escribe para buscar", fits.len() - MOST), DIM);
    }
    // Lo escrito tambien puede ser una orden.
    if !q.is_empty() {
        match platform::apps::custom(&p.pick.text, p.pick.console) {
            Ok(a) => {
                ui.horizontal(|ui| {
                    if ui.button("Añadir como orden").clicked() {
                        add = Some(a);
                    }
                    ui.checkbox(&mut p.pick.console, "En una terminal");
                });
                small(ui, "%f es el archivo. Si no lo pones, va al final.", DIM);
            }
            Err(e) if fits.is_empty() => small(ui, format!("Ningún programa se llama así. Como orden: {e}."), DIM),
            Err(_) => {}
        }
    }
    if let Some(a) = add.filter(|a| !p.programs.iter().any(|b| b.id == a.id)) {
        p.programs.push(a);
        p.pick.sel = p.programs.len() - 1;
        p.pick.text.clear();
        back = true;
    }
    if back {
        ui.memory_mut(|m| if let Some(id) = m.focused() { m.surrender_focus(id) });
    }
    head(ui, "");
    ui.horizontal(|ui| {
        if ui.checkbox(&mut p.pick.reset, "Volver a lo que trae el sistema").changed() && p.pick.reset {
            p.programs = p.was.clone();
        }
    });
    if p.pick.reset && p.programs != p.was {
        p.pick.reset = false;
    }
}

#[cfg(unix)]
fn modes(ui: &mut egui::Ui, p: &mut Props) {
    let load = p.load.clone();
    let l = load.lock().unwrap();
    if l.ones.is_empty() {
        return;
    }
    let keeps = l.stat.volume.as_ref().is_none_or(|v| v.modes);
    let on = l.stat.mine && keeps;
    if p.items.len() == 1 {
        value(ui, "Dueño", &l.stat.owner);
        value(ui, "Grupo", &l.stat.group);
    }
    if !keeps {
        small(ui, format!("Este disco es {}: no guarda permisos de Linux, así que aquí no se pueden cambiar.", l.stat.volume.as_ref().map_or("", |v| &v.kind)), DIM);
    } else if !on {
        small(ui, "Solo su dueño o el administrador pueden cambiarlos.", DIM);
    }
    let dirs = l.ones.iter().any(|o| o.dir);
    if p.items.len() == 1 || !on {
        head(ui, "Quién puede hacer qué");
    }
    const LEVELS: [(&str, u32); 4] = [("Nada", 0), ("Solo ver", 0o4), ("Ver y modificar", 0o6), ("Solo modificar", 0o2)];
    for (who, up) in [("El dueño", 6), ("El grupo", 3), ("Los demás", 0)] {
        let get = |bit: u32| shared(&l.ones, |o| p.with(o), bit << up);
        let now = Some((get(0o4), get(0o2))).and_then(|(r, w)| Some(u32::from(r?) * 4 + u32::from(w?) * 2));
        let mut to = now;
        row(ui, who, |ui| {
            ui.add_enabled_ui(on, |ui| {
                egui::ComboBox::from_id_salt(who).selected_text(now.map_or(MANY, |n| LEVELS.iter().find(|x| x.1 == n).map_or("", |x| x.0))).width(200.0).show_ui(ui, |ui| {
                    for (t, v) in LEVELS.iter().take(3) {
                        ui.selectable_value(&mut to, Some(*v), *t);
                    }
                });
            });
        });
        if let Some(v) = to.filter(|_| to != now) {
            set(&mut p.bits, 0o4 << up, v & 4 != 0);
            set(&mut p.bits, 0o2 << up, v & 2 != 0);
            // En una carpeta, sin poder entrar no se ve nada.
            set(&mut p.dirs, 1 << up, v != 0);
        }
    }
    head(ui, "En detalle");
    let mut hits = Vec::new();
    egui::Grid::new("permisos").num_columns(4).spacing(vec2(26.0, 7.0)).show(ui, |ui| {
        for t in ["", "Leer", "Escribir", if l.ones.iter().all(|o| o.dir) { "Entrar" } else if dirs { "Ejecutar o entrar" } else { "Ejecutar" }] {
            ui.label(RichText::new(t).font(sans(12.5)).color(DIM));
        }
        ui.end_row();
        for (who, up) in [("Dueño", 6), ("Grupo", 3), ("Los demás", 0)] {
            ui.label(RichText::new(who).font(sans(13.0)).color(TEXT));
            for b in [4, 2, 1] {
                let bit = b << up;
                hits.extend(tick(ui, on, shared(&l.ones, |o| p.with(o), bit), "").map(|to| (bit, to)));
            }
            ui.end_row();
        }
    });
    for (bit, to) in hits {
        set(&mut p.bits, bit, to);
        // Lo dicho a mano manda sobre lo que se puso por nivel.
        (p.dirs.on, p.dirs.off) = (p.dirs.on & !bit, p.dirs.off & !bit);
    }
    if let [o] = &l.ones[..] {
        let m = p.with(o).over(o.bits);
        row(ui, "En números", |ui| {
            ui.add(egui::Label::new(RichText::new(format!("{:03o}   {}", m, letters(m))).monospace().size(13.0).color(TEXT)).selectable(true));
        });
    }
    if dirs {
        head(ui, "");
        ui.add_enabled(on, egui::Checkbox::new(&mut p.deep, "Aplicarlo también a todo lo que hay dentro"));
        if p.deep {
            small(ui, "Los archivos de dentro cambian en leer y escribir. Si se pueden ejecutar o no, se queda como estaba en cada uno.", DIM);
        }
    }
}

#[cfg(windows)]
fn modes(ui: &mut egui::Ui, p: &mut Props) {
    let load = p.load.clone();
    let l = load.lock().unwrap();
    if l.ones.is_empty() {
        return;
    }
    let only_dirs = l.ones.iter().all(|o| o.dir);
    for (bit, t) in [(1, "Solo lectura"), (2, "Oculto")] {
        // En una carpeta, «solo lectura» no quiere decir nada para Windows: vale para lo de dentro.
        let on = bit != 1 || !only_dirs || p.deep;
        if let Some(to) = tick(ui, on, shared(&l.ones, |o| p.with(o), bit), t) {
            set(&mut p.bits, bit, to);
        }
    }
    if l.ones.iter().any(|o| o.dir) {
        ui.checkbox(&mut p.deep, "Aplicarlo también a todo lo que hay dentro");
    }
    if p.items.len() > 1 {
        return;
    }
    head(ui, "Quién tiene acceso");
    if !l.stat.owner.is_empty() {
        value(ui, "Dueño", &l.stat.owner);
    }
    for (who, what) in &l.stat.access {
        value(ui, who, what);
    }
    if l.stat.access.is_empty() {
        small(ui, "Este disco no guarda permisos, o no se pueden leer.", DIM);
    }
    ui.add_space(4.0);
    if ui.button("Propiedades de Windows…").on_hover_text("Para cambiar la seguridad y ver las versiones anteriores").clicked() {
        if let Err(e) = platform::stat::dialog(&p.items[0]) {
            p.said = e;
        }
    }
}

fn details(ui: &mut egui::Ui, p: &mut Props) {
    let load = p.load.clone();
    let l = load.lock().unwrap();
    let many = p.items.len() > 1;
    for (n, v) in &l.details.rows {
        value(ui, n, v);
    }
    if let [(_, m)] = &l.metas[..] {
        if let Some((a, o)) = m.place {
            row(ui, "Ubicación", |ui| {
                told(ui, format!("{a:.5}, {o:.5}"));
                small(ui, "Son la latitud y la longitud: pégalas en un mapa para ver el sitio", DIM);
            });
        }
    }
    if many && l.busy {
        small(ui, format!("Mirando los datos… {}", l.metas.len()), DIM);
    }
    // Lo que se puede escribir.
    let mut have: Vec<Field> = Vec::new();
    for f in l.metas.iter().flat_map(|m| &m.1.fields) {
        if !have.contains(&f.0) {
            have.push(f.0);
        }
    }
    if !have.is_empty() && many {
        small(ui, "Se puede cambiar, en los que lo llevan", DIM);
    } else if !have.is_empty() {
        head(ui, "Se puede cambiar");
    }
    for f in have {
        let all: Vec<&String> = l.metas.iter().flat_map(|m| &m.1.fields).filter(|x| x.0 == f).map(|x| &x.1).collect();
        let same = all.iter().all(|v| *v == all[0]);
        let gone = p.clean == Some(Clean::All) && matches!(f, Field::Taken | Field::Author);
        let mut t = p.fields.iter().find(|x| x.0 == f).map(|x| x.1.clone()).unwrap_or_else(|| if same { all[0].clone() } else { String::new() });
        row(ui, f.name(), |ui| {
            if gone {
                return small(ui, "Se quitará", DIM);
            }
            let hint = if !same { MANY } else if f == Field::Taken { "31/12/2026 18:30" } else { "" };
            if ui.add(TextEdit::singleline(&mut t).desired_width(f32::INFINITY).hint_text(hint).margin(egui::Margin::symmetric(6, 4))).changed() {
                p.fields.retain(|x| x.0 != f);
                p.fields.push((f, t.clone()));
            }
            if f == Field::Taken && p.fields.iter().any(|x| x.0 == f) && core_meta::read_date(&t).is_none() {
                small(ui, "Escríbela como 31/12/2026 18:30", RED);
            }
        });
        if gone {
            p.fields.retain(|x| x.0 != f);
        }
    }
    let count = |c: Clean| l.metas.iter().filter(|m| m.1.clean.contains(&c)).count();
    let (place, whole) = (count(Clean::Place), count(Clean::All));
    if place + whole > 0 {
        head(ui, "Datos personales");
        let mut carries: Vec<&str> = Vec::new();
        for t in l.metas.iter().flat_map(|m| &m.1.carries) {
            if !carries.contains(t) {
                carries.push(t);
            }
        }
        value(ui, if many { "Llevan" } else { "Lleva" }, carries.join(", "));
        let of = |n: usize| if many { format!(" (en {n} de {})", p.items.len()) } else { String::new() };
        for (c, n, t) in [(Clean::Place, place, "Quitar la ubicación"), (Clean::All, whole, "Quitar todos los datos personales")] {
            if n > 0 {
                let mut on = p.clean == Some(c);
                if ui.checkbox(&mut on, format!("{t}{}", of(n))).changed() {
                    p.clean = on.then_some(c);
                }
            }
        }
        if p.clean.is_some() {
            small(ui, "El archivo de antes, con sus datos, va a la papelera. La imagen o el texto no se tocan.", DIM);
        }
    }
    let mut notes: Vec<&str> = Vec::new();
    for n in l.metas.iter().filter_map(|m| m.1.note) {
        if !notes.contains(&n) {
            notes.push(n);
        }
    }
    notes.into_iter().for_each(|n| small(ui, n, DIM));
}

fn check(ui: &mut egui::Ui, p: &mut Props) {
    if !std::mem::replace(&mut p.asked, true) {
        let (f, to, pr, ctx) = (p.items[0].clone(), p.sums.clone(), p.p.clone(), ui.ctx().clone());
        std::thread::spawn(move || {
            let r = core_ops::sums(&f, &pr).map_err(|e| core_ops::explain(&e));
            *to.lock().unwrap() = Some(r);
            ctx.request_repaint();
        });
    }
    small(ui, "Las huellas de un archivo cambian si cambia un solo bit. Sirven para saber si una descarga ha llegado bien.", DIM);
    ui.add_space(2.0);
    let got = p.sums.lock().unwrap().clone();
    let s = match got {
        None => {
            let (done, all) = (p.p.done.load(Relaxed), p.load.lock().unwrap().ones.first().map_or(0, |o| o.size));
            ui.add(egui::ProgressBar::new(if all > 0 { done as f32 / all as f32 } else { 0.0 }).text(format!("Leyendo… {} de {}", size(done), size(all))));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            return;
        }
        Some(Err(e)) => return small(ui, format!("No se puede leer: {e}"), RED),
        Some(Ok(s)) => s,
    };
    for (n, v) in [("MD5", &s.md5), ("SHA-1", &s.sha1), ("SHA-256", &s.sha256), ("BLAKE3", &s.blake3)] {
        row(ui, n, |ui| {
            ui.add(egui::Label::new(RichText::new(v.as_str()).monospace().size(12.0).color(TEXT)).wrap().selectable(true));
            if ui.small_button("Copiar").clicked() {
                ui.ctx().copy_text(v.clone());
            }
        });
    }
    head(ui, "Comparar con la que da la página de la descarga");
    let t = ui.add(TextEdit::singleline(&mut p.paste).desired_width(f32::INFINITY).font(egui::FontId::monospace(12.0)).hint_text("Pégala aquí").margin(egui::Margin::symmetric(6, 5)));
    if std::mem::take(&mut p.fresh) {
        t.request_focus();
    }
    if !p.paste.trim().is_empty() {
        match s.matches(&p.paste) {
            Some(k) => small(ui, format!("Coincide con {k}: el archivo está bien"), GREEN),
            None => small(ui, "No coincide con ninguna: el archivo no es el mismo, o la huella no está entera", RED),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permisos_de_varios() {
        let o = |bits, dir| One { bits, dir, ..Default::default() };
        let v = [o(0o755, true), o(0o644, false)];
        let none = |_: &One| Bits::default();
        assert_eq!((shared(&v, none, 0o400), shared(&v, none, 0o100), shared(&v, none, 0o002)), (Some(true), None, Some(false)));
        assert_eq!(shared(&v, |o| if o.dir { Bits { on: 0, off: 0o100 } } else { Bits::default() }, 0o100), Some(false));
        let mut b = Bits::default();
        set(&mut b, 0o100, true);
        set(&mut b, 0o100, false);
        assert_eq!((b, b.over(0o755)), (Bits { on: 0, off: 0o100 }, 0o655));
        assert_eq!((letters(0o754), exact(1_234_567), exact(12)), ("rwxr-xr--".into(), "1,2 MB (1.234.567 bytes)".into(), "12 B".into()));
    }
}
