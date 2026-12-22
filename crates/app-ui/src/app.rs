//! El estado del programa y lo que hace cada orden. El dibujo esta en `view.rs`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use core_ops::{Queue, Report};
use core_vfs::{SortBy, View, Watcher};
use eframe::egui::{self, pos2, Key, Modifiers, Pos2, Rect};
use platform::dnd::{self, Dnd, Ev};
use platform::{Drive, Place};

use crate::config::{Action, Config, PaneSession, Session, TabSession};
use crate::tab::{Loader, PaneLayout, Tab, TabGroup};

/// Lo que llega de los hilos de trabajo.
pub enum Msg {
    Changed(PathBuf),
    Copied(PathBuf, Report),
    Note(String),
    Places(Vec<Place>),
    Drives(Vec<Drive>),
    Go { side: usize, path: PathBuf, file: bool },
}

/// Lo que piden los elementos de la ventana. Se hace despues de dibujar.
pub enum Cmd {
    Click { side: usize, col: usize, row: usize, toggle: bool, range: bool },
    Column(usize, usize),
    Open(PathBuf),
    Go(usize, PathBuf),
    GoOther(usize, PathBuf),
    NewTab(usize, PathBuf),
    Tab(usize, usize),
    Close(usize, usize),
    Pin(usize, usize),
    Sort(SortBy),
    Do(Action),
    Favorite(PathBuf),
    Unfavorite(PathBuf),
    Drag(Vec<PathBuf>),
    CancelCopy,
    Measure,
    Report,
}

pub struct Edit {
    pub side: usize,
    pub text: String,
    pub fresh: bool,
}

pub struct Measure {
    pub frames: u32,
    pub start: Instant,
    pub cpu: f64,
}

pub struct App {
    pub ctx: egui::Context,
    t0: Instant,
    pub first_ms: Option<f64>,
    pub cfg: Config,
    pub dnd: Dnd,
    pub loader: Loader,
    pub layout: PaneLayout,
    pub focus: usize,
    pub favorites: Vec<PathBuf>,
    pub places: Vec<Place>,
    pub drives: Vec<Drive>,
    pub col_w: f32,
    pub queue: Queue,
    watcher: Watcher,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    dirty: HashSet<PathBuf>,
    flushed: Instant,
    keys: Vec<(Modifiers, Key)>,
    pub edit: Option<Edit>,
    pub cmds: Vec<Cmd>,
    /// Donde se puede soltar en este fotograma; las ultimas mandan.
    pub targets: Vec<(Rect, PathBuf)>,
    pub panes: Vec<Rect>,
    /// Arrastre de archivos dentro de la ventana, donde no lo lleva el sistema.
    pub drag: Option<Vec<PathBuf>>,
    pub over: Option<Pos2>,
    pub tab_drag: Option<(usize, usize)>,
    release_pointer: bool,
    pub page: isize,
    pub status: String,
    pub log: Vec<String>,
    pub diagnostics: bool,
    pub measure: Option<Measure>,
    pub measured: Option<(f64, f64, usize)>,
    pub memory: Option<u64>,
    pub gpu: String,
    saved: Session,
    changed_at: Option<Instant>,
    closing: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, t0: Instant) -> Self {
        let cfg = Config::load();
        let s = cfg.session();
        crate::view::style(&cc.egui_ctx, cfg.accent);
        let ctx = cc.egui_ctx.clone();
        let wake = {
            let c = ctx.clone();
            move || c.request_repaint()
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let by = match s.orden.as_str() {
            "tamano" => SortBy::Size,
            "fecha" => SortBy::Date,
            _ => SortBy::Name,
        };
        let loader = Loader::new(View { by, desc: s.descendente, hidden: s.ocultos }, wake.clone());
        let mut panes: Vec<TabGroup> = s
            .paneles
            .iter()
            .take(2)
            .filter(|p| !p.pestanas.is_empty())
            .map(|p| TabGroup { tabs: p.pestanas.iter().map(|t| Tab::chain(&t.raiz, &t.carpeta, t.fijada, &loader)).collect(), active: p.activa.min(p.pestanas.len() - 1) })
            .collect();
        let mut focus = s.foco;
        let arg = std::env::args_os().nth(1).map(|a| tidy(Path::new(&a)));
        if panes.is_empty() {
            panes.push(TabGroup::one(Tab::open(arg.as_deref().unwrap_or(&home()), &loader)));
        } else if let Some(a) = arg {
            focus = focus.min(panes.len() - 1);
            panes[focus].insert(usize::MAX, Tab::open(&a, &loader));
        }
        let layout = match (panes.pop(), panes.pop()) {
            (Some(right), Some(left)) => PaneLayout::Split { left, right, ratio: s.proporcion.clamp(0.15, 0.85) },
            (Some(g), None) => PaneLayout::Single(g),
            _ => unreachable!(),
        };
        let queue = {
            let (tx, w) = (tx.clone(), wake.clone());
            Queue::new(move |d, r| {
                let _ = tx.send(Msg::Copied(d, r));
                w();
            })
        };
        let watcher = {
            let (tx, w) = (tx.clone(), wake.clone());
            Watcher::new(move |d| {
                let _ = tx.send(Msg::Changed(d));
                w();
            })
        };
        {
            // Las unidades se miran cada tres segundos en su hilo: una de red apagada puede tardar mucho en contestar.
            let (tx, w) = (tx.clone(), wake.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Places(platform::places()));
                let mut last = Vec::new();
                loop {
                    let mut now = platform::drives();
                    // Se redondea para no repintar por cada kilobyte.
                    now.iter_mut().for_each(|d| d.free &= !((1 << 26) - 1));
                    if now != last {
                        if tx.send(Msg::Drives(now.clone())).is_err() {
                            return;
                        }
                        w();
                        last = now;
                    }
                    std::thread::sleep(Duration::from_secs(3));
                }
            });
        }
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut gpu = cc.gl.as_ref().map_or("?".into(), |gl| {
            use eframe::glow::HasContext;
            // SAFETY: el contexto GL es el de la ventana y esta activo aqui.
            unsafe { gl.get_parameter_string(eframe::glow::RENDERER) }
        });
        #[cfg(windows)]
        if let Some(r) = &cc.wgpu_render_state {
            gpu = format!("{} (DirectX)", r.adapter.get_info().name);
        }
        let mut a = Self {
            dnd: Dnd::new(cc, wake), ctx, t0, first_ms: None, loader, focus: focus.min(layout.count() - 1), layout, favorites: s.favoritos.clone(),
            places: Vec::new(), drives: Vec::new(), col_w: s.ancho_columna.clamp(120.0, 900.0), queue, watcher, tx, rx, dirty: HashSet::new(),
            flushed: Instant::now(), keys: Vec::new(), edit: None, cmds: Vec::new(), targets: Vec::new(), panes: Vec::new(), drag: None, over: None,
            tab_drag: None, release_pointer: false, page: 20, status: String::new(), log: Vec::new(), diagnostics: false, measure: None,
            measured: None, memory: None, gpu, saved: s, changed_at: None, closing: false, cfg,
        };
        for n in std::mem::take(&mut a.cfg.notices) {
            a.note(n);
        }
        a
    }

    pub fn note(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.log.push(format!("{:>7.1} s  {}", self.t0.elapsed().as_secs_f32(), self.status));
        if self.log.len() > 200 {
            self.log.remove(0);
        }
    }

    pub fn tab(&mut self) -> &mut Tab {
        self.layout.group(self.focus).tab()
    }

    fn reload_all(&mut self) {
        for t in self.layout.tabs_mut() {
            t.cols.iter_mut().for_each(|c| c.reload(&self.loader));
        }
    }

    fn messages(&mut self) {
        while let Ok(l) = self.loader.rx.try_recv() {
            let failed = l.result.is_err();
            let mut r = Some(l.result);
            for t in self.layout.tabs_mut() {
                if t.fill(l.col, &mut r, &self.loader) {
                    if let (true, Some(c)) = (failed, t.cols.iter().find(|c| c.id == l.col)) {
                        self.watcher.forget(&c.dir);
                    }
                    break;
                }
            }
        }
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Changed(d) => drop(self.dirty.insert(d)),
                Msg::Note(s) => self.note(s),
                Msg::Places(p) => self.places = p,
                Msg::Drives(d) => self.drives = d,
                Msg::Go { side, path, file } => {
                    let side = side.min(self.layout.count() - 1);
                    let t = self.layout.group(side).tab();
                    if file {
                        t.go_file(&path, &self.loader);
                    } else {
                        t.go(&path, &path, &self.loader);
                    }
                }
                Msg::Copied(d, r) => {
                    self.dirty.insert(d.clone());
                    let mut s = if r.cancelled { "Copia cancelada".to_string() } else { format!("{} en {}", plural(r.copied, "elemento copiado", "elementos copiados"), d.display()) };
                    if let Some(e) = r.errors.first() {
                        s += &format!(". {}: {e}", plural(r.errors.len(), "error", "errores"));
                    }
                    self.note(s);
                    for e in r.errors.iter().skip(1).take(50) {
                        self.log.push(format!("           {e}"));
                    }
                }
            }
        }
        // Los avisos llegan a rafagas: como mucho una lectura cada 200 ms.
        if !self.dirty.is_empty() {
            let wait = Duration::from_millis(200).saturating_sub(self.flushed.elapsed());
            if wait.is_zero() {
                let dirty = std::mem::take(&mut self.dirty);
                self.flushed = Instant::now();
                for t in self.layout.tabs_mut() {
                    t.cols.iter_mut().filter(|c| dirty.contains(&c.dir)).for_each(|c| c.reload(&self.loader));
                }
            } else {
                self.ctx.request_repaint_after(wait);
            }
        }
    }

    fn drops(&mut self) {
        let scale = if self.dnd.pixels() { self.ctx.pixels_per_point() } else { self.ctx.zoom_factor() };
        let at = |x: f32, y: f32| pos2(x / scale, y / scale);
        for e in self.dnd.events() {
            match e {
                Ev::Enter { mimes, x, y } => {
                    self.log.push(format!("{:>7.1} s  entra un arrastre: {}", self.t0.elapsed().as_secs_f32(), mimes.join(" | ")));
                    self.over = Some(at(x, y));
                }
                Ev::Motion { x, y } => self.over = Some(at(x, y)),
                Ev::Leave => self.over = None,
                Ev::DropFailed(e) => self.note(format!("No se pudo soltar: {e}")),
                Ev::SourceEnd(ok) => self.log.push(format!("{:>7.1} s  arrastre {}", self.t0.elapsed().as_secs_f32(), if ok { "aceptado" } else { "cancelado" })),
                Ev::Drop { x, y, mime, data, .. } => {
                    let Some(dest) = self.target(at(x, y)) else {
                        self.note("Suéltalo sobre una carpeta");
                        continue;
                    };
                    let (files, urls) = if mime == dnd::URI { dnd::parse_uris(&data) } else { Default::default() };
                    if !files.is_empty() {
                        self.copy(files, dest);
                        continue;
                    }
                    let (name, bytes) = match (dnd::file_name(&mime), mime.strip_prefix("image/")) {
                        (Some(n), _) => (n.to_string(), data),
                        (_, Some(ext)) => (format!("imagen.{}", ext.split([';', '+']).next().unwrap_or("bin")), data),
                        _ if !urls.is_empty() => ("enlace.txt".into(), urls.join("\n").into_bytes()),
                        _ => ("texto.txt".into(), data),
                    };
                    let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(Msg::Note(match core_ops::save_bytes(&dest, &name, &bytes) {
                            Ok(p) => format!("Guardado {}", p.display()),
                            Err(e) => format!("No se pudo guardar {name}: {}", core_ops::explain(&e)),
                        }));
                        let _ = tx.send(Msg::Changed(dest));
                        ctx.request_repaint();
                    });
                }
            }
        }
    }

    pub fn target(&self, at: Pos2) -> Option<PathBuf> {
        self.targets.iter().rev().find(|(r, _)| r.contains(at)).map(|(_, p)| p.clone())
    }

    pub fn copy(&mut self, files: Vec<PathBuf>, dest: PathBuf) {
        let n = files.len();
        // Lo que ya esta en esa carpeta, o es esa carpeta, no se copia: casi siempre es un arrastre sin querer.
        let files: Vec<PathBuf> = files.into_iter().filter(|f| f.parent() != Some(&dest) && *f != dest).collect();
        if files.is_empty() {
            return self.note("Ya está en esa carpeta");
        }
        self.note(format!("Copiando {} a {}", plural(n, "elemento", "elementos"), dest.display()));
        self.queue.copy(files, dest);
    }

    fn keyboard(&mut self) {
        for (m, k) in std::mem::take(&mut self.keys) {
            if let Some(a) = self.cfg.action(m, k) {
                self.act(a);
                continue;
            }
            let (page, shift) = (self.page, m.shift);
            let l = &self.loader;
            let t = self.layout.group(self.focus).tab();
            match k {
                Key::ArrowDown => t.step(1, shift, l),
                Key::ArrowUp => t.step(-1, shift, l),
                Key::PageDown => t.step(page, shift, l),
                Key::PageUp => t.step(-page, shift, l),
                Key::Home => t.step(isize::MIN / 2, shift, l),
                Key::End => t.step(isize::MAX / 2, shift, l),
                Key::ArrowRight => t.right(l),
                Key::ArrowLeft | Key::Backspace => t.left(l),
                Key::Enter => {
                    let c = t.col();
                    if c.cursor.and_then(|i| c.entries.get(i)).is_some_and(|e| e.dir) {
                        t.right(l);
                    } else {
                        // Un Intro con cientos de archivos elegidos no debe abrir cientos de ventanas.
                        let files = c.selected();
                        self.cmds.extend(files.into_iter().take(10).map(Cmd::Open));
                    }
                }
                Key::Escape => {
                    self.tab_drag = None;
                    self.drag = None;
                    self.diagnostics = false;
                }
                _ => {}
            }
        }
    }

    fn act(&mut self, a: Action) {
        let f = self.focus;
        match a {
            Action::NewTab => {
                let d = self.tab().dir().to_path_buf();
                self.run(Cmd::NewTab(f, d));
            }
            Action::CloseTab => {
                let i = self.layout.group(f).active;
                self.run(Cmd::Close(f, i));
            }
            Action::NextTab | Action::PrevTab => {
                let g = self.layout.group(f);
                let n = g.tabs.len();
                let i = (g.active + if a == Action::NextTab { 1 } else { n - 1 }) % n;
                self.run(Cmd::Tab(f, i));
            }
            Action::PinTab => {
                let i = self.layout.group(f).active;
                self.run(Cmd::Pin(f, i));
            }
            Action::Split => {
                if self.layout.is_split() {
                    self.layout.join(f);
                    self.focus = 0;
                } else {
                    let i = self.layout.group(0).active;
                    self.layout.split(i, true, &self.loader);
                    self.focus = 1;
                }
            }
            Action::OtherPane => {
                if self.layout.is_split() {
                    self.focus = 1 - f;
                }
            }
            Action::EditPath => {
                let text = self.tab().dir().display().to_string();
                self.edit = Some(Edit { side: f, text, fresh: true });
            }
            Action::Hidden => {
                self.loader.view.hidden ^= true;
                self.reload_all();
            }
            Action::Reload => self.reload_all(),
            Action::SelectAll => {
                let l = &self.loader;
                let t = self.layout.group(f).tab();
                let c = t.active;
                t.cols[c].sel = (0..t.cols[c].entries.len()).collect();
                t.follow(c, l);
            }
            Action::Home => self.run(Cmd::Go(f, home())),
            Action::Diagnostics => {
                self.diagnostics ^= true;
                self.memory = platform::private_bytes();
            }
        }
    }

    fn run(&mut self, c: Cmd) {
        let l = &self.loader;
        match c {
            Cmd::Click { side, col, row, toggle, range } => {
                self.focus = side;
                self.layout.group(side).tab().click(col, row, toggle, range, l);
            }
            Cmd::Column(side, col) => {
                self.focus = side;
                let t = self.layout.group(side).tab();
                t.cols[col].sel.clear();
                t.cols[col].cursor = None;
                t.active = col;
                t.follow(col, l);
            }
            Cmd::Open(p) => {
                if let Err(e) = platform::open(&p) {
                    self.note(format!("No se pudo abrir: {e}"));
                }
            }
            Cmd::Go(side, p) => {
                self.focus = side;
                let t = self.layout.group(side).tab();
                // Si la carpeta ya es una de las columnas, se vuelve a ella sin perder las anteriores.
                if let Some(i) = t.cols.iter().position(|c| c.dir == p) {
                    self.run(Cmd::Column(side, i));
                } else {
                    t.go(&p, &p, l);
                }
            }
            Cmd::GoOther(side, p) => {
                if self.layout.is_split() {
                    self.layout.group(1 - side).insert(usize::MAX, Tab::open(&p, l));
                    self.focus = 1 - side;
                } else {
                    let i = self.layout.group(0).active;
                    let n = self.layout.group(0).tabs.len();
                    self.layout.group(0).insert(usize::MAX, Tab::open(&p, l));
                    self.layout.split(n, true, l);
                    self.layout.group(0).active = i;
                    self.focus = 1;
                }
            }
            Cmd::NewTab(side, p) => {
                self.focus = side;
                self.layout.group(side).insert(usize::MAX, Tab::open(&p, l));
            }
            Cmd::Tab(side, i) => {
                self.focus = side;
                let g = self.layout.group(side);
                if g.active != i {
                    g.active = i;
                    // Las pestanas de detras no se vigilan: se ponen al dia al volver a ellas.
                    g.tab().cols.iter_mut().for_each(|c| c.reload(l));
                }
            }
            Cmd::Close(side, i) => {
                let split = self.layout.is_split();
                let g = self.layout.group(side);
                if g.tabs[i].pinned {
                    self.note("La pestaña está fijada: suéltala antes de cerrarla");
                } else if split || g.tabs.len() > 1 {
                    g.take(i);
                    if self.layout.collapse() {
                        self.focus = 0;
                    }
                }
            }
            Cmd::Pin(side, i) => self.layout.group(side).toggle_pin(i),
            Cmd::Sort(by) => {
                let v = &mut self.loader.view;
                v.desc = if v.by == by { !v.desc } else { by != SortBy::Name };
                v.by = by;
                self.reload_all();
            }
            Cmd::Do(a) => self.act(a),
            Cmd::Favorite(p) => {
                if !self.favorites.contains(&p) {
                    self.favorites.push(p);
                }
            }
            Cmd::Unfavorite(p) => self.favorites.retain(|f| *f != p),
            Cmd::Drag(paths) => {
                self.log.push(format!("{:>7.1} s  se arrastra {}", self.t0.elapsed().as_secs_f32(), plural(paths.len(), "elemento", "elementos")));
                if self.dnd.from_the_start() {
                    self.dnd.start(&paths);
                    self.release_pointer = true;
                } else {
                    self.drag = Some(paths);
                }
            }
            Cmd::CancelCopy => self.queue.cancel(),
            Cmd::Measure => {
                self.measured = None;
                self.tab().col().off = 0.0;
                self.measure = Some(Measure { frames: 0, start: Instant::now(), cpu: 0.0 });
            }
            Cmd::Report => self.report(),
        }
    }

    /// Arrastre dentro de la ventana en Windows y X11; al salir de ella pasa a llevarlo el sistema.
    fn inner_drag(&mut self) {
        if self.drag.is_none() {
            return;
        }
        let (pos, down) = self.ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let inside = pos.filter(|p| self.ctx.content_rect().contains(*p));
        self.over = inside;
        match inside {
            Some(p) if !down => {
                let files = self.drag.take().unwrap();
                self.over = None;
                match self.target(p) {
                    Some(d) => self.copy(files, d),
                    None => self.note("Suéltalo sobre una carpeta"),
                }
            }
            Some(_) => {}
            None => {
                let files = self.drag.take().unwrap();
                self.log.push(format!("{:>7.1} s  sale de la ventana ({pos:?})", self.t0.elapsed().as_secs_f32()));
                if self.dnd.error().is_none() {
                    self.release_pointer = true;
                    self.dnd.start(&files);
                }
            }
        }
    }

    pub fn go_text(&mut self, side: usize, text: &str) {
        let t = text.trim().trim_matches('"');
        let mut p = match dnd::parse_uris(t.as_bytes()).0.pop() {
            Some(p) => p,
            None => PathBuf::from(t),
        };
        if let Ok(r) = p.strip_prefix("~") {
            p = home().join(r);
        }
        if p.is_relative() {
            p = self.layout.group(side).tab().dir().join(p);
        }
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let p = tidy(&p);
            let _ = tx.send(match std::fs::metadata(&p) {
                Ok(m) => Msg::Go { side, path: p, file: !m.is_dir() },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Msg::Note(format!("No existe {}", p.display())),
                Err(e) => Msg::Note(format!("{}: {}", p.display(), core_ops::explain(&e))),
            });
            ctx.request_repaint();
        });
    }

    fn snapshot(&self) -> Session {
        let paneles = self
            .layout
            .groups()
            .iter()
            .map(|g| PaneSession { activa: g.active, pestanas: g.tabs.iter().map(|t| TabSession { raiz: t.cols[0].dir.clone(), carpeta: t.dir().to_path_buf(), fijada: t.pinned }).collect() })
            .collect();
        let v = self.loader.view;
        Session {
            ocultos: v.hidden,
            orden: match v.by {
                SortBy::Name => "nombre",
                SortBy::Size => "tamano",
                SortBy::Date => "fecha",
            }
            .into(),
            descendente: v.desc,
            ancho_columna: self.col_w,
            proporcion: if let PaneLayout::Split { ratio, .. } = self.layout { ratio } else { self.saved.proporcion },
            foco: self.focus,
            favoritos: self.favorites.clone(),
            paneles,
        }
    }

    fn save(&mut self, now: bool) {
        let s = self.snapshot();
        if s == self.saved {
            self.changed_at = None;
            return;
        }
        let since = self.changed_at.get_or_insert_with(Instant::now).elapsed();
        if !now && since < Duration::from_secs(1) {
            self.ctx.request_repaint_after(Duration::from_secs(1) - since);
            return;
        }
        if let Err(e) = self.cfg.save_session(&s) {
            self.note(format!("No se pudo guardar la sesión: {e}"));
        }
        self.saved = s;
        self.changed_at = None;
    }

    pub fn report_text(&self) -> String {
        let env = |k: &str| std::env::var(k).unwrap_or_else(|_| "-".into());
        let mut s = format!(
            "INFORME DOCFILES {}\nSistema: {} {} | escritorio: {} | sesión: {} | GPU: {}\nEscala: {}\nPortable: {}\nArrastre del sistema: {}\nPrimer fotograma: {:.0} ms\nMemoria privada: {}\n",
            env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH, env("XDG_CURRENT_DESKTOP"), env("XDG_SESSION_TYPE"), self.gpu,
            self.ctx.pixels_per_point(), if self.cfg.portable { "sí" } else { "no" }, self.dnd.error().map_or("sí".into(), |e| format!("NO ({e})")),
            self.first_ms.unwrap_or(0.0), platform::private_bytes().map_or("?".into(), |m| format!("{:.0} MB", m as f64 / 1048576.0)),
        );
        if let Some((fps, ms, n)) = self.measured {
            s += &format!("Desplazar {}: {fps:.0} FPS, {ms:.2} ms de CPU por fotograma\n", plural(n, "elemento", "elementos"));
        }
        s + "\nRegistro:\n" + &self.log.join("\n") + "\n"
    }

    fn report(&mut self) {
        let Some(d) = self.cfg.dir.clone() else { return self.note("No hay dónde guardar el informe") };
        let f = d.join("informe.txt");
        match std::fs::write(&f, self.report_text()) {
            Ok(()) => self.note(format!("Informe guardado en {}", f.display())),
            Err(e) => self.note(format!("No se pudo guardar el informe: {}", core_ops::explain(&e))),
        }
    }
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    let d = n.to_string();
    let mut t = String::new();
    for (i, c) in d.chars().enumerate() {
        // En espanol, el punto de los millares empieza en las cinco cifras.
        if i > 0 && d.len() > 4 && (d.len() - i) % 3 == 0 {
            t.push('.');
        }
        t.push(c);
    }
    format!("{t} {}", if n == 1 { one } else { many })
}

fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map_or_else(|| Path::new("/").to_path_buf(), PathBuf::from)
}

/// Ruta completa y sin «..» en medio.
fn tidy(p: &Path) -> PathBuf {
    let p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut out = PathBuf::new();
    for c in p.components() {
        if c == std::path::Component::ParentDir {
            out.pop();
        } else {
            out.push(c);
        }
    }
    out
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        if std::mem::take(&mut self.release_pointer) {
            // El sistema se quedo con el raton: hay que decirle a egui que el boton se solto.
            let pos = raw.events.iter().rev().find_map(|e| if let egui::Event::PointerMoved(p) = e { Some(*p) } else { None }).unwrap_or(pos2(-1.0, -1.0));
            raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
            raw.events.push(egui::Event::PointerGone);
        }
        // Escribiendo una ruta, las teclas son del cuadro de texto. Si no, son nuestras y egui no mueve su propio foco con ellas.
        if self.edit.is_some() {
            return;
        }
        let keys = &mut self.keys;
        raw.events.retain(|e| match e {
            egui::Event::Key { key, pressed, modifiers, .. } => {
                if *pressed {
                    keys.push((*modifiers, *key));
                }
                *key == Key::Escape
            }
            _ => true,
        });
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let t = Instant::now();
        if self.first_ms.is_none() {
            self.first_ms = Some(self.t0.elapsed().as_secs_f64() * 1e3);
            crate::start::STARTED.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.messages();
        self.drops();
        self.keyboard();
        self.draw(ui);
        self.inner_drag();
        for c in std::mem::take(&mut self.cmds) {
            self.run(c);
            self.ctx.request_repaint();
        }
        self.focus = self.focus.min(self.layout.count() - 1);

        // Se vigilan las carpetas a la vista.
        let watch = self.layout.groups().iter().flat_map(|g| g.tabs[g.active].cols.iter()).filter(|c| c.loaded && c.error.is_none()).map(|c| c.dir.clone()).collect();
        self.watcher.set(watch);
        self.save(false);

        if self.queue.pending() > 0 {
            self.ctx.request_repaint_after(Duration::from_millis(100));
        } else {
            self.closing = false;
        }
        if ui.input(|i| i.viewport().close_requested()) && self.queue.pending() > 0 && !self.closing {
            self.closing = true;
            self.ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.note("Hay una copia en curso. Vuelve a cerrar para cancelarla y salir.");
        }
        if let Some(m) = &mut self.measure {
            m.frames += 1;
            m.cpu += t.elapsed().as_secs_f64() * 1e3;
            if m.frames >= 300 {
                let (fps, ms) = (f64::from(m.frames) / m.start.elapsed().as_secs_f64(), m.cpu / f64::from(m.frames));
                self.measure = None;
                let n = self.tab().col().entries.len();
                self.measured = Some((fps, ms, n));
                self.memory = platform::private_bytes();
            }
            self.ctx.request_repaint();
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save(true);
        self.queue.cancel();
        let t = Instant::now();
        while self.queue.pending() > 0 && t.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(10));
        }
        // El hilo del arrastre usa la conexion de la ventana: el proceso acaba antes de que se cierre.
        std::process::exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plurales() {
        assert_eq!(plural(1, "a", "b"), "1 a");
        assert_eq!(plural(1234, "a", "b"), "1234 b");
        assert_eq!(plural(1234567, "a", "b"), "1.234.567 b");
    }
    #[test]
    fn rutas_sin_puntos() {
        assert_eq!(tidy(Path::new("/a/b/../c/./d")), tidy(Path::new("/a/c/d")));
        assert_eq!(tidy(Path::new("/..")), tidy(Path::new("/")));
    }
}
