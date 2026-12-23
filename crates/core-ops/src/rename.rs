//! Renombrar muchos de una vez. Entre ellos pueden pasarse los nombres: el uno para el dos y el dos para el uno.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use crate::transfer::{cut, Cx};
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

    fn level(&mut self, mut todo: Vec<Turn>) -> Vec<PathBuf> {
        let mut done = Vec::new();
        let mut held: HashSet<String> = todo.iter().map(|t| key(&t.at)).collect();
        while !todo.is_empty() {
            if self.p.check().is_err() {
                // Lo que se quedara con un nombre de paso vuelve al suyo.
                for t in todo.iter().filter(|t| t.at != t.first) {
                    let _ = self.move_name(&t.at, &t.first);
                }
                break;
            }
            let mut wait = Vec::new();
            let before = todo.len();
            for t in todo {
                let own = key(&t.at);
                // Otro tiene todavia ese nombre: que se aparte antes.
                if key(&t.to) != own && held.contains(&key(&t.to)) || self.p.cancel.load(Relaxed) {
                    wait.push(t);
                    continue;
                }
                held.remove(&own);
                self.p.done.fetch_add(1, Relaxed);
                match self.move_name(&t.at, &t.to) {
                    Ok(()) => done.push(t.to),
                    Err(e) => {
                        if t.at != t.first {
                            let _ = self.move_name(&t.at, &t.first);
                        }
                        if !cut(&e) {
                            self.errors.push(format!("{}: {}", t.to.file_name().unwrap_or_default().to_string_lossy(), explain(&e)));
                        }
                    }
                }
            }
            todo = wait;
            if todo.len() == before && !self.p.cancel.load(Relaxed) {
                // Todos esperan a otro: es un corro. Uno se aparta y los demas ya pueden.
                let t = &mut todo[0];
                let n = (0..).map(|n| t.first.with_file_name(format!(".docfiles-paso-{}-{n}", std::process::id()))).find(|p| !held.contains(&key(p))).unwrap();
                held.remove(&key(&t.at));
                match self.move_name(&t.at.clone(), &n) {
                    Ok(()) => t.at = n,
                    Err(e) => {
                        self.fail(&todo[0].at.clone(), &e);
                        todo.remove(0);
                    }
                }
            }
        }
        done
    }
}
