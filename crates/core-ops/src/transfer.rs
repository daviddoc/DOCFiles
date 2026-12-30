//! Copiar y mover, con los choques de nombre apartados para el final.

use std::collections::{BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use core_remote::guard::Guard;
use core_remote::Item;

use crate::journal::Journal;
use crate::net::Batch;
use crate::sys::{self, rename_new};
use crate::undo::{to_trash, Step};
use crate::{disk, explain, Choice, Conflict, Deed, Fate, Kind, Progress};

/// Todo lo que un trabajo va acumulando.
pub struct Cx<'a> {
    pub p: &'a Progress,
    pub j: &'a Journal,
    pub errors: Vec<String>,
    pub conflicts: Vec<Conflict>,
    pub steps: Vec<Step>,
    pub lasting: bool,
    pub touched: BTreeSet<PathBuf>,
    /// Lo que hay en las carpetas de los servidores, segun se van mirando.
    pub seen: HashMap<PathBuf, Vec<Item>>,
    /// Lo que se va a sacar de archivos comprimidos, todo junto al final.
    pub batch: Option<Batch>,
    /// El trabajo en curso borrara los originales.
    pub sync: bool,
    /// Un comprimido al que no se ha podido añadir porque falta su contraseña.
    pub locked: Option<PathBuf>,
}

pub fn cut(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::Interrupted
}

impl<'a> Cx<'a> {
    pub fn new(p: &'a Progress, j: &'a Journal) -> Self {
        Self { p, j, errors: Vec::new(), conflicts: Vec::new(), steps: Vec::new(), lasting: false, touched: BTreeSet::new(), seen: HashMap::new(), batch: None, sync: false, locked: None }
    }

    pub fn fail(&mut self, p: &Path, e: &io::Error) {
        if !cut(e) {
            self.wrong(p, &explain(e));
        }
    }
    pub fn wrong(&mut self, p: &Path, why: &str) {
        self.errors.push(format!("{}: {why}", p.display()));
        self.p.track.end(p, Fate::Failed, why);
    }
    /// Hay otro con ese nombre: se aparta, y se pregunta al final.
    pub fn clash(&mut self, kind: Kind, src: &Path, dst: PathBuf) {
        self.p.track.close_all(src, Fate::Skipped, "Ya hay otro con ese nombre");
        self.p.asks.store(true, Relaxed);
        self.conflicts.push(Conflict { kind, src: src.into(), dst });
    }

    /// Lleva `items` a `dest`. Devuelve cuantos de los pedidos han llegado enteros.
    pub fn transfer_all(&mut self, kind: Kind, items: &[PathBuf], dest: &Path) -> usize {
        if core_remote::arch::is_arch(dest) {
            self.p.track.deed(Deed::Copy);
            return self.insert(items, dest);
        }
        // Mover dentro del mismo disco es instantaneo: solo se mide lo que hay que copiar.
        let here = disk::id(dest);
        let far = |i: &Path| core_remote::is_remote(i) || core_remote::is_remote(dest);
        self.p.track.deed(if kind == Kind::Copy { Deed::Copy } else { Deed::Move });
        let mut bytes = 0;
        for i in items.iter().filter(|i| !far(i)) {
            if kind == Kind::Copy || i.parent().map(disk::id) != Some(here) {
                bytes += tree_size(i, self.p);
            } else {
                self.p.track.plan(i, 0);
            }
        }
        for i in items.iter().filter(|i| far(i)) {
            bytes += self.size_net(kind, i, dest);
        }
        self.p.total.fetch_add(bytes, Relaxed);
        self.batch = items.iter().any(|i| core_remote::arch::is_arch(i)).then(Batch::default);
        let mut ok = 0;
        for i in items {
            if self.p.check().is_err() {
                break;
            }
            let before = (self.errors.len(), self.conflicts.len());
            let r = if far(i) { self.transfer_net(kind, i, dest) } else { check(i, dest).and_then(|name| self.transfer(kind, i, dest, &name)) };
            match r {
                Ok(()) => {
                    let whole = (self.errors.len(), self.conflicts.len()) == before;
                    ok += usize::from(whole);
                    // Lo de un comprimido se saca al final, todo junto.
                    if !core_remote::arch::is_arch(i) {
                        self.p.track.close(i, if whole { Fate::Done } else { Fate::Skipped }, if whole { "" } else { "Algo de dentro se ha quedado" });
                    }
                }
                Err(e) if cut(&e) => break,
                Err(e) => {
                    self.p.track.close_all(i, Fate::Failed, &explain(&e));
                    self.fail(i, &e);
                }
            }
        }
        ok.saturating_sub(self.run_batch())
    }

    fn transfer(&mut self, kind: Kind, src: &Path, dir: &Path, name: &OsStr) -> io::Result<()> {
        self.p.check()?;
        let m = fs::symlink_metadata(src)?;
        let dst = dir.join(name);
        let Ok(d) = fs::symlink_metadata(&dst) else {
            return match self.fresh(kind, src, &m, &dst) {
                // Alguien lo ha creado justo ahora: es un choque como los demas.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    self.clash(kind, src, dst);
                    Ok(())
                }
                r => r,
            };
        };
        if sys::same_file(src, &dst) {
            return if kind == Kind::Move { Ok(()) } else { self.keep_both(kind, src, &m, dir, name) };
        }
        if !(m.is_dir() && d.is_dir()) {
            self.clash(kind, src, dst);
            return Ok(());
        }
        // Dos carpetas con el mismo nombre se juntan; los choques, si los hay, seran de sus archivos.
        let kids: Vec<_> = fs::read_dir(src)?.collect::<Result<_, _>>()?;
        for k in kids {
            match self.transfer(kind, &k.path(), &dst, &k.file_name()) {
                Err(e) if cut(&e) => return Err(e),
                Err(e) => self.fail(&k.path(), &e),
                Ok(()) => {}
            }
        }
        // `remove_dir` solo quita carpetas vacias: si algo se ha quedado, la carpeta se queda.
        if kind == Kind::Move && fs::remove_dir(src).is_ok() {
            self.steps.push(Step::RemovedDir(src.into()));
        }
        Ok(())
    }

    fn keep_both(&mut self, kind: Kind, src: &Path, m: &Metadata, dir: &Path, name: &OsStr) -> io::Result<()> {
        for n in 2..10_000 {
            let dst = dir.join(numbered(name, n, m.is_dir()));
            if fs::symlink_metadata(&dst).is_ok() {
                continue;
            }
            match self.fresh(kind, src, m, &dst) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                r => return r,
            }
        }
        Err(io::Error::other("demasiadas copias con el mismo nombre"))
    }

    /// Lleva `src` a `dst`, que no existe.
    pub fn fresh(&mut self, kind: Kind, src: &Path, m: &Metadata, dst: &Path) -> io::Result<()> {
        if kind == Kind::Move {
            match rename_new(src, dst) {
                Ok(()) => {
                    self.p.track.end(src, Fate::Done, "");
                    self.steps.push(Step::Moved { from: src.into(), to: dst.into() });
                    return Ok(());
                }
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
                Err(e) => return Err(e),
            }
        }
        let plan = Plan::new(src, dst, m)?;
        let errors = self.copy_plan(&plan)?;
        if kind == Kind::Copy {
            return Ok(());
        }
        if errors {
            return Err(io::Error::other("no se ha copiado todo, así que el original se queda en su sitio"));
        }
        self.remove_originals(&plan, dst)
    }

    /// Copia lo del plan. `true` si algun archivo ha fallado. Apunta lo creado aunque se corte a la mitad.
    fn copy_plan(&mut self, plan: &Plan) -> io::Result<bool> {
        for (i, d) in plan.dirs.iter().enumerate() {
            fs::create_dir(&d.dst)?;
            if i == 0 {
                self.steps.push(Step::Created(d.dst.clone()));
            }
        }
        let (next, there, errors) = (AtomicUsize::new(0), AtomicBool::new(false), Mutex::new(Vec::new()));
        let (p, j) = (self.p, self.j);
        let work = || {
            let _g = Guard::new();
            while let Some(f) = plan.files.get(next.fetch_add(1, Relaxed)) {
                match copy_one(f, p, j) {
                    Err(e) if cut(&e) => break,
                    Err(e) => {
                        p.track.end(&f.src, Fate::Failed, &explain(&e));
                        errors.lock().unwrap().push((f.src.clone(), e));
                    }
                    Ok(()) => {
                        there.store(true, Relaxed);
                        p.track.end(&f.src, Fate::Done, "");
                    }
                }
            }
        };
        let n = if plan.files.len() < 8 { 1 } else { disk::threads(&plan.files[0].src, &plan.files[0].dst) };
        std::thread::scope(|s| {
            (1..n).for_each(|_| drop(s.spawn(work)));
            work();
        });
        let errors = errors.into_inner().unwrap();
        // De dentro afuera y al final: escribir en una carpeta cambia su fecha, y en una de solo lectura no se podria escribir.
        for d in plan.dirs.iter().rev() {
            #[cfg(target_os = "linux")]
            sys::copy_dir_xattrs(&d.src, &d.dst);
            #[cfg(unix)]
            if let (Ok(t), Ok(f)) = (d.meta.modified(), File::open(&d.dst)) {
                let _ = f.set_modified(t);
            }
            let _ = fs::set_permissions(&d.dst, d.meta.permissions());
        }
        if plan.dirs.is_empty() {
            // Un archivo suelto: su error es el del trabajo.
            if let Some((_, e)) = errors.into_iter().next() {
                return Err(e);
            }
            // Si ya ha llegado se tiene que poder deshacer, aunque se cancele justo ahora.
            if there.into_inner() {
                self.steps.push(Step::Created(plan.files[0].dst.clone()));
            }
            self.p.check()?;
            return Ok(false);
        }
        self.p.check()?;
        for (f, e) in &errors {
            self.fail(f, e);
        }
        Ok(!errors.is_empty())
    }

    /// Tras copiar a otro disco: comprueba y borra solo lo que se copio, y solo si sigue igual.
    fn remove_originals(&mut self, plan: &Plan, dst: &Path) -> io::Result<()> {
        sys::flush(&plan.files.iter().map(|f| f.dst.clone()).collect::<Vec<_>>())?;
        for f in &plan.files {
            if f.meta.is_file() && fs::symlink_metadata(&f.dst)?.len() != f.meta.len() {
                return Err(io::Error::other("la copia no coincide, así que el original se queda en su sitio"));
            }
        }
        let mut left = false;
        for f in &plan.files {
            let same = fs::symlink_metadata(&f.src).is_ok_and(|m| m.len() == f.meta.len() && m.modified().ok() == f.meta.modified().ok());
            if !same {
                left = true;
                self.wrong(&f.src, "cambió mientras se copiaba y no se ha borrado");
                continue;
            }
            sys::writable(&f.src);
            if let Err(e) = fs::remove_file(&f.src) {
                left = true;
                self.fail(&f.src, &e);
            }
        }
        for d in plan.dirs.iter().rev() {
            sys::writable(&d.src);
            // Si ha aparecido algo nuevo dentro, no esta vacia y se queda.
            left |= fs::remove_dir(&d.src).is_err();
        }
        if !left {
            self.steps.pop();
            self.steps.push(Step::Moved { from: plan.root.clone(), to: dst.into() });
        }
        Ok(())
    }

    pub fn resolve(&mut self, list: &[(Conflict, Choice)]) -> usize {
        let (inside, list): (Vec<_>, Vec<_>) = list.iter().cloned().partition(|(c, _)| core_remote::arch::is_arch(&c.dst));
        let list = &list[..];
        let first = if inside.is_empty() { 0 } else { self.insert_chosen(&inside) };
        for (c, h) in list {
            let deed = match (c.kind, *h) {
                (_, Choice::Replace | Choice::Newer) => Deed::Replace,
                (Kind::Copy, _) => Deed::Copy,
                _ => Deed::Move,
            };
            // De una carpeta ya se han apuntado sus archivos.
            if !c.src.is_dir() {
                self.p.track.plan_to(deed, &c.src, 0);
            }
        }
        let size = |c: &Conflict| if c.kind == Kind::Copy || c.src.parent().map(disk::id) != c.dst.parent().map(disk::id) { tree_size(&c.src, self.p) } else { 0 };
        let far = |c: &Conflict| core_remote::is_remote(&c.src) || core_remote::is_remote(&c.dst);
        self.p.total.fetch_add(list.iter().filter(|(c, h)| *h != Choice::Skip && !far(c)).map(|(c, _)| size(c)).sum(), Relaxed);
        self.batch = list.iter().any(|(c, _)| core_remote::arch::is_arch(&c.src)).then(Batch::default);
        let mut ok = 0;
        for (c, h) in list {
            if self.p.check().is_err() {
                break;
            }
            match if far(c) { self.resolve_net(c, *h) } else { self.resolve_one(c, *h) } {
                Ok(done) => {
                    ok += usize::from(done);
                    if !core_remote::arch::is_arch(&c.src) || !done {
                        let why = match h {
                            _ if done => "",
                            Choice::Skip => "Se ha dejado el que había",
                            _ => "El que había no es más antiguo",
                        };
                        self.p.track.close_all(&c.src, if done { Fate::Done } else { Fate::Skipped }, why);
                    }
                }
                Err(e) if cut(&e) => break,
                Err(e) => {
                    self.p.track.close_all(&c.src, Fate::Failed, &explain(&e));
                    self.fail(&c.src, &e);
                }
            }
        }
        first + ok.saturating_sub(self.run_batch())
    }

    fn resolve_one(&mut self, c: &Conflict, h: Choice) -> io::Result<bool> {
        let (dir, name) = (c.dst.parent().unwrap_or(Path::new("/")), c.dst.file_name().unwrap_or_default());
        if h == Choice::Skip {
            return Ok(false);
        }
        let m = fs::symlink_metadata(&c.src)?;
        let Ok(d) = fs::symlink_metadata(&c.dst) else {
            // El que estorbaba ya no esta.
            return self.fresh(c.kind, &c.src, &m, &c.dst).map(|()| true);
        };
        if h == Choice::KeepBoth {
            return self.keep_both(c.kind, &c.src, &m, dir, name).map(|()| true);
        }
        if h == Choice::Newer && m.modified()? <= d.modified()? {
            return Ok(false);
        }
        if c.src.starts_with(&c.dst) || c.dst.starts_with(&c.src) || sys::same_file(&c.src, &c.dst) {
            return Err(io::Error::other("uno está dentro del otro y no se puede sobrescribir"));
        }
        let kind = c.kind;
        if !m.is_file() {
            self.steps.push(to_trash(&c.dst)?);
            return self.fresh(kind, &c.src, &m, &c.dst).map(|()| true);
        }
        // Primero la copia completa al lado; el viejo solo se toca cuando el nuevo ya esta entero.
        let f = Piece { src: c.src.clone(), dst: c.dst.clone(), meta: m };
        let tmp = if kind == Kind::Move && disk::id(&c.src) == disk::id(dir) { None } else { Some(copy_temp(&f, self.p, self.j)?) };
        let from = tmp.as_deref().unwrap_or(&c.src);
        let put = match to_trash(&c.dst) {
            Ok(s) => {
                self.steps.push(s);
                rename_new(from, &c.dst)
            }
            // Un disco sin papelera: el usuario ha pedido sobrescribir. Para una carpeta entera no se da por bueno.
            Err(_) if d.is_file() => {
                sys::writable(&c.dst);
                fs::rename(from, &c.dst)
            }
            Err(e) => Err(e),
        };
        if let Err(e) = put {
            if let Some(t) = &tmp {
                remove_own(t);
            }
            return Err(e);
        }
        if tmp.is_none() {
            self.steps.push(Step::Moved { from: c.src.clone(), to: c.dst.clone() });
            return Ok(true);
        }
        self.steps.push(Step::Created(c.dst.clone()));
        if kind == Kind::Move {
            let plan = Plan { root: c.src.clone(), dirs: Vec::new(), files: vec![f] };
            self.remove_originals(&plan, &c.dst)?;
        }
        Ok(true)
    }
}

pub struct Piece {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub meta: Metadata,
}

/// Todo lo que hay que copiar, decidido antes de empezar: lo que se cree dentro despues no entra, ni se borra.
struct Plan {
    root: PathBuf,
    /// Cada carpeta va antes que las que contiene.
    dirs: Vec<Piece>,
    files: Vec<Piece>,
}

impl Plan {
    fn new(src: &Path, dst: &Path, m: &Metadata) -> io::Result<Self> {
        let mut p = Self { root: src.into(), dirs: Vec::new(), files: Vec::new() };
        p.add(src, dst, m.clone())?;
        Ok(p)
    }
    fn add(&mut self, src: &Path, dst: &Path, meta: Metadata) -> io::Result<()> {
        let dir = meta.is_dir();
        let item = Piece { src: src.into(), dst: dst.into(), meta };
        if !dir {
            self.files.push(item);
            return Ok(());
        }
        self.dirs.push(item);
        // Una subcarpeta ilegible corta todo el elemento antes de haber tocado nada.
        let named = |e: io::Error| io::Error::new(e.kind(), format!("{}: {}", src.display(), explain(&e)));
        for e in fs::read_dir(src).map_err(named)? {
            let e = e.map_err(named)?;
            self.add(&e.path(), &dst.join(e.file_name()), e.metadata()?)?;
        }
        Ok(())
    }
}

pub fn copy_one(f: &Piece, p: &Progress, j: &Journal) -> io::Result<()> {
    p.check()?;
    if f.meta.file_type().is_symlink() {
        p.track.start(&f.src, 0);
        return sys::symlink(&fs::read_link(&f.src)?, &f.dst, &f.src);
    }
    let tmp = copy_temp(f, p, j)?;
    rename_new(&tmp, &f.dst).inspect_err(|_| remove_own(&tmp))
}

/// Copia a un temporal junto al destino y devuelve su ruta.
pub fn copy_temp(f: &Piece, p: &Progress, j: &Journal) -> io::Result<PathBuf> {
    p.track.start(&f.src, f.meta.len());
    if !f.meta.is_file() {
        return Err(io::Error::other("no es un archivo normal"));
    }
    let tmp = temp_in(f.dst.parent().unwrap_or(Path::new("/")));
    j.temp(&tmp, f.meta.len());
    let check = || if p.verify.load(Relaxed) { crate::check::same(&f.src, None, &tmp, f.meta.len(), p) } else { Ok(()) };
    sys::copy_file(&f.src, &tmp, p).and_then(|()| check()).inspect_err(|_| remove_own(&tmp))?;
    Ok(tmp)
}

static N: AtomicU64 = AtomicU64::new(0);

pub fn temp_in(dir: &Path) -> PathBuf {
    dir.join(format!(".docfiles-{}-{}.part", std::process::id(), N.fetch_add(1, Relaxed)))
}

pub fn remove_own(tmp: &Path) {
    sys::writable(tmp);
    let _ = fs::remove_file(tmp);
}

/// El nombre de `src`, si tiene sentido llevarlo a `dir`.
fn check(src: &Path, dir: &Path) -> io::Result<OsString> {
    let name = src.file_name().ok_or_else(|| io::Error::other("no se puede copiar un disco entero"))?;
    // Con las rutas reales, para que un enlace simbolico no esconda la recursion.
    if let (Ok(s), Ok(d)) = (src.canonicalize(), dir.canonicalize()) {
        if fs::symlink_metadata(src)?.is_dir() && d.starts_with(&s) {
            return Err(io::Error::other("una carpeta no cabe dentro de sí misma"));
        }
    }
    Ok(name.to_owned())
}

fn tree_size(p: &Path, prog: &Progress) -> u64 {
    if prog.cancel.load(Relaxed) {
        return 0;
    }
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::read_dir(p).map_or(0, |d| d.flatten().map(|e| tree_size(&e.path(), prog)).sum()),
        Ok(m) => {
            let n = if m.is_file() { m.len() } else { 0 };
            prog.track.plan(p, n);
            n
        }
        _ => 0,
    }
}

/// «acta.md» → «acta (2).md». En una carpeta, el punto no es una extension.
pub fn numbered(name: &OsStr, n: usize, dir: bool) -> OsString {
    let p = Path::new(name);
    let ext = p.extension().filter(|_| !dir);
    let mut s = if ext.is_some() { p.file_stem().unwrap_or(name) } else { name }.to_owned();
    s.push(format!(" ({n})"));
    if let Some(x) = ext {
        s.push(".");
        s.push(x);
    }
    s
}

/// Guarda unos datos recibidos (la imagen de un navegador, un texto) con un nombre libre.
pub fn save_bytes(dir: &Path, name: &str, data: &[u8]) -> io::Result<PathBuf> {
    let name = OsString::from(clean_name(name));
    let tmp = temp_in(dir);
    let r = File::options().write(true).create_new(true).open(&tmp).and_then(|mut f| f.write_all(data)).and_then(|()| {
        for n in 1..10_000 {
            let to = dir.join(if n == 1 { name.clone() } else { numbered(&name, n, false) });
            match rename_new(&tmp, &to) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                r => return r.map(|()| to),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    });
    if r.is_err() {
        remove_own(&tmp);
    }
    r
}

/// Un nombre valido en Windows y en Linux, que no puede salir de su carpeta.
pub fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let s: String = base.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).take(120).collect();
    let s = s.trim().trim_end_matches('.');
    if s.is_empty() { "sin nombre".into() } else { s.into() }
}
