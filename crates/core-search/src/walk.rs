//! Busqueda en una carpeta y todo lo que cuelga de ella. El arbol se lee una sola vez, en varios hilos; los nombres se quedan en
//! memoria y cambiar el texto solo los vuelve a comparar.

use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use core_vfs::plain;

use crate::Filter;

/// Los nombres de una carpeta, uno detras de otro: tipo, nombre y un cero. Ocupa mucho menos que un texto por archivo.
struct Dir {
    path: PathBuf,
    names: Vec<u8>,
}

impl Dir {
    fn each(&self) -> impl Iterator<Item = (u8, &OsStr)> {
        self.names.split(|b| *b == 0).filter(|s| s.len() > 1).map(|s| {
            // SAFETY: los bytes salieron de `as_encoded_bytes` y se cortan junto a un caracter ASCII, que nunca forma parte de un nombre.
            (s[0], unsafe { OsStr::from_encoded_bytes_unchecked(&s[1..]) })
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    pub dir: bool,
    /// Lo que ocupa y cuando cambio, si se ha preguntado.
    pub facts: Option<(u64, Option<SystemTime>)>,
    rank: (bool, u8, usize, usize),
}

#[derive(Clone, Default)]
pub struct Results {
    /// Los mejores, ordenados.
    pub hits: Vec<Hit>,
    pub found: usize,
    pub seen: usize,
    /// Queda arbol por leer o nombres por comparar.
    pub busy: bool,
    /// El texto al que responden.
    pub query: String,
}

pub const MAX: usize = 500;
/// Para no llenar la memoria al buscar en un disco enorme.
const MAX_NAMES: usize = 5_000_000;

#[derive(Default)]
struct Tree {
    dirs: Vec<Arc<Dir>>,
    done: bool,
    query: String,
}

struct Shared {
    root: PathBuf,
    hidden: bool,
    dirs_first: bool,
    stop: AtomicBool,
    seen: AtomicUsize,
    /// Carpetas por leer y cuantas se estan leyendo.
    todo: Mutex<(VecDeque<PathBuf>, usize)>,
    more: Condvar,
    tree: Mutex<Tree>,
    news: Condvar,
    out: Mutex<Results>,
}

pub struct Search(Arc<Shared>);

impl Drop for Search {
    fn drop(&mut self) {
        self.0.stop.store(true, Relaxed);
        // Con el candado cogido, nadie puede estar entre mirar `stop` y ponerse a esperar.
        drop(self.0.todo.lock().map(|_| self.0.more.notify_all()));
        drop(self.0.tree.lock().map(|_| self.0.news.notify_all()));
    }
}

impl Search {
    pub fn new(root: &Path, hidden: bool, dirs_first: bool, wake: impl Fn() + Send + 'static) -> Self {
        let s = Arc::new(Shared {
            root: root.into(), hidden, dirs_first, stop: AtomicBool::new(false), seen: AtomicUsize::new(0), todo: Mutex::new((VecDeque::from([root.to_path_buf()]), 0)),
            more: Condvar::new(), tree: Mutex::default(), news: Condvar::new(), out: Mutex::default(),
        });
        // Medido: en Linux, con el disco sin leer todavia, ayuda tener mas hilos que nucleos. En Windows no, y despues estorban.
        let threads = if cfg!(windows) { std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(2, 8) } else { 16 };
        for _ in 0..threads {
            let s = s.clone();
            std::thread::spawn(move || s.walk());
        }
        let t = s.clone();
        std::thread::spawn(move || {
            t.compare(&wake);
            t.tree.lock().unwrap().dirs = Vec::new();
            give_back();
        });
        Self(s)
    }
    pub fn root(&self) -> &Path {
        &self.0.root
    }
    pub fn query(&self, q: &str) {
        let mut t = self.0.tree.lock().unwrap();
        if t.query != q {
            t.query = q.into();
            self.0.news.notify_all();
        }
    }
    pub fn results(&self) -> Results {
        self.0.out.lock().unwrap().clone()
    }
}

impl Shared {
    fn walk(&self) {
        loop {
            let dir = {
                let mut t = self.todo.lock().unwrap();
                loop {
                    if self.stop.load(Relaxed) {
                        return;
                    }
                    if let Some(d) = t.0.pop_front() {
                        t.1 += 1;
                        break d;
                    }
                    if t.1 == 0 {
                        drop(t);
                        self.more.notify_all();
                        self.tree.lock().unwrap().done = true;
                        self.news.notify_all();
                        return;
                    }
                    t = self.more.wait(t).unwrap();
                }
            };
            let (names, n, subs) = self.read(&dir);
            if self.seen.fetch_add(n, Relaxed) + n > MAX_NAMES {
                self.todo.lock().unwrap().0.clear();
            }
            if n > 0 {
                self.tree.lock().unwrap().dirs.push(Arc::new(Dir { path: dir, names }));
                self.news.notify_all();
            }
            let mut t = self.todo.lock().unwrap();
            if self.seen.load(Relaxed) <= MAX_NAMES {
                t.0.extend(subs);
            }
            t.1 -= 1;
            drop(t);
            self.more.notify_all();
        }
    }

    fn read(&self, dir: &Path) -> (Vec<u8>, usize, Vec<PathBuf>) {
        let (mut names, mut n, mut subs) = (Vec::new(), 0, Vec::new());
        let mut add = |name: OsString, kind: u8| {
            let is = kind == b'd';
            names.push(kind);
            names.extend_from_slice(name.as_encoded_bytes());
            names.push(0);
            n += 1;
            if is {
                let p = dir.join(name);
                // Archivos inventados por el nucleo de Linux: no hay nada que buscar.
                if !(cfg!(target_os = "linux") && ["/proc", "/sys", "/dev"].iter().any(|x| p == Path::new(x))) {
                    subs.push(p);
                }
            }
        };
        // Lo que no se puede leer se salta sin mas, y los enlaces no se siguen: podrian dar vueltas sin fin.
        if core_remote::is_remote(dir) {
            core_remote::list(dir).unwrap_or_default().into_iter().filter(|i| self.hidden || !i.hidden).for_each(|i| add(i.name.into(), if i.dir && !i.link { b'd' } else { b'f' }));
            return (names, n, subs);
        }
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if self.stop.load(Relaxed) {
                break;
            }
            if self.hidden || !core_vfs::hidden(&e) {
                add(e.file_name(), e.file_type().map_or(b'f', |t| if t.is_dir() { b'd' } else if t.is_symlink() { b'l' } else { b'f' }));
            }
        }
        (names, n, subs)
    }

    fn compare(&self, wake: &dyn Fn()) {
        let mut query = String::new();
        let mut filter = Filter::new("");
        let mut only = false;
        let (mut next, mut found, mut hits) = (0, 0, Vec::<Hit>::new());
        let mut told = Instant::now() - Duration::from_secs(1);
        loop {
            let (batch, end) = {
                let mut t = self.tree.lock().unwrap();
                loop {
                    if self.stop.load(Relaxed) {
                        return;
                    }
                    if t.query != query {
                        query = t.query.clone();
                        let (dirs, text) = crate::folders(&query);
                        (only, filter) = (dirs, Filter::new(text));
                        (next, found) = (0, 0);
                        hits.clear();
                        break;
                    }
                    if t.dirs.len() > next || t.done {
                        break;
                    }
                    t = self.news.wait(t).unwrap();
                }
                // Preguntando por cada archivo se va mas despacio: en tandas mas cortas, para poder cambiar de idea.
                let to = t.dirs.len().min(next + if filter.1.sized() || filter.1.dated() { 400 } else { 2_000 });
                let b: Vec<Arc<Dir>> = t.dirs[next..to].to_vec();
                next = to;
                (b, t.done && to == t.dirs.len())
            };
            if only || !filter.is_empty() {
                self.scan_all(&batch, &filter, only, &mut hits, &mut found);
            }
            if hits.len() > MAX {
                best(&mut hits);
            }
            // Mientras se lee no se avisa a cada paso: diez veces por segundo sobra.
            if end || told.elapsed() > Duration::from_millis(100) {
                told = Instant::now();
                best(&mut hits);
                *self.out.lock().unwrap() = Results { hits: hits.clone(), found, seen: self.seen.load(Relaxed), busy: !end, query: query.clone() };
                wake();
            }
            if end {
                let mut t = self.tree.lock().unwrap();
                while t.query == query && !self.stop.load(Relaxed) {
                    t = self.news.wait(t).unwrap();
                }
            }
        }
    }

    /// Lo que hay que preguntar al disco se pregunta desde varios hilos: con el disco en frio, casi todo es esperar.
    fn scan_all(&self, batch: &[Arc<Dir>], f: &Filter, only: bool, hits: &mut Vec<Hit>, found: &mut usize) {
        if !f.1.sized() && !f.1.dated() || batch.len() < 8 {
            return batch.iter().for_each(|d| self.scan(d, f, only, hits, found));
        }
        let next = AtomicUsize::new(0);
        let parts: Vec<(Vec<Hit>, usize)> = std::thread::scope(|s| {
            let all: Vec<_> = (0..8).map(|_| s.spawn(|| {
                let (mut hits, mut found) = (Vec::new(), 0);
                while let Some(d) = batch.get(next.fetch_add(1, Relaxed)).filter(|_| !self.stop.load(Relaxed)) {
                    self.scan(d, f, only, &mut hits, &mut found);
                }
                (hits, found)
            })).collect();
            all.into_iter().filter_map(|t| t.join().ok()).collect()
        });
        for (h, n) in parts {
            hits.extend(h);
            *found += n;
        }
    }

    fn scan(&self, d: &Dir, f: &Filter, only: bool, hits: &mut Vec<Hit>, found: &mut usize) {
        let rel = d.path.strip_prefix(&self.root).unwrap_or(&d.path);
        let (depth, mut dir) = (rel.components().count(), plain(&rel.to_string_lossy()));
        if cfg!(windows) {
            dir = dir.replace('\\', "/");
        }
        let ask = f.1.sized() || f.1.dated();
        // En Windows y en un servidor los datos vienen con la lista: se vuelve a leer la carpeta, y no archivo por archivo.
        let mut list: Option<HashMap<OsString, (u64, Option<SystemTime>)>> = None;
        let mut know = |name: &OsStr| -> Option<(u64, Option<SystemTime>)> {
            if core_remote::is_remote(&d.path) {
                return list.get_or_insert_with(|| core_remote::list(&d.path).unwrap_or_default().into_iter().map(|i| (i.name.into(), (i.size, i.modified))).collect()).get(name).copied();
            }
            if cfg!(windows) {
                return list.get_or_insert_with(|| std::fs::read_dir(&d.path).into_iter().flatten().flatten().filter_map(|e| Some((e.file_name(), e.metadata().ok().map(|m| (m.len(), m.modified().ok()))?))).collect()).get(name).copied();
            }
            std::fs::metadata(d.path.join(name)).ok().map(|m| (m.len(), m.modified().ok()))
        };
        for (kind, name) in d.each() {
            let mut is = kind == b'd';
            if only && kind == b'f' {
                continue;
            }
            let folded = plain(&name.to_string_lossy());
            // Una barra sola: todas las carpetas.
            if let Some(r) = if f.bare() { Some(0) } else { f.rank(&dir, &folded) } {
                // Un enlace a una carpeta tambien es una carpeta. Se mira solo si el nombre casa.
                if only && !is {
                    is = std::fs::metadata(d.path.join(name)).is_ok_and(|m| m.is_dir());
                    if !is {
                        continue;
                    }
                }
                // De un enlace no se sabe si es a una carpeta hasta que se pregunta.
                if kind == b'l' && !f.1.is_empty() && !is {
                    is = std::fs::metadata(d.path.join(name)).is_ok_and(|m| m.is_dir());
                }
                if !f.1.kind(&folded, is) {
                    continue;
                }
                let facts = if ask { know(name) } else { None };
                if ask && !facts.is_some_and(|(n, t)| f.1.fits(n, t)) {
                    continue;
                }
                *found += 1;
                // Solo con datos no hay nombres que se parezcan mas: delante lo mas grande o lo mas nuevo.
                let far = match facts.filter(|_| f.bare()) {
                    Some((n, _)) if f.1.sized() => usize::MAX - n as usize,
                    Some((_, t)) => usize::MAX - t.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as usize),
                    None => depth,
                };
                hits.push(Hit { path: d.path.join(name), dir: is, facts, rank: (self.dirs_first && !is, r, far, folded.len()) });
                if hits.len() > MAX * 8 {
                    best(hits);
                }
            }
        }
    }
}

/// Devuelve al sistema la memoria ya liberada: la libreria de C de Linux se la queda por si acaso.
pub fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: se puede llamar en cualquier momento y desde cualquier hilo.
        unsafe { malloc_trim(0) };
    }
}

fn best(hits: &mut Vec<Hit>) {
    hits.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.path.cmp(&b.path)));
    hits.truncate(MAX);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(s: &Search, q: &str) -> Results {
        s.query(q);
        let t = Instant::now();
        loop {
            let r = s.results();
            if r.query == q && !r.busy {
                return r;
            }
            assert!(t.elapsed() < Duration::from_secs(20), "la busqueda no acaba");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn busca_en_subcarpetas_y_cambia_de_texto() {
        let d = std::env::temp_dir().join(format!("walk-{}", std::process::id()));
        for x in ["CFIE/2026/enero", ".oculta", "vacia"] {
            std::fs::create_dir_all(d.join(x)).unwrap();
        }
        for x in ["CFIE/2026/Reunión.md", "CFIE/2026/enero/acta.md", "acta.md", "acta final.md", ".oculta/acta.md"] {
            std::fs::write(d.join(x), "").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&d, d.join("vacia/bucle")).unwrap();
        let s = Search::new(&d, false, false, || {});
        let rel = |r: &Results| r.hits.iter().map(|h| h.path.strip_prefix(&d).unwrap().to_string_lossy().replace('\\', "/")).collect::<Vec<_>>();
        let mut want = vec!["acta.md", "CFIE/2026/enero/acta.md", "acta final.md"];
        let r = wait(&s, "acta");
        if cfg!(windows) {
            // Alli el punto no oculta.
            want.insert(1, ".oculta/acta.md");
        }
        assert_eq!((rel(&r), r.found), (want.iter().map(|s| s.to_string()).collect(), want.len()));
        assert_eq!(rel(&wait(&s, "reunion")), ["CFIE/2026/Reunión.md"]);
        assert_eq!(rel(&wait(&s, "acta cfie")), ["CFIE/2026/enero/acta.md"]);
        let r = wait(&s, "2026");
        assert!(r.hits.len() == 1 && r.hits[0].dir);
        // «enero» es una carpeta mas honda que «acta.md»: con las carpetas delante, sale primero.
        assert_eq!(rel(&wait(&s, "e"))[0], "CFIE/2026/enero");
        assert_eq!(rel(&wait(&s, "a"))[0], "acta.md");
        assert_eq!(rel(&wait(&Search::new(&d, false, true, || {}), "a"))[0], "vacia");
        assert!(wait(&s, "nada de nada").hits.is_empty());
        assert!(wait(&s, "").hits.is_empty());
        // Con una barra al final, solo carpetas; un enlace a una tambien lo es.
        assert_eq!(rel(&wait(&s, "a/")), if cfg!(windows) { vec!["vacia", ".oculta"] } else { vec!["vacia"] });
        assert_eq!(rel(&wait(&s, "2026 cfie/")), ["CFIE/2026"]);
        assert!(wait(&s, "reunion/").hits.is_empty() && wait(&s, "/").hits.iter().all(|h| h.dir) && rel(&wait(&s, "/")).contains(&"CFIE/2026/enero".to_string()));
        #[cfg(unix)]
        assert_eq!(rel(&wait(&s, "bucle/")), ["vacia/bucle"]);
        // Por datos. Solo con ellos, lo mas grande delante.
        std::fs::write(d.join("CFIE/2026/enero/acta.md"), vec![b'x'; 5000]).unwrap();
        std::fs::write(d.join("acta final.md"), vec![b'x'; 3000]).unwrap();
        assert_eq!(rel(&wait(&s, ">2kb")), ["CFIE/2026/enero/acta.md", "acta final.md"]);
        assert_eq!(rel(&wait(&s, "acta :hoy >2kb <4kb")), ["acta final.md"]);
        assert!(wait(&s, "acta :2001").hits.is_empty() && wait(&s, "acta :foto").hits.is_empty() && wait(&s, "2026 :carpeta").hits.len() == 1);
        assert_eq!(wait(&s, "acta :doc").found, want.len());
        assert!(rel(&wait(&Search::new(&d, true, false, || {}), "acta")).contains(&".oculta/acta.md".to_string()));
        std::fs::remove_dir_all(d).unwrap();
    }
    /// No es una prueba: mide un disco entero. `DOCFILES_MEDIR=C:\\ cargo test --release -p core-search medir -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn medir() {
        let root = std::env::var("DOCFILES_MEDIR").unwrap();
        for n in 1..=2 {
            let s = Search::new(Path::new(&root), true, false, || {});
            for q in ["notepad", "*.rs", "a"] {
                let t = Instant::now();
                s.query(q);
                while s.results().query != q || s.results().busy {
                    std::thread::sleep(Duration::from_millis(1));
                }
                let r = s.results();
                println!("MEDIDA {n} {root} {q}: {} de {} en {:.2} s", r.found, r.seen, t.elapsed().as_secs_f32());
            }
        }
    }
    #[test]
    fn muchos_y_cerrar_a_medias() {
        let d = std::env::temp_dir().join(format!("walk2-{}", std::process::id()));
        for i in 0..60 {
            let s = d.join(format!("c{i}"));
            std::fs::create_dir_all(&s).unwrap();
            for j in 0..50 {
                std::fs::write(s.join(format!("f{j}.txt")), "").unwrap();
            }
        }
        let s = Search::new(&d, false, false, || {});
        let r = wait(&s, "f txt");
        assert_eq!((r.found, r.hits.len(), r.seen), (3_000, MAX, 3_060));
        for _ in 0..50 {
            let s = Search::new(&d, false, false, || {});
            s.query("f");
            let w = Arc::downgrade(&s.0);
            drop(s);
            let t = Instant::now();
            // Los hilos terminan solos.
            while w.strong_count() > 0 {
                assert!(t.elapsed() < Duration::from_secs(10), "hilos sin terminar");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
