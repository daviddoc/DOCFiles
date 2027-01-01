//! Que pasa con cada cosa de un trabajo: lo que espera, lo que se esta haciendo y como ha acabado.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// Las que se apuntan con su nombre en cada trabajo. De las demas se sabe como han ido, y las que fallan se apuntan siempre.
pub const MOST: usize = 50_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Deed {
    #[default]
    Copy,
    Move,
    Replace,
    Remove,
    Folder,
    /// A la papelera.
    Bin,
}

/// El orden es el de los contadores.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fate {
    Queued,
    Doing,
    Done,
    /// Se ha dejado como estaba, y no por un fallo.
    Skipped,
    Failed,
}
const ALL: [Fate; 5] = [Fate::Queued, Fate::Doing, Fate::Done, Fate::Skipped, Fate::Failed];

#[derive(Clone, PartialEq, Debug)]
pub struct Line {
    pub path: PathBuf,
    pub size: u64,
    pub deed: Deed,
    pub fate: Fate,
    /// Por que ha fallado o se ha dejado.
    pub note: Box<str>,
}

/// Las que no caben: en vez de su puesto, como van.
const LATE: u32 = u32::MAX - 8;

#[derive(Default, Debug)]
pub struct Inner {
    pub lines: Vec<Line>,
    /// Cuantas hay de cada.
    pub n: [usize; 5],
    /// La ultima que ha empezado.
    pub now: Option<(PathBuf, Deed)>,
    /// Cambia con cada cambio.
    pub stamp: u64,
    at: HashMap<u64, u32>,
    /// Lo que se hace, si no se dice otra cosa.
    deed: Deed,
}

#[derive(Default, Debug)]
pub struct Track(Mutex<Inner>);

fn key(p: &Path) -> u64 {
    let mut h = DefaultHasher::new();
    p.as_os_str().hash(&mut h);
    h.finish()
}

impl Inner {
    fn put(&mut self, k: u64, l: Line) {
        self.n[l.fate as usize] += 1;
        self.stamp += 1;
        if self.lines.len() < MOST || l.fate == Fate::Failed {
            self.at.insert(k, self.lines.len() as u32);
            self.lines.push(l);
        } else {
            self.at.insert(k, LATE + l.fate as u32);
        }
    }
    fn set(&mut self, p: &Path, deed: Option<Deed>, size: u64, fate: Fate, note: &str) {
        let k = key(p);
        let new = |deed| Line { path: p.into(), size, deed, fate, note: note.into() };
        let Some(at) = self.at.get(&k).copied() else {
            let l = new(deed.unwrap_or(self.deed));
            return self.put(k, l);
        };
        let was = if at < LATE { self.lines[at as usize].fate } else { ALL[(at - LATE) as usize] };
        self.n[was as usize] -= 1;
        if at >= LATE {
            let l = new(deed.unwrap_or(self.deed));
            return self.put(k, l);
        }
        self.n[fate as usize] += 1;
        self.stamp += 1;
        let l = &mut self.lines[at as usize];
        (l.fate, l.note) = (fate, note.into());
    }
}

impl Track {
    pub fn look(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Lo que se hace en este trabajo mientras no se diga otra cosa.
    pub fn deed(&self, d: Deed) {
        self.look().deed = d;
    }
    /// Se hara. Dos veces lo mismo es una.
    pub fn plan(&self, p: &Path, size: u64) {
        let d = self.look().deed;
        self.plan_to(d, p, size);
    }
    pub fn plan_to(&self, deed: Deed, p: &Path, size: u64) {
        let (mut t, k) = (self.look(), key(p));
        if !t.at.contains_key(&k) {
            t.put(k, Line { path: p.into(), size, deed, fate: Fate::Queued, note: "".into() });
        }
    }
    pub fn start(&self, p: &Path, size: u64) {
        let mut t = self.look();
        t.set(p, None, size, Fate::Doing, "");
        let d = t.at.get(&key(p)).and_then(|i| t.lines.get(*i as usize)).map_or(t.deed, |l| l.deed);
        t.now = Some((p.into(), d));
    }
    pub fn end(&self, p: &Path, fate: Fate, note: &str) {
        self.look().set(p, None, 0, fate, note);
    }
    /// Solo si estaba apuntada y sin acabar.
    pub fn close(&self, p: &Path, fate: Fate, note: &str) -> bool {
        let open = matches!(self.fate(p), Some(Fate::Queued | Fate::Doing));
        if open {
            self.end(p, fate, note);
        }
        open
    }
    /// Esa y, si es una carpeta, lo que lleve dentro y siga sin acabar.
    pub fn close_all(&self, p: &Path, fate: Fate, note: &str) {
        if self.close(p, fate, note) {
            return;
        }
        let mut t = self.look();
        let Inner { lines, n, stamp, .. } = &mut *t;
        for l in lines.iter_mut().filter(|l| matches!(l.fate, Fate::Queued | Fate::Doing) && l.path.starts_with(p)) {
            n[l.fate as usize] -= 1;
            n[fate as usize] += 1;
            *stamp += 1;
            (l.fate, l.note) = (fate, note.into());
        }
    }
    /// Todas, hayan acabado o no: lo hecho no ha servido.
    pub fn all(&self, fate: Fate, note: &str) {
        let mut t = self.look();
        for l in &mut t.lines {
            (l.fate, l.note) = (fate, note.into());
        }
        let sum = t.n.iter().sum();
        t.n = Default::default();
        t.n[fate as usize] = sum;
        t.stamp += 1;
    }
    pub fn fate(&self, p: &Path) -> Option<Fate> {
        let t = self.look();
        let at = *t.at.get(&key(p))?;
        Some(if at < LATE { t.lines[at as usize].fate } else { ALL[(at - LATE) as usize] })
    }
    /// Se ha acabado: lo que no se haya hecho, ya no se hace.
    pub fn finish(&self, note: &str) {
        let mut t = self.look();
        for l in t.lines.iter_mut().filter(|l| matches!(l.fate, Fate::Queued | Fate::Doing)) {
            (l.fate, l.note) = (Fate::Skipped, note.into());
        }
        t.n[3] += t.n[0] + t.n[1];
        (t.n[0], t.n[1], t.now, t.at) = (0, 0, None, HashMap::new());
        t.lines.shrink_to_fit();
        t.stamp += 1;
    }
    /// Olvida los nombres de lo que ha ido bien, para no gastar memoria. Los numeros se quedan.
    pub fn slim(&self) {
        let mut t = self.look();
        t.lines.retain(|l| l.fate != Fate::Done);
        t.lines.shrink_to_fit();
        t.stamp += 1;
    }
}

/// Lo que tiene que cuadrar al acabar cualquier trabajo.
#[cfg(test)]
pub fn squares(d: &crate::Done) {
    use crate::What;
    let t = d.progress.track.look();
    let [wait, doing, ok, _, bad] = t.n;
    let all = || format!("{:?}\n{:?}\n{:?} {:?}", d.title, t.lines, t.n, d.errors);
    assert_eq!((wait, doing), (0, 0), "{}", all());
    for f in ALL {
        assert_eq!(t.lines.iter().filter(|l| l.fate == f).count(), t.n[f as usize], "{}", all());
    }
    match d.what {
        What::Sync { .. } | What::Spare => assert_eq!(ok, d.ok, "{}", all()),
        What::Delete => assert_eq!(ok, d.ok, "{}", all()),
        What::Copy if d.errors.is_empty() && d.conflicts.is_empty() && !d.cancelled => assert!(bad == 0 && (ok > 0 || d.ok == 0), "{}", all()),
        _ => {}
    }
    assert!(d.what == What::Other || d.errors.is_empty() || bad > 0 || d.cancelled, "{}", all());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Suelta el candado antes de seguir.
    fn n(t: &Track) -> [usize; 5] {
        t.look().n
    }
    #[test]
    fn cada_una_como_ha_ido() {
        let t = Track::default();
        let p = |n: usize| PathBuf::from(format!("/a/{n}"));
        t.deed(Deed::Move);
        for i in 0..MOST + 10 {
            t.plan(&p(i), 1);
        }
        t.plan(&p(0), 1);
        assert_eq!((n(&t), t.look().lines.len()), ([MOST + 10, 0, 0, 0, 0], MOST));
        t.start(&p(0), 1);
        t.end(&p(0), Fate::Done, "");
        // Las que no caben tambien cuentan, y la que falla sale con su nombre.
        for i in MOST..MOST + 3 {
            t.start(&p(i), 1);
            assert_eq!(t.look().now.as_ref().unwrap().0, p(i));
        }
        assert_eq!(t.look().n, [MOST + 6, 3, 1, 0, 0]);
        t.end(&p(MOST), Fate::Done, "");
        t.end(&p(MOST + 1), Fate::Failed, "no cabe");
        t.end(&p(MOST + 1), Fate::Failed, "no cabe");
        assert_eq!((n(&t), t.fate(&p(MOST)), t.fate(&p(MOST + 1))), ([MOST + 6, 1, 2, 0, 1], Some(Fate::Done), Some(Fate::Failed)));
        assert_eq!(t.look().lines[MOST], Line { path: p(MOST + 1), size: 0, deed: Deed::Move, fate: Fate::Failed, note: "no cabe".into() });
        t.finish("Cancelado");
        assert_eq!(t.look().n, [0, 0, 2, MOST + 7, 1]);
        t.slim();
        assert_eq!((n(&t)[2], t.look().lines.len()), (2, MOST));
    }
    #[test]
    fn una_carpeta_entera() {
        let t = Track::default();
        ["/a/b/1", "/a/b/2", "/a/bc"].iter().for_each(|p| t.plan(Path::new(p), 1));
        t.end(Path::new("/a/b/1"), Fate::Done, "");
        t.close_all(Path::new("/a/b"), Fate::Skipped, "ya existe");
        assert_eq!(t.look().n, [1, 0, 1, 1, 0]);
        assert!(!t.close(Path::new("/a/b/1"), Fate::Failed, "") && !t.close(Path::new("/otro"), Fate::Failed, ""));
        // Lo que no estaba previsto se apunta al empezar.
        t.start(Path::new("/nuevo"), 7);
        assert_eq!(t.look().n, [1, 1, 1, 1, 0]);
    }
}
