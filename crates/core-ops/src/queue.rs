//! Cola: en cada disco, un trabajo detras de otro. Lo que es instantaneo (renombrar, crear, papelera) no espera a una copia larga.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

use crate::journal::Journal;
use crate::transfer::{save_bytes, Cx};
use crate::undo::Step;
use crate::{disk, explain, plural, sys, valid_name, Choice, Done, Kind, Progress, Task};

#[derive(Clone)]
pub struct Info {
    pub id: u64,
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
}

fn title(t: &Task) -> String {
    let n = |v: &[PathBuf]| if let [p] = v { format!("«{}»", name(p)) } else { plural(v.len(), "elemento", "elementos") };
    match t {
        Task::Transfer { kind, items, dest } => format!("{} {} a {}", if *kind == Kind::Copy { "Copiar" } else { "Mover" }, n(items), dest.display()),
        Task::Resolve(v) => format!("Resolver {}", plural(v.iter().filter(|(_, c)| *c != Choice::Skip).count(), "nombre repetido", "nombres repetidos")),
        Task::Trash(v) => format!("Llevar a la papelera {}", n(v)),
        Task::Delete(v) => format!("Borrar {}", n(v)),
        Task::Rename { from, name: to } => format!("Renombrar «{}» a «{to}»", name(from)),
        Task::Create { text, .. } => format!("Crear «{text}»"),
        Task::Save { name, .. } => format!("Guardar «{name}»"),
        Task::Undo { title, .. } => format!("Deshacer: {title}"),
    }
}

fn name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

impl Queue {
    /// `dir`: donde llevar el diario.
    pub fn new(dir: Option<PathBuf>, finished: impl Fn(Done) + Send + Sync + 'static) -> Self {
        Self { inner: Default::default(), finished: Arc::new(finished), dir }
    }

    pub fn add(&self, task: Task) {
        let mut disks = HashSet::new();
        match &task {
            Task::Transfer { items, dest, .. } => {
                disks.insert(disk::id(dest));
                disks.extend(items.iter().filter_map(|i| i.parent()).map(disk::id));
            }
            Task::Resolve(v) => disks.extend(v.iter().flat_map(|(c, _)| [&c.src, &c.dst]).filter_map(|p| p.parent()).map(disk::id)),
            _ => {}
        }
        {
            let mut i = self.inner.lock().unwrap();
            i.next += 1;
            let info = Info { id: i.next, title: title(&task), waiting: true, progress: Default::default() };
            i.waiting.push_back(Job { info, task, disks });
        }
        pump(&self.inner, &self.finished, &self.dir);
    }

    /// En marcha y en espera, por orden.
    pub fn jobs(&self) -> Vec<Info> {
        let i = self.inner.lock().unwrap();
        i.running.iter().map(|r| r.0.clone()).chain(i.waiting.iter().map(|j| j.info.clone())).collect()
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
    let long = matches!(task, Task::Transfer { .. } | Task::Resolve(_) | Task::Delete(_) | Task::Undo { .. });
    let j = if long { Journal::start(dir, info.id, &info.title) } else { Journal::none() };
    let mut cx = Cx::new(&info.progress, &j);
    let mut d = Done { title: info.title.clone(), ..Default::default() };
    match task {
        Task::Transfer { kind, items, dest } => {
            d.ok = cx.transfer_all(kind, &items, &dest);
        }
        Task::Resolve(v) => d.ok = cx.resolve(&v),
        Task::Trash(v) => d.ok = cx.trash_all(&v),
        Task::Delete(v) => d.ok = cx.delete_all(&v),
        Task::Undo { steps, .. } => {
            d.undo = true;
            d.ok = cx.undo(steps);
        }
        Task::Rename { from, name } => {
            let to = from.with_file_name(&name);
            let r = valid_name(&name).map_err(io::Error::other).and_then(|()| sys::rename_new(&from, &to));
            match r {
                Ok(()) => {
                    d.ok = 1;
                    d.select = Some(to.clone());
                    cx.steps.push(Step::Moved { from, to });
                }
                Err(e) => cx.errors.push(format!("{name}: {}", explain(&e))),
            }
        }
        Task::Create { dir, text } => match create(&dir, &text, &mut cx.steps) {
            Ok(p) => {
                d.ok = 1;
                d.select = Some(p);
            }
            Err(e) => cx.errors.push(format!("{text}: {}", explain(&e))),
        },
        Task::Save { dir, name, data } => match save_bytes(&dir, &name, &data) {
            Ok(p) => {
                d.ok = 1;
                cx.steps.push(Step::Created(p.clone()));
                d.select = Some(p);
            }
            Err(e) => cx.errors.push(format!("{name}: {}", explain(&e))),
        },
    }
    d.cancelled = info.progress.cancel.load(Relaxed);
    (d.errors, d.conflicts, d.steps) = (cx.errors, cx.conflicts, cx.steps);
    d
}

/// Devuelve lo primero que ha creado dentro de `dir`.
fn create(dir: &Path, text: &str, steps: &mut Vec<Step>) -> io::Result<PathBuf> {
    let text = if cfg!(windows) { text.replace('\\', "/") } else { text.to_string() };
    let folder = text.ends_with('/');
    let parts: Vec<&str> = text.trim_end_matches('/').split('/').map(str::trim).collect();
    for p in &parts {
        valid_name(p).map_err(io::Error::other)?;
    }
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
    Ok(dir.join(parts[0]))
}
