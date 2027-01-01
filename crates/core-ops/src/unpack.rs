//! Sacar un comprimido entero a una carpeta, y comprobar que se puede.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use core_remote::arch;

use crate::transfer::Cx;
use crate::undo::to_trash;
use crate::{explain, Deed, Done, Fate, Kind, Step};

impl Cx<'_> {
    /// Cada uno en `dest`, en una carpeta con su nombre; salvo que dentro ya venga todo en una sola cosa.
    pub(crate) fn unpack(&mut self, archives: &[PathBuf], dest: &Path, d: &mut Done) {
        if core_remote::is_remote(dest) || arch::is_arch(dest) {
            return self.errors.push("solo se puede extraer a una carpeta de este equipo".into());
        }
        d.dest = Some(dest.into());
        let mut done: Vec<PathBuf> = Vec::new();
        for (n, a) in archives.iter().enumerate() {
            let first = arch::first(a);
            if self.p.check().is_err() {
                break;
            }
            if done.contains(&first) {
                continue;
            }
            done.push(first);
            let clashes = self.conflicts.len();
            match self.one(a, dest) {
                Ok((whole, at)) => {
                    if d.drop && self.p.check().is_ok() {
                        if whole && self.conflicts.len() == clashes {
                            self.drop_archive(a);
                        } else {
                            self.wrong(a, "el comprimido se conserva, porque no ha salido todo");
                        }
                    }
                    d.ok += usize::from(whole);
                    d.select = d.select.take().or(Some(at));
                }
                // Se sigue con este y los demas cuando se sepa la contraseña.
                Err(e) if arch::needs_key(&e).is_some() => {
                    d.locked = Some((a.clone(), archives[n..].to_vec()));
                    break;
                }
                Err(e) => self.fail(a, &e),
            }
        }
    }

    /// A la papelera, con todos sus volumenes.
    fn drop_archive(&mut self, a: &Path) {
        // La suma de un tar comprimido esta al final, y al sacarlo no se llega hasta ella.
        let n = a.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        if [".tar.", ".tgz", ".tbz", ".txz", ".tzst"].iter().any(|e| n.contains(e)) {
            let p = self.p;
            if let Err(e) = arch::test(a, &|_| p.check()) {
                if p.check().is_ok() {
                    self.wrong(a, &format!("se conserva: {}", explain(&e)));
                }
                return;
            }
        }
        let set = arch::set(a);
        if set.iter().any(|f| crate::no_trash(f)) {
            return self.wrong(a, "se conserva, porque ahí no hay papelera");
        }
        for f in set {
            self.p.track.plan_to(Deed::Bin, &f, std::fs::metadata(&f).map_or(0, |m| m.len()));
            match to_trash(&f) {
                Ok(s) => {
                    self.steps.push(s);
                    self.p.track.end(&f, Fate::Done, "");
                }
                Err(e) => self.fail(&f, &e),
            }
        }
    }

    /// Si ha salido entero, y lo que se ha creado en `dest`.
    fn one(&mut self, a: &Path, dest: &Path) -> io::Result<(bool, PathBuf)> {
        let root = arch::enter(a).ok_or_else(|| io::Error::other("no es un comprimido"))?;
        let inside = core_remote::list(&root)?;
        if inside.is_empty() {
            return Err(io::Error::other("está vacío"));
        }
        std::fs::create_dir_all(dest)?;
        let items: Vec<PathBuf> = inside.iter().map(|i| root.join(&i.name)).collect();
        let errors = self.errors.len();
        if let [only] = &inside[..] {
            let at = dest.join(&only.name);
            if std::fs::symlink_metadata(&at).is_err() {
                self.transfer_all(Kind::Copy, &items, dest);
                self.left_out(a);
                return Ok((self.errors.len() == errors, at));
            }
        }
        let name = arch::stem(a);
        let mut into = dest.join(&name);
        for n in 2.. {
            match std::fs::create_dir(&into) {
                Ok(()) => break,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 1000 => into = dest.join(format!("{name} ({n})")),
                Err(e) => return Err(e),
            }
        }
        let before = self.steps.len();
        self.transfer_all(Kind::Copy, &items, &into);
        self.left_out(a);
        // La carpeta es nueva: para deshacerlo basta con quitarla a ella.
        self.steps.truncate(before);
        self.steps.push(Step::Created(into.clone()));
        Ok((self.errors.len() == errors, into))
    }

    /// Dice lo que lleva dentro y no puede salir.
    fn left_out(&mut self, a: &Path) {
        const MOST: usize = 50;
        let Ok(x) = arch::extras(a) else { return };
        for (n, why) in x.left().iter().take(MOST) {
            self.wrong(&a.join(n.trim_start_matches(['/', '\\'])), why);
        }
        if x.left().len() > MOST {
            self.wrong(a, &format!("y otros {} que no han salido por lo mismo", x.left().len() - MOST));
        }
    }

    /// Lee cada uno entero, sin escribir nada.
    pub(crate) fn test(&mut self, archives: &[PathBuf], d: &mut Done) {
        let mut done: Vec<PathBuf> = Vec::new();
        for (n, a) in archives.iter().enumerate() {
            let first = arch::first(a);
            if self.p.check().is_err() {
                break;
            }
            if done.contains(&first) {
                continue;
            }
            done.push(first);
            let p = self.p;
            let r = arch::size(a).and_then(|s| {
                p.total.fetch_add(s, Relaxed);
                arch::test(a, &|k| {
                    p.check()?;
                    p.done.fetch_add(k, Relaxed);
                    Ok(())
                })
            });
            match r {
                Ok(()) => d.ok += 1,
                Err(e) if arch::needs_key(&e).is_some() => {
                    d.locked = Some((a.clone(), archives[n..].to_vec()));
                    break;
                }
                Err(_) if p.check().is_err() => break,
                Err(e) => self.errors.push(format!("{}: {}", a.file_name().unwrap_or_default().to_string_lossy(), explain(&e))),
            }
        }
    }
}
