//! Buscar archivos repetidos: los que tienen exactamente lo mismo dentro, se llamen como se llamen. Solo mira. Quitar los que sobran es otra
//! orden, que antes de cada uno comprueba que el que se queda sigue en su sitio.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::Hash as Key;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};

use blake3::{Hash, Hasher};
use core_remote::guard::Guard;
use core_remote::{self as remote, is_remote};

use crate::compare::{join, ours, side, Side};
use crate::mirror::{same, MOVED};
use crate::transfer::{cut, Cx};
use crate::undo::{remove_tree, to_trash};
use crate::{disk, explain, no_trash, Deed, Fate, Progress};

/// Lo que se lee de cada punta para descartar pronto. Uno que cabe en las dos se lee entero.
const TIP: u64 = 32 << 10;

pub struct Hunt {
    /// Una carpeta o dos.
    pub dirs: Vec<PathBuf>,
    pub deep: bool,
    /// Con dos, tambien lo repetido dentro de una sola.
    pub inside: bool,
    pub hidden: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Twin {
    pub path: PathBuf,
    /// Esta en la segunda carpeta.
    pub second: bool,
    pub side: Side,
}

#[derive(Default, Debug)]
pub struct Twins {
    /// Primero los que mas ocupan de mas.
    pub groups: Vec<Vec<Twin>>,
    /// Los archivos mirados.
    pub files: u64,
    /// Lo que no se ha podido leer.
    pub failed: Vec<String>,
    /// Los que estan solo en la nube: leerlos seria descargarlos.
    pub cloud: u64,
}

/// Por donde va.
#[derive(Default)]
pub struct Watch {
    pub p: Progress,
    pub files: AtomicU64,
    /// 0: recorriendo las carpetas. 1: descartando. 2: leyendo enteros, con lo leido en `p`.
    pub stage: AtomicU64,
    pub step: AtomicU64,
    pub steps: AtomicU64,
}

/// Unas copias que se quedan y otras que se quitan, tal como estaban al mirarlas.
pub type Spare = (Vec<(PathBuf, Side)>, Vec<(PathBuf, Side)>);

#[cfg(windows)]
fn cloud(m: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // OFFLINE, RECALL_ON_OPEN y RECALL_ON_DATA_ACCESS: OneDrive y similares.
    m.file_attributes() & (0x1000 | 0x4_0000 | 0x40_0000) != 0
}
#[cfg(not(windows))]
fn cloud(_: &fs::Metadata) -> bool {
    false
}

/// Lo que es igual para todos los nombres de un mismo archivo.
#[cfg(unix)]
fn identity(f: &fs::File) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    f.metadata().ok().map(|m| (m.dev(), m.ino()))
}
#[cfg(windows)]
fn identity(f: &fs::File) -> Option<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: el archivo esta abierto, y la estructura es nuestra.
    unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut i) }.ok()?;
    Some((i.dwVolumeSerialNumber.into(), u64::from(i.nFileIndexHigh) << 32 | u64::from(i.nFileIndexLow)))
}

struct Walk<'a> {
    ask: &'a Hunt,
    w: &'a Watch,
    /// Si una carpeta esta dentro de la otra, lo de dentro es solo de la de dentro.
    skip: Option<PathBuf>,
    todo: Mutex<(Vec<(PathBuf, bool)>, usize)>,
    news: Condvar,
    out: Mutex<Vec<Twin>>,
    failed: Mutex<Vec<String>>,
    cloud: AtomicU64,
}

impl Walk<'_> {
    fn read(&self, d: &Path, second: bool) -> io::Result<()> {
        let (mut dirs, mut files) = (Vec::new(), Vec::new());
        let mut put = |path: PathBuf, side: Side| {
            if side.link {
            } else if side.dir {
                let odd = cfg!(target_os = "linux") && ["/proc", "/sys", "/dev", "/run"].iter().any(|x| path == Path::new(x));
                if self.ask.deep && !odd && self.skip.as_ref() != Some(&path) {
                    dirs.push((path, second));
                }
            } else if side.size > 0 {
                files.push(Twin { path, second, side });
            }
        };
        if is_remote(d) {
            for i in remote::list_until(d, &|| self.w.p.cancel.load(Relaxed))? {
                if (self.ask.hidden || !i.hidden) && !ours(i.name.as_ref()) {
                    put(join(d, i.name.as_ref()), (&i).into());
                }
            }
        } else {
            for e in fs::read_dir(d)? {
                let e = e?;
                if !self.ask.hidden && core_vfs::hidden(&e) || ours(&e.file_name()) {
                    continue;
                }
                let Ok(m) = e.metadata() else { continue };
                if m.is_file() && cloud(&m) {
                    self.cloud.fetch_add(1, Relaxed);
                } else if m.is_file() || m.is_dir() {
                    put(e.path(), Side { dir: m.is_dir(), link: false, size: m.len(), modified: m.modified().ok() });
                }
            }
        }
        self.w.files.fetch_add(files.len() as u64, Relaxed);
        self.out.lock().unwrap().append(&mut files);
        if !dirs.is_empty() {
            self.todo.lock().unwrap().0.append(&mut dirs);
            self.news.notify_all();
        }
        Ok(())
    }

    fn work(&self) {
        let _g = Guard::new();
        loop {
            let (d, second) = {
                let mut t = self.todo.lock().unwrap();
                loop {
                    if self.w.p.cancel.load(Relaxed) {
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
            // Que un fallo aqui no deje a los demas esperando para siempre.
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.read(&d, second))).unwrap_or_else(|_| Err(io::Error::other("no se ha podido leer")));
            match r {
                Err(e) if !cut(&e) && e.kind() != io::ErrorKind::NotFound => self.failed.lock().unwrap().push(format!("{}: {}", d.display(), explain(&e))),
                _ => {}
            }
            self.todo.lock().unwrap().1 -= 1;
            self.news.notify_all();
        }
    }
}

/// Lo mismo para cada uno, entre varios hilos. El orden se conserva.
fn each<T: Sync, R: Send>(v: &[T], n: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::with_capacity(v.len()));
    let work = || {
        let _g = Guard::new();
        loop {
            let i = next.fetch_add(1, Relaxed);
            let Some(x) = v.get(i) else { return };
            let r = f(x);
            out.lock().unwrap().push((i, r));
        }
    };
    std::thread::scope(|s| {
        (1..n.min(v.len())).for_each(|_| drop(s.spawn(work)));
        work();
    });
    let mut v = out.into_inner().unwrap();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

/// Junta los que tienen la misma clave, y deja los grupos que sirven.
fn split<K: Key + Eq>(v: Vec<(K, Twin)>, both: bool) -> Vec<Vec<Twin>> {
    let mut m: HashMap<K, Vec<Twin>> = HashMap::new();
    for (k, t) in v {
        m.entry(k).or_default().push(t);
    }
    m.into_values().filter(|g| g.len() > 1 && (!both || g.iter().any(|t| t.second) && g.iter().any(|t| !t.second))).collect()
}

/// Las puntas de un archivo de este equipo: que archivo es, su huella, y como esta ahora.
fn tips(t: &Twin) -> io::Result<(Option<(u64, u64)>, Hash, Side)> {
    let now = side(&t.path)?.filter(|s| !s.dir && !s.link && s.size == t.side.size).ok_or(io::ErrorKind::NotFound)?;
    let mut f = fs::File::open(&t.path)?;
    let id = identity(&f);
    let mut h = Hasher::new();
    let mut b = Vec::with_capacity(2 * TIP as usize);
    if now.size <= 2 * TIP {
        (&mut f).take(2 * TIP + 1).read_to_end(&mut b)?;
    } else {
        (&mut f).take(TIP).read_to_end(&mut b)?;
        f.seek(SeekFrom::End(-(TIP as i64)))?;
        f.take(TIP).read_to_end(&mut b)?;
    }
    h.update(&b);
    Ok((id, h.finalize(), now))
}

/// Busca los repetidos. Con dos carpetas y sin `inside`, solo lo que esta en las dos.
pub fn twins(ask: &Hunt, w: &Watch) -> io::Result<Twins> {
    if ask.dirs.iter().any(|d| remote::arch::is_arch(d)) {
        return Err(io::Error::other("dentro de un archivo comprimido no se buscan repetidos"));
    }
    let real = |p: &Path| if is_remote(p) { p.to_path_buf() } else { p.canonicalize().unwrap_or_else(|_| p.into()) };
    let mut skip = None;
    if let [a, b] = &ask.dirs[..] {
        let (ra, rb) = (real(a), real(b));
        if ra == rb {
            return Err(io::Error::other("las dos pestañas están en la misma carpeta"));
        }
        let within = |out: &Path, ro: &Path, ri: &Path| ri.strip_prefix(ro).ok().map(|r| r.iter().fold(out.to_path_buf(), |d, n| join(&d, n)));
        skip = within(a, &ra, &rb).or_else(|| within(b, &rb, &ra));
    }
    let both = ask.dirs.len() == 2 && !ask.inside;
    let far = ask.dirs.iter().any(|d| is_remote(d));
    let k = Walk { ask, w, skip, todo: Mutex::default(), news: Condvar::new(), out: Mutex::default(), failed: Mutex::default(), cloud: AtomicU64::new(0) };
    // Las de fuera, aparte: si no se pueden leer no hay nada que buscar.
    for (i, d) in ask.dirs.iter().enumerate() {
        k.read(d, i == 1).map_err(|e| if cut(&e) { e } else { io::Error::other(format!("{}: {}", d.display(), explain(&e))) })?;
    }
    std::thread::scope(|s| (0..if far { 3 } else { 4 }).for_each(|_| drop(s.spawn(|| k.work()))));
    w.p.check()?;
    let mut failed = k.failed.into_inner().unwrap();
    let all = k.out.into_inner().unwrap();
    let files = all.len() as u64;
    let groups = split(all.into_iter().map(|t| (t.side.size, t)).collect(), both);

    // Las puntas. De un servidor no se puede pedir un trozo suelto sin romper la conexion: esos van enteros, y los de su grupo con ellos.
    w.stage.store(1, Relaxed);
    let net = |g: &[Twin]| g.iter().any(|t| is_remote(&t.path));
    let (whole, near): (Vec<_>, Vec<_>) = groups.into_iter().partition(|g| net(g));
    let mut flat: Vec<(usize, Twin)> = near.into_iter().enumerate().flat_map(|(i, g)| g.into_iter().map(move |t| (i, t))).collect();
    // Por carpetas: lo que esta junto en el disco se lee junto.
    flat.sort_by(|a, b| a.1.path.cmp(&b.1.path));
    w.steps.store(flat.len() as u64, Relaxed);
    let n = ask.dirs.iter().filter(|d| !is_remote(d)).map(|d| disk::threads(d, d)).min().unwrap_or(1);
    let got = each(&flat, n, |(_, t)| {
        w.p.check()?;
        w.step.fetch_add(1, Relaxed);
        tips(t)
    });
    w.p.check()?;
    let mut ids = HashSet::new();
    let mut keyed = Vec::new();
    for ((i, mut t), r) in flat.into_iter().zip(got) {
        match r {
            Ok((id, h, now)) => {
                // Otro nombre del mismo archivo no es una copia: borrarlo no libera nada.
                if id.is_none_or(|id| ids.insert(id)) {
                    t.side = now;
                    keyed.push(((i, h), t));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => failed.push(format!("{}: {}", t.path.display(), explain(&e))),
        }
    }
    let (mut done, big): (Vec<_>, Vec<_>) = split(keyed, both).into_iter().partition(|g| g[0].side.size <= 2 * TIP);

    // Enteros. Primero los grandes: es donde se nota.
    let mut groups: Vec<Vec<Twin>> = big.into_iter().chain(whole).collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g[0].side.size));
    let flat: Vec<(usize, Twin)> = groups.into_iter().enumerate().flat_map(|(i, g)| g.into_iter().map(move |t| (i, t))).collect();
    w.p.total.store(flat.iter().map(|t| t.1.side.size).sum(), Relaxed);
    w.stage.store(2, Relaxed);
    let got = each(&flat, if far { 3 } else { n }, |(_, t)| crate::check::digest(&t.path, false, &w.p));
    w.p.check()?;
    let mut keyed = Vec::new();
    for ((i, t), r) in flat.into_iter().zip(got) {
        match r {
            Ok(h) => keyed.push(((i, h), t)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => failed.push(format!("{}: {}", t.path.display(), explain(&e))),
        }
    }
    done.extend(split(keyed, both));
    for g in &mut done {
        g.sort_by(|a, b| a.second.cmp(&b.second).then_with(|| a.path.cmp(&b.path)));
    }
    done.sort_by(|a, b| {
        let more = |g: &[Twin]| g[0].side.size * (g.len() as u64 - 1);
        more(b).cmp(&more(a)).then_with(|| a[0].path.cmp(&b[0].path))
    });
    Ok(Twins { groups: done, files, failed, cloud: k.cloud.into_inner() })
}

impl Cx<'_> {
    /// Quita las copias que sobran. A la papelera si la hay.
    pub fn spare(&mut self, v: &[Spare]) -> usize {
        self.p.total.fetch_add(v.iter().map(|g| g.1.len() as u64).sum(), Relaxed);
        v.iter().flat_map(|g| &g.1).for_each(|(p, s)| self.p.track.plan_to(Deed::Remove, p, s.size));
        let mut ok = 0;
        for (keep, drop) in v {
            for (d, then) in drop {
                if self.p.check().is_err() {
                    return ok;
                }
                self.p.track.start(d, then.size);
                match self.spare_one(keep, d, then) {
                    Ok(()) => {
                        ok += 1;
                        self.p.track.end(d, Fate::Done, "");
                    }
                    Err(e) => self.fail(d, &e),
                }
                self.p.done.fetch_add(1, Relaxed);
            }
        }
        ok
    }

    fn spare_one(&mut self, keep: &[(PathBuf, Side)], d: &Path, then: &Side) -> io::Result<()> {
        if !keep.iter().any(|(k, s)| k != d && matches!(self.now(k), Ok(Some(n)) if same(&n, s))) {
            return Err(io::Error::other("no se ha tocado: la copia que se quedaba ya no está, o ha cambiado"));
        }
        match self.now(d)? {
            Some(n) if same(&n, then) => {}
            None => return Err(io::ErrorKind::NotFound.into()),
            _ => return Err(io::Error::other(MOVED)),
        }
        if is_remote(d) {
            return self.delete_net(d);
        }
        if no_trash(d) {
            return remove_tree(d, self.p);
        }
        let s = to_trash(d)?;
        self.steps.push(s);
        Ok(())
    }
}
