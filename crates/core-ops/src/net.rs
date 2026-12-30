//! Lo mismo que `transfer`, cuando uno de los dos lados (o los dos) es un servidor. Las reglas son las mismas, salvo que alli no hay
//! papelera: lo que se sobrescribe o se borra en un servidor no vuelve.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Duration;

use blake3::Hasher;
use core_remote::guard::Guard;
use core_remote::arch::{self, is_arch};
use core_remote::{self as remote, broken, is_remote, Addr, Item, Scheme};

use crate::check;
use crate::journal::Journal;
use crate::queue::parts;
use crate::sys::{self, rename_new};
use crate::transfer::{clean_name, cut, numbered, remove_own, temp_in, Cx};
use crate::undo::{to_trash, Step};
use crate::{valid_name, Choice, Conflict, Fate, Kind, Progress};

/// Las veces que se vuelve a intentar un archivo si se corta la conexion.
const TRIES: u32 = 3;

pub struct One {
    /// Se va a borrar el original: que el destino lo tenga de verdad en su disco.
    pub sync: bool,
    pub src: PathBuf,
    pub dst: PathBuf,
    pub item: Item,
}

#[derive(Default)]
struct Plan {
    dirs: Vec<One>,
    files: Vec<One>,
    /// Los enlaces de un comprimido: se crean al final, cuando ya no se escribe nada que pueda pasar por ellos.
    links: Vec<One>,
}

/// Lo que sale de archivos comprimidos se junta para sacarlo de una pasada.
#[derive(Default)]
pub struct Batch {
    plan: Plan,
    /// Lo pedido: el resto cuelga de ello.
    tops: Vec<PathBuf>,
}

fn other(s: &str) -> io::Error {
    io::Error::other(s.to_string())
}

/// En un telefono: las copias van con su nombre desde el principio, que cambiarlo despues no siempre lo admite.
fn phone(p: &Path) -> bool {
    remote::phone::is(p)
}

/// La misma cuenta en el mismo servidor.
fn together(a: &Path, b: &Path) -> bool {
    Addr::parse(a).zip(Addr::parse(b)).is_some_and(|(a, b)| a.key == b.key)
}

fn name(p: &Path) -> io::Result<String> {
    Ok(remote::base(p).ok_or_else(|| other("no se puede copiar un servidor entero"))?.to_string_lossy().into_owned())
}

fn local(p: &Path) -> io::Result<Item> {
    let own = fs::symlink_metadata(p)?;
    let link = own.file_type().is_symlink();
    let m = if link { fs::metadata(p).unwrap_or(own) } else { own };
    if !m.is_dir() && !m.is_file() {
        return Err(other("no es un archivo normal"));
    }
    Ok(Item { name: p.file_name().unwrap_or_default().to_string_lossy().into_owned(), dir: m.is_dir(), link, hidden: false, size: if m.is_dir() { 0 } else { m.len() }, modified: m.modified().ok() })
}

impl Cx<'_> {
    /// Lo que hay en una carpeta. Las del servidor se leen una vez por trabajo.
    fn kids(&mut self, d: &Path) -> io::Result<Vec<Item>> {
        if !is_remote(d) {
            // Lo que no se puede copiar se cuenta como error al llegar a ello, no aqui.
            return Ok(fs::read_dir(d)?.flatten().map(|e| local(&e.path()).unwrap_or_else(|_| Item { name: e.file_name().to_string_lossy().into_owned(), dir: false, link: false, hidden: false, size: 0, modified: None })).collect());
        }
        if let Some(v) = self.seen.get(d) {
            return Ok(v.clone());
        }
        let v = remote::list(d)?;
        self.seen.insert(d.into(), v.clone());
        Ok(v)
    }

    pub fn look(&mut self, p: &Path) -> io::Result<Option<Item>> {
        if !is_remote(p) {
            return match local(p) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                r => r.map(Some),
            };
        }
        let Some(up) = remote::up(p) else { return remote::stat(p).map(Some) };
        let n = name(p)?;
        // Hay carpetas a las que se llega sin poder leer la de encima.
        // Se busca una vez por archivo: ni copiar la lista ni descifrar la direccion en cada vuelta.
        let read = if self.seen.contains_key(&up) { Ok(()) } else { self.kids(&up).map(drop) };
        match read {
            Ok(()) => {
                let v = self.seen.get(&up).map_or(&[][..], Vec::as_slice);
                let fold = Addr::parse(&up).is_some_and(|d| matches!(d.scheme, Scheme::Smb | Scheme::Mtp));
                let low = n.to_lowercase();
                Ok(v.iter().find(|i| i.name == n).or_else(|| v.iter().find(|i| fold && i.name.to_lowercase() == low)).cloned())
            }
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && remote::needs_login(&e).is_none() => match remote::stat(p) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                r => r.map(Some),
            },
            Err(e) => Err(e),
        }
    }

    /// Ha cambiado algo en esa carpeta.
    pub fn touch(&mut self, p: &Path) {
        if let Some(up) = remote::up(p) {
            self.seen.remove(&up);
            self.touched.insert(up);
        }
    }

    /// Lo que habra que mover por la red.
    pub fn size_net(&mut self, kind: Kind, src: &Path, dest: &Path) -> u64 {
        if kind == Kind::Move && together(src, dest) {
            self.p.track.plan(src, 0);
            return 0;
        }
        match self.look(src) {
            Ok(Some(i)) => self.weigh(src, &i, true),
            _ => 0,
        }
    }
    fn weigh(&mut self, p: &Path, i: &Item, top: bool) -> u64 {
        if self.p.cancel.load(Relaxed) || (i.link && i.dir && !top) {
            return 0;
        }
        if !i.dir {
            self.p.track.plan(p, i.size);
            return i.size;
        }
        self.kids(p).unwrap_or_default().iter().map(|k| self.weigh(&p.join(&k.name), k, false)).sum()
    }

    pub fn transfer_net(&mut self, kind: Kind, src: &Path, dir: &Path) -> io::Result<()> {
        let n = name(src)?;
        self.put_net(kind, src, dir, &n)
    }

    fn put_net(&mut self, kind: Kind, src: &Path, dir: &Path, n: &str) -> io::Result<()> {
        self.p.check()?;
        let i = self.look(src)?.ok_or(io::ErrorKind::NotFound)?;
        let dst = dir.join(n);
        if kind == Kind::Move && is_arch(src) {
            return Err(other("de un archivo comprimido se puede copiar, pero no mover"));
        }
        if i.dir && dir.starts_with(src) {
            return Err(other("una carpeta no cabe dentro de sí misma"));
        }
        if !is_remote(&dst) {
            valid_name(n).map_err(other)?;
        }
        let Some(d) = self.look(&dst)? else {
            return match self.fresh_net(kind, src, &i, &dst) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    self.clash(kind, src, dst);
                    Ok(())
                }
                r => r,
            };
        };
        if src == dst {
            return if kind == Kind::Move { Ok(()) } else { self.both_net(kind, src, &i, dir, n) };
        }
        if !(i.dir && d.dir) {
            self.clash(kind, src, dst);
            return Ok(());
        }
        for k in self.kids(src)? {
            let from = src.join(&k.name);
            match self.put_net(kind, &from, &dst, &k.name) {
                Err(e) if cut(&e) => return Err(e),
                Err(e) => self.fail(&from, &e),
                Ok(()) => {}
            }
        }
        if kind == Kind::Move && self.rmdir_any(src).is_ok() {
            self.lasting = true;
        }
        Ok(())
    }

    /// Solo quita carpetas vacias.
    pub fn rmdir_any(&mut self, p: &Path) -> io::Result<()> {
        if is_remote(p) {
            // Algun servidor borraria tambien lo de dentro.
            if !remote::list(p)?.is_empty() {
                return Err(io::ErrorKind::DirectoryNotEmpty.into());
            }
            remote::rmdir(p)?;
            self.touch(p);
            return Ok(());
        }
        fs::remove_dir(p)
    }

    fn both_net(&mut self, kind: Kind, src: &Path, i: &Item, dir: &Path, n: &str) -> io::Result<()> {
        for k in 2..10_000 {
            let dst = dir.join(numbered(OsStr::new(n), k, i.dir));
            if self.look(&dst)?.is_none() {
                match self.fresh_net(kind, src, i, &dst) {
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => self.touch(&dst),
                    r => return r,
                }
            }
        }
        Err(other("demasiadas copias con el mismo nombre"))
    }

    /// Lleva `src` a `dst`, que no existe.
    fn fresh_net(&mut self, kind: Kind, src: &Path, i: &Item, dst: &Path) -> io::Result<()> {
        if kind == Kind::Move && together(src, dst) {
            match self.rename_net(src, dst) {
                Ok(()) => {
                    self.p.track.end(src, Fate::Done, "");
                    self.steps.push(Step::Moved { from: src.into(), to: dst.into() });
                    return Ok(());
                }
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
                Err(e) => return Err(e),
            }
        }
        let mut plan = Plan::default();
        self.sync = kind == Kind::Move;
        self.plan(&mut plan, src, dst, i.clone(), true)?;
        self.touch(dst);
        if let Some(b) = self.batch.as_mut().filter(|_| is_arch(src)) {
            b.plan.dirs.append(&mut plan.dirs);
            b.plan.files.append(&mut plan.files);
            b.plan.links.append(&mut plan.links);
            b.tops.push(dst.into());
            return Ok(());
        }
        let errors = self.copy_net(&plan, i.dir, &[dst.to_path_buf()])?;
        if kind == Kind::Copy {
            return Ok(());
        }
        if errors {
            return Err(other("no se ha copiado todo, así que el original se queda en su sitio"));
        }
        self.remove_net(&plan)
    }

    fn plan(&mut self, plan: &mut Plan, src: &Path, dst: &Path, item: Item, top: bool) -> io::Result<()> {
        if !is_remote(dst) {
            if let Err(e) = valid_name(&dst.file_name().unwrap_or_default().to_string_lossy()) {
                // De un comprimido sale todo lo demas; de un servidor, no: al mover se quedaria sin borrar.
                if !top && is_arch(src) {
                    self.wrong(src, &e.to_string());
                    return Ok(());
                }
                return Err(other(&format!("{}: {e}", src.display())));
            }
        }
        // Un enlace a una carpeta puede dar vueltas sobre si misma.
        if item.dir && item.link && !top {
            self.wrong(src, "es un enlace a una carpeta y no se ha copiado");
            return Ok(());
        }
        if item.link && is_arch(src) {
            plan.links.push(One { sync: false, src: src.into(), dst: dst.into(), item });
            return Ok(());
        }
        let dir = item.dir;
        let one = One { sync: self.sync, src: src.into(), dst: dst.into(), item };
        if !dir {
            plan.files.push(one);
            return Ok(());
        }
        plan.dirs.push(one);
        self.p.check()?;
        for k in self.kids(src).map_err(|e| io::Error::new(e.kind(), format!("{}: {}", src.display(), crate::explain(&e))))? {
            self.plan(plan, &src.join(&k.name), &dst.join(&k.name), k, false)?;
        }
        Ok(())
    }

    /// Saca lo juntado. Devuelve cuantos de los pedidos han fallado.
    pub fn run_batch(&mut self) -> usize {
        let Some(b) = self.batch.take().filter(|b| !b.tops.is_empty()) else { return 0 };
        let before = self.errors.len();
        if let Err(e) = self.copy_net(&b.plan, true, &b.tops) {
            if !cut(&e) {
                let why = crate::explain(&e);
                b.plan.files.iter().for_each(|f| {
                    self.p.track.close(&f.src, Fate::Failed, &why);
                });
                self.errors.push(why);
            }
        }
        (self.errors.len() - before).min(b.tops.len())
    }

    /// Crea los enlaces de lo que ha salido de un comprimido. Los simbolicos, solo si no llevan fuera de lo extraido.
    fn links(&mut self, plan: &Plan, tops: &[PathBuf]) -> io::Result<()> {
        let mut left: Vec<(PathBuf, String, &One)> = plan.links.iter().filter_map(|l| arch::split(&l.src).map(|(a, i)| (a, i, l))).collect();
        if left.is_empty() {
            return Ok(());
        }
        let out: std::collections::HashMap<&Path, &Path> = plan.files.iter().map(|f| (&*f.src, &*f.dst)).collect();
        while let Some(a) = left.first().map(|x| x.0.clone()) {
            let (mine, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(|x| x.0 == a);
            left = rest;
            let x = arch::extras(&a)?;
            let ask: Vec<String> = mine.iter().filter(|m| x.link(&m.1) == Some(&arch::Link::Inside)).map(|m| m.1.clone()).collect();
            let p = self.p;
            let read = if ask.is_empty() { Default::default() } else { arch::targets(&a, &ask, &|| p.check())? };
            for (_, inner, l) in mine {
                self.p.check()?;
                let r = match x.link(&inner) {
                    _ if is_remote(&l.dst) => Err(other("es un enlace, y no se puede crear en un servidor")),
                    Some(arch::Link::Hard(to)) => self.twin(&a, to, l, &out),
                    Some(arch::Link::Soft(to)) => soft(to, &l.dst, tops),
                    _ => read.get(&inner).map_or_else(|| Err(other("es un enlace que no se puede leer, y se ha dejado fuera")), |to| soft(to, &l.dst, tops)),
                };
                match r {
                    Ok(()) => {
                        self.p.track.end(&l.src, Fate::Done, "");
                        if tops.contains(&l.dst) {
                            self.steps.push(Step::Created(l.dst.clone()));
                        }
                    }
                    Err(e) if cut(&e) => return Err(e),
                    Err(e) => self.wrong(&l.src, &crate::explain(&e)),
                }
            }
        }
        Ok(())
    }

    /// Otro nombre de un archivo del mismo comprimido.
    fn twin(&mut self, a: &Path, to: &str, l: &One, out: &std::collections::HashMap<&Path, &Path>) -> io::Result<()> {
        let src = arch::enter(a).filter(|_| !to.is_empty()).ok_or_else(|| other("es un enlace a algo que no está"))?.join(to);
        if let Some(have) = out.get(&*src).filter(|d| fs::symlink_metadata(d).is_ok_and(|m| m.is_file())) {
            if fs::hard_link(have, &l.dst).is_ok() {
                return Ok(());
            }
        }
        // El disco no los admite, o el otro no se ha pedido: sale su contenido.
        let item = remote::stat(&src).ok().filter(|i| !i.dir && !i.link).ok_or_else(|| other("es un enlace a algo que no está"))?;
        let one = One { sync: false, src, dst: l.dst.clone(), item };
        let errors = Mutex::new(Vec::new());
        pull(&[&one], self.p, self.j, &errors)?;
        errors.into_inner().unwrap().into_iter().next().map_or(Ok(()), |(_, e)| Err(e))
    }

    /// `folder`: los errores se apuntan uno a uno; si no, el de su unico archivo es el del trabajo. `tops`: lo pedido.
    fn copy_net(&mut self, plan: &Plan, folder: bool, tops: &[PathBuf]) -> io::Result<bool> {
        let before = self.errors.len();
        for d in &plan.dirs {
            self.p.check()?;
            if is_remote(&d.dst) {
                remote::mkdir(&d.dst)?;
                self.lasting = true;
            } else {
                fs::create_dir(&d.dst)?;
                if tops.contains(&d.dst) {
                    self.steps.push(Step::Created(d.dst.clone()));
                }
            }
        }
        let (next, there, errors) = (AtomicUsize::new(0), AtomicBool::new(false), Mutex::new(Vec::new()));
        let (p, j) = (self.p, self.j);
        let (packed, files): (Vec<&One>, Vec<&One>) = plan.files.iter().partition(|f| is_arch(&f.src));
        let r = pull(&packed, p, j, &errors);
        let work = || {
            let _g = Guard::new();
            while let Some(&f) = files.get(next.fetch_add(1, Relaxed)) {
                match temp_net(f, p, j).and_then(|t| place(&t, &f.dst, false)) {
                    Err(e) if cut(&e) => break,
                    Err(e) => {
                        p.track.end(&f.src, Fate::Failed, &crate::explain(&e));
                        errors.lock().unwrap().push((f, e));
                    }
                    Ok(()) => {
                        there.store(true, Relaxed);
                        p.track.end(&f.src, Fate::Done, "");
                    }
                }
            }
        };
        // Con archivos pequeños casi todo es esperar respuestas: varios a la vez. De servidor a servidor harian falta el doble de conexiones.
        let n = if files.len() < 6 || plan.files.iter().any(|f| phone(&f.src) || phone(&f.dst)) || plan.files.iter().any(|f| is_remote(&f.src) && is_remote(&f.dst)) { 1 } else { 3 };
        std::thread::scope(|s| {
            (1..n).for_each(|_| drop(s.spawn(work)));
            work();
        });
        let mut errors = errors.into_inner().unwrap();
        // Un archivo suelto que ya ha llegado se tiene que poder deshacer, aunque se cancele justo ahora.
        if !folder && there.into_inner() && !is_remote(&plan.files[0].dst) {
            self.steps.push(Step::Created(plan.files[0].dst.clone()));
        }
        // Lo que haya salido antes de un fallo general se queda, y se puede deshacer.
        for f in packed.iter().filter(|f| !is_remote(&f.dst) && tops.contains(&f.dst) && fs::symlink_metadata(&f.dst).is_ok()) {
            self.steps.push(Step::Created(f.dst.clone()));
        }
        self.p.check()?;
        r?;
        self.links(plan, tops)?;
        // Lo subido se comprueba con lo que el servidor dice que tiene.
        let up: BTreeSet<&Path> = plan.files.iter().filter(|f| is_remote(&f.dst)).filter_map(|f| f.dst.parent()).collect();
        for d in up {
            let v = remote::list(d)?;
            for f in plan.files.iter().filter(|f| f.dst.parent() == Some(d)) {
                self.lasting = true;
                let Some(n) = remote::base(&f.dst) else { continue };
                let ok = v.iter().any(|i| *n == *i.name && (i.size == f.item.size || i.link));
                if !ok && !errors.iter().any(|(e, _)| e.src == f.src) {
                    errors.push((f, other("no ha llegado entero")));
                }
            }
        }
        if !folder {
            if let Some((_, e)) = errors.into_iter().next() {
                return Err(e);
            }
            return Ok(false);
        }
        for (f, e) in &errors {
            self.fail(&f.src, e);
        }
        Ok(self.errors.len() > before)
    }

    /// Tras mover a otro sitio: borra lo que se copio, si sigue igual.
    fn remove_net(&mut self, plan: &Plan) -> io::Result<()> {
        // Mover entre equipos no se puede deshacer con lo que hay apuntado.
        self.lasting = true;
        sys::flush(&plan.files.iter().filter(|f| !is_remote(&f.dst)).map(|f| f.dst.clone()).collect::<Vec<_>>())?;
        for f in &plan.files {
            self.touch(&f.src);
        }
        for f in &plan.files {
            let now = self.look(&f.src)?;
            if !now.is_some_and(|i| i.size == f.item.size && i.modified == f.item.modified) {
                self.wrong(&f.src, "cambió mientras se copiaba y no se ha borrado");
                continue;
            }
            let r = if is_remote(&f.src) {
                remote::remove(&f.src, f.item.link)
            } else {
                sys::writable(&f.src);
                fs::remove_file(&f.src)
            };
            if let Err(e) = r {
                self.fail(&f.src, &e);
            }
        }
        for d in plan.dirs.iter().rev() {
            let _ = self.rmdir_any(&d.src);
        }
        if let Some(d) = plan.dirs.first() {
            self.touch(&d.src);
        }
        plan.files.iter().for_each(|f| self.touch(&f.src));
        Ok(())
    }

    pub fn resolve_net(&mut self, c: &Conflict, h: Choice) -> io::Result<bool> {
        if h == Choice::Skip {
            return Ok(false);
        }
        let i = self.look(&c.src)?.ok_or(io::ErrorKind::NotFound)?;
        self.p.total.fetch_add(if c.kind == Kind::Move && together(&c.src, &c.dst) { 0 } else { self.weigh(&c.src, &i, true) }, Relaxed);
        let Some(d) = self.look(&c.dst)? else { return self.fresh_net(c.kind, &c.src, &i, &c.dst).map(|()| true) };
        if h == Choice::KeepBoth {
            let dir = remote::up(&c.dst).ok_or(io::ErrorKind::InvalidInput)?;
            return self.both_net(c.kind, &c.src, &i, &dir, &name(&c.dst)?).map(|()| true);
        }
        if h == Choice::Newer && i.modified <= d.modified {
            return Ok(false);
        }
        if c.src.starts_with(&c.dst) || c.dst.starts_with(&c.src) {
            return Err(other("uno está dentro del otro y no se puede sobrescribir"));
        }
        self.touch(&c.dst);
        if i.dir || d.dir {
            // Sin papelera, cambiar una carpeta entera por otra cosa seria perderla.
            if is_remote(&c.dst) {
                return Err(other("uno es una carpeta y el otro un archivo: ahí hay que borrar antes el que sobra"));
            }
            self.steps.push(to_trash(&c.dst)?);
            return self.fresh_net(c.kind, &c.src, &i, &c.dst).map(|()| true);
        }
        if c.kind == Kind::Move && together(&c.src, &c.dst) {
            match remote::rename(&c.src, &c.dst, true) {
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
                r => {
                    self.lasting = true;
                    self.touch(&c.src);
                    return r.map(|()| true);
                }
            }
        }
        // Primero la copia entera al lado.
        let f = One { sync: c.kind == Kind::Move, src: c.src.clone(), dst: c.dst.clone(), item: i };
        if phone(&c.dst) {
            // El de antes se aparta, y vuelve si la copia no llega.
            let old = remote::up(&c.dst).ok_or(io::ErrorKind::InvalidInput)?.join(format!("antes-docfiles-{}", name(&c.dst)?));
            remote::rename(&c.dst, &old, false)?;
            self.lasting = true;
            if let Err(e) = temp_net(&f, self.p, self.j) {
                let _ = remote::rename(&old, &c.dst, false);
                return Err(e);
            }
            remote::remove(&old, false)?;
            if c.kind == Kind::Move {
                self.remove_net(&Plan { files: vec![f], ..Default::default() })?;
            }
            return Ok(true);
        }
        let t = temp_net(&f, self.p, self.j)?;
        if is_remote(&c.dst) {
            place(&t, &c.dst, true)?;
            self.lasting = true;
            if self.look(&c.dst)?.is_none_or(|i| i.size != f.item.size && !i.link) {
                return Err(other("no ha llegado entero"));
            }
        } else {
            let put = match to_trash(&c.dst) {
                Ok(s) => {
                    self.steps.push(s);
                    place(&t, &c.dst, false)
                }
                Err(_) => {
                    sys::writable(&c.dst);
                    fs::rename(&t, &c.dst).inspect_err(|_| remove_own(&t))
                }
            };
            put?;
            self.steps.push(Step::Created(c.dst.clone()));
        }
        if c.kind == Kind::Move {
            self.remove_net(&Plan { files: vec![f], ..Default::default() })?;
        }
        Ok(true)
    }

    pub fn delete_net(&mut self, p: &Path) -> io::Result<()> {
        let a = Addr::parse(p).ok_or(io::ErrorKind::InvalidInput)?;
        if a.path.is_empty() || top(&a) {
            return Err(other(if a.scheme == Scheme::Mtp { "es la memoria entera del teléfono y DOCFiles no la borra" } else { "es una carpeta compartida entera y DOCFiles no la borra" }));
        }
        self.lasting = true;
        // De nuevo: puede haberse creado algo desde que se miro.
        self.seen.clear();
        let i = self.look(p)?.ok_or(io::ErrorKind::NotFound)?;
        let r = self.wipe(p, &i);
        self.touch(p);
        r
    }
    fn wipe(&mut self, p: &Path, i: &Item) -> io::Result<()> {
        self.p.check()?;
        if !i.dir || i.link {
            return remote::remove(p, i.link);
        }
        for k in remote::list(p)? {
            self.wipe(&p.join(&k.name), &k)?;
        }
        remote::rmdir(p)
    }

    pub fn rename_net(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        if Addr::parse(from).is_some_and(|a| top(&a)) {
            return Err(other(if phone(from) { "eso no se puede cambiar de nombre" } else { "el nombre de una carpeta compartida se cambia en su propio equipo" }));
        }
        remote::rename(from, to, false)?;
        self.touch(from);
        self.touch(to);
        Ok(())
    }

    pub fn back_net(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        if self.look(from)?.is_some() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "en su sitio de antes hay otra cosa"));
        }
        self.rename_net(to, from)
    }

    pub fn create_net(&mut self, dir: &Path, text: &str) -> io::Result<PathBuf> {
        let (v, folder) = parts(text)?;
        self.lasting = true;
        let mut at = dir.to_path_buf();
        for (n, x) in v.iter().enumerate() {
            at.push(x);
            let last = n + 1 == v.len();
            let there = self.look(&at)?;
            if last && there.is_some() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            if last && !folder {
                remote::put(&at, &mut |_| Ok(0), None, true)?;
            } else if there.is_none() {
                remote::mkdir(&at)?;
            }
            self.touch(&at);
        }
        Ok(dir.join(&v[0]))
    }

    pub fn save_net(&mut self, dir: &Path, n: &str, data: &[u8]) -> io::Result<PathBuf> {
        let n = clean_name(n);
        for k in 1..10_000 {
            let to = if k == 1 { dir.join(&n) } else { dir.join(numbered(OsStr::new(&n), k, false)) };
            if self.look(&to)?.is_some() {
                continue;
            }
            let t = if phone(dir) { to.clone() } else { temp_in(dir) };
            let mut left = data;
            remote::put(&t, &mut |b| left.read(b), None, true).and_then(|()| place(&t, &to, false)).inspect_err(|_| drop(remote::remove(&t, false)))?;
            self.lasting = true;
            self.touch(&to);
            return Ok(to);
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// Una copia local para abrirla con otro programa.
    pub fn fetch_net(&mut self, p: &Path) -> io::Result<PathBuf> {
        let item = self.look(p)?.ok_or(io::ErrorKind::NotFound)?;
        self.p.total.fetch_add(item.size, Relaxed);
        let dst = remote::desk()?.join(clean_name(&item.name));
        let f = One { sync: false, src: p.into(), dst: dst.clone(), item };
        place(&temp_net(&f, self.p, self.j)?, &dst, false)?;
        Ok(dst)
    }
}

/// Una carpeta compartida entera, o una de las memorias de un telefono.
fn top(a: &Addr) -> bool {
    matches!(a.scheme, Scheme::Smb | Scheme::Mtp) && a.path.matches('/').count() < 2
}

/// Da su nombre definitivo a un temporal ya completo.
pub fn place(t: &Path, to: &Path, replace: bool) -> io::Result<()> {
    if t == to {
        return Ok(());
    }
    if is_remote(t) {
        return remote::rename(t, to, replace).inspect_err(|_| drop(remote::remove(t, false)));
    }
    rename_new(t, to).inspect_err(|_| remove_own(t))
}

/// Si el enlace `at` a `to` se queda dentro de lo extraido. Tras la primera carpeta no vale «..»: podria ser otro enlace, y llevar a otro sitio.
#[cfg_attr(windows, allow(dead_code))]
fn inside(to: &str, at: &Path, tops: &[PathBuf]) -> bool {
    use std::path::Component::*;
    let mut d = at.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut down = false;
    for c in Path::new(to).components() {
        match c {
            CurDir => {}
            ParentDir if !down && d.pop() => {}
            Normal(n) => {
                down = true;
                d.push(n);
            }
            _ => return false,
        }
    }
    tops.iter().any(|t| d.starts_with(t))
}

#[cfg(unix)]
fn soft(to: &str, at: &Path, tops: &[PathBuf]) -> io::Result<()> {
    if !inside(to, at, tops) {
        return Err(other("es un enlace que apunta fuera de lo extraído, y se ha dejado fuera por seguridad"));
    }
    std::os::unix::fs::symlink(to, at)
}
#[cfg(not(unix))]
fn soft(to: &str, _: &Path, _: &[PathBuf]) -> io::Result<()> {
    Err(other(&format!("es un enlace a «{to}», y Windows no deja crearlo sin permisos de administrador")))
}

/// Saca de sus archivos comprimidos lo que haya en `files`.
fn pull<'a>(files: &[&'a One], p: &Progress, j: &Journal, errors: &Mutex<Vec<(&'a One, io::Error)>>) -> io::Result<()> {
    struct Pull<'a, 'b> {
        files: Vec<&'a One>,
        temps: Vec<PathBuf>,
        #[cfg_attr(not(unix), allow(dead_code))]
        exec: Vec<bool>,
        seen: Vec<Mutex<Hasher>>,
        p: &'b Progress,
        j: &'b Journal,
        errors: &'b Mutex<Vec<(&'a One, io::Error)>>,
        /// El aviso de que el archivo comprimido viene de internet, que pasa a lo que lleva dentro.
        #[cfg(windows)]
        mark: Option<Vec<u8>>,
    }
    impl Pull<'_, '_> {
        fn land(&self, n: usize, w: File) -> io::Result<()> {
            let (f, t) = (self.files[n], &self.temps[n]);
            // Antes que la fecha, que si no cambiaria.
            #[cfg(windows)]
            if let Some(m) = &self.mark {
                sys::mark(t, m);
            }
            if let Some(m) = f.item.modified {
                let _ = w.set_modified(m);
            }
            #[cfg(unix)]
            if self.exec[n] {
                use std::os::unix::fs::PermissionsExt;
                // Para quien lo pueda leer: lo demas, como cualquier archivo nuevo.
                if let Ok(m) = w.metadata().map(|m| m.permissions().mode()) {
                    let _ = w.set_permissions(fs::Permissions::from_mode(m | (m & 0o444) >> 2));
                }
            }
            drop(w);
            if self.p.verify.load(Relaxed) {
                check::same(t, Some(self.seen[n].lock().unwrap().finalize()), t, f.item.size, self.p)?;
            }
            if !is_remote(&f.dst) {
                return place(t, &f.dst, false);
            }
            self.p.total.fetch_add(f.item.size, Relaxed);
            let r = temp_of(&One { sync: false, src: t.clone(), dst: f.dst.clone(), item: f.item.clone() }, self.p, self.j).and_then(|t| place(&t, &f.dst, false));
            remove_own(t);
            r
        }
    }
    impl arch::Out for Pull<'_, '_> {
        fn open(&self, n: usize) -> io::Result<File> {
            self.p.track.start(&self.files[n].src, self.files[n].item.size);
            self.j.temp(&self.temps[n], self.files[n].item.size);
            self.seen[n].lock().unwrap().reset();
            File::create(&self.temps[n])
        }
        fn tick(&self, n: Option<usize>, b: &[u8]) -> io::Result<()> {
            self.p.check()?;
            if let Some(n) = n.filter(|_| self.p.verify.load(Relaxed)) {
                self.seen[n].lock().unwrap().update(b);
            }
            self.p.done.fetch_add(if n.is_some() { b.len() as u64 } else { 0 }, Relaxed);
            Ok(())
        }
        fn done(&self, n: usize, r: io::Result<File>) {
            if let Err(e) = r.and_then(|w| self.land(n, w)).inspect(|()| self.p.track.end(&self.files[n].src, Fate::Done, "")) {
                remove_own(&self.temps[n]);
                if !cut(&e) {
                    self.p.track.end(&self.files[n].src, Fate::Failed, &crate::explain(&e));
                }
                self.errors.lock().unwrap().push((self.files[n], e));
            }
        }
    }
    let mut left: Vec<(PathBuf, String, &One)> = files.iter().filter_map(|f| arch::split(&f.src).map(|(a, i)| (a, i, *f))).collect();
    while let Some(a) = left.first().map(|x| x.0.clone()) {
        let (mine, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(|x| x.0 == a);
        left = rest;
        // Lo que va a un servidor pasa antes por este disco.
        let desk = if mine.iter().any(|x| is_remote(&x.2.dst)) { Some(remote::tray()?) } else { None };
        let temps: Vec<PathBuf> = mine.iter().map(|x| temp_in(desk.as_deref().or(x.2.dst.parent()).unwrap_or(Path::new("/")))).collect();
        let want: Vec<(String, u64)> = mine.iter().map(|x| (x.1.clone(), x.2.item.size)).collect();
        let x = arch::extras(&a)?;
        let exec = mine.iter().map(|m| x.exec(&m.1)).collect();
        let out = Pull { exec, files: mine.iter().map(|x| x.2).collect(), seen: temps.iter().map(|_| Mutex::default()).collect(), temps, p, j, errors, #[cfg(windows)] mark: sys::marked(&a) };
        let r = arch::extract(&a, &want, &out);
        if r.is_err() {
            // Los que han llegado ya no se llaman asi.
            out.temps.iter().for_each(|t| remove_own(t));
        }
        if let Some(d) = desk {
            let _ = fs::remove_dir_all(d);
        }
        r.map_err(|e| if cut(&e) { e } else { io::Error::new(e.kind(), format!("{}: {}", a.display(), crate::explain(&e))) })?;
    }
    Ok(())
}

/// Copia un archivo a un temporal junto al destino y devuelve su ruta. En un telefono, directamente al destino.
pub fn temp_net(f: &One, p: &Progress, j: &Journal) -> io::Result<PathBuf> {
    p.track.start(&f.src, f.item.size);
    temp_of(f, p, j)
}
/// Lo mismo, sin apuntarlo.
fn temp_of(f: &One, p: &Progress, j: &Journal) -> io::Result<PathBuf> {
    p.check()?;
    let t = if phone(&f.dst) { f.dst.clone() } else { temp_in(f.dst.parent().ok_or(io::ErrorKind::InvalidInput)?) };
    j.temp(&t, f.item.size);
    // La huella de lo que se va leyendo: asi el original no se lee dos veces.
    let mut h = p.verify.load(Relaxed).then(Hasher::new);
    let r = match (is_remote(&f.src), is_remote(&f.dst)) {
        (true, false) => down(f, &t, p, &mut h),
        (false, _) if phone(&f.dst) => hand(f, p, &mut h),
        (false, _) => upload(f, &t, p, &mut h),
        (true, true) => across(f, &t, p, &mut h),
    };
    let r = r.and_then(|()| h.map_or(Ok(()), |h| check::same(&f.src, Some(h.finalize()), &t, f.item.size, p)));
    r.inspect_err(|_| if is_remote(&t) { drop(remote::remove(&t, false)) } else { remove_own(&t) })?;
    Ok(t)
}

fn wait(n: u32, p: &Progress) -> io::Result<()> {
    std::thread::sleep(Duration::from_millis(700) * n);
    p.check()
}

fn down(f: &One, t: &Path, p: &Progress, h: &mut Option<Hasher>) -> io::Result<()> {
    let mut out = File::options().write(true).create_new(true).open(t)?;
    let mut got = 0;
    for n in 1.. {
        let r = remote::get(&f.src, got, &mut |b| {
            p.check()?;
            // Un fallo del disco no es de la red: no se reintenta.
            out.write_all(b).map_err(|e| if broken(&e) { io::Error::other(e) } else { e })?;
            got += b.len() as u64;
            if let Some(h) = h {
                h.update(b);
            }
            p.done.fetch_add(b.len() as u64, Relaxed);
            Ok(())
        });
        match r {
            Err(e) if broken(&e) && n < TRIES => wait(n, p)?,
            r => {
                r?;
                break;
            }
        }
    }
    #[cfg(windows)]
    if let Some(m) = arch::split(&f.src).and_then(|(a, _)| sys::marked(&a)) {
        sys::mark(t, &m);
    }
    if got != f.item.size && !f.item.link {
        return Err(other("ha cambiado en el servidor mientras se copiaba"));
    }
    if let Some(m) = remote::modified(&f.src, &f.item) {
        let _ = out.set_modified(m);
    }
    Ok(())
}

fn upload(f: &One, t: &Path, p: &Progress, h: &mut Option<Hasher>) -> io::Result<()> {
    let mut src = File::open(&f.src)?;
    for n in 1.. {
        src.seek(SeekFrom::Start(0))?;
        let mut sent = 0;
        if let Some(h) = h {
                h.reset();
            }
        let r = remote::put(t, &mut |b| {
            p.check()?;
            let k = src.read(b)?;
            sent += k as u64;
            if let Some(h) = h {
                h.update(&b[..k]);
            }
            p.done.fetch_add(k as u64, Relaxed);
            Ok(k)
        }, f.item.modified, f.sync);
        match r {
            Err(e) if broken(&e) && n < TRIES => {
                p.done.fetch_sub(sent, Relaxed);
                wait(n, p)?;
            }
            r => {
                r?;
                break;
            }
        }
    }
    Ok(())
}

/// A un telefono: el archivo lo lee quien habla con el.
fn hand(f: &One, p: &Progress, h: &mut Option<Hasher>) -> io::Result<()> {
    let src = File::open(&f.src)?;
    if let Some(h) = h {
        std::io::copy(&mut &src, h)?;
    }
    remote::send(&f.dst, &src, &mut |n| {
        p.done.fetch_add(n, Relaxed);
        p.check()
    })
}

/// De un servidor a otro, sin pasar por el disco.
fn across(f: &One, t: &Path, p: &Progress, h: &mut Option<Hasher>) -> io::Result<()> {
    std::thread::scope(|s| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<io::Result<Vec<u8>>>(4);
        s.spawn(move || {
            let _g = Guard::new();
            let r = remote::get(&f.src, 0, &mut |b| if b.is_empty() { p.check() } else { tx.send(Ok(b.to_vec())).map_err(|_| other("el otro lado ha dejado de escribir")) });
            // El final tambien se dice: que se acabe el canal sin mas seria un corte.
            let _ = tx.send(r.map(|()| Vec::new()));
        });
        let (mut have, mut at, mut end) = (Vec::new(), 0, false);
        remote::put(t, &mut |b| {
            p.check()?;
            if at == have.len() && !end {
                have = rx.recv().map_err(|_| other("se ha cortado la lectura"))??;
                at = 0;
                end = have.is_empty();
            }
            let k = b.len().min(have.len() - at);
            b[..k].copy_from_slice(&have[at..at + k]);
            at += k;
            if let Some(h) = h {
                h.update(&b[..k]);
            }
            p.done.fetch_add(k as u64, Relaxed);
            Ok(k)
        }, remote::modified(&f.src, &f.item), true)
    })
}

/// Con servidores de verdad: direcciones con usuario y contraseña en `DOCFILES_SMB`, `DOCFILES_FTP` y `DOCFILES_FTPS`. Y con el telefono de
/// pega de `pruebas/telefono.py`: la suya en `DOCFILES_TELEFONO`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Done, Queue, Task};
    use std::sync::mpsc::Receiver;

    fn run(q: &Queue, rx: &Receiver<Done>, t: Task) -> Done {
        q.add(t);
        let d = rx.recv_timeout(Duration::from_secs(60)).unwrap();
        crate::track::squares(&d);
        d
    }
    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = if is_remote(d) { remote::list(d).unwrap().into_iter().map(|i| i.name).collect() } else { fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect() };
        v.sort();
        v
    }
    fn text(p: &Path) -> String {
        let mut v = Vec::new();
        remote::get(p, 0, &mut |b| Ok(v.extend_from_slice(b))).unwrap();
        String::from_utf8(v).unwrap()
    }

    #[test]
    fn sacar_de_comprimidos() {
        let samples = PathBuf::from(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pruebas/muestras").canonicalize().unwrap().to_str().unwrap().trim_start_matches(r"\\?\"));
        let (tx, rx) = std::sync::mpsc::channel();
        let q = Queue::new(None, move |d| drop(tx.send(d)));
        let here = std::env::temp_dir().join(format!("ops-arch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&here);
        let mut first: Option<Vec<String>> = None;
        for (n, e) in ["cosas.rar", "varias.zip", "varias.7z", "varias.tar.xz"].iter().enumerate() {
            q.verify.store(n % 2 == 0, Relaxed);
            let d = here.join(e);
            fs::create_dir_all(&d).unwrap();
            let z = arch::enter(&samples.join(e)).unwrap();
            if n == 0 {
                arch::unlock(&z, "şifre 123").unwrap();
            }
            let items: Vec<PathBuf> = remote::list(&z).unwrap().iter().map(|i| z.join(&i.name)).collect();
            let r = run(&q, &rx, Task::Transfer { kind: Kind::Copy, items: items.clone(), dest: d.clone() });
            assert!(r.ok == items.len() && r.errors.is_empty() && r.steps.len() == items.len() && !r.lasting, "{e}: {r:?}");
            assert_eq!(r.checked > 0, n % 2 == 0);
            if n > 0 {
                assert_eq!(*first.get_or_insert_with(|| names(&d)), names(&d));
                assert_eq!(names(&d.join("sub dir")), ["hondo", "ñ [1].txt"]);
                assert_eq!(fs::read_to_string(d.join("f12.txt")).unwrap(), "línea 12\n".repeat(3600));
            }
            assert!(!names(&d).iter().any(|n| n.contains(".part")));
            // Otra vez: todo repetido. Y conservar los dos.
            let r = run(&q, &rx, Task::Transfer { kind: Kind::Copy, items: items.clone(), dest: d.clone() });
            assert!(!r.conflicts.is_empty() && r.errors.is_empty() && r.steps.is_empty(), "{e}: {r:?}");
            let r2 = run(&q, &rx, Task::Resolve(r.conflicts.iter().map(|c| (c.clone(), Choice::KeepBoth)).collect()));
            assert!(r2.ok == r.conflicts.len() && r2.errors.is_empty(), "{e}: {r2:?}");
            // Mover y borrar no se puede, ni meter en un RAR, y no estropea nada.
            let before = fs::metadata(samples.join(e)).unwrap().len();
            assert_eq!(run(&q, &rx, Task::Transfer { kind: Kind::Move, items: items.clone(), dest: here.clone() }).ok, 0);
            if e.ends_with(".rar") {
                assert_eq!(run(&q, &rx, Task::Transfer { kind: Kind::Copy, items: vec![d.clone()], dest: z.clone() }).errors.len(), 1);
            }
            assert_eq!(run(&q, &rx, Task::Delete(items.clone())).ok, 0);
            assert_eq!(fs::metadata(samples.join(e)).unwrap().len(), before);
            let r = run(&q, &rx, Task::Out(items.clone()));
            let (_, got) = r.out.unwrap();
            assert!(got.len() == items.len() && got.iter().all(|p| p.exists()) && r.steps.is_empty());
        }
        let _ = fs::remove_dir_all(&here);
    }

    #[test]
    fn servidores() {
        let roots: Vec<PathBuf> = ["DOCFILES_SMB", "DOCFILES_FTP", "DOCFILES_FTPS", "DOCFILES_TELEFONO"]
            .iter()
            .filter_map(|k| {
                let (p, l) = remote::clean(&std::env::var(k).ok()?).unwrap();
                let Some((u, w)) = l else { return Some(p) };
                if let Some(c) = remote::login(&p, &u, &w).err().as_ref().and_then(remote::needs_trust) {
                    remote::trust(&p, &c.print);
                    remote::login(&p, &u, &w).unwrap();
                }
                Some(p)
            })
            .collect();
        let (tx, rx) = std::sync::mpsc::channel();
        let q = Queue::new(None, move |d| drop(tx.send(d)));
        let here = std::env::temp_dir().join(format!("ops-red-{}", std::process::id()));
        for r in &roots {
            eprintln!("== {}", r.display());
            let _ = fs::remove_dir_all(&here);
            fs::create_dir_all(here.join("cosas/sub")).unwrap();
            for n in 0..20 {
                fs::write(here.join(format!("cosas/sub/f{n}.txt")), format!("texto {n}")).unwrap();
            }
            fs::write(here.join("cosas/acta ñ.txt"), "uno").unwrap();
            let far = r.join("ops");
            if remote::stat(&far).is_ok() {
                assert_eq!(run(&q, &rx, Task::Delete(vec![far.clone()])).ok, 1);
            }
            let d = run(&q, &rx, Task::Create { dir: r.clone(), text: "ops/".into() });
            assert!(d.errors.is_empty() && d.lasting && d.touched == [r.clone()], "{d:?}");
            // Subir una carpeta.
            let d = run(&q, &rx, Task::Transfer { kind: Kind::Copy, items: vec![here.join("cosas")], dest: far.clone() });
            assert!(d.ok == 1 && d.errors.is_empty() && d.lasting && d.steps.is_empty(), "{d:?}");
            assert_eq!(names(&far.join("cosas/sub")).len(), 20);
            assert_eq!(text(&far.join("cosas/acta ñ.txt")), "uno");
            // Otra vez: se juntan las carpetas y chocan los archivos.
            fs::write(here.join("cosas/nuevo.txt"), "n").unwrap();
            fs::write(here.join("cosas/acta ñ.txt"), "dos!").unwrap();
            let d = run(&q, &rx, Task::Transfer { kind: Kind::Copy, items: vec![here.join("cosas")], dest: far.clone() });
            assert_eq!((d.conflicts.len(), d.errors.len()), (21, 0), "{d:?}");
            let c = d.conflicts.iter().find(|c| c.src.ends_with("acta ñ.txt")).unwrap().clone();
            let d = run(&q, &rx, Task::Resolve(vec![(c.clone(), Choice::KeepBoth)]));
            assert!(d.ok == 1 && d.errors.is_empty(), "{d:?}");
            let d = run(&q, &rx, Task::Resolve(vec![(c, Choice::Replace)]));
            assert!(d.ok == 1 && d.errors.is_empty(), "{d:?}");
            assert_eq!(names(&far.join("cosas")), ["acta ñ (2).txt", "acta ñ.txt", "nuevo.txt", "sub"]);
            assert_eq!(text(&far.join("cosas/acta ñ.txt")), "dos!");
            // Renombrar, y deshacerlo.
            let d = run(&q, &rx, Task::Rename { from: far.join("cosas/nuevo.txt"), name: "acta ñ.txt".into() });
            assert_eq!(d.errors.len(), 1);
            let d = run(&q, &rx, Task::Rename { from: far.join("cosas/nuevo.txt"), name: "viejo.txt".into() });
            assert!(d.errors.is_empty() && !d.lasting);
            let d = run(&q, &rx, Task::Undo { title: String::new(), steps: d.steps });
            assert!(d.errors.is_empty() && names(&far.join("cosas")).contains(&"nuevo.txt".into()), "{d:?}");
            let d = run(&q, &rx, Task::RenameAll(vec![(far.join("cosas/acta ñ.txt"), "nuevo.txt".into()), (far.join("cosas/nuevo.txt"), "acta ñ.txt".into())]));
            assert!(d.ok == 2 && d.errors.is_empty() && !d.lasting && text(&far.join("cosas/nuevo.txt")) == "dos!", "{d:?}");
            let d = run(&q, &rx, Task::Undo { title: String::new(), steps: d.steps });
            assert!(d.errors.is_empty() && text(&far.join("cosas/acta ñ.txt")) == "dos!", "{d:?}");
            // Mover dentro del servidor y bajar moviendo.
            run(&q, &rx, Task::Create { dir: far.clone(), text: "otra/".into() });
            let d = run(&q, &rx, Task::Transfer { kind: Kind::Move, items: vec![far.join("cosas")], dest: far.join("otra") });
            // Un telefono no sabe cambiar algo de carpeta: se copia y se borra.
            assert!(d.ok == 1 && d.errors.is_empty() && (phone(r) || d.steps.len() == 1 && !d.lasting), "{d:?}");
            let down = here.join("bajado");
            fs::create_dir(&down).unwrap();
            let d = run(&q, &rx, Task::Transfer { kind: Kind::Move, items: vec![far.join("otra/cosas")], dest: down.clone() });
            assert!(d.ok == 1 && d.errors.is_empty() && d.lasting, "{d:?}");
            assert_eq!((names(&far.join("otra")).len(), names(&down.join("cosas/sub")).len()), (0, 20));
            assert_eq!(fs::read_to_string(down.join("cosas/acta ñ.txt")).unwrap(), "dos!");
            // De un comprimido al servidor, comprobado, y de uno que esta en el servidor.
            let zip = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pruebas/muestras/varias.zip");
            q.verify.store(true, Relaxed);
            let z = arch::enter(&zip).unwrap();
            let items: Vec<PathBuf> = remote::list(&z).unwrap().iter().map(|i| z.join(&i.name)).collect();
            let d = run(&q, &rx, Task::Transfer { kind: Kind::Copy, items: items.clone(), dest: far.join("otra") });
            assert!(d.ok == items.len() && d.errors.is_empty() && d.lasting && d.checked > 0, "{d:?}");
            let d = run(&q, &rx, Task::Transfer { kind: Kind::Copy, items: vec![zip], dest: far.join("otra") });
            assert!(d.ok == 1 && d.checked == 1, "{d:?}");
            let z = arch::enter(&far.join("otra/varias.zip")).unwrap();
            assert_eq!(remote::list(&z).unwrap().len(), items.len());
            let d = run(&q, &rx, Task::Transfer { kind: Kind::Copy, items: vec![far.join("otra")], dest: down.clone() });
            assert!(d.ok == 1 && d.checked as usize >= 2, "{d:?}");
            run(&q, &rx, Task::Delete(remote::list(&far.join("otra")).unwrap().iter().map(|i| far.join("otra").join(&i.name)).collect()));
            q.verify.store(false, Relaxed);
            // Comparar y sincronizar: subir los cambios, no ver ninguno despues, y bajar en espejo.
            if phone(r) {
                assert!(crate::compare(&here, &far, false, &Progress::default(), &Default::default()).is_err());
            } else {
            let (one, two) = (here.join("sinc"), far.join("sinc"));
            for n in ["1.txt", "sub/2.txt", "sub/hondo/ñ 3.txt"] {
                fs::create_dir_all(one.join(n).parent().unwrap()).unwrap();
                fs::write(one.join(n), n).unwrap();
            }
            run(&q, &rx, Task::Create { dir: far.clone(), text: "sinc/sobra/x.txt".into() });
            let see = |c| crate::compare(&one, &two, c, &Progress::default(), &Default::default()).unwrap();
            let go = |up: bool, mirror: bool| {
                let ops = see(false).diffs.into_iter().map(|d| {
                    let act = d.act(up, mirror);
                    if up { crate::Op { act, src: d.a, dst: d.b, from: d.left, there: d.right } } else { crate::Op { act, src: d.b, dst: d.a, from: d.right, there: d.left } }
                });
                let ops = ops.filter(|o| o.act != crate::Act::Nothing).collect();
                run(&q, &rx, if up { Task::Sync { from: one.clone(), to: two.clone(), ops } } else { Task::Sync { from: two.clone(), to: one.clone(), ops } })
            };
            assert_eq!(see(false).diffs.len(), 7);
            let d = go(true, false);
            assert!(d.ok == 5 && d.errors.is_empty() && d.lasting, "{d:?}");
            assert_eq!(names(&two), ["1.txt", "sobra", "sub"]);
            let d = go(true, true);
            assert!(d.ok == 2 && d.errors.is_empty() && names(&two) == ["1.txt", "sub"], "{d:?}");
            assert!(see(false).diffs.is_empty() && see(true).diffs.is_empty(), "{:?}", see(false).diffs);
            fs::write(one.join("sub/2.txt"), "otra cosa, larga").unwrap();
            let d = go(true, true);
            assert!(d.ok == 1 && d.errors.is_empty() && text(&two.join("sub/2.txt")) == "otra cosa, larga", "{d:?}");
            fs::write(one.join("mio.txt"), "local").unwrap();
            run(&q, &rx, Task::Delete(vec![two.join("sub/hondo")]));
            let d = go(false, true);
            assert!(d.ok == 3 && d.errors.is_empty() && !d.lasting && names(&one) == ["1.txt", "sub"] && names(&one.join("sub")) == ["2.txt"], "{d:?}");
            run(&q, &rx, Task::Delete(vec![two.clone()]));
            }
            // Pegar una imagen y crear con carpetas.
            let d = run(&q, &rx, Task::Save { dir: far.clone(), name: "a.png".into(), data: vec![7; 300_000] });
            assert!(d.select == Some(far.join("a.png")), "{d:?}");
            let d = run(&q, &rx, Task::Save { dir: far.clone(), name: "a.png".into(), data: vec![7] });
            assert!(d.select == Some(far.join("a (2).png")), "{d:?}");
            run(&q, &rx, Task::Create { dir: far.clone(), text: "x/y/z.txt".into() });
            assert_eq!(names(&far.join("x/y")), ["z.txt"]);
            let d = run(&q, &rx, Task::Fetch(far.join("a.png")));
            assert_eq!(fs::metadata(d.open.unwrap().0).unwrap().len(), 300_000);
            // El servidor cifrado de las pruebas, en Windows, no suelta el archivo de una transferencia cortada.
            if cfg!(windows) && r.to_string_lossy().starts_with("ftps:") {
                continue;
            }
            // Cancelar a medias no deja nada.
            fs::write(here.join("gordo"), vec![1; 40 << 20]).unwrap();
            q.add(Task::Transfer { kind: Kind::Copy, items: vec![here.join("gordo")], dest: far.clone() });
            while q.jobs().first().is_some_and(|j| j.progress.done.load(Relaxed) == 0) {
                std::thread::sleep(Duration::from_millis(1));
            }
            q.cancel_all();
            let d = rx.recv_timeout(Duration::from_secs(60)).unwrap();
            assert!(d.cancelled, "{d:?}");
            assert_eq!(names(&far), ["a (2).png", "a.png", "otra", "x"]);
        }
        // De unos a otros.
        for (n, w) in roots.windows(2).enumerate() {
            let (a, b) = (w[0].join("ops"), w[1].join("ops"));
            let to = b.join(format!("de {n}"));
            run(&q, &rx, Task::Create { dir: b, text: format!("de {n}/") });
            let d = run(&q, &rx, Task::Transfer { kind: Kind::Move, items: vec![a.join("a.png")], dest: to.clone() });
            assert!(d.ok == 1 && d.errors.is_empty(), "{d:?}");
            assert_eq!((names(&a).contains(&"a.png".into()), remote::stat(&to.join("a.png")).unwrap().size), (false, 300_000));
        }
        for r in &roots {
            // Dos direcciones de las pruebas pueden llevar a la misma carpeta.
            assert!(remote::stat(&r.join("ops")).is_err() || run(&q, &rx, Task::Delete(vec![r.join("ops")])).ok == 1);
        }
        let _ = fs::remove_dir_all(&here);
    }
}
