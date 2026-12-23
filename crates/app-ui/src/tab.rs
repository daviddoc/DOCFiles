//! Pestanas, columnas y paneles: el estado, sin nada de dibujo.

use std::collections::{BTreeSet, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use core_search::Filter;
use core_vfs::{plain, Entry, View};

struct Request {
    col: u64,
    dir: PathBuf,
    view: View,
    cancel: Arc<AtomicBool>,
}

pub struct Listing {
    pub col: u64,
    pub result: std::io::Result<Vec<Entry>>,
}

/// Lee carpetas en unos pocos hilos. Cerrar una columna cancela su lectura.
pub struct Loader {
    tx: Sender<Request>,
    /// Las de otros equipos, aparte: uno apagado no puede dejar esperando a las del disco.
    far: Sender<Request>,
    pub rx: Receiver<Listing>,
    pub view: View,
}

impl Loader {
    pub fn new(view: View, wake: impl Fn() + Send + Sync + Clone + 'static) -> Self {
        let (tx, jobs) = std::sync::mpsc::channel::<Request>();
        let (far, far_jobs) = std::sync::mpsc::channel::<Request>();
        let (done, rx) = std::sync::mpsc::channel();
        let (jobs, far_jobs) = (Arc::new(Mutex::new(jobs)), Arc::new(Mutex::new(far_jobs)));
        for n in 0..7 {
            let (jobs, done, wake) = (if n < 4 { jobs.clone() } else { far_jobs.clone() }, done.clone(), wake.clone());
            std::thread::spawn(move || loop {
                let Ok(r) = jobs.lock().unwrap().recv() else { return };
                if r.cancel.load(Relaxed) {
                    continue;
                }
                let result = core_vfs::list_dir(&r.dir, r.view, &r.cancel);
                if !r.cancel.load(Relaxed) && done.send(Listing { col: r.col, result }).is_ok() {
                    wake();
                }
            });
        }
        Self { tx, far, rx, view }
    }
}

static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
pub enum Ask {
    Login(core_remote::Login),
    Trust(core_remote::Cert),
    /// La contraseña de un archivo comprimido.
    Key(core_remote::arch::Key),
}

impl Ask {
    pub fn of(e: &std::io::Error) -> Option<Self> {
        core_remote::needs_login(e).map(Self::Login).or_else(|| core_remote::needs_trust(e).map(Self::Trust)).or_else(|| core_remote::arch::needs_key(e).map(Self::Key))
    }
}

pub struct Column {
    pub id: u64,
    pub dir: PathBuf,
    /// Lo que se ve: todo, o lo que deja pasar el filtro.
    pub entries: Vec<Entry>,
    pub filter: String,
    /// Con filtro, la carpeta entera.
    all: Vec<Entry>,
    pub loaded: bool,
    pub error: Option<String>,
    /// Lo que le falta para poder leerse, si se arregla preguntando.
    pub ask: Option<Ask>,
    pub cursor: Option<usize>,
    pub sel: BTreeSet<usize>,
    pub anchor: usize,
    /// Lo que hay que seleccionar cuando termine la lectura.
    want: Option<OsString>,
    /// `want` es algo recien creado o renombrado: hay que abrirlo como si se hubiera pulsado.
    picked: bool,
    /// Llevar el cursor a la vista en el proximo fotograma.
    pub reveal: bool,
    /// Desplazamiento vertical.
    pub off: f32,
    cancel: Arc<AtomicBool>,
    reading: bool,
    /// Cambio mientras se leia: hay que repetir.
    again: bool,
}

impl Drop for Column {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
    }
}

impl Column {
    pub fn new(dir: PathBuf, want: Option<OsString>, l: &Loader) -> Self {
        let mut c = Self {
            id: NEXT.fetch_add(1, Relaxed), dir, entries: Vec::new(), filter: String::new(), all: Vec::new(), loaded: false, error: None, ask: None, cursor: None, sel: BTreeSet::new(), anchor: 0, want, picked: false,
            reveal: false, off: 0.0, cancel: Arc::new(AtomicBool::new(false)), reading: false, again: false,
        };
        c.reload(l);
        c
    }
    pub fn reload(&mut self, l: &Loader) {
        if self.reading {
            self.again = true;
            return;
        }
        self.reading = true;
        let to = if core_remote::on_net(&self.dir) { &l.far } else { &l.tx };
        let _ = to.send(Request { col: self.id, dir: self.dir.clone(), view: l.view, cancel: self.cancel.clone() });
    }
    /// Pone lo leido conservando por nombre la seleccion y el cursor.
    pub fn fill(&mut self, r: std::io::Result<Vec<Entry>>, l: &Loader) {
        self.reading = false;
        if std::mem::take(&mut self.again) {
            self.reload(l);
        }
        let first = !self.loaded || self.picked;
        self.loaded = true;
        let mut entries = match r {
            Ok(e) => {
                (self.error, self.ask) = (None, None);
                e
            }
            Err(e) => {
                self.error = Some(core_ops::explain(&e));
                self.ask = Ask::of(&e);
                Vec::new()
            }
        };
        // Lo recien creado se tiene que ver.
        if self.picked && !self.reading {
            self.filter.clear();
            self.all = Vec::new();
        }
        if !self.filter.is_empty() {
            self.all = entries;
            entries = pass(&self.all, &self.filter);
        }
        let names: HashSet<OsString> = self.sel.iter().filter_map(|i| self.entries.get(*i)).map(|e| e.name.clone()).collect();
        // Lo esperado puede llegar en la lectura siguiente: esta ya habia empezado.
        let want = if self.picked && self.reading { self.want.clone() } else { self.want.take() };
        let cur = want.or_else(|| self.cursor.and_then(|i| self.entries.get(i)).map(|e| e.name.clone()));
        self.entries = entries;
        self.sel = if names.is_empty() { BTreeSet::new() } else { self.entries.iter().enumerate().filter(|(_, e)| names.contains(&e.name)).map(|(i, _)| i).collect() };
        self.cursor = cur.and_then(|n| self.entries.iter().position(|e| e.name == n));
        self.anchor = self.cursor.unwrap_or(0);
        if self.sel.is_empty() {
            self.sel.extend(self.cursor);
        }
        self.reveal |= first && self.cursor.is_some();
    }
    pub fn total(&self) -> usize {
        if self.filter.is_empty() { self.entries.len() } else { self.all.len() }
    }
    pub fn has(&self, name: &str) -> bool {
        self.entries.iter().chain(&self.all).any(|e| e.name.to_str() == Some(name))
    }
    /// Cambia el filtro y deja el cursor donde estaba o, si ya no se ve, en lo primero que queda.
    fn set_filter(&mut self, text: String) {
        let old = self.cursor.and_then(|i| self.entries.get(i)).map(|e| e.name.clone());
        let was = std::mem::replace(&mut self.filter, text);
        if was.is_empty() {
            self.all = std::mem::take(&mut self.entries);
        }
        self.entries = if self.filter.is_empty() { std::mem::take(&mut self.all) } else { pass(&self.all, &self.filter) };
        self.cursor = old.and_then(|n| self.entries.iter().position(|e| e.name == n));
        if self.cursor.is_none() && !self.filter.is_empty() && !self.entries.is_empty() {
            self.cursor = Some(0);
        }
        self.sel = self.cursor.into_iter().collect();
        self.anchor = self.cursor.unwrap_or(0);
        self.reveal = true;
    }
    /// Elige `name` cuando aparezca en la carpeta.
    pub fn pick(&mut self, name: OsString, l: &Loader) {
        self.want = Some(name);
        self.picked = true;
        self.reveal = true;
        self.sel.clear();
        self.reload(l);
    }
    pub fn path(&self, i: usize) -> Option<PathBuf> {
        self.entries.get(i).map(|e| join(&self.dir, &e.name))
    }
    pub fn selected(&self) -> Vec<PathBuf> {
        self.sel.iter().filter_map(|i| self.path(*i)).collect()
    }
}

fn pass(all: &[Entry], filter: &str) -> Vec<Entry> {
    let f = Filter::new(filter);
    all.iter().filter(|e| f.matches(&plain(&e.label()))).cloned().collect()
}

pub struct Tab {
    pub id: u64,
    pub cols: Vec<Column>,
    pub active: usize,
    pub pinned: bool,
    /// Llevar la columna activa a la vista.
    pub reveal: bool,
    /// Desplazamiento horizontal.
    pub off: f32,
    /// Por donde se ha pasado, hacia atras y hacia delante, y donde se estaba.
    past: Vec<PathBuf>,
    next: Vec<PathBuf>,
    here: PathBuf,
}

impl Tab {
    pub fn open(dir: &Path, l: &Loader) -> Self {
        Self::chain(dir, dir, false, l)
    }
    /// Columnas desde `root` hasta `dir`, que queda activa.
    pub fn chain(root: &Path, dir: &Path, pinned: bool, l: &Loader) -> Self {
        let mut t = Self { id: NEXT.fetch_add(1, Relaxed), cols: Vec::new(), active: 0, pinned, reveal: true, off: 0.0, past: Vec::new(), next: Vec::new(), here: dir.to_path_buf() };
        t.go(root, dir, l);
        t
    }
    pub fn go(&mut self, root: &Path, dir: &Path, l: &Loader) {
        // Subiendo desde `dir`: asi se pasa tambien de dentro de un comprimido a la carpeta donde esta.
        let mut way = vec![dir.to_path_buf()];
        while way.last().is_some_and(|d| d != root) {
            match core_vfs::up(way.last().unwrap()) {
                Some(d) => way.push(d),
                // `root` no esta encima.
                None => way.truncate(1),
            }
            if way.len() == 1 {
                break;
            }
        }
        self.cols.clear();
        for n in (0..way.len()).rev() {
            let next = n.checked_sub(1).and_then(|n| core_vfs::base(&way[n]));
            self.cols.push(Column::new(way[n].clone(), next, l));
        }
        self.active = self.cols.len() - 1;
        self.reveal = true;
    }
    /// Una vez por fotograma: si se ha cambiado de carpeta, se apunta la de antes.
    pub fn track(&mut self) {
        if self.dir() != self.here {
            let old = std::mem::replace(&mut self.here, self.cols[self.active].dir.clone());
            self.past.push(old);
            self.next.clear();
            if self.past.len() > 100 {
                self.past.remove(0);
            }
        }
    }
    pub fn can_back(&self) -> bool {
        !self.past.is_empty()
    }
    pub fn can_next(&self) -> bool {
        !self.next.is_empty()
    }
    /// Vuelve a la carpeta de antes o, con `forward`, a la de despues.
    pub fn travel(&mut self, forward: bool, l: &Loader) {
        let Some(to) = (if forward { &mut self.next } else { &mut self.past }).pop() else { return };
        let old = std::mem::replace(&mut self.here, to.clone());
        if forward { &mut self.past } else { &mut self.next }.push(old);
        self.show(&to, l);
    }
    /// Lleva a una carpeta: si es una de las columnas, sin perder las anteriores.
    pub fn show(&mut self, to: &Path, l: &Loader) {
        if let Some(i) = self.cols.iter().position(|c| c.dir == to) {
            self.cols[i].sel.clear();
            self.cols[i].cursor = None;
            self.active = i;
            self.follow(i, l);
            return;
        }
        let root = self.cols[0].dir.clone();
        if to.starts_with(&root) { self.go(&root, to, l) } else { self.go(to, to, l) }
    }
    /// Abre la carpeta de `file` con el archivo elegido.
    pub fn go_file(&mut self, file: &Path, l: &Loader) {
        let (Some(d), Some(n)) = (core_vfs::up(file), core_vfs::base(file)) else { return };
        self.cols = vec![Column::new(d, Some(n), l)];
        self.active = 0;
        self.reveal = true;
    }
    pub fn dir(&self) -> &Path {
        &self.cols[self.active].dir
    }
    pub fn title(&self) -> String {
        name_of(self.dir())
    }
    pub fn col(&mut self) -> &mut Column {
        &mut self.cols[self.active]
    }

    /// La seleccion de la columna `c` ha cambiado: a su derecha va la carpeta elegida, si es una sola.
    pub fn follow(&mut self, c: usize, l: &Loader) {
        let col = &self.cols[c];
        let child = (col.sel.len() == 1).then(|| col.sel.first().copied()).flatten().and_then(|i| col.entries.get(i).filter(|e| e.dir).map(|e| join(&col.dir, &e.name)));
        if let (Some(d), Some(n)) = (&child, self.cols.get(c + 1)) {
            if n.dir == *d {
                return;
            }
        }
        self.cols.truncate(c + 1);
        self.active = self.active.min(c);
        if let Some(d) = child {
            self.cols.push(Column::new(d, None, l));
        }
        self.reveal = true;
    }

    /// Filtra la columna activa.
    pub fn filter(&mut self, text: String, l: &Loader) {
        let c = self.active;
        if self.cols[c].filter != text {
            self.cols[c].set_filter(text);
            self.follow(c, l);
        }
    }

    pub fn click(&mut self, c: usize, i: usize, toggle: bool, range: bool, l: &Loader) {
        let col = &mut self.cols[c];
        if range {
            let (a, b) = (col.anchor.min(i), col.anchor.max(i));
            if !toggle {
                col.sel.clear();
            }
            col.sel.extend(a..=b.min(col.entries.len().saturating_sub(1)));
        } else {
            if toggle {
                if !col.sel.remove(&i) {
                    col.sel.insert(i);
                }
            } else {
                col.sel.clear();
                col.sel.insert(i);
            }
            col.anchor = i;
        }
        col.cursor = Some(i);
        self.active = c;
        self.follow(c, l);
    }

    /// Mueve el cursor `by` filas; con `extend`, amplia la seleccion.
    pub fn step(&mut self, by: isize, extend: bool, l: &Loader) {
        let c = self.active;
        let col = &mut self.cols[c];
        if col.entries.is_empty() {
            return;
        }
        let last = col.entries.len() as isize - 1;
        let to = match col.cursor {
            Some(i) => (i as isize).saturating_add(by).clamp(0, last),
            // Sin cursor: Fin y Flecha arriba van al ultimo; Inicio y Flecha abajo, al primero.
            None if by > isize::MAX / 4 || (by < 0 && by > isize::MIN / 4) => last,
            None => 0,
        };
        col.reveal = true;
        self.click(c, to as usize, false, extend, l);
    }

    /// Si lo elegido es un archivo comprimido, entra en el como si fuera una carpeta.
    pub fn into(&mut self, l: &Loader) -> bool {
        let c = self.col();
        let Some(d) = c.cursor.filter(|_| c.sel.len() == 1).and_then(|i| c.path(i).filter(|_| !c.entries[i].dir)).and_then(|p| core_remote::arch::enter(&p)) else { return false };
        self.cols.truncate(self.active + 1);
        self.cols.push(Column::new(d, None, l));
        self.active += 1;
        self.reveal = true;
        true
    }

    pub fn right(&mut self, l: &Loader) {
        if self.active + 1 == self.cols.len() && self.into(l) {
            return;
        }
        if self.active + 1 < self.cols.len() {
            self.active += 1;
            self.reveal = true;
            if self.col().cursor.is_none() {
                self.step(0, false, l);
            }
        }
    }

    pub fn left(&mut self, l: &Loader) {
        if self.active > 0 {
            self.cols.truncate(self.active + 1);
            let c = self.col();
            c.sel.clear();
            c.cursor = None;
            self.active -= 1;
            // Al salir de un comprimido vuelve a verse lo que es: un archivo.
            if core_remote::arch::is_arch(&self.cols[self.active + 1].dir) && !core_remote::arch::is_arch(self.dir()) {
                self.cols.truncate(self.active + 1);
            }
        } else if let (Some(p), Some(n)) = (core_vfs::up(self.dir()), core_vfs::base(self.dir())) {
            self.cols.truncate(1);
            let c = self.col();
            c.sel.clear();
            c.cursor = None;
            self.cols.insert(0, Column::new(p, Some(n), l));
        }
        self.reveal = true;
    }

    /// Lectura terminada de la columna `id`. `false` si no es de esta pestana.
    pub fn fill(&mut self, id: u64, r: &mut Option<std::io::Result<Vec<Entry>>>, l: &Loader) -> bool {
        let Some(c) = self.cols.iter().position(|c| c.id == id) else { return false };
        self.cols[c].fill(r.take().unwrap(), l);
        if self.cols[c].picked && !self.cols[c].reading {
            self.cols[c].picked = false;
            if self.cols[c].cursor.is_some() && c <= self.active {
                self.active = c;
                self.follow(c, l);
            }
        }
        // Si la carpeta que seguia a la derecha ya no esta, se cierran sus columnas.
        if let Some(n) = self.cols.get(c + 1) {
            let name = core_vfs::base(&n.dir);
            let ok = self.cols[c].entries.iter().any(|e| (e.dir || core_remote::arch::is_arch(&n.dir)) && Some(&e.name) == name.as_ref());
            // Una carpeta oculta abierta a proposito no sale en la lista, pero existe.
            // De un servidor no se puede saber aqui sin esperar; si falta, su columna ya lo dice.
            if !ok && !core_remote::on_net(&n.dir) && (core_remote::arch::is_arch(&n.dir) || !n.dir.is_dir()) {
                self.cols.truncate(c + 1);
                self.active = self.active.min(c);
            }
        }
        true
    }
}

/// En un servidor la barra es siempre la misma, tambien en Windows.
pub fn join(dir: &Path, name: &std::ffi::OsStr) -> PathBuf {
    match (cfg!(windows) && core_remote::is_remote(dir), dir.to_str(), name.to_str()) {
        (true, Some(d), Some(n)) => PathBuf::from(format!("{}/{n}", d.trim_end_matches(['/', '\\']))),
        _ => dir.join(name),
    }
}

pub fn name_of(p: &Path) -> String {
    if let Some(n) = core_vfs::base(p) {
        return n.to_string_lossy().into_owned();
    }
    match core_remote::Addr::parse(p) {
        Some(a) => a.host,
        None => p.display().to_string().trim_start_matches(r"\\").to_string(),
    }
}

pub struct TabGroup {
    pub tabs: Vec<Tab>,
    pub active: usize,
}

impl TabGroup {
    pub fn one(t: Tab) -> Self {
        Self { tabs: vec![t], active: 0 }
    }
    pub fn tab(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }
    pub fn pins(&self) -> usize {
        self.tabs.iter().filter(|t| t.pinned).count()
    }
    pub fn take(&mut self, i: usize) -> Tab {
        let t = self.tabs.remove(i);
        if self.active > i || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        t
    }
    /// Las fijadas van siempre delante, se suelten donde se suelten.
    pub fn insert(&mut self, i: usize, t: Tab) {
        let pins = self.pins();
        let i = if t.pinned { i.min(pins) } else { i.clamp(pins, self.tabs.len()) };
        self.tabs.insert(i, t);
        self.active = i;
    }
    pub fn toggle_pin(&mut self, i: usize) {
        let act = self.tabs[self.active].id;
        let mut t = self.tabs.remove(i);
        t.pinned = !t.pinned;
        self.insert(self.pins(), t);
        self.active = self.tabs.iter().position(|t| t.id == act).unwrap_or(0);
    }
}

/// El arbol del PRD: un panel o dos con divisor.
pub enum PaneLayout {
    Single(TabGroup),
    Split { left: TabGroup, right: TabGroup, ratio: f32 },
}

const EMPTY: TabGroup = TabGroup { tabs: Vec::new(), active: 0 };

impl PaneLayout {
    pub fn count(&self) -> usize {
        1 + usize::from(self.is_split())
    }
    pub fn is_split(&self) -> bool {
        matches!(self, Self::Split { .. })
    }
    pub fn group(&mut self, side: usize) -> &mut TabGroup {
        match self {
            Self::Single(g) => g,
            Self::Split { left, right, .. } => {
                if side == 0 {
                    left
                } else {
                    right
                }
            }
        }
    }
    pub fn groups(&self) -> Vec<&TabGroup> {
        match self {
            Self::Single(g) => vec![g],
            Self::Split { left, right, .. } => vec![left, right],
        }
    }
    pub fn tabs_mut(&mut self) -> impl Iterator<Item = &mut Tab> {
        let (a, b) = match self {
            Self::Single(g) => (g, None),
            Self::Split { left, right, .. } => (left, Some(right)),
        };
        a.tabs.iter_mut().chain(b.into_iter().flat_map(|g| g.tabs.iter_mut()))
    }
    /// Suelta la pestana `i` del unico panel en un borde. Si era la unica, se queda tambien donde estaba.
    pub fn split(&mut self, i: usize, to_right: bool, l: &Loader) {
        let Self::Single(g) = self else { return };
        let moved = if g.tabs.len() > 1 { g.take(i) } else { Tab::open(g.tabs[0].dir(), l) };
        let rest = std::mem::replace(g, EMPTY);
        let moved = TabGroup::one(moved);
        let (left, right) = if to_right { (rest, moved) } else { (moved, rest) };
        *self = Self::Split { left, right, ratio: 0.5 };
    }
    /// Un panel sin pestanas desaparece.
    pub fn collapse(&mut self) -> bool {
        let Self::Split { left, right, .. } = self else { return false };
        let keep = if left.tabs.is_empty() {
            right
        } else if right.tabs.is_empty() {
            left
        } else {
            return false;
        };
        *self = Self::Single(std::mem::replace(keep, EMPTY));
        true
    }
    /// Todas las pestanas a un panel, con la que se estaba usando delante.
    pub fn join(&mut self, focus: usize) {
        let Self::Split { left, right, .. } = self else { return };
        let id = if focus == 0 { left.tab().id } else { right.tab().id };
        for t in std::mem::take(&mut right.tabs) {
            left.insert(usize::MAX, t);
        }
        left.active = left.tabs.iter().position(|t| t.id == id).unwrap_or(0);
        self.collapse();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_vfs::SortBy;
    use std::time::Duration;

    struct T {
        dir: PathBuf,
        l: Loader,
    }
    impl T {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("tab-{}-{}", std::process::id(), NEXT.fetch_add(1, Relaxed)));
            for d in ["a/b/c", "z"] {
                std::fs::create_dir_all(dir.join(d)).unwrap();
            }
            std::fs::write(dir.join("a/f.txt"), "1").unwrap();
            std::fs::write(dir.join("m.txt"), "1").unwrap();
            Self { dir, l: Loader::new(View { by: SortBy::Name, desc: false, hidden: false, dirs_first: true }, || {}) }
        }
        fn settle(&self, t: &mut Tab) {
            while t.cols.iter().any(|c| c.reading) {
                let r = self.l.rx.recv_timeout(Duration::from_secs(5)).expect("lectura sin respuesta");
                t.fill(r.col, &mut Some(r.result), &self.l);
            }
        }
        fn dirs(&self, t: &Tab) -> Vec<String> {
            t.cols.iter().map(|c| c.dir.strip_prefix(&self.dir).map_or("..".into(), |p| p.to_string_lossy().replace('\\', "/"))).collect()
        }
    }
    impl Drop for T {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn se_navega_con_flechas() {
        let t = T::new();
        let mut tab = Tab::open(&t.dir, &t.l);
        t.settle(&mut tab);
        tab.step(1, false, &t.l);
        t.settle(&mut tab);
        assert_eq!(t.dirs(&tab), ["", "a"]);
        tab.right(&t.l);
        t.settle(&mut tab);
        assert_eq!((tab.active, t.dirs(&tab)), (1, vec!["".into(), "a".into(), "a/b".into()]));
        tab.step(1, false, &t.l);
        assert_eq!(t.dirs(&tab), ["", "a"]);
        assert_eq!(tab.col().selected(), [t.dir.join("a/f.txt")]);
        tab.left(&t.l);
        assert_eq!((tab.active, tab.cols[1].sel.len()), (0, 0));
        tab.left(&t.l);
        t.settle(&mut tab);
        assert_eq!(tab.cols[0].dir, t.dir.parent().unwrap());
        assert_eq!(tab.cols[0].selected(), [t.dir.clone()]);
        assert_eq!(tab.cols[1].dir, t.dir);
    }
    #[test]
    fn abrir_una_ruta_marca_el_camino() {
        let t = T::new();
        let mut tab = Tab::chain(&t.dir, &t.dir.join("a/b"), false, &t.l);
        t.settle(&mut tab);
        assert_eq!(t.dirs(&tab), ["", "a", "a/b"]);
        assert_eq!(tab.cols[1].selected(), [t.dir.join("a/b")]);
        assert_eq!(tab.title(), "b");
    }
    #[test]
    fn al_actualizar_se_conserva_la_seleccion_por_nombre() {
        let t = T::new();
        let mut tab = Tab::open(&t.dir, &t.l);
        t.settle(&mut tab);
        tab.click(0, 2, false, false, &t.l);
        assert_eq!(tab.col().selected(), [t.dir.join("m.txt")]);
        std::fs::write(t.dir.join("b.txt"), "1").unwrap();
        tab.col().reload(&t.l);
        t.settle(&mut tab);
        assert_eq!(tab.col().entries.len(), 4);
        assert_eq!(tab.col().selected(), [t.dir.join("m.txt")]);
        std::fs::remove_file(t.dir.join("m.txt")).unwrap();
        tab.col().reload(&t.l);
        t.settle(&mut tab);
        assert!(tab.col().selected().is_empty());
    }
    #[test]
    fn lo_recien_creado_queda_elegido_y_abierto() {
        let t = T::new();
        let mut tab = Tab::open(&t.dir, &t.l);
        t.settle(&mut tab);
        std::fs::create_dir(t.dir.join("nueva")).unwrap();
        tab.col().reload(&t.l);
        tab.col().pick("nueva".into(), &t.l);
        t.settle(&mut tab);
        assert_eq!(tab.cols[0].selected(), [t.dir.join("nueva")]);
        assert_eq!((tab.active, t.dirs(&tab)), (0, vec![String::new(), "nueva".into()]));
    }
    #[test]
    fn filtrar_y_volver() {
        let t = T::new();
        let mut tab = Tab::open(&t.dir, &t.l);
        t.settle(&mut tab);
        tab.filter("M".into(), &t.l);
        assert_eq!((tab.col().selected(), tab.col().total()), (vec![t.dir.join("m.txt")], 3));
        // Lo que cambia en el disco pasa tambien por el filtro, y lo elegido se conserva.
        for n in ["amigo", "b.txt"] {
            std::fs::write(t.dir.join(n), "").unwrap();
        }
        tab.col().reload(&t.l);
        t.settle(&mut tab);
        assert_eq!((tab.col().entries.len(), tab.col().total(), tab.col().selected()), (2, 5, vec![t.dir.join("m.txt")]));
        assert!(tab.col().has("b.txt") && !tab.col().has("nada"));
        // Escribir mas y borrar.
        tab.filter("mx".into(), &t.l);
        assert!(tab.col().entries.is_empty() && tab.col().cursor.is_none());
        tab.filter("a".into(), &t.l);
        t.settle(&mut tab);
        assert_eq!(t.dirs(&tab), ["", "a"]);
        tab.filter(String::new(), &t.l);
        assert_eq!((tab.col().entries.len(), tab.col().selected()), (5, vec![t.dir.join("a")]));
        // Lo recien creado se ve aunque no pase el filtro.
        tab.filter("m".into(), &t.l);
        std::fs::write(t.dir.join("zzz"), "").unwrap();
        tab.col().pick("zzz".into(), &t.l);
        t.settle(&mut tab);
        let c = tab.col();
        assert_eq!((c.filter.as_str(), c.entries.len(), c.selected()), ("", 6, vec![t.dir.join("zzz")]));
    }
    #[test]
    fn una_carpeta_borrada_cierra_sus_columnas() {
        let t = T::new();
        let mut tab = Tab::chain(&t.dir, &t.dir.join("a/b/c"), false, &t.l);
        t.settle(&mut tab);
        std::fs::remove_dir_all(t.dir.join("a")).unwrap();
        tab.cols[0].reload(&t.l);
        t.settle(&mut tab);
        assert_eq!((tab.active, t.dirs(&tab)), (0, vec![String::new()]));
    }
    #[test]
    fn seleccion_multiple() {
        let t = T::new();
        let mut tab = Tab::open(&t.dir, &t.l);
        t.settle(&mut tab);
        tab.step(isize::MAX / 2, false, &t.l);
        assert_eq!(tab.col().cursor, Some(2));
        tab.step(isize::MIN / 2, false, &t.l);
        assert_eq!(tab.col().cursor, Some(0));
        tab.step(isize::MAX / 2, true, &t.l);
        assert_eq!((tab.col().sel.len(), tab.cols.len()), (3, 1));
        tab.click(0, 1, true, false, &t.l);
        assert_eq!(tab.col().sel.iter().copied().collect::<Vec<_>>(), [0, 2]);
    }
    #[test]
    fn fijadas_delante_y_paneles() {
        let t = T::new();
        let tab = || Tab::open(&t.dir, &t.l);
        let mut g = TabGroup { tabs: vec![tab(), tab(), tab()], active: 2 };
        let ids: Vec<u64> = g.tabs.iter().map(|t| t.id).collect();
        g.toggle_pin(1);
        assert_eq!(g.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [ids[1], ids[0], ids[2]]);
        assert_eq!(g.active, 2);
        let x = g.take(2);
        g.insert(0, x);
        assert_eq!((g.tabs[0].id, g.active), (ids[1], 1));
        let mut p = PaneLayout::Single(g);
        p.split(0, false, &t.l);
        assert_eq!(p.count(), 2);
        assert_eq!(p.group(0).tabs[0].id, ids[1]);
        p.join(1);
        assert_eq!((p.count(), p.group(0).tabs.len(), p.group(0).tab().id), (1, 3, ids[2]));
    }
}
