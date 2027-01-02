//! Pestanas, columnas y paneles: el estado, sin nada de dibujo.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use core_search::Filter;
use core_vfs::{Changed, Days, Entry, SortBy, View};
use serde::{Deserialize, Serialize};

/// Como se ve una carpeta.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Mode {
    #[serde(rename = "columnas")]
    Columns,
    #[default]
    #[serde(rename = "detallada")]
    Detail,
    #[serde(rename = "lista")]
    List,
    #[serde(rename = "iconos")]
    Icons,
}

/// Por que se ordena, y si es del reves.
pub type Order = (SortBy, bool);

/// Lo elegido en una carpeta. Lo que no, como en las demas.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Own {
    pub dir: PathBuf,
    pub mode: Option<Mode>,
    pub order: Option<Order>,
    /// Agrupada por fecha, y como van dentro de cada grupo.
    pub days: Option<Order>,
    /// Agrupados, solo los archivos.
    pub files: bool,
    /// Las fotos, por el dia en que se hicieron.
    pub photo: bool,
}

/// La vista y el orden elegidos en cada carpeta.
#[derive(Default)]
pub struct Views {
    pub normal: Mode,
    /// Las ultimas elegidas, al final.
    pub seen: Vec<Own>,
}

impl Views {
    const MAX: usize = 500;
    pub fn of(&self, d: &Path) -> Mode {
        self.own(d).and_then(|v| v.mode).unwrap_or(self.normal)
    }
    pub fn own(&self, d: &Path) -> Option<&Own> {
        self.seen.iter().find(|v| v.dir == d)
    }
    pub fn remember(&mut self, d: &Path, f: impl FnOnce(&mut Own)) {
        let mut v = self.seen.iter().position(|v| v.dir == d).map_or_else(|| Own { dir: d.into(), ..Default::default() }, |i| self.seen.remove(i));
        f(&mut v);
        if v.mode.is_none() && v.order.is_none() && v.days.is_none() {
            return;
        }
        self.seen.push(v);
        if self.seen.len() > Self::MAX {
            // Las agrupadas son pocas, y se han pedido una a una: antes se olvidan las otras.
            let i = self.seen.iter().position(|v| v.days.is_none()).unwrap_or(0);
            self.seen.remove(i);
        }
    }
    /// Si esa carpeta va por la fecha de las fotos. Sin agrupar no cuenta.
    pub fn by_photo(&self, d: &Path) -> bool {
        self.own(d).is_some_and(|o| o.photo && o.days.is_some())
    }
    /// Como se ordena esa carpeta.
    pub fn view(&self, d: &Path, base: View) -> View {
        let own = self.own(d);
        let days = own.and_then(|o| o.days);
        let (by, desc) = days.or(own.and_then(|o| o.order)).unwrap_or((base.by, base.desc));
        View { by, desc, days: match own { Some(o) if days.is_some() => if o.files { Days::Files } else { Days::All }, _ => Days::No }, ..base }
    }
}

/// Que archivos se enseñan, por su nombre.
pub type Only = Arc<dyn Fn(&str) -> bool + Send + Sync>;

struct Request {
    col: u64,
    /// Una carpeta desplegada: su ruta desde la de la columna.
    sub: Option<OsString>,
    dir: PathBuf,
    view: View,
    only: Option<Only>,
    /// Las fotos, por el dia en que se hicieron.
    photo: bool,
    /// Lo que habia y lo que ha cambiado, para no preguntar por todo.
    had: Option<(Vec<Entry>, HashSet<OsString>)>,
    cancel: Arc<AtomicBool>,
}

pub struct Listing {
    pub col: u64,
    pub sub: Option<OsString>,
    pub result: std::io::Result<Vec<Entry>>,
    /// Lo que ha costado leerla. Las de un servidor no cuentan: esas no avisan de sus cambios.
    pub took: Duration,
    /// Si va agrupada por fecha.
    pub days: Days,
    /// Falta otra, con las fechas de las fotos ya leidas.
    pub more: bool,
}

/// Lee carpetas en unos pocos hilos. Cerrar una columna cancela su lectura.
pub struct Loader {
    tx: Sender<Request>,
    /// Las de otros equipos, aparte: uno apagado no puede dejar esperando a las del disco.
    far: Sender<Request>,
    pub rx: Receiver<Listing>,
    pub view: View,
    pub views: Views,
    /// En el cuadro de abrir de otro programa, los del tipo que pide.
    pub only: Option<Only>,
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
                let Ok(mut r) = jobs.lock().unwrap().recv() else { return };
                if r.cancel.load(Relaxed) {
                    continue;
                }
                let t = Instant::now();
                if !r.photo {
                    r.had.iter_mut().flat_map(|h| h.0.iter_mut()).for_each(|e| e.taken = None);
                }
                let mut result = match r.had.take() {
                    Some((old, names)) => core_vfs::list_again(&r.dir, r.view, &r.cancel, old, &names),
                    None => core_vfs::list_dir(&r.dir, r.view, &r.cancel),
                };
                if let (Some(only), Ok(v)) = (&r.only, &mut result) {
                    v.retain(|e| e.dir || only(&e.label()));
                }
                let took = if core_remote::is_remote(&r.dir) { Duration::ZERO } else { t.elapsed() };
                let send = |col, sub, result, more| {
                    if !r.cancel.load(Relaxed) && done.send(Listing { col, sub, result, days: r.view.days, took, more }).is_ok() {
                        wake();
                    }
                };
                // Primero lo que ya se sabe; si quedan fotos por leer, la lista sale y despues se pone en su sitio.
                if let (true, Ok(v)) = (r.photo && photo::can(&r.dir), &mut result) {
                    let left = photo::known(&r.dir, v);
                    core_vfs::sort(v, r.view);
                    if !left.is_empty() {
                        send(r.col, r.sub.clone(), Ok(v.clone()), true);
                        photo::read(&r.dir, v, &left, &r.cancel);
                        core_vfs::sort(v, r.view);
                    }
                }
                send(r.col, r.sub, result, false);
            });
        }
        Self { tx, far, rx, view, views: Views::default(), only: None }
    }
    /// Como se ordena esa carpeta, que puede no ser como las demas.
    pub fn view_of(&self, d: &Path) -> View {
        self.views.view(d, self.view)
    }
}

/// La fecha en que se hizo cada foto, que esta dentro del archivo. Lo leido se recuerda mientras el archivo no cambie.
mod photo {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::sync::{Mutex, MutexGuard};
    use std::time::SystemTime;

    use core_vfs::Entry;

    const KINDS: [&str; 13] = ["jpg", "jpeg", "heic", "heif", "hif", "avif", "tif", "tiff", "dng", "cr2", "nef", "arw", "webp"];
    const MOST: usize = 50_000;
    type Seen = HashMap<PathBuf, (u64, Option<SystemTime>, Option<SystemTime>)>;
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

    fn seen() -> MutexGuard<'static, Option<Seen>> {
        SEEN.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// De otro equipo o de dentro de un comprimido habria que traer cada foto.
    pub fn can(dir: &Path) -> bool {
        !core_remote::on_net(dir) && !core_remote::arch::is_arch(dir)
    }

    /// Pone las que ya se saben y dice cuales quedan por leer.
    pub fn known(dir: &Path, v: &mut [Entry]) -> Vec<std::ffi::OsString> {
        let seen = seen();
        let mut left = Vec::new();
        for e in v.iter_mut().filter(|e| !e.dir && Path::new(&e.name).extension().and_then(|x| x.to_str()).is_some_and(|x| KINDS.iter().any(|k| x.eq_ignore_ascii_case(k)))) {
            match seen.as_ref().and_then(|s| s.get(&dir.join(&e.name))).filter(|s| (s.0, s.1) == (e.size, e.modified)) {
                Some(s) => e.taken = s.2,
                None => left.push(e.name.clone()),
            }
        }
        left
    }

    pub fn read(dir: &Path, v: &mut [Entry], left: &[std::ffi::OsString], cancel: &AtomicBool) {
        let left: std::collections::HashSet<_> = left.iter().collect();
        for e in v.iter_mut().filter(|e| left.contains(&e.name)) {
            if cancel.load(Relaxed) {
                return;
            }
            let p = dir.join(&e.name);
            // Una que solo este en la nube se descargaria al mirarla.
            if !std::fs::metadata(&p).is_ok_and(|m| m.is_file() && !core_preview::in_the_cloud(&m)) {
                continue;
            }
            e.taken = core_meta::exif::taken(&p).and_then(|t| t.and_local_timezone(chrono::Local).earliest()).map(SystemTime::from);
            let mut seen = seen();
            let s = seen.get_or_insert_default();
            if s.len() >= MOST {
                s.clear();
            }
            s.insert(p, (e.size, e.modified, e.taken));
        }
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

/// Una carpeta desplegada dentro de la lista.
#[derive(Default)]
struct Branch {
    /// Con la ruta entera desde la carpeta de la columna. `None`: aun no se ha leido.
    list: Option<Vec<Entry>>,
    reading: bool,
    /// Lo que ha cambiado mientras se leia: hay que repetir.
    again: Option<Changed>,
}

/// Junta lo que ya se sabia que habia cambiado con otro cambio.
pub fn both(a: Option<Changed>, b: Changed) -> Changed {
    match (a, b) {
        (None, b) => b,
        (Some(Some(mut a)), Some(b)) => {
            a.extend(b);
            Some(a)
        }
        _ => None,
    }
}

/// Lo que separa los nombres en esa carpeta.
fn sep(dir: &Path) -> char {
    if core_remote::is_remote(dir) { '/' } else { std::path::MAIN_SEPARATOR }
}

fn is_sep(b: u8) -> bool {
    b == b'/' || cfg!(windows) && b == b'\\'
}

/// Cuantas carpetas desplegadas tiene por encima.
pub fn depth(name: &std::ffi::OsStr) -> usize {
    name.as_encoded_bytes().iter().filter(|b| is_sep(**b)).count()
}

/// Si `name` esta dentro de `dir`, las dos desde el mismo sitio.
fn inside(name: &std::ffi::OsStr, dir: &std::ffi::OsStr) -> bool {
    name.as_encoded_bytes().strip_prefix(dir.as_encoded_bytes()).is_some_and(|r| r.first().is_some_and(|b| is_sep(*b)))
}

/// La carpeta desplegada en la que esta, si no es la de fuera.
fn parent(name: &std::ffi::OsStr) -> Option<OsString> {
    let b = name.as_encoded_bytes();
    let i = b.iter().rposition(|b| is_sep(*b))?;
    // SAFETY: se corta justo antes de una barra, que es un caracter entero.
    Some(unsafe { OsString::from_encoded_bytes_unchecked(b[..i].to_vec()) })
}

pub struct Column {
    pub id: u64,
    pub dir: PathBuf,
    /// Lo que se ve: todo, o lo que deja pasar el filtro.
    pub entries: Vec<Entry>,
    pub filter: String,
    /// Con filtro o con carpetas desplegadas, la carpeta tal cual.
    all: Vec<Entry>,
    open: BTreeMap<OsString, Branch>,
    /// Cambia con la lista.
    pub stamp: u64,
    days: Days,
    /// Donde empieza cada grupo, como se llama y cuantos tiene. Vacio si no va agrupada.
    pub heads: Vec<(usize, String, usize)>,
    /// Los anchos de las columnas de la vista de lista, y para que se midieron.
    pub widths: ((u64, usize, u32), Vec<f32>),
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
    /// Lo que ha cambiado mientras se leia: hay que repetir.
    again: Option<Changed>,
}

impl Drop for Column {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
    }
}

impl Column {
    pub fn new(dir: PathBuf, want: Option<OsString>, l: &Loader) -> Self {
        let mut c = Self {
            id: NEXT.fetch_add(1, Relaxed), dir, entries: Vec::new(), filter: String::new(), all: Vec::new(), open: BTreeMap::new(), stamp: 0, days: Days::No, heads: Vec::new(), widths: Default::default(), loaded: false, error: None, ask: None, cursor: None, sel: BTreeSet::new(), anchor: 0, want, picked: false,
            reveal: false, off: 0.0, cancel: Arc::new(AtomicBool::new(false)), reading: false, again: None,
        };
        c.reload(l);
        c
    }
    pub fn reload(&mut self, l: &Loader) {
        for d in self.open.keys().cloned().collect::<Vec<_>>() {
            self.read_sub(&d, None, l);
        }
        self.read_top(None, l);
    }
    /// Deja de enseñar lo que habia, porque ya no se puede llegar a ello.
    pub fn cut(&mut self, why: String) {
        self.change(None, |c, top| {
            top.clear();
            c.open.clear();
        });
        (self.error, self.ask, self.loaded) = (Some(why), None, true);
    }
    /// Como la primera vez: con «Conectando…» en vez del error.
    pub fn again_from_zero(&mut self, l: &Loader) {
        (self.error, self.ask, self.loaded) = (None, None, false);
        self.reload(l);
    }
    fn read_top(&mut self, c: Changed, l: &Loader) {
        if self.reading {
            self.again = Some(both(self.again.take(), c));
            return;
        }
        self.reading = true;
        self.send(None, c, l);
    }
    fn send(&self, sub: Option<OsString>, c: Changed, l: &Loader) {
        let old = match &sub {
            None if self.loaded && self.error.is_none() => Some(if self.apart() { &self.all } else { &self.entries }),
            None => None,
            Some(d) => self.open.get(d).and_then(|b| b.list.as_ref()),
        };
        let had = c.and_then(|c| {
            let mut v = old?.clone();
            if let Some(d) = &sub {
                // Dentro de una desplegada, el nombre es la ruta desde fuera.
                v.iter_mut().for_each(|e| e.name = join(&self.dir, &e.name).strip_prefix(join(&self.dir, d)).map_or_else(|_| e.name.clone(), |n| n.into()));
            }
            Some((v, c))
        });
        let to = if core_remote::on_net(&self.dir) { &l.far } else { &l.tx };
        let dir = sub.as_ref().map_or_else(|| self.dir.clone(), |s| join(&self.dir, s));
        let view = l.view_of(&self.dir);
        // Lo de dentro de una desplegada va con ella, no por grupos.
        let view = View { days: if sub.is_none() { view.days } else { Days::No }, ..view };
        let photo = sub.is_none() && l.views.by_photo(&self.dir);
        let _ = to.send(Request { col: self.id, sub, dir, view, only: l.only.clone(), photo, had, cancel: self.cancel.clone() });
    }
    fn read_sub(&mut self, d: &std::ffi::OsStr, c: Changed, l: &Loader) {
        let Some(b) = self.open.get_mut(d) else { return };
        if b.reading {
            b.again = Some(both(b.again.take(), c));
            return;
        }
        b.reading = true;
        self.send(Some(d.into()), c, l);
    }
    /// Lee de nuevo lo que haya cambiado, sea la carpeta o una desplegada.
    pub fn refresh(&mut self, changed: &HashMap<PathBuf, Changed>, l: &Loader) {
        for (d, c) in self.open.keys().filter_map(|d| Some((d.clone(), changed.get(&join(&self.dir, d))?))).collect::<Vec<_>>() {
            self.read_sub(&d, c.clone(), l);
        }
        if let Some(c) = changed.get(&self.dir) {
            self.read_top(c.clone(), l);
        }
    }
    /// Las carpetas que se ven: la suya y las desplegadas.
    pub fn dirs(&self) -> impl Iterator<Item = PathBuf> + '_ {
        std::iter::once(self.dir.clone()).chain(self.open.iter().filter(|b| b.1.list.is_some()).map(|b| join(&self.dir, b.0)))
    }
    /// Si va agrupada por fecha.
    pub fn by_days(&self) -> Days {
        self.days
    }
    pub fn is_open(&self, i: usize) -> bool {
        self.entries.get(i).is_some_and(|e| self.open.contains_key(&e.name))
    }
    fn apart(&self) -> bool {
        !self.filter.is_empty() || !self.open.is_empty()
    }
    /// Cambia lo que se enseña conservando por nombre la seleccion y el cursor, que pasa a `want` si se dice.
    fn change(&mut self, want: Option<OsString>, f: impl FnOnce(&mut Self, &mut Vec<Entry>)) {
        let names: HashSet<OsString> = self.sel.iter().filter_map(|i| self.entries.get(*i)).map(|e| e.name.clone()).collect();
        let cur = want.or_else(|| self.cursor.and_then(|i| self.entries.get(i)).map(|e| e.name.clone()));
        let mut top = std::mem::take(if self.apart() { &mut self.all } else { &mut self.entries });
        f(self, &mut top);
        if self.apart() {
            self.all = top;
            self.entries = self.rows();
        } else {
            (self.all, self.entries) = (Vec::new(), top);
        }
        self.stamp += 1;
        self.heads = if self.days.on() { heads(&self.entries, self.days, core_vfs::today()) } else { Vec::new() };
        self.sel = if names.is_empty() { BTreeSet::new() } else { self.entries.iter().enumerate().filter(|(_, e)| names.contains(&e.name)).map(|(i, _)| i).collect() };
        self.cursor = cur.and_then(|n| self.entries.iter().position(|e| e.name == n));
        self.anchor = self.cursor.unwrap_or(0);
        if self.sel.is_empty() {
            self.sel.extend(self.cursor);
        }
    }
    /// La carpeta con lo desplegado en su sitio, y pasada por el filtro.
    fn rows(&mut self) -> Vec<Entry> {
        fn add(v: &[Entry], open: &BTreeMap<OsString, Branch>, out: &mut Vec<Entry>, seen: &mut HashSet<OsString>) {
            for e in v {
                out.push(e.clone());
                if let Some(b) = open.get(&e.name).filter(|_| e.dir) {
                    seen.insert(e.name.clone());
                    add(b.list.as_deref().unwrap_or_default(), open, out, seen);
                }
            }
        }
        if self.open.is_empty() {
            return pass(&self.all, &self.filter);
        }
        let (mut out, mut seen) = (Vec::with_capacity(self.all.len()), HashSet::new());
        add(&self.all, &self.open, &mut out, &mut seen);
        self.open.retain(|k, _| seen.contains(k));
        // Lo que se esperaba dentro de una carpeta que ya no esta no va a llegar.
        if self.want.as_deref().and_then(parent).is_some_and(|p| !self.open.contains_key(&p)) {
            (self.want, self.picked) = (None, false);
        }
        if self.filter.is_empty() {
            return out;
        }
        // De abajo arriba: una carpeta se queda si se queda algo de lo que tiene dentro.
        let f = Filter::new(&self.filter);
        let mut up = 0;
        let mut keep: Vec<bool> = out.iter().rev().map(|e| {
            let d = depth(&e.name);
            let ok = d < up || f.takes(e);
            if ok {
                up = d;
            }
            ok
        }).collect();
        out.retain(|_| keep.pop().unwrap());
        out
    }
    /// Pone lo leido conservando por nombre la seleccion y el cursor.
    pub fn fill(&mut self, r: std::io::Result<Vec<Entry>>, days: Days, more: bool, l: &Loader) {
        self.days = days;
        // Si falta la segunda, se sigue leyendo.
        let again = if more { None } else { self.again.take() };
        self.reading = more || again.is_some();
        let deep = self.waits_inside();
        let first = !self.loaded || self.picked && !deep;
        self.loaded = true;
        let entries = match r {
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
        // Lo esperado puede llegar en la lectura siguiente: esta ya habia empezado.
        let want = if deep { None } else if self.picked && self.reading { self.want.clone() } else { self.want.take() };
        // Lo recien creado se tiene que ver.
        let clear = self.picked && !self.reading && !deep;
        self.change(want, |c, top| {
            *top = entries;
            if clear {
                c.filter.clear();
            }
        });
        self.reveal |= first && self.cursor.is_some();
        if let Some(c) = again {
            self.send(None, c, l);
        }
    }
    fn waits_inside(&self) -> bool {
        self.want.as_deref().and_then(parent).is_some()
    }
    /// Lo leido de una carpeta desplegada. Devuelve por que no se ha podido.
    fn fill_sub(&mut self, d: &std::ffi::OsStr, r: std::io::Result<Vec<Entry>>, l: &Loader) -> Option<String> {
        let b = self.open.get_mut(d)?;
        b.reading = false;
        let again = b.again.take();
        b.reading = again.is_some();
        let reading = b.reading;
        let mine = self.want.as_deref().and_then(parent).is_some_and(|p| p == d);
        let mut v = match r {
            Ok(v) => v,
            Err(e) => {
                if mine {
                    (self.want, self.picked) = (None, false);
                }
                self.shut(d);
                return Some(core_ops::explain(&e));
            }
        };
        let mut pre = d.to_os_string();
        pre.push(sep(&self.dir).to_string());
        for e in &mut v {
            let mut n = pre.clone();
            n.push(&e.name);
            e.name = n;
        }
        let want = if !mine { None } else if reading { self.want.clone() } else { self.want.take() };
        let clear = mine && !reading;
        self.change(want, |c, _| {
            c.open.get_mut(d).unwrap().list = Some(v);
            if clear {
                c.filter.clear();
            }
        });
        self.picked &= !clear;
        self.reveal |= mine;
        if let Some(c) = again.filter(|_| self.open.contains_key(d)) {
            self.send(Some(d.into()), c, l);
        }
        None
    }
    /// Despliega la carpeta de esa fila, o la pliega si ya lo estaba.
    pub fn unfold(&mut self, i: usize, l: &Loader) {
        let Some(e) = self.entries.get(i).filter(|e| e.dir) else { return };
        let n = e.name.clone();
        if self.open.contains_key(&n) {
            return self.shut(&n);
        }
        self.change(None, |c, _| drop(c.open.insert(n.clone(), Branch::default())));
        self.read_sub(&n, None, l);
    }
    fn shut(&mut self, d: &std::ffi::OsStr) {
        // Con el cursor dentro, pasa a la carpeta.
        let want = self.cursor.and_then(|i| self.entries.get(i)).filter(|e| inside(&e.name, d)).map(|_| d.to_os_string());
        self.change(want, |c, _| c.open.retain(|k, _| k != d && !inside(k, d)));
    }
    fn shut_all(&mut self) {
        if !self.open.is_empty() {
            // Con el cursor dentro de una, pasa a la de fuera.
            let out = |n: &OsString| std::iter::successors(parent(n), |p| parent(p)).last();
            let want = self.cursor.and_then(|i| self.entries.get(i)).and_then(|e| out(&e.name));
            self.change(want, |c, _| c.open.clear());
        }
    }
    pub fn total(&self) -> usize {
        if self.apart() { self.all.len() + self.open.values().filter_map(|b| b.list.as_ref()).map(Vec::len).sum::<usize>() } else { self.entries.len() }
    }
    /// Si ya hay algo que se llama asi junto a `by`.
    pub fn has(&self, by: &std::ffi::OsStr, name: &str) -> bool {
        let n = match parent(by) {
            Some(mut p) => {
                p.push(sep(&self.dir).to_string());
                p.push(name);
                p
            }
            None => name.into(),
        };
        self.entries.iter().chain(&self.all).any(|e| e.name == n)
    }
    /// Cambia el filtro y deja el cursor donde estaba o, si ya no se ve, en lo primero que queda.
    fn set_filter(&mut self, text: String) {
        self.change(None, |c, _| c.filter = text);
        if self.cursor.is_none() && !self.filter.is_empty() {
            let f = Filter::new(&self.filter);
            self.cursor = self.entries.iter().position(|e| f.takes(e));
        }
        self.sel = self.cursor.into_iter().collect();
        self.anchor = self.cursor.unwrap_or(0);
        self.reveal = true;
    }
    /// Elige `name` cuando aparezca en la carpeta.
    pub fn pick(&mut self, name: OsString, l: &Loader) {
        let new = Path::new(&name).file_name().map(|n| HashSet::from([n.to_os_string()]));
        self.want = Some(name);
        self.picked = true;
        self.reveal = true;
        self.sel.clear();
        match self.want.as_deref().and_then(parent) {
            Some(d) => self.read_sub(&d, new, l),
            None => self.read_top(new, l),
        }
    }
    /// Como se llama desde aqui lo que hay en `dir`, si es esta carpeta o una desplegada.
    pub fn rel(&self, dir: &Path, name: &std::ffi::OsStr) -> Option<OsString> {
        if self.dir == dir {
            return Some(name.into());
        }
        let mut n = self.open.keys().find(|d| join(&self.dir, d) == dir)?.clone();
        n.push(sep(&self.dir).to_string());
        n.push(name);
        Some(n)
    }
    pub fn path(&self, i: usize) -> Option<PathBuf> {
        self.entries.get(i).map(|e| join(&self.dir, &e.name))
    }
    pub fn selected(&self) -> Vec<PathBuf> {
        // Lo que va dentro de una carpeta que tambien esta elegida ya va con ella.
        let mut last: Option<&Entry> = None;
        let mut v = Vec::with_capacity(self.sel.len());
        for e in self.sel.iter().filter_map(|i| self.entries.get(*i)) {
            if last.is_none_or(|l| !inside(&e.name, &l.name)) {
                v.push(join(&self.dir, &e.name));
                last = Some(e);
            }
        }
        v
    }
}

/// Los grupos de una lista ya ordenada. Lo que va dentro de una carpeta desplegada es del grupo de la carpeta.
fn heads(v: &[Entry], days: Days, today: chrono::NaiveDate) -> Vec<(usize, String, usize)> {
    let mut out: Vec<(usize, String, usize)> = Vec::new();
    let mut last = None;
    for (i, e) in v.iter().enumerate().filter(|(_, e)| depth(&e.name) == 0) {
        // Las carpetas aparte llevan un numero que no tiene ninguna fecha.
        let (n, name) = if days == Days::Files && e.dir { (-1, "Carpetas".into()) } else { core_vfs::day_group(e.date(), today) };
        if last.replace(n) != Some(n) {
            // El primero, desde el principio: con un filtro puede ir delante algo desplegado.
            out.push((if out.is_empty() { 0 } else { i }, name, 0));
        }
        out.last_mut().unwrap().2 += 1;
    }
    out
}

/// El de la fila de encima o la de debajo, con filas de `span` y grupos que empiezan en `heads`. `None`: no hay.
fn hop(heads: &[(usize, String, usize)], n: usize, span: usize, i: usize, down: bool) -> Option<usize> {
    let g = heads.partition_point(|h| h.0 <= i);
    let (from, to) = (if g == 0 { 0 } else { heads[g - 1].0 }, heads.get(g).map_or(n, |h| h.0));
    let (line, at) = ((i - from) / span, (i - from) % span);
    if down {
        return if line < (to - from - 1) / span {
            Some((i + span).min(to - 1))
        } else {
            (to < n).then(|| (to + at).min(heads.get(g + 1).map_or(n, |h| h.0) - 1))
        };
    }
    if line > 0 {
        return Some(i - span);
    }
    (g > 1).then(|| {
        let up = heads[g - 2].0;
        (up + (from - up - 1) / span * span + at).min(from - 1)
    })
}

fn pass(all: &[Entry], filter: &str) -> Vec<Entry> {
    let f = Filter::new(filter);
    all.iter().filter(|e| f.takes(e)).cloned().collect()
}

pub struct Tab {
    pub id: u64,
    pub cols: Vec<Column>,
    pub active: usize,
    pub pinned: bool,
    /// Fuera de la vista de columnas solo hay una.
    pub mode: Mode,
    /// La primera columna que habia al dejar esa vista.
    root: Option<PathBuf>,
    /// Cuantos elementos hay en cada fila de iconos, o en cada columna de la lista.
    pub span: usize,
    /// Por que no se ha podido desplegar una carpeta.
    pub fail: Option<String>,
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
        Self::chain(dir, dir, false, None, l)
    }
    /// Columnas desde `root` hasta `dir`, que queda activa.
    pub fn chain(root: &Path, dir: &Path, pinned: bool, mode: Option<Mode>, l: &Loader) -> Self {
        let mut t = Self { id: NEXT.fetch_add(1, Relaxed), cols: Vec::new(), active: 0, pinned, mode: Mode::Columns, root: None, span: 1, fail: None, reveal: true, off: 0.0, past: Vec::new(), next: Vec::new(), here: dir.to_path_buf() };
        t.go_as(root, dir, mode.unwrap_or_else(|| l.views.of(dir)), l);
        t
    }
    pub fn go(&mut self, root: &Path, dir: &Path, l: &Loader) {
        self.go_as(root, dir, l.views.of(dir), l);
    }
    /// Con la vista que se dice, y no con la de esa carpeta.
    pub fn go_as(&mut self, root: &Path, dir: &Path, mode: Mode, l: &Loader) {
        self.mode = mode;
        if mode != Mode::Columns {
            // Al subir queda elegida la carpeta de la que se sale.
            let from = self.cols.get(self.active).and_then(|c| {
                let mut p = c.dir.clone();
                loop {
                    match core_vfs::up(&p)? {
                        u if u == dir => return core_vfs::base(&p),
                        u => p = u,
                    }
                }
            });
            self.cols = vec![Column::new(dir.into(), from, l)];
            (self.active, self.reveal) = (0, true);
            return;
        }
        self.cols = Self::way(root, dir, l);
        self.cols.push(Column::new(dir.into(), None, l));
        self.active = self.cols.len() - 1;
        self.reveal = true;
    }
    /// Las columnas que van delante de `dir`.
    fn way(root: &Path, dir: &Path, l: &Loader) -> Vec<Column> {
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
        (1..way.len()).rev().map(|n| Column::new(way[n].clone(), core_vfs::base(&way[n - 1]), l)).collect()
    }
    /// Cambia de vista sin perder la seleccion.
    pub fn set_mode(&mut self, m: Mode, l: &Loader) {
        let was = std::mem::replace(&mut self.mode, m);
        if was == m {
            return;
        }
        if was == Mode::Columns {
            self.root = Some(self.cols[0].dir.clone());
            let c = self.cols.swap_remove(self.active);
            self.cols = vec![c];
            self.active = 0;
        }
        if m != Mode::Detail {
            self.cols[0].shut_all();
        }
        let c = &mut self.cols[0];
        (c.off, c.reveal) = (0.0, c.cursor.is_some());
        self.reveal = true;
        if m == Mode::Columns {
            let dir = c.dir.clone();
            let before = Self::way(&self.root.take().unwrap_or_else(|| dir.clone()), &dir, l);
            self.active = before.len();
            self.cols.splice(0..0, before);
            self.follow(self.active, l);
        }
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
        self.mode = l.views.of(&d);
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
        if self.mode != Mode::Columns {
            return;
        }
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
        if self.mode != Mode::Columns {
            self.go(&d, &d, l);
            return true;
        }
        self.cols.truncate(self.active + 1);
        self.cols.push(Column::new(d, None, l));
        self.active += 1;
        self.reveal = true;
        true
    }

    /// Una flecha, segun la vista.
    pub fn arrow(&mut self, dx: isize, dy: isize, extend: bool, l: &Loader) {
        let span = self.span.max(1) as isize;
        let by = match self.mode {
            Mode::Columns if dx > 0 => return self.right(l),
            Mode::Columns if dx < 0 => return self.left(l),
            Mode::Detail if dx != 0 => return self.fold(dx > 0, l),
            Mode::Columns | Mode::Detail => dy,
            Mode::List => dy + dx * span,
            Mode::Icons => dx + dy * span,
        };
        let across = self.mode == Mode::Icons && dy != 0 || self.mode == Mode::List && dx != 0;
        let c = self.col();
        if let (true, Some(i)) = (across, c.cursor.filter(|i| *i < c.entries.len())) {
            // De la primera fila no se sube a la esquina; a una ultima fila a medias si se baja.
            let Some(to) = hop(&c.heads, c.entries.len(), span as usize, i, dx + dy > 0) else { return };
            return self.step(to as isize - i as isize, extend, l);
        }
        self.step(by, extend, l);
    }

    /// Despliega la carpeta del cursor y luego entra en ella, o la pliega y luego sale.
    fn fold(&mut self, open: bool, l: &Loader) {
        let c = self.col();
        let Some(i) = c.cursor else { return self.step(0, false, l) };
        let Some(e) = c.entries.get(i) else { return };
        match (open, c.is_open(i)) {
            (true, false) | (false, true) => c.unfold(i, l),
            (true, true) => {
                if c.entries.get(i + 1).is_some_and(|n| inside(&n.name, &e.name)) {
                    self.step(1, false, l);
                }
            }
            (false, false) => {
                if let Some(p) = parent(&e.name).and_then(|p| c.entries.iter().position(|e| e.name == p)) {
                    c.reveal = true;
                    self.click(0, p, false, false, l);
                }
            }
        }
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
        if self.mode != Mode::Columns {
            if let Some(p) = core_vfs::up(self.dir()) {
                self.go(&p, &p, l);
            }
            return;
        }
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

    /// Lectura terminada de la columna `id`, o de la carpeta `sub` desplegada en ella. `false` si no es de esta pestana.
    pub fn fill(&mut self, id: u64, sub: Option<&std::ffi::OsStr>, r: &mut Option<std::io::Result<Vec<Entry>>>, days: Days, more: bool, l: &Loader) -> bool {
        let Some(c) = self.cols.iter().position(|c| c.id == id) else { return false };
        if let Some(d) = sub {
            self.fail = self.cols[c].fill_sub(d, r.take().unwrap(), l);
            return true;
        }
        self.cols[c].fill(r.take().unwrap(), days, more, l);
        if self.cols[c].picked && !self.cols[c].reading && !self.cols[c].waits_inside() {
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
        Some(a) if a.scheme == core_remote::Scheme::Mtp => core_remote::phone::label(&a.host),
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
    /// Si alguno de los paneles esta en columnas.
    pub fn any_columns(&self) -> bool {
        let is = |g: &TabGroup| g.tabs[g.active].mode == Mode::Columns;
        match self {
            Self::Single(g) => is(g),
            Self::Split { left, right, .. } => is(left) || is(right),
        }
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
        let moved = if g.tabs.len() > 1 { g.take(i) } else { Tab::chain(g.tabs[0].dir(), g.tabs[0].dir(), false, Some(g.tabs[0].mode), l) };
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
            let mut l = Loader::new(View { by: SortBy::Name, desc: false, hidden: false, dirs_first: true, dirs_az: false, days: Days::No }, || {});
            l.views.normal = Mode::Columns;
            Self { dir, l }
        }
        fn settle(&self, t: &mut Tab) {
            while t.cols.iter().any(|c| c.reading || c.open.values().any(|b| b.reading)) {
                let r = self.l.rx.recv_timeout(Duration::from_secs(5)).expect("lectura sin respuesta");
                t.fill(r.col, r.sub.as_deref(), &mut Some(r.result), r.days, r.more, &self.l);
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
    fn las_fotos_por_el_dia_en_que_se_hicieron() {
        let mut t = T::new();
        let dir = t.dir.join("z");
        std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/../../pruebas/muestras/con-sitio.jpg"), dir.join("foto.jpg")).unwrap();
        std::fs::write(dir.join("nota.txt"), "1").unwrap();
        t.l.views.normal = Mode::Detail;
        t.l.views.remember(&dir, |o| (o.days, o.photo) = (Some((SortBy::Date, true)), true));
        for _ in 0..2 {
            // La segunda vez la fecha ya se sabe y llega de una.
            let mut tab = Tab::open(&dir, &t.l);
            t.settle(&mut tab);
            let v = &tab.col().entries;
            assert_eq!(v.iter().map(|e| e.label().into_owned()).collect::<Vec<_>>(), ["nota.txt", "foto.jpg"]);
            let day = |e: &Entry| chrono::DateTime::<chrono::Local>::from(e.date().unwrap()).format("%Y-%m-%d").to_string();
            assert_eq!((day(&v[1]), v[0].taken, v[1].modified == v[1].date()), ("2026-10-17".into(), None, false));
        }
        // Al volver a la fecha del archivo no queda rastro.
        t.l.views.remember(&dir, |o| o.photo = false);
        let mut tab = Tab::open(&dir, &t.l);
        t.settle(&mut tab);
        assert!(tab.col().entries.iter().all(|e| e.taken.is_none()));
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
        let mut tab = Tab::chain(&t.dir, &t.dir.join("a/b"), false, None, &t.l);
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
        let any = std::ffi::OsStr::new("m.txt");
        assert!(tab.col().has(any, "b.txt") && !tab.col().has(any, "nada"));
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
        let mut tab = Tab::chain(&t.dir, &t.dir.join("a/b/c"), false, None, &t.l);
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
    fn saltar_entre_grupos() {
        // De tres en tres: 5, 1 y 4.
        let h: Vec<_> = [(0, 5), (5, 1), (6, 4)].map(|(i, n)| (i, String::new(), n)).into();
        let go = |i, down| hop(&h, 10, 3, i, down);
        assert_eq!([go(0, true), go(2, true), go(4, true), go(5, true), go(6, true), go(8, true), go(9, true)], [Some(3), Some(4), Some(5), Some(6), Some(9), Some(9), None]);
        assert_eq!([go(9, false), go(7, false), go(5, false), go(4, false), go(1, false)], [Some(6), Some(5), Some(3), Some(1), None]);
        // Sin grupos, como una cuadricula normal.
        assert_eq!([hop(&[], 5, 3, 1, true), hop(&[], 5, 3, 2, true), hop(&[], 5, 3, 3, true), hop(&[], 5, 3, 1, false)], [Some(4), Some(4), None, None]);
    }
    #[test]
    fn cada_carpeta_con_su_orden() {
        let mut t = T::new();
        t.l.views.normal = Mode::Detail;
        let day = |n: u64| std::time::SystemTime::now() - Duration::from_secs(n * 86400);
        for (n, d) in [("a.txt", 400), ("b.txt", 0), ("c.txt", 400), ("d.txt", 0)] {
            std::fs::File::create(t.dir.join(n)).unwrap().set_modified(day(d)).unwrap();
        }
        let dir = t.dir.clone();
        std::fs::remove_file(t.dir.join("m.txt")).unwrap();
        let names = |t: &T, tab: &mut Tab| { t.settle(tab); tab.col().entries.iter().filter(|e| !e.dir).map(|e| e.label().into_owned()).collect::<Vec<_>>().join(" ") };
        t.l.views.remember(&dir, |o| o.order = Some((SortBy::Name, true)));
        let mut tab = Tab::open(&dir, &t.l);
        assert!(names(&t, &mut tab).starts_with("d.txt c.txt b.txt a.txt"));
        assert!(tab.col().heads.is_empty());
        // Por dias, y dentro por nombre.
        t.l.views.remember(&dir, |o| o.days = Some((SortBy::Name, false)));
        let mut tab = Tab::open(&dir, &t.l);
        let v = names(&t, &mut tab);
        assert!(v.contains("b.txt") && v.find("d.txt") < v.find("a.txt") && v.find("a.txt") < v.find("c.txt"), "{v}");
        let c = tab.col();
        assert_eq!((c.heads[0].0, c.heads[0].1.as_str(), c.heads.len()), (0, "Hoy", 2));
        assert_eq!(c.heads.iter().map(|h| h.2).sum::<usize>(), c.entries.len());
        // Solo los archivos: las carpetas, delante y con su titulo.
        t.l.views.remember(&dir, |o| o.files = true);
        let mut tab = Tab::open(&dir, &t.l);
        t.settle(&mut tab);
        let c = tab.col();
        let dirs = c.entries.iter().filter(|e| e.dir).count();
        assert!(dirs > 0 && c.entries[..dirs].iter().all(|e| e.dir));
        assert_eq!((&c.heads[0], c.heads[1].0, c.heads[1].1.as_str(), c.heads.len()), (&(0, "Carpetas".to_string(), dirs), dirs, "Hoy", 3));
        // Las demas carpetas, igual que estaban; y sin nada elegido no se apunta.
        assert_eq!(t.l.view_of(&dir.join("a")), t.l.view);
        t.l.views.remember(&dir, |o| (o.order, o.days) = (None, None));
        assert!(t.l.views.own(&dir).is_none());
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
    fn seen(t: &mut Tab) -> Vec<String> {
        t.col().entries.iter().map(|e| e.name.to_string_lossy().replace('\\', "/")).collect()
    }
    #[test]
    fn detallada_se_despliega_y_se_pliega() {
        let mut t = T::new();
        t.l.views.normal = Mode::Detail;
        let mut tab = Tab::open(&t.dir, &t.l);
        t.settle(&mut tab);
        tab.arrow(0, 1, false, &t.l);
        assert_eq!((tab.cols.len(), seen(&mut tab)), (1, vec!["a".to_string(), "z".into(), "m.txt".into()]));
        tab.arrow(1, 0, false, &t.l);
        t.settle(&mut tab);
        assert_eq!(seen(&mut tab), ["a", "a/b", "a/f.txt", "z", "m.txt"]);
        // Otra vez a la derecha entra en ella, y otra despliega la siguiente.
        for _ in 0..2 {
            tab.arrow(1, 0, false, &t.l);
            t.settle(&mut tab);
        }
        assert_eq!(seen(&mut tab), ["a", "a/b", "a/b/c", "a/f.txt", "z", "m.txt"]);
        assert_eq!(tab.col().selected(), [t.dir.join("a").join("b")]);
        assert_eq!((tab.col().entries[2].label().into_owned(), depth(&tab.col().entries[2].name)), ("c".into(), 2));
        // Un filtro deja tambien el camino hasta lo que encuentra.
        tab.filter("f.t".into(), &t.l);
        assert_eq!((seen(&mut tab), tab.col().selected()), (vec!["a".into(), "a/f.txt".into()], vec![t.dir.join("a").join("f.txt")]));
        tab.filter(String::new(), &t.l);
        // Lo que cambia dentro se ve, y lo elegido se conserva.
        std::fs::write(t.dir.join("a/e.txt"), "").unwrap();
        tab.col().refresh(&HashMap::from([(t.dir.join("a"), None)]), &t.l);
        t.settle(&mut tab);
        assert_eq!((tab.col().entries.len(), tab.col().selected()), (7, vec![t.dir.join("a").join("f.txt")]));
        // Lo creado o renombrado dentro queda elegido.
        std::fs::write(t.dir.join("a/n.txt"), "").unwrap();
        let n = tab.col().rel(&t.dir.join("a"), "n.txt".as_ref()).unwrap();
        tab.col().pick(n, &t.l);
        t.settle(&mut tab);
        assert_eq!(tab.col().selected(), [t.dir.join("a").join("n.txt")]);
        assert!(tab.col().has("a/x".as_ref(), "n.txt") && !tab.col().has("x".as_ref(), "n.txt"));
        // Una carpeta y lo de dentro, elegidos a la vez: basta la carpeta.
        tab.click(0, 0, false, false, &t.l);
        tab.click(0, 3, false, true, &t.l);
        assert_eq!(tab.col().selected(), [t.dir.join("a")]);
        // Hacia la izquierda: a la carpeta, y plegarla.
        tab.click(0, 3, false, false, &t.l);
        tab.arrow(-1, 0, false, &t.l);
        assert_eq!(tab.col().cursor, Some(0));
        tab.arrow(-1, 0, false, &t.l);
        assert_eq!(seen(&mut tab), ["a", "z", "m.txt"]);
    }
    #[test]
    fn una_carpeta_desplegada_que_desaparece() {
        let mut t = T::new();
        t.l.views.normal = Mode::Detail;
        let mut tab = Tab::open(&t.dir, &t.l);
        t.settle(&mut tab);
        tab.col().unfold(0, &t.l);
        t.settle(&mut tab);
        std::fs::remove_dir_all(t.dir.join("a")).unwrap();
        tab.col().reload(&t.l);
        t.settle(&mut tab);
        assert_eq!((seen(&mut tab), tab.col().open.len()), (vec!["z".to_string(), "m.txt".into()], 0));
    }
    #[test]
    fn cada_carpeta_con_su_vista() {
        let mut t = T::new();
        t.l.views.normal = Mode::Detail;
        t.l.views.remember(&t.dir.join("a"), |o| o.mode = Some(Mode::Icons));
        let mut tab = Tab::open(&t.dir, &t.l);
        tab.go(&t.dir.join("a"), &t.dir.join("a"), &t.l);
        assert_eq!((tab.mode, tab.cols.len()), (Mode::Icons, 1));
        t.settle(&mut tab);
        // Al volver a la de fuera, su vista, y elegida la carpeta de la que se sale.
        tab.left(&t.l);
        t.settle(&mut tab);
        assert_eq!((tab.mode, tab.col().selected()), (Mode::Detail, vec![t.dir.join("a")]));
        // A columnas y vuelta, sin perder lo elegido.
        tab.set_mode(Mode::Columns, &t.l);
        t.settle(&mut tab);
        assert_eq!((t.dirs(&tab), tab.col().selected()), (vec![String::new(), "a".into()], vec![t.dir.join("a")]));
        tab.right(&t.l);
        tab.set_mode(Mode::List, &t.l);
        assert_eq!((t.dirs(&tab), tab.active), (vec!["a".to_string()], 0));
        tab.set_mode(Mode::Columns, &t.l);
        t.settle(&mut tab);
        assert_eq!((t.dirs(&tab), tab.active), (vec![String::new(), "a".into(), "a/b".into()], 1));
    }
    #[test]
    fn flechas_en_iconos_y_en_lista() {
        let mut t = T::new();
        t.l.views.normal = Mode::Icons;
        for i in 0..7 {
            std::fs::write(t.dir.join(format!("x{i}")), "").unwrap();
        }
        let mut tab = Tab::open(&t.dir, &t.l);
        t.settle(&mut tab);
        tab.span = 4;
        let mut go = |m: Mode, from: usize, dx, dy| {
            tab.mode = m;
            tab.click(0, from, false, false, &t.l);
            tab.arrow(dx, dy, false, &t.l);
            tab.col().cursor.unwrap()
        };
        // Diez, de cuatro en cuatro.
        assert_eq!([go(Mode::Icons, 1, 0, 1), go(Mode::Icons, 1, 0, -1), go(Mode::Icons, 7, 0, 1), go(Mode::Icons, 8, 0, 1), go(Mode::Icons, 3, 1, 0)], [5, 1, 9, 8, 4]);
        assert_eq!([go(Mode::List, 1, 1, 0), go(Mode::List, 5, -1, 0), go(Mode::List, 5, 0, 1), go(Mode::List, 9, 1, 0)], [5, 1, 6, 9]);
    }
}
