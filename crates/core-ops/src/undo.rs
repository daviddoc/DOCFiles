//! Papelera, borrado, y dar marcha atras a lo hecho.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::transfer::Cx;
use crate::{sys, Deed, Fate, Kind};

/// Una cosa hecha en el disco y que se puede deshacer.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Moved { from: PathBuf, to: PathBuf },
    /// Un archivo o una carpeta entera que no existia. Deshacerlo lo lleva a la papelera, no lo borra.
    Created(PathBuf),
    MadeDir(PathBuf),
    /// Una carpeta que se quedo vacia al mover su contenido.
    RemovedDir(PathBuf),
    Trashed { path: PathBuf, at: i64 },
    /// Los permisos que tenia; en Windows, los atributos.
    Mode { path: PathBuf, was: u32 },
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Ni un disco, ni la carpeta personal, ni nada que la contenga.
pub(crate) fn protected(p: &Path) -> bool {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let real = p.canonicalize().unwrap_or_else(|_| p.into());
    // Un enlace hacia esas carpetas si se puede quitar: se quita el enlace.
    let link = fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    p.file_name().is_none() || (!link && home.is_some_and(|h| h.canonicalize().unwrap_or(h).starts_with(&real)))
}

fn refuse() -> io::Error {
    io::Error::other("es una carpeta principal del sistema y DOCFiles no la borra")
}

fn to_io(e: trash::Error) -> io::Error {
    #[cfg(target_os = "linux")]
    if let trash::Error::FileSystem { source, .. } = e {
        return source;
    }
    match e {
        trash::Error::CouldNotAccess { .. } => io::ErrorKind::PermissionDenied.into(),
        trash::Error::RestoreCollision { path, .. } => io::Error::new(io::ErrorKind::AlreadyExists, format!("{} ya existe", path.display())),
        e => io::Error::other(format!("no se puede usar la papelera ({e})")),
    }
}

/// Lleva una cosa a la papelera del sistema.
pub fn to_trash(p: &Path) -> io::Result<Step> {
    if protected(p) {
        return Err(refuse());
    }
    if crate::no_trash(p) {
        return Err(io::Error::other("en otro equipo no hay papelera"));
    }
    let at = now();
    trash::delete(p).map_err(to_io)?;
    if fs::symlink_metadata(p).is_ok() {
        return Err(io::Error::other("el sistema no lo ha llevado a la papelera"));
    }
    Ok(Step::Trashed { path: p.into(), at })
}

/// La misma ruta escrita siempre igual, aunque su carpeta ya no exista.
fn real(p: &Path) -> String {
    let mut tail = Vec::new();
    let mut dir = p;
    let q = loop {
        // El propio archivo no se resuelve: podria ser un enlace.
        if let Some(d) = (!tail.is_empty()).then(|| dir.canonicalize().ok()).flatten() {
            break tail.iter().rev().fold(d, |d, n| d.join(n));
        }
        match (dir.parent(), dir.file_name()) {
            (Some(up), Some(n)) => {
                tail.push(n);
                dir = up;
            }
            _ => break p.to_path_buf(),
        }
    };
    let s = q.to_string_lossy().into_owned();
    if cfg!(windows) { s.trim_start_matches(r"\\?\").to_lowercase() } else { s }
}

type Found = io::Result<trash::TrashItem>;

/// Busca en la papelera lo que tiro cada paso. Se hace antes de deshacer nada, porque deshacer
/// tambien tira cosas, con el mismo nombre y a veces en el mismo segundo.
fn find(steps: &[Step]) -> HashMap<(PathBuf, i64), Found> {
    let mut out = HashMap::new();
    if !steps.iter().any(|s| matches!(s, Step::Trashed { .. })) {
        return out;
    }
    let mut bin: HashMap<String, Vec<trash::TrashItem>> = HashMap::new();
    let listed = trash::os_limited::list().map_err(to_io);
    let bad = listed.as_ref().err().map(|e| e.to_string());
    for i in listed.unwrap_or_default() {
        bin.entry(real(&i.original_path())).or_default().push(i);
    }
    for s in steps {
        let Step::Trashed { path, at } = s else { continue };
        let r = match &bad {
            Some(e) => Err(io::Error::other(e.clone())),
            None => {
                let v = bin.entry(real(path)).or_default();
                // Pudo tirarse varias veces algo con ese nombre: el primero desde ese momento, con un margen por el redondeo.
                let n = (0..v.len())
                    .filter(|&n| v[n].time_deleted >= at - 2)
                    .min_by_key(|&n| if v[n].time_deleted >= *at { v[n].time_deleted - at } else { i64::MAX - v[n].time_deleted });
                n.map(|n| v.remove(n)).ok_or_else(|| io::Error::other("ya no está en la papelera"))
            }
        };
        out.insert((path.clone(), *at), r);
    }
    out
}

/// Devuelve a su sitio lo que se acaba de tirar.
pub fn put_back(s: &Step) -> io::Result<()> {
    let Step::Trashed { path, at } = s else { return Ok(()) };
    restore(path, find(std::slice::from_ref(s)).remove(&(path.clone(), *at)))
}

fn restore(path: &Path, item: Option<Found>) -> io::Result<()> {
    let item = item.unwrap_or_else(|| Err(io::Error::other("ya no está en la papelera")))?;
    if fs::symlink_metadata(path).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    trash::os_limited::restore_all([item]).map_err(to_io)
}

impl Cx<'_> {
    pub fn trash_all(&mut self, items: &[PathBuf]) -> usize {
        self.plan_out(Deed::Bin, items);
        self.each(items, |cx, p| {
            let s = to_trash(p)?;
            cx.steps.push(s);
            Ok(())
        })
    }

    /// Apunta lo que se va a quitar, para que quede en la actividad. De una carpeta, solo ella.
    fn plan_out(&self, deed: Deed, items: &[PathBuf]) {
        for p in items {
            let size = if core_remote::is_remote(p) { 0 } else { fs::symlink_metadata(p).map_or(0, |m| if m.is_dir() { 0 } else { m.len() }) };
            self.p.track.plan_to(deed, p, size);
        }
    }

    pub fn delete_all(&mut self, items: &[PathBuf]) -> usize {
        self.plan_out(Deed::Remove, items);
        self.each(items, |cx, p| {
            if core_remote::is_remote(p) {
                return cx.delete_net(p);
            }
            if protected(p) {
                return Err(refuse());
            }
            remove_tree(p, cx.p)
        })
    }

    pub(crate) fn each(&mut self, items: &[PathBuf], mut f: impl FnMut(&mut Self, &Path) -> io::Result<()>) -> usize {
        self.p.total.fetch_add(items.len() as u64, std::sync::atomic::Ordering::Relaxed);
        let mut ok = 0;
        for i in items {
            if self.p.check().is_err() {
                break;
            }
            self.p.track.start(i, 0);
            match f(self, i) {
                Ok(()) => {
                    ok += 1;
                    self.p.track.close(i, Fate::Done, "");
                }
                Err(e) => self.fail(i, &e),
            }
            self.p.done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        ok
    }

    /// Deshace del ultimo paso al primero. Lo que no se puede se cuenta y se sigue con lo demas.
    pub fn undo(&mut self, steps: Vec<Step>) -> usize {
        let mut ok = 0;
        let mut bin = find(&steps);
        // A las carpetas a las que se les quito el paso hay que poder entrar para devolver lo de dentro.
        #[cfg(unix)]
        for s in &steps {
            if let Step::Mode { path, was } = s {
                if let Ok(m) = fs::metadata(path).map(|m| m.is_dir().then(|| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o7777)) {
                    m.into_iter().for_each(|m| drop(crate::props::put(path, m | was)));
                }
            }
        }
        for s in steps.into_iter().rev() {
            let (p, r) = match &s {
                Step::Moved { from, to } => (to, self.back(from, to)),
                Step::Created(p) => (p, if fs::symlink_metadata(p).is_ok() { to_trash(p).map(|_| ()) } else { Ok(()) }),
                Step::MadeDir(p) => {
                    // Si ya tiene algo dentro, no es solo nuestra.
                    let _ = fs::remove_dir(p);
                    (p, Ok(()))
                }
                Step::RemovedDir(p) => (p, fs::create_dir(p).or_else(|e| if p.is_dir() { Ok(()) } else { Err(e) })),
                Step::Mode { path, was } => (path, crate::props::put(path, *was)),
                Step::Trashed { path, at } => (path, restore(path, bin.remove(&(path.clone(), *at)))),
            };
            match r {
                Ok(()) => ok += 1,
                Err(e) => self.fail(p, &e),
            }
        }
        // Deshacer no se puede deshacer.
        self.steps.clear();
        ok
    }

    fn back(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        if core_remote::is_remote(to) {
            return self.back_net(from, to);
        }
        let m = fs::symlink_metadata(to)?;
        if fs::symlink_metadata(from).is_ok() && !sys::same_file(from, to) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "en su sitio de antes hay otra cosa"));
        }
        self.fresh(Kind::Move, to, &m, from)
    }
}

/// Lo borra con todo lo que tenga dentro. Se puede cancelar: lo que aun no se ha borrado se queda.
pub fn remove_tree(p: &Path, on: &crate::Progress) -> io::Result<()> {
    let m = fs::symlink_metadata(p)?;
    // Un enlace a una carpeta no es una carpeta: se quita el enlace.
    if m.is_dir() {
        on.check()?;
        for e in fs::read_dir(p)? {
            let e = e?;
            if e.file_type()?.is_dir() {
                remove_tree(&e.path(), on)?;
            } else {
                on.check()?;
                remove_one(&e.path(), false)?;
            }
        }
    }
    remove_one(p, m.is_dir())
}

fn remove_one(p: &Path, dir: bool) -> io::Result<()> {
    let go = || if dir { fs::remove_dir(p) } else { fs::remove_file(p).or_else(|e| fs::remove_dir(p).map_err(|_| e)) };
    match go() {
        Err(e) if cfg!(windows) && e.kind() == io::ErrorKind::PermissionDenied => {
            sys::writable(p);
            go()
        }
        r => r,
    }
}
