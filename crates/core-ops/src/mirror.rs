//! Llevar una carpeta a otra segun una lista ya comparada y vista. Nada que no este en la lista se toca, y lo que haya cambiado desde entonces
//! tampoco.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use core_remote::guard::Guard;
use core_remote::{self as remote, is_remote};

use crate::compare::{side, Act, Side};
use crate::journal::Journal;
use crate::net::{place, temp_net, One};
use crate::sys::{self, rename_new};
use crate::transfer::{copy_one, copy_temp, cut, remove_own, Cx, Piece};
use crate::undo::{put_back, to_trash, Step};
use crate::{disk, explain, no_trash, valid_name, Deed, Fate, Progress};

/// Una cosa de la lista, con lo que habia en el destino cuando se miro.
#[derive(Clone, PartialEq, Debug)]
pub struct Op {
    pub act: Act,
    pub src: PathBuf,
    pub dst: PathBuf,
    pub from: Option<Side>,
    pub there: Option<Side>,
}

/// Con que nombre se apunta: lo que llega, por su origen; lo que se borra, por donde esta.
pub fn key(o: &Op) -> &Path {
    if o.act == Act::Remove { &o.dst } else { &o.src }
}

pub const MOVED: &str = "ha cambiado desde que se miró y no se ha tocado";

pub fn same(now: &Side, then: &Side) -> bool {
    now.dir == then.dir && now.link == then.link && (now.dir || now.size == then.size && now.modified == then.modified)
}

enum Way {
    Near(Piece),
    Far(One),
}

/// Copia uno. Lo que sustituye va a la papelera, si alli la hay. En `steps`, lo que se podra deshacer, haya ido bien o mal.
fn one(w: &Way, replace: bool, p: &Progress, j: &Journal, bin: &Mutex<()>, steps: &mut Vec<Step>) -> io::Result<()> {
    let dst = match w {
        Way::Near(f) => &f.dst,
        Way::Far(f) => &f.dst,
    };
    if is_remote(dst) {
        let Way::Far(f) = w else { unreachable!() };
        return temp_net(f, p, j).and_then(|t| place(&t, dst, replace));
    }
    if !replace {
        match w {
            Way::Near(f) => copy_one(f, p, j)?,
            Way::Far(f) => temp_net(f, p, j).and_then(|t| place(&t, dst, false))?,
        }
        steps.push(Step::Created(dst.clone()));
        return Ok(());
    }
    // Primero la copia entera al lado; el viejo solo se toca cuando el nuevo ya esta completo.
    let link = matches!(w, Way::Near(f) if f.meta.file_type().is_symlink());
    let tmp = match w {
        _ if link => None,
        Way::Near(f) => Some(copy_temp(f, p, j)?),
        Way::Far(f) => Some(temp_net(f, p, j)?),
    };
    let old = {
        let _one = bin.lock();
        to_trash(dst)
    };
    let put = match (&tmp, &old, w) {
        (None, Ok(_), Way::Near(f)) => copy_one(f, p, j),
        (Some(t), Ok(_), _) => rename_new(t, dst),
        // Un disco sin papelera: se ha pedido sustituirlo, y se ha dicho.
        (Some(t), Err(_), _) => {
            sys::writable(dst);
            fs::rename(t, dst)
        }
        _ => Err(io::Error::other("no hay papelera")),
    };
    if let (Err(_), Some(t)) = (&put, &tmp) {
        remove_own(t);
    }
    if let (Err(e), Ok(s)) = (&put, &old) {
        // Que lo apartado vuelva a su sitio. Si no se puede, que al menos se pueda deshacer.
        let _one = bin.lock();
        if put_back(s).is_err() {
            steps.push(s.clone());
            return Err(io::Error::new(e.kind(), format!("{} (el que había está en la papelera: {})", crate::explain(e), dst.display())));
        }
    }
    put?;
    steps.extend(old);
    steps.push(Step::Created(dst.clone()));
    Ok(())
}

impl Cx<'_> {
    /// Lo que hay ahora en esa ruta.
    pub fn now(&mut self, p: &Path) -> io::Result<Option<Side>> {
        if is_remote(p) {
            return Ok(self.look(p)?.as_ref().map(Side::from));
        }
        match side(p) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            r => r,
        }
    }

    /// `root`: la carpeta de destino, que ya existe. Devuelve cuantas cosas de la lista se han hecho.
    pub fn mirror(&mut self, ops: &[Op], root: &Path) -> usize {
        let bytes = |o: &&Op| if matches!(o.act, Act::New | Act::Replace) { o.from.as_ref().map_or(0, |s| if s.link && !is_remote(&o.src) && !is_remote(&o.dst) { 0 } else { s.size }) } else { 0 };
        self.p.total.fetch_add(ops.iter().map(|o| bytes(&o)).sum(), Relaxed);
        for o in ops {
            let deed = match o.act {
                Act::Replace => Deed::Replace,
                Act::Remove => Deed::Remove,
                _ if o.from.as_ref().is_some_and(|s| s.dir && !s.link) => Deed::Folder,
                _ => Deed::Copy,
            };
            self.p.track.plan_to(deed, key(o), if o.act == Act::Remove { &o.there } else { &o.from }.as_ref().map_or(0, |s| s.size));
        }
        let before = self.errors.len();
        let made = self.folders(ops, root);
        let mut ok = made.iter().filter(|m| m.1).count();
        ok += self.files(ops);
        // Escribir dentro de una carpeta cambia su fecha: se pone al final.
        #[cfg(unix)]
        for (o, _) in made.iter().filter(|m| m.1 && !is_remote(&m.0.dst)) {
            if let (Some(t), Ok(f)) = (o.from.as_ref().and_then(|s| s.modified), fs::File::open(&o.dst)) {
                let _ = f.set_modified(t);
            }
        }
        if self.p.check().is_err() || !ops.iter().any(|o| o.act == Act::Remove) {
            return ok;
        }
        if self.errors.len() > before {
            // Lo que sobra puede ser lo mismo que no ha llegado, con otro nombre.
            ops.iter().filter(|o| o.act == Act::Remove).for_each(|o| self.p.track.end(&o.dst, Fate::Skipped, "No se borra: algo no se ha podido copiar"));
            self.errors.push("No se ha borrado nada de lo que sobraba, porque algo no se ha podido copiar".into());
            return ok;
        }
        ok + self.extras(ops)
    }

    /// Las carpetas que hacen falta, de fuera adentro.
    fn folders<'o>(&mut self, ops: &'o [Op], root: &Path) -> Vec<(&'o Op, bool)> {
        let mut want: BTreeSet<PathBuf> = BTreeSet::new();
        let folder = |o: &Op| o.from.as_ref().is_some_and(|s| s.dir && !s.link);
        for o in ops.iter().filter(|o| o.act == Act::New) {
            if folder(o) {
                want.insert(o.dst.clone());
            }
            // Quitar una carpeta de la lista no deja sin sitio a lo que lleva dentro.
            let mut p = o.dst.clone();
            while let Some(up) = remote::up(&p).filter(|u| u != root && u.starts_with(root)) {
                if !want.insert(up.clone()) {
                    break;
                }
                p = up;
            }
        }
        let mut made = BTreeSet::new();
        for d in want {
            if self.p.check().is_err() {
                break;
            }
            match self.folder(&d) {
                Ok(()) => drop(made.insert(d)),
                Err(e) => {
                    match ops.iter().find(|o| o.act == Act::New && o.dst == d) {
                        Some(o) => self.p.track.end(&o.src, Fate::Failed, &explain(&e)),
                        None => self.p.track.end(&d, Fate::Failed, &explain(&e)),
                    }
                    self.errors.push(format!("{}: {}", d.display(), explain(&e)));
                }
            }
        }
        ops.iter().filter(|o| o.act == Act::New && folder(o) && made.contains(&o.dst)).for_each(|o| self.p.track.end(&o.src, Fate::Done, ""));
        ops.iter().filter(|o| o.act == Act::New && folder(o)).map(|o| (o, made.contains(&o.dst))).collect()
    }

    fn folder(&mut self, d: &Path) -> io::Result<()> {
        match self.now(d)? {
            Some(s) if s.dir => return Ok(()),
            Some(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            None => {}
        }
        if is_remote(d) {
            remote::mkdir(d)?;
            self.lasting = true;
            self.touch(d);
            // Recien hecha, no tiene nada: no hace falta preguntarlo.
            self.seen.insert(d.into(), Vec::new());
            return Ok(());
        }
        valid_name(&d.file_name().unwrap_or_default().to_string_lossy()).map_err(io::Error::other)?;
        fs::create_dir(d)?;
        self.steps.push(Step::MadeDir(d.into()));
        Ok(())
    }

    fn way(&mut self, o: &Op) -> io::Result<Way> {
        let now = self.now(&o.dst)?;
        match (o.act, &now, &o.there) {
            (Act::New, None, _) => {}
            (Act::Replace, Some(n), Some(t)) if same(n, t) => {}
            (Act::New, ..) => return Err(io::Error::other("ha aparecido en el destino después de comparar y no se ha tocado")),
            _ => return Err(io::Error::other(MOVED)),
        }
        if !is_remote(&o.src) && !is_remote(&o.dst) {
            return Ok(Way::Near(Piece { src: o.src.clone(), dst: o.dst.clone(), meta: fs::symlink_metadata(&o.src)? }));
        }
        if !is_remote(&o.dst) {
            valid_name(&o.dst.file_name().unwrap_or_default().to_string_lossy()).map_err(io::Error::other)?;
        }
        let item = self.look(&o.src)?.ok_or(io::ErrorKind::NotFound)?;
        Ok(Way::Far(One { sync: false, src: o.src.clone(), dst: o.dst.clone(), item }))
    }

    fn files(&mut self, ops: &[Op]) -> usize {
        let mut list = Vec::new();
        for o in ops.iter().filter(|o| matches!(o.act, Act::New | Act::Replace) && !o.from.as_ref().is_some_and(|s| s.dir && !s.link)) {
            if self.p.check().is_err() {
                return 0;
            }
            match self.way(o) {
                Ok(w) => list.push((o, w)),
                Err(e) => self.fail(&o.src, &e),
            }
        }
        let Some((first, _)) = list.first() else { return 0 };
        let n = match (is_remote(&first.src), is_remote(&first.dst)) {
            (true, true) => 1,
            (false, false) if list.len() >= 8 => disk::threads(&first.src, &first.dst),
            (false, false) => 1,
            _ => if list.len() < 6 { 1 } else { 3 },
        };
        let (next, bin, done) = (AtomicUsize::new(0), Mutex::new(()), Mutex::new(Vec::new()));
        let (p, j) = (self.p, self.j);
        let work = || {
            let _g = Guard::new();
            while let Some((o, w)) = list.get(next.fetch_add(1, Relaxed)) {
                let mut steps = Vec::new();
                let r = one(w, o.act == Act::Replace, p, j, &bin, &mut steps);
                let stop = r.as_ref().is_err_and(cut);
                match &r {
                    Ok(()) => p.track.end(&o.src, Fate::Done, ""),
                    Err(e) if !stop => p.track.end(&o.src, Fate::Failed, &explain(e)),
                    _ => {}
                }
                done.lock().unwrap().push((*o, r, steps));
                if stop {
                    break;
                }
            }
        };
        std::thread::scope(|s| {
            (1..n).for_each(|_| drop(s.spawn(work)));
            work();
        });
        let far = is_remote(&first.dst);
        let mut good = Vec::new();
        for (o, r, steps) in done.into_inner().unwrap() {
            self.steps.extend(steps);
            match r {
                Ok(()) => good.push(o),
                Err(e) => self.fail(&o.src, &e),
            }
        }
        if !far {
            return good.len();
        }
        // Lo subido se comprueba con lo que el servidor dice que tiene.
        self.lasting |= !good.is_empty();
        good.iter().for_each(|o| self.touch(&o.dst));
        let mut ok = 0;
        for o in good {
            let want = o.from.as_ref().map_or(0, |s| s.size);
            match self.look(&o.dst) {
                Ok(Some(i)) if i.size == want || i.link => ok += 1,
                Ok(_) => self.fail(&o.src, &io::Error::other("no ha llegado entero al servidor")),
                Err(e) => self.fail(&o.src, &e),
            }
        }
        ok
    }

    /// Quita lo que sobra: solo lo de la lista.
    fn extras(&mut self, ops: &[Op]) -> usize {
        let set: HashMap<&Path, &Side> = ops.iter().filter(|o| o.act == Act::Remove).filter_map(|o| Some((o.dst.as_path(), o.there.as_ref()?))).collect();
        let mut tops: Vec<&Path> = set.keys().copied().filter(|p| remote::up(p).is_none_or(|u| !set.contains_key(u.as_path()))).collect();
        tops.sort();
        let mut ok = 0;
        for p in tops {
            if self.p.check().is_err() {
                break;
            }
            self.gone(p, &set, &mut ok);
        }
        ok
    }

    /// Lo de dentro, con su nombre entero.
    fn inside(&mut self, p: &Path) -> io::Result<Vec<PathBuf>> {
        if is_remote(p) {
            return Ok(remote::list(p)?.iter().map(|k| p.join(&k.name)).collect());
        }
        fs::read_dir(p)?.map(|e| e.map(|e| e.path())).collect()
    }

    /// Si todo lo que hay ahi se vio, y sigue igual.
    fn known(&mut self, p: &Path, set: &HashMap<&Path, &Side>) -> bool {
        let Some(then) = set.get(p) else { return false };
        match self.now(p) {
            Ok(Some(n)) if same(&n, then) => !n.dir || n.link || self.inside(p).is_ok_and(|v| v.iter().all(|k| self.known(k, set))),
            _ => false,
        }
    }

    /// Devuelve si ya no queda nada ahi.
    fn gone(&mut self, p: &Path, set: &HashMap<&Path, &Side>, ok: &mut usize) -> bool {
        let Some(then) = set.get(p) else { return false };
        let now = match self.now(p) {
            Ok(Some(n)) if same(&n, then) => n,
            Ok(None) => {
                self.p.track.end(p, Fate::Skipped, "Ya no estaba");
                return true;
            }
            Ok(Some(_)) => {
                self.fail(p, &io::Error::other(MOVED));
                return false;
            }
            Err(e) => {
                self.fail(p, &e);
                return false;
            }
        };
        self.p.track.start(p, now.size);
        let folder = now.dir && !now.link;
        if !no_trash(p) {
            if !folder || self.known(p, set) {
                return match to_trash(p) {
                    Ok(s) => {
                        self.steps.push(s);
                        for k in set.keys().filter(|k| k.starts_with(p)) {
                            *ok += 1;
                            self.p.track.end(k, Fate::Done, "");
                        }
                        true
                    }
                    Err(e) => {
                        self.fail(p, &e);
                        false
                    }
                };
            }
        }
        let mut empty = true;
        if folder {
            match self.inside(p) {
                Ok(v) => {
                    for k in v {
                        if self.p.check().is_err() {
                            return false;
                        }
                        empty &= self.gone(&k, set, ok);
                    }
                }
                Err(e) => {
                    self.fail(p, &e);
                    return false;
                }
            }
        }
        if !empty || !no_trash(p) {
            self.p.track.end(p, Fate::Skipped, "Lleva dentro algo que no se ha borrado");
            return false;
        }
        let r = match (is_remote(p), folder) {
            (true, true) => self.rmdir_any(p),
            (true, false) => remote::remove(p, now.link),
            (false, true) => fs::remove_dir(p),
            (false, false) => {
                sys::writable(p);
                fs::remove_file(p)
            }
        };
        match r {
            Ok(()) => {
                self.lasting = true;
                // Sin olvidar lo leido de la carpeta: volver a pedirlo por cada archivo seria eterno.
                if let Some(up) = remote::up(p) {
                    self.touched.insert(up);
                }
                *ok += 1;
                self.p.track.end(p, Fate::Done, "");
                true
            }
            Err(e) => {
                self.fail(p, &e);
                false
            }
        }
    }
}
