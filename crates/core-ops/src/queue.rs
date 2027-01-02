//! Cola: en cada disco, un trabajo detras de otro. Lo que es instantaneo (renombrar, crear, papelera) no espera a una copia larga.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use core_remote::guard::guard;

use crate::journal::Journal;
use crate::transfer::{save_bytes, Cx};
use crate::undo::Step;
use crate::{disk, explain, mirror, plural, sys, valid_name, Again, Choice, Done, Fate, Kind, Progress, Task, What};

#[derive(Clone)]
pub struct Info {
    pub id: u64,
    pub what: What,
    pub title: String,
    pub waiting: bool,
    pub progress: Arc<Progress>,
}

struct Job {
    info: Info,
    task: Task,
    disks: HashSet<u64>,
}

#[derive(Default)]
struct Inner {
    next: u64,
    waiting: VecDeque<Job>,
    running: Vec<(Info, HashSet<u64>)>,
}

pub struct Queue {
    inner: Arc<Mutex<Inner>>,
    finished: Arc<dyn Fn(Done) + Send + Sync>,
    dir: Option<PathBuf>,
    /// Comprobar las copias que se pidan desde ahora.
    pub verify: AtomicBool,
}

/// Lo que se saca de un comprimido solo por si lo pide otro programa.
const OUT_MAX: u64 = 300 << 20;

fn title(t: &Task) -> String {
    let n = |v: &[PathBuf]| if let [p] = v { format!("«{}»", name(p)) } else { plural(v.len(), "elemento", "elementos") };
    match t {
        Task::Transfer { items, dest, .. } if core_remote::arch::is_arch(dest) => format!("Añadir {} a «{}»", n(items), core_remote::arch::split(dest).map(|x| name(&x.0)).unwrap_or_default()),
        Task::Transfer { kind, items, dest } => format!("{} {} a {}", if *kind == Kind::Copy { "Copiar" } else { "Mover" }, n(items), dest.display()),
        Task::Resolve(v) => format!("Resolver {}", plural(v.iter().filter(|(_, c)| *c != Choice::Skip).count(), "nombre repetido", "nombres repetidos")),
        Task::Trash(v) => format!("Llevar a la papelera {}", n(v)),
        Task::Delete(v) => format!("Borrar {}", n(v)),
        Task::Rename { from, name: to } => format!("Renombrar «{}» a «{to}»", name(from)),
        Task::RenameAll(v) => format!("Renombrar {}", plural(v.len(), "elemento", "elementos")),
        Task::Create { text, .. } => format!("Crear «{text}»"),
        Task::Link { items, .. } => format!("Crear {} {}", if items.len() == 1 { "un acceso directo a" } else { "accesos directos a" }, n(items)),
        Task::Save { name, .. } => format!("Guardar «{name}»"),
        Task::Fetch(p) => format!("Traer «{}»", name(p)),
        Task::Out(v) => format!("Sacar {}", n(v)),
        Task::Sync { from, to, .. } => format!("Llevar los cambios de «{}» a {}", core_remote::base(from).map_or_else(|| from.display().to_string(), |n| n.to_string_lossy().into_owned()), to.display()),
        Task::Spare(v) => format!("Quitar {}", plural(v.iter().map(|g| g.1.len()).sum(), "repetido", "repetidos")),
        Task::Props { items, .. } => format!("Cambiar las propiedades de {}", n(items)),
        Task::Extract { archives, dest } => format!("Extraer {} en {}", if archives.len() == 1 { n(archives) } else { plural(archives.len(), "comprimido", "comprimidos") }, dest.display()),
        Task::ExtractDrop { archives, .. } => format!("Extraer {} y borrar {}", if archives.len() == 1 { n(archives) } else { plural(archives.len(), "comprimido", "comprimidos") }, if archives.len() == 1 { "el comprimido" } else { "los comprimidos" }),
        Task::Test(v) => format!("Comprobar {}", n(v)),
        Task::Pack { items, name, how, .. } => format!("Comprimir {} en «{name}{}»", n(items), how.ext()),
        Task::Undo { title, .. } => format!("Deshacer: {title}"),
    }
}

/// Lo que ha fallado al copiar o mover, para probar otra vez sin repetir lo que ya esta. De una carpeta que se movia a medias no se ofrece:
/// dejaria atras las carpetas vacias.
pub(crate) fn unsent(kind: Kind, items: &[PathBuf], dest: &Path, t: &crate::track::Track) -> Option<Again> {
    if core_remote::arch::is_arch(dest) {
        return None;
    }
    let mut v: Vec<(Vec<PathBuf>, PathBuf)> = Vec::new();
    for l in t.look().lines.iter().filter(|l| l.fate == Fate::Failed) {
        let item = items.iter().find(|i| l.path.starts_with(i))?;
        let rel = l.path.strip_prefix(item).ok()?;
        let top = rel.as_os_str().is_empty();
        if !top && kind == Kind::Move {
            return None;
        }
        let to = if top { dest.to_path_buf() } else { dest.join(item.file_name()?).join(rel).parent()?.to_path_buf() };
        match v.iter_mut().find(|g| g.1 == to) {
            Some(g) => g.0.push(l.path.clone()),
            None => v.push((vec![l.path.clone()], to)),
        }
    }
    Some(Again::Send(kind, v)).filter(|a| !a.is_empty())
}

fn undropped(mut v: Vec<PathBuf>, ever: bool, t: &crate::track::Track) -> Option<Again> {
    let bad: Vec<PathBuf> = t.look().lines.iter().filter(|l| l.fate == Fate::Failed).map(|l| l.path.clone()).collect();
    v.retain(|i| bad.iter().any(|b| b.starts_with(i)));
    Some(Again::Drop(v, ever)).filter(|a| !a.is_empty())
}

fn name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn jobs(i: &Mutex<Inner>) -> Vec<Info> {
    let i = i.lock().unwrap();
    i.running.iter().map(|r| r.0.clone()).chain(i.waiting.iter().map(|j| j.info.clone())).collect()
}

impl Queue {
    /// `dir`: donde llevar el diario.
    pub fn new(dir: Option<PathBuf>, finished: impl Fn(Done) + Send + Sync + 'static) -> Self {
        Self { inner: Default::default(), finished: Arc::new(finished), dir, verify: AtomicBool::new(false) }
    }

    pub fn add(&self, task: Task) {
        self.send(task);
    }

    /// Lo mismo, y devuelve su numero.
    pub fn send(&self, task: Task) -> u64 {
        let mut disks = HashSet::new();
        match &task {
            Task::Transfer { items, dest, .. } => {
                disks.insert(disk::id(dest));
                disks.extend(items.iter().filter_map(|i| i.parent()).map(disk::id));
            }
            Task::Resolve(v) => disks.extend(v.iter().flat_map(|(c, _)| [&c.src, &c.dst]).filter_map(|p| p.parent()).map(disk::id)),
            Task::Sync { from, to, .. } => disks.extend([disk::id(from), disk::id(to)]),
            Task::Fetch(p) => disks.extend(disk::server(p)),
            Task::Extract { archives, dest } | Task::ExtractDrop { archives, dest } => disks.extend(archives.iter().map(|a| disk::id(a)).chain([disk::id(dest)])),
            Task::Test(v) => disks.extend(v.iter().map(|a| disk::id(a))),
            Task::Pack { items, dir, .. } => disks.extend(items.iter().map(|a| disk::id(a)).chain([disk::id(dir)])),
            _ => {}
        }
        // Una transferencia por la red no ocupa el disco: que no retrase lo que se haga en el mientras.
        let paths: Vec<&PathBuf> = match &task {
            Task::Transfer { items, dest, .. } => items.iter().chain([dest]).collect(),
            Task::Resolve(v) => v.iter().flat_map(|(c, _)| [&c.src, &c.dst]).collect(),
            Task::Sync { from, to, .. } => vec![from, to],
            _ => Vec::new(),
        };
        let net: HashSet<u64> = paths.into_iter().filter_map(|p| disk::server(p)).collect();
        if !net.is_empty() {
            disks = net;
        }
        // Añadir a un comprimido es escribir en su disco.
        let into: Vec<&Path> = match &task {
            Task::Transfer { dest, .. } => vec![dest],
            Task::Resolve(v) => v.iter().map(|(c, _)| &*c.dst).collect(),
            _ => Vec::new(),
        };
        disks.extend(into.into_iter().filter_map(core_remote::arch::split).map(|(f, _)| disk::id(&f)));
        let what = match &task {
            Task::Transfer { .. } | Task::Resolve(_) | Task::Extract { .. } | Task::ExtractDrop { .. } | Task::Pack { .. } => What::Copy,
            Task::Sync { from, to, .. } => What::Sync { from: from.clone(), to: to.clone() },
            Task::Spare(_) => What::Spare,
            Task::Trash(_) | Task::Delete(_) => What::Delete,
            _ => What::Other,
        };
        let id = {
            let mut i = self.inner.lock().unwrap();
            i.next += 1;
            let info = Info { id: i.next, what, title: title(&task), waiting: true, progress: Arc::new(Progress { verify: AtomicBool::new(self.verify.load(Relaxed)), ..Default::default() }) };
            i.waiting.push_back(Job { info, task, disks });
            i.next
        };
        pump(&self.inner, &self.finished, &self.dir);
        id
    }

    /// En marcha y en espera, por orden.
    pub fn jobs(&self) -> Vec<Info> {
        jobs(&self.inner)
    }

    /// Lo mismo, para mirarlo desde otro hilo.
    pub fn view(&self) -> impl Fn() -> Vec<Info> + Send + 'static {
        let i = self.inner.clone();
        move || jobs(&i)
    }

    pub fn cancel(&self, id: u64) {
        let mut i = self.inner.lock().unwrap();
        i.waiting.retain(|j| j.info.id != id);
        i.running.iter().filter(|r| r.0.id == id).for_each(|r| r.0.progress.cancel.store(true, Relaxed));
    }

    pub fn cancel_all(&self) {
        let mut i = self.inner.lock().unwrap();
        i.waiting.clear();
        i.running.iter().for_each(|r| r.0.progress.cancel.store(true, Relaxed));
    }
}

fn pump(inner: &Arc<Mutex<Inner>>, finished: &Arc<dyn Fn(Done) + Send + Sync>, dir: &Option<PathBuf>) {
    let mut i = inner.lock().unwrap();
    let mut busy: HashSet<u64> = i.running.iter().flat_map(|r| r.1.iter().copied()).collect();
    let mut n = 0;
    while n < i.waiting.len() {
        if !i.waiting[n].disks.is_disjoint(&busy) {
            // Sus discos quedan reservados: nadie de detras se le cuela.
            busy.extend(i.waiting[n].disks.iter().copied());
            n += 1;
            continue;
        }
        let mut j = i.waiting.remove(n).unwrap();
        j.info.waiting = false;
        busy.extend(j.disks.iter().copied());
        i.running.push((j.info.clone(), j.disks.clone()));
        let (inner, finished, dir) = (inner.clone(), finished.clone(), dir.clone());
        std::thread::spawn(move || {
            let d = run(&j.info, j.task, dir.as_deref());
            inner.lock().unwrap().running.retain(|r| r.0.id != j.info.id);
            pump(&inner, &finished, &dir);
            finished(d);
        });
    }
}

fn run(info: &Info, task: Task, dir: Option<&Path>) -> Done {
    let long = matches!(task, Task::Transfer { .. } | Task::Resolve(_) | Task::Delete(_) | Task::Fetch(_) | Task::Out(_) | Task::Sync { .. } | Task::Undo { .. } | Task::Extract { .. } | Task::ExtractDrop { .. } | Task::Pack { .. });
    let j = if long { Journal::start(dir, info.id, &info.title) } else { Journal::none() };
    let mut cx = Cx::new(&info.progress, &j);
    let mut d = Done { id: info.id, what: info.what.clone(), progress: info.progress.clone(), title: info.title.clone(), ..Default::default() };
    let t = std::time::Instant::now();
    // Lo ya hecho se queda apuntado, y se puede deshacer. Los discos de este trabajo no se quedan reservados.
    let whole = guard(|| match task {
        #[cfg(test)]
        Task::RenameAll(v) if v.iter().any(|x| x.1 == "REVIENTA") => panic!("de prueba"),
        // Mucho: quien lo quiera fuera, que lo saque a una carpeta.
        Task::Out(v) if v.iter().map(|p| cx.size_net(Kind::Copy, p, Path::new(""))).sum::<u64>() > OUT_MAX => d.out = Some((v, Vec::new())),
        Task::Out(v) => match core_remote::tray() {
            Ok(to) => {
                d.ok = cx.transfer_all(Kind::Copy, &v, &to);
                cx.steps.clear();
                cx.conflicts.clear();
                let got: Vec<PathBuf> = v.iter().filter_map(|p| Some(to.join(core_remote::base(p)?))).filter(|p| p.exists()).collect();
                d.out = Some((v, got));
            }
            Err(e) => cx.errors.push(explain(&e)),
        },
        Task::Transfer { kind, items, dest } => {
            d.ok = cx.transfer_all(kind, &items, &dest);
            if d.ok > 0 && core_remote::arch::is_arch(&dest) {
                d.select = items.first().and_then(|i| i.file_name()).map(|n| dest.join(n));
            }
            if let Some(f) = cx.locked.take() {
                (d.locked, d.dest) = (Some((f, items)), Some(dest));
            } else {
                d.again = unsent(kind, &items, &dest, &cx.p.track);
            }
        }
        Task::Resolve(v) => d.ok = cx.resolve(&v),
        Task::Extract { archives, dest } => cx.unpack(&archives, &dest, &mut d),
        Task::ExtractDrop { archives, dest } => {
            d.drop = true;
            cx.unpack(&archives, &dest, &mut d);
        }
        Task::Test(v) => cx.test(&v, &mut d),
        Task::Pack { items, dir, name, how, check } => cx.pack(&items, &dir, &name, &how, check, &mut d),
        Task::Sync { from, to, mut ops } => {
            d.ok = cx.mirror(&ops, &to);
            ops.retain(|o| cx.p.track.fate(mirror::key(o)) != Some(Fate::Done));
            d.again = Some(Again::Sync { from, to, ops }).filter(|a| !a.is_empty());
        }
        Task::Spare(mut v) => {
            d.ok = cx.spare(&v);
            v.iter_mut().for_each(|g| g.1.retain(|x| cx.p.track.fate(&x.0) != Some(Fate::Done)));
            v.retain(|g| !g.1.is_empty());
            d.again = Some(Again::Spare(v)).filter(|a| !a.is_empty());
        }
        Task::Trash(v) => {
            d.ok = cx.trash_all(&v);
            d.again = undropped(v, false, &cx.p.track);
        }
        Task::Delete(v) => {
            d.ok = cx.delete_all(&v);
            d.again = undropped(v, true, &cx.p.track);
        }
        Task::Undo { steps, .. } => {
            d.undo = true;
            d.ok = cx.undo(steps);
        }
        Task::Props { items, set } => (d.ok, d.select) = cx.props(&items, &set),
        Task::Rename { from, name } => {
            let to = from.with_file_name(&name);
            let r = valid_name(&name).map_err(io::Error::other).and_then(|()| if core_remote::is_remote(&from) { cx.rename_net(&from, &to) } else { sys::rename_new(&from, &to) });
            match r {
                Ok(()) => {
                    d.ok = 1;
                    d.select = Some(to.clone());
                    cx.steps.push(Step::Moved { from, to });
                }
                Err(e) => cx.errors.push(format!("{name}: {}", explain(&e))),
            }
        }
        Task::RenameAll(v) => {
            (d.ok, d.select) = cx.rename_all(v);
        }
        Task::Create { dir, text } => match if core_remote::is_remote(&dir) { cx.create_net(&dir, &text) } else { create(&dir, &text, &mut cx.steps) } {
            Ok(p) => {
                d.ok = 1;
                d.select = Some(p);
            }
            Err(e) => cx.errors.push(format!("{text}: {}", explain(&e))),
        },
        Task::Link { items, dir } => (d.ok, d.select) = cx.link_all(&items, &dir),
        Task::Fetch(p) => match cx.fetch_net(&p) {
            Ok(to) => {
                d.ok = 1;
                d.open = Some((to, p));
            }
            Err(e) => cx.fail(&p, &e),
        },
        Task::Save { dir, name, data } if core_remote::is_remote(&dir) => match cx.save_net(&dir, &name, &data) {
            Ok(p) => {
                d.ok = 1;
                d.select = Some(p);
            }
            Err(e) => cx.errors.push(format!("{name}: {}", explain(&e))),
        },
        Task::Save { dir, name, data } => match save_bytes(&dir, &name, &data) {
            Ok(p) => {
                d.ok = 1;
                cx.steps.push(Step::Created(p.clone()));
                d.select = Some(p);
            }
            Err(e) => cx.errors.push(format!("{name}: {}", explain(&e))),
        },
    });
    if whole.is_none() {
        cx.errors.push("ha fallado algo por dentro y el trabajo se ha quedado a medias".into());
    }
    (d.bytes, d.secs, d.checked) = (info.progress.done.load(Relaxed), t.elapsed().as_secs_f64(), info.progress.checked.load(Relaxed));
    d.cancelled = info.progress.cancel.load(Relaxed);
    info.progress.track.finish(if d.cancelled { "Cancelado" } else { "No se ha hecho" });
    (d.errors, d.conflicts, d.steps, d.lasting) = (cx.errors, cx.conflicts, cx.steps, cx.lasting);
    d.touched = cx.touched.into_iter().collect();
    d
}

/// Los nombres de «a/b/c.txt», y si lo ultimo es una carpeta.
pub fn parts(text: &str) -> io::Result<(Vec<String>, bool)> {
    let text = if cfg!(windows) { text.replace('\\', "/") } else { text.to_string() };
    let v: Vec<String> = text.trim_end_matches('/').split('/').map(|p| p.trim().to_string()).collect();
    for p in &v {
        valid_name(p).map_err(io::Error::other)?;
    }
    Ok((v, text.ends_with('/')))
}

/// Devuelve lo primero que ha creado dentro de `dir`.
fn create(dir: &Path, text: &str, steps: &mut Vec<Step>) -> io::Result<PathBuf> {
    let (parts, folder) = parts(text)?;
    let mut at = dir.to_path_buf();
    for (i, p) in parts.iter().enumerate() {
        at.push(p);
        let last = i + 1 == parts.len();
        if last && !folder {
            fs::File::options().write(true).create_new(true).open(&at)?;
            steps.push(Step::Created(at.clone()));
        } else {
            match fs::create_dir(&at) {
                Ok(()) => steps.push(Step::MadeDir(at.clone())),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && at.is_dir() && !last => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(dir.join(&parts[0]))
}
