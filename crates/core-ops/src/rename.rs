//! Renombrar muchos de una vez. Entre ellos pueden pasarse los nombres: el uno para el dos y el dos para el uno.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use crate::transfer::{cut, numbered, Cx};
use crate::undo::Step;
use crate::{explain, sys, valid_name};

struct Turn {
    /// Donde esta ahora: su sitio, o uno de paso.
    at: PathBuf,
    first: PathBuf,
    to: PathBuf,
}

/// Con las mayusculas juntas: hay discos que no las distinguen, y dar un rodeo de mas no estropea nada. Por partes, que en Windows valen las dos barras.
fn key(p: &Path) -> String {
    p.components().collect::<PathBuf>().to_string_lossy().to_lowercase()
}

impl Cx<'_> {
    fn move_name(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        if core_remote::is_remote(from) { self.rename_net(from, to) } else { sys::rename_new(from, to) }?;
        self.steps.push(Step::Moved { from: from.into(), to: to.into() });
        Ok(())
    }

    /// Cuantos han cambiado de nombre, y el primero de ellos.
    pub fn rename_all(&mut self, v: Vec<(PathBuf, String)>) -> (usize, Option<PathBuf>) {
        self.p.total.fetch_add(v.len() as u64, Relaxed);
        let lead = v.first().map(|(p, n)| p.with_file_name(n));
        let mut todo = Vec::new();
        for (p, n) in v {
            match valid_name(&n) {
                Ok(()) => todo.push(Turn { to: p.with_file_name(&n), at: p.clone(), first: p }),
                Err(e) => self.fail(&p, &io::Error::other(e)),
            }
        }
        // Lo de dentro antes que su carpeta: despues, su direccion ya no seria esa.
        todo.sort_by_key(|t| std::cmp::Reverse(t.first.components().count()));
        let (mut ok, mut done) = (0, None);
        while let Some(deep) = todo.first().map(|t| t.first.components().count()) {
            let n = todo.iter().take_while(|t| t.first.components().count() == deep).count();
            let level: Vec<Turn> = todo.drain(..n).collect();
            for to in self.level(level) {
                ok += 1;
                if done.is_none() || lead.as_ref() == Some(&to) {
                    done = Some(to);
                }
            }
        }
        (ok, done)
    }

    /// El que estaba de paso y no puede llegar a su nombre nuevo: vuelve al suyo o, si ya es de otro, a uno que se vea.
    fn settle(&mut self, t: &Turn) {
        if self.move_name(&t.at, &t.first).is_ok() {
            return;
        }
        for n in 2..1000 {
            let to = t.first.with_file_name(numbered(t.first.file_name().unwrap_or_default(), n, false));
            match self.move_name(&t.at, &to) {
                Ok(()) => return self.wrong(&t.first, &format!("no se ha podido renombrar, y se llama ahora «{}»", to.file_name().unwrap_or_default().to_string_lossy())),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(_) => break,
            }
        }
        self.wrong(&t.first, &format!("no se ha podido renombrar, y se llama ahora «{}», que está oculto", t.at.file_name().unwrap_or_default().to_string_lossy()));
    }

    fn level(&mut self, mut todo: Vec<Turn>) -> Vec<PathBuf> {
        let mut done = Vec::new();
        // Cuantos hay con cada nombre sin mirar las mayusculas, y los nombres exactos: «b» y «B» pueden ser dos, o el mismo.
        let mut held: HashMap<String, usize> = HashMap::new();
        todo.iter().for_each(|t| *held.entry(key(&t.at)).or_default() += 1);
        let mut exact: HashSet<PathBuf> = todo.iter().map(|t| t.at.clone()).collect();
        while !todo.is_empty() {
            // Con uno de paso no se corta: se acaba el corro, que es un momento, y no queda ninguno con un nombre raro.
            if self.p.check().is_err() && todo.iter().all(|t| t.at == t.first) {
                break;
            }
            let mut wait = Vec::new();
            let before = todo.len();
            for t in todo {
                let (own, new) = (key(&t.at), key(&t.to));
                // Otro tiene todavia ese nombre: que se aparte antes.
                if held.get(&new).is_some_and(|n| *n > usize::from(new == own)) && (new != own || t.to != t.at) || t.to != t.at && exact.contains(&t.to) {
                    wait.push(t);
                    continue;
                }
                leave(&mut held, &mut exact, &t.at);
                self.p.done.fetch_add(1, Relaxed);
                match self.move_name(&t.at, &t.to) {
                    Ok(()) => done.push(t.to),
                    Err(e) => {
                        if !cut(&e) {
                            self.errors.push(format!("{}: {}", t.to.file_name().unwrap_or_default().to_string_lossy(), explain(&e)));
                        }
                        if t.at != t.first {
                            self.settle(&t);
                        }
                    }
                }
            }
            todo = wait;
            if todo.len() == before {
                // Todos esperan a otro: es un corro. Uno se aparta y los demas ya pueden. Si ya hay uno apartado, le toca al siguiente.
                let i = todo.iter().position(|t| t.at == t.first).unwrap_or(0);
                let t = &mut todo[i];
                let n = (0..).map(|n| t.first.with_file_name(format!(".docfiles-paso-{}-{n}", std::process::id()))).find(|p| !exact.contains(p) && std::fs::symlink_metadata(p).is_err()).unwrap();
                leave(&mut held, &mut exact, &t.at);
                match self.move_name(&t.at.clone(), &n) {
                    Ok(()) => {
                        *held.entry(key(&n)).or_default() += 1;
                        exact.insert(n.clone());
                        t.at = n;
                    }
                    Err(e) => {
                        self.fail(&todo[i].at.clone(), &e);
                        todo.remove(i);
                    }
                }
            }
        }
        done
    }
}

/// Ese nombre queda libre.
fn leave(held: &mut HashMap<String, usize>, exact: &mut HashSet<PathBuf>, p: &Path) {
    exact.remove(p);
    if let Some(n) = held.get_mut(&key(p)) {
        *n = n.saturating_sub(1);
    }
}
