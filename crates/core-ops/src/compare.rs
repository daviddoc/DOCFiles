//! Comparar dos carpetas con todo lo que llevan dentro. Solo mira: lo que haya que cambiar lo hace `mirror`, con la lista que se haya visto.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, SystemTime};

use core_remote::{self as remote, is_remote, Addr, Item, Scheme};

use crate::transfer::cut;
use crate::{explain, Progress};

/// Si son fechas distintas. No todos los discos y servidores las guardan con la misma finura: dos segundos, si alguna no trae decimas.
fn apart(a: SystemTime, b: SystemTime) -> bool {
    let fine = |t: SystemTime| t.duration_since(SystemTime::UNIX_EPOCH).is_ok_and(|d| d.subsec_nanos() > 0);
    let gap = a.duration_since(b).unwrap_or_else(|e| e.duration());
    gap > if fine(a) && fine(b) { Duration::from_millis(100) } else { Duration::from_secs(2) }
}

/// Lo que hay a un lado.
#[derive(Clone, PartialEq, Debug)]
pub struct Side {
    pub dir: bool,
    pub link: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    OnlyA,
    OnlyB,
    NewerA,
    NewerB,
    /// Distintos, y la fecha no dice cual vale.
    Other,
    /// No se compara, y por que. No se toca nunca.
    Skip(String),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Diff {
    /// Donde esta, o donde estaria, a cada lado.
    pub a: PathBuf,
    pub b: PathBuf,
    pub left: Option<Side>,
    pub right: Option<Side>,
    pub state: State,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    New,
    Replace,
    Remove,
    Nothing,
}

impl Diff {
    /// Que hay que hacer para llevar un lado al otro. `to_b`: el destino es el segundo. `mirror`: que quede igual, no solo al dia.
    pub fn act(&self, to_b: bool, mirror: bool) -> Act {
        let (src, dst) = if to_b { (&self.left, &self.a) } else { (&self.right, &self.b) };
        let other = if to_b { &self.b } else { &self.a };
        let near = !is_remote(dst) && !is_remote(other);
        match (&self.state, to_b) {
            (State::Skip(_), _) => Act::Nothing,
            // Un enlace a una carpeta solo se sabe copiar tal cual dentro del equipo.
            (State::OnlyA, true) | (State::OnlyB, false) if src.as_ref().is_some_and(|s| s.dir && s.link) && !near => Act::Nothing,
            (State::OnlyA, true) | (State::OnlyB, false) => Act::New,
            (State::NewerA, true) | (State::NewerB, false) => Act::Replace,
            _ if !mirror => Act::Nothing,
            (State::OnlyA, false) | (State::OnlyB, true) => Act::Remove,
            _ => Act::Replace,
        }
    }
}

pub struct Report {
    pub diffs: Vec<Diff>,
    /// Los archivos iguales.
    pub same: u64,
    /// Lo que hay a cada lado en la propia carpeta: vacia puede ser un disco sin montar.
    pub empty: [bool; 2],
}

enum Job {
    Both(PathBuf, PathBuf),
    /// Una carpeta que solo esta a un lado. `true`: en el primero.
    One(bool, PathBuf, PathBuf),
}

struct Walk<'a> {
    todo: Mutex<(Vec<Job>, usize)>,
    news: Condvar,
    out: Mutex<Vec<Diff>>,
    /// Mismo tamaño: hay que leerlos.
    doubts: Mutex<Vec<Diff>>,
    same: AtomicU64,
    content: bool,
    /// Sin distinguir mayusculas.
    fold: bool,
    both_local: bool,
    p: &'a Progress,
    /// Lo mirado, para que se vea que avanza.
    count: &'a AtomicU64,
}

fn scheme(p: &Path) -> Option<Scheme> {
    Addr::parse(p).map(|a| a.scheme)
}
fn ftp(p: &Path) -> bool {
    matches!(scheme(p), Some(Scheme::Ftp | Scheme::Ftps))
}

/// En un servidor la barra es siempre la misma, tambien en Windows.
pub fn join(d: &Path, n: &OsStr) -> PathBuf {
    match (cfg!(windows) && is_remote(d), d.to_str(), n.to_str()) {
        (true, Some(d), Some(n)) => PathBuf::from(format!("{}/{n}", d.trim_end_matches(['/', '\\']))),
        _ => d.join(n),
    }
}

/// Lo nuestro a medias, y lo que cada sistema guarda para si en la raiz de sus discos.
pub fn ours(n: &OsStr) -> bool {
    let n = n.to_string_lossy();
    n.starts_with(".docfiles-") && n.ends_with(".part") || n.starts_with(".Trash-") || ["$RECYCLE.BIN", "System Volume Information", "lost+found"].contains(&&*n)
}

impl From<&Item> for Side {
    fn from(i: &Item) -> Self {
        Self { dir: i.dir, link: i.link, size: i.size, modified: i.modified }
    }
}

/// Lo que hay en una ruta ahora mismo. `None`: no es ni archivo ni carpeta.
pub fn side(p: &Path) -> io::Result<Option<Side>> {
    let own = fs::symlink_metadata(p)?;
    let link = own.file_type().is_symlink();
    let m = if link { fs::metadata(p).unwrap_or(own) } else { own };
    let ok = m.is_dir() || m.is_file() || link;
    Ok(ok.then(|| Side { dir: m.is_dir(), link, size: if m.is_dir() { 0 } else { m.len() }, modified: m.modified().ok() }))
}

type Kids = Vec<(OsString, Option<Side>)>;

/// Todo o nada: una carpeta leida a medias haria creer que falta lo demas.
fn kids(d: &Path) -> io::Result<Kids> {
    if is_remote(d) {
        return Ok(remote::list(d)?.iter().map(|i| (OsString::from(&i.name), Some(i.into()))).filter(|k| !ours(&k.0)).collect());
    }
    let mut v = Vec::new();
    for e in fs::read_dir(d)? {
        let e = e?;
        let n = e.file_name();
        if ours(&n) {
            continue;
        }
        match side(&e.path()) {
            // Se ha ido mientras se leia.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            r => v.push((n, r?)),
        }
    }
    Ok(v)
}

/// Compara las dos carpetas. `content`: leer los del mismo tamaño en vez de fiarse de la fecha.
pub fn compare(a: &Path, b: &Path, content: bool, p: &Progress, count: &AtomicU64) -> io::Result<Report> {
    let real = |p: &Path| if is_remote(p) { p.to_path_buf() } else { p.canonicalize().unwrap_or_else(|_| p.into()) };
    let (ra, rb) = (real(a), real(b));
    if remote::phone::is(a) || remote::phone::is(b) {
        return Err(io::Error::other("con un teléfono no se puede sincronizar: no guarda las fechas de lo que se le copia"));
    }
    if ra == rb {
        return Err(io::Error::other("los dos paneles están en la misma carpeta"));
    }
    if ra.starts_with(&rb) || rb.starts_with(&ra) {
        return Err(io::Error::other("una carpeta está dentro de la otra"));
    }
    let smb = |p: &Path| scheme(p) == Some(Scheme::Smb);
    let w = Walk {
        todo: Mutex::new((Vec::new(), 0)),
        news: Condvar::new(),
        out: Mutex::default(),
        doubts: Mutex::default(),
        same: AtomicU64::new(0),
        content,
        fold: cfg!(windows) || smb(a) || smb(b),
        both_local: !is_remote(a) && !is_remote(b),
        p,
        count,
    };
    // Las de fuera, aparte: si no se pueden leer no hay nada que comparar.
    let (ka, kb) = pair(a, b);
    let named = |d: &Path, e: io::Error| if e.get_ref().is_some() { e } else { io::Error::new(e.kind(), format!("{}: {}", d.display(), explain(&e))) };
    let (ka, kb) = (ka.map_err(|e| named(a, e))?, kb.map_err(|e| named(b, e))?);
    let empty = [ka.is_empty(), kb.is_empty()];
    w.both(a, b, ka, kb);
    std::thread::scope(|s| {
        for _ in 0..if w.both_local { 2 } else { 3 } {
            s.spawn(|| w.work());
        }
    });
    p.check()?;
    w.read()?;
    p.check()?;
    let mut diffs = w.out.into_inner().unwrap();
    // Cada carpeta delante de lo que lleva dentro.
    diffs.sort_by_cached_key(|d| {
        let r = d.a.strip_prefix(a).unwrap_or(&d.a).to_string_lossy().to_lowercase();
        r.replace(['/', '\\'], "\0")
    });
    Ok(Report { diffs, same: w.same.into_inner(), empty })
}

/// Las dos a la vez, si alguna esta lejos.
fn pair(a: &Path, b: &Path) -> (io::Result<Kids>, io::Result<Kids>) {
    if !is_remote(a) && !is_remote(b) {
        return (kids(a), kids(b));
    }
    std::thread::scope(|s| {
        let t = s.spawn(|| kids(a));
        let kb = kids(b);
        (t.join().unwrap_or_else(|_| Err(io::Error::other("no se ha podido leer"))), kb)
    })
}

impl Walk<'_> {
    fn add(&self, j: Job) {
        self.todo.lock().unwrap().0.push(j);
        self.news.notify_one();
    }
    fn put(&self, a: &Path, b: &Path, left: Option<Side>, right: Option<Side>, state: State) {
        self.out.lock().unwrap().push(Diff { a: a.into(), b: b.into(), left, right, state });
    }

    fn work(&self) {
        loop {
            let j = {
                let mut t = self.todo.lock().unwrap();
                loop {
                    if self.p.cancel.load(Relaxed) {
                        t.0.clear();
                    }
                    if let Some(j) = t.0.pop() {
                        t.1 += 1;
                        break j;
                    }
                    if t.1 == 0 {
                        self.news.notify_all();
                        return;
                    }
                    t = self.news.wait(t).unwrap();
                }
            };
            match j {
                Job::Both(a, b) => match pair(&a, &b) {
                    (Ok(ka), Ok(kb)) => self.both(&a, &b, ka, kb),
                    // Sin saber lo que hay a un lado no se puede decir que sobre nada en el otro.
                    (Err(e), _) | (_, Err(e)) => {
                        let d = || Some(Side { dir: true, link: false, size: 0, modified: None });
                        self.put(&a, &b, d(), d(), State::Skip(format!("no se puede leer: {}", explain(&e))));
                    }
                },
                Job::One(first, a, b) => self.one(first, &a, &b),
            }
            self.todo.lock().unwrap().1 -= 1;
            self.news.notify_all();
        }
    }

    fn both(&self, a: &Path, b: &Path, ka: Kids, kb: Kids) {
        self.count.fetch_add((ka.len() + kb.len()) as u64, Relaxed);
        let mut right: HashMap<OsString, Option<Side>> = kb.into_iter().collect();
        let mut left = Vec::new();
        for (n, s) in ka {
            match right.remove(&n) {
                Some(t) => self.two(&join(a, &n), &join(b, &n), s, t),
                None => left.push((n, s)),
            }
        }
        // Lo que solo se diferencia en las mayusculas es lo mismo para quien no las distingue.
        let low = |n: &OsStr| n.to_string_lossy().to_lowercase();
        let mut loose: HashMap<String, OsString> = if self.fold && !left.is_empty() { right.keys().map(|n| (low(n), n.clone())).collect() } else { HashMap::new() };
        for (n, s) in left {
            match loose.remove(&low(&n)) {
                Some(m) => {
                    let t = right.remove(&m).unwrap();
                    self.two(&join(a, &n), &join(b, &m), s, t);
                }
                None => self.alone(true, &join(a, &n), &join(b, &n), s),
            }
        }
        for (n, s) in right {
            self.alone(false, &join(a, &n), &join(b, &n), s);
        }
    }

    fn alone(&self, first: bool, a: &Path, b: &Path, s: Option<Side>) {
        let Some(s) = s else { return self.put(a, b, None, None, State::Skip("no es un archivo normal".into())) };
        let deep = s.dir && !s.link;
        let (l, r, st) = if first { (Some(s), None, State::OnlyA) } else { (None, Some(s), State::OnlyB) };
        self.put(a, b, l, r, st);
        if deep {
            self.add(Job::One(first, a.into(), b.into()));
        }
    }

    fn one(&self, first: bool, a: &Path, b: &Path) {
        match kids(if first { a } else { b }) {
            Ok(v) => {
                self.count.fetch_add(v.len() as u64, Relaxed);
                v.into_iter().for_each(|(n, s)| self.alone(first, &join(a, &n), &join(b, &n), s));
            }
            Err(e) => {
                // Lo de dentro no se conoce: ni se copia entera ni se borra.
                let mut o = self.out.lock().unwrap();
                if let Some(d) = o.iter_mut().find(|d| d.a == a) {
                    d.state = State::Skip(format!("no se puede leer: {}", explain(&e)));
                }
            }
        }
    }

    fn two(&self, a: &Path, b: &Path, s: Option<Side>, t: Option<Side>) {
        let (Some(s), Some(t)) = (s, t) else { return self.put(a, b, None, None, State::Skip("no es un archivo normal".into())) };
        let skip = |s: Side, t: Side, w: &str| self.put(a, b, Some(s), Some(t), State::Skip(w.into()));
        if self.both_local && (s.link || t.link) {
            return match (s.link && t.link).then(|| (fs::read_link(a), fs::read_link(b))) {
                None => skip(s, t, "es un enlace en un solo lado"),
                Some((Ok(x), Ok(y))) if x == y => drop(self.same.fetch_add(1, Relaxed)),
                Some(_) => self.put(a, b, Some(s), Some(t), State::Other),
            };
        }
        match (s.dir, t.dir) {
            (true, true) if s.link || t.link => skip(s, t, "es un enlace a una carpeta"),
            (true, true) => self.add(Job::Both(a.into(), b.into())),
            (false, false) => self.files(a, b, s, t),
            _ => skip(s, t, "en un lado es una carpeta y en el otro un archivo"),
        }
    }

    fn files(&self, a: &Path, b: &Path, s: Side, t: Side) {
        let by_date = |x: Option<SystemTime>, y: Option<SystemTime>| match (x, y) {
            (Some(x), Some(y)) if apart(x, y) => if x > y { State::NewerA } else { State::NewerB },
            _ => State::Other,
        };
        let state = by_date(s.modified, t.modified);
        let equal = s.size == t.size;
        let d = |state| Diff { a: a.into(), b: b.into(), left: Some(s.clone()), right: Some(t.clone()), state };
        if equal && self.content && s.size > 0 {
            self.p.total.fetch_add(s.size * 2, Relaxed);
            return self.doubts.lock().unwrap().push(d(state));
        }
        // Con el mismo tamaño y la misma fecha, son el mismo.
        if equal && (s.size == 0 || state == State::Other && s.modified.is_some() && t.modified.is_some()) {
            self.same.fetch_add(1, Relaxed);
            return;
        }
        if ftp(a) || ftp(b) {
            // La lista de un FTP no suele dar los segundos, ni decir de que hora habla: se le pregunta por este.
            let sure = |p: &Path, s: &Side| if ftp(p) { remote::modified(p, &Item { name: String::new(), dir: false, link: s.link, hidden: false, size: s.size, modified: s.modified }) } else { s.modified };
            let now = by_date(sure(a, &s), sure(b, &t));
            // Muchos FTP ponen la fecha de cuando se subio.
            if equal && (now == State::Other || now == State::NewerA && ftp(a) || now == State::NewerB && ftp(b)) {
                self.same.fetch_add(1, Relaxed);
                return;
            }
            return self.out.lock().unwrap().push(d(now));
        }
        self.out.lock().unwrap().push(d(state));
    }

    /// Lee los del mismo tamaño.
    fn read(&self) -> io::Result<()> {
        for mut d in std::mem::take(&mut *self.doubts.lock().unwrap()) {
            self.p.check()?;
            let (x, y) = std::thread::scope(|s| {
                let t = s.spawn(|| crate::check::digest(&d.a, false, self.p));
                let y = crate::check::digest(&d.b, false, self.p);
                (t.join().unwrap_or_else(|_| Err(io::Error::other("no se ha podido leer"))), y)
            });
            match (x, y) {
                (Ok(x), Ok(y)) if x == y => drop(self.same.fetch_add(1, Relaxed)),
                (Ok(_), Ok(_)) => self.out.lock().unwrap().push(d),
                (Err(e), _) | (_, Err(e)) => {
                    if cut(&e) {
                        return Err(e);
                    }
                    d.state = State::Skip(format!("no se puede leer: {}", explain(&e)));
                    self.out.lock().unwrap().push(d);
                }
            }
        }
        Ok(())
    }
}
