//! Añadir a un comprimido que ya existe. Se hace otro al lado, se lee entero, y solo entonces ocupa el sitio del de antes, que va a la papelera.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use core_remote::arch;
use core_remote::pack::{self, Entry, Format, Level, What};

use crate::pack::Desk;
use crate::sys::{self, rename_new};
use crate::transfer::{cut, numbered, remove_own, Cx};
use crate::undo::{put_back, to_trash};
use crate::{explain, Choice, Conflict, Fate, Kind, Step};

/// En Windows «A» y «a» son el mismo.
fn key(n: &str) -> String {
    if cfg!(windows) { n.to_lowercase() } else { n.into() }
}

fn other(s: &str) -> io::Error {
    io::Error::other(s.to_string())
}

impl Cx<'_> {
    /// Mete `items` en `dest`, que es de dentro de un comprimido. Siempre copia. Lo que ya tenga alli otro con su nombre se aparta para preguntar.
    pub(crate) fn insert(&mut self, items: &[PathBuf], dest: &Path) -> usize {
        let Some((file, inner)) = arch::split(dest) else { return 0 };
        let mut all = Vec::new();
        let r = self.ready(&file).and_then(|have| {
            let have: HashSet<String> = have.keys().map(|k| key(k)).collect();
            if !inner.is_empty() && !have.contains(&key(&inner)) {
                return Err(other("esa carpeta ya no está en el comprimido"));
            }
            let up = if inner.is_empty() { String::new() } else { format!("{inner}/") };
            let mut ok = 0;
            let mut names = HashSet::new();
            for i in items {
                // Lo que ya va dentro de otra carpeta elegida no se mete dos veces.
                if items.iter().any(|o| o != i && i.starts_with(o)) {
                    continue;
                }
                let before = (self.errors.len(), self.conflicts.len());
                if let Err(e) = self.fits(i, &file) {
                    self.fail(i, &e);
                    continue;
                }
                let base = i.file_name().unwrap_or_default();
                // Dos con el mismo nombre, de carpetas distintas.
                let own = (1..).map(|n| if n == 1 { base.to_owned() } else { numbered(base, n, i.is_dir()) }).find(|n| names.insert(key(&n.to_string_lossy()))).unwrap();
                let from = all.len();
                self.gather(i, &own, &up, &mut all)?;
                self.apart(&have, &file, &mut all, from);
                ok += usize::from((self.errors.len(), self.conflicts.len()) == before);
            }
            Ok(ok)
        });
        self.close_insert(&file, &inner, r, &HashSet::new(), all)
    }

    /// Lo decidido con los nombres repetidos.
    pub(crate) fn insert_chosen(&mut self, list: &[(Conflict, Choice)]) -> usize {
        let mut files: Vec<PathBuf> = Vec::new();
        for (f, _) in list.iter().filter_map(|(c, _)| arch::split(&c.dst)) {
            if !files.contains(&f) {
                files.push(f);
            }
        }
        let mut ok = 0;
        for file in files {
            if self.p.check().is_err() {
                break;
            }
            let mut all = Vec::new();
            let mut drop = HashSet::new();
            let r = self.ready(&file).and_then(|have| {
                let mut taken: HashSet<String> = have.keys().map(|k| key(k)).collect();
                let mut ok = 0;
                for (c, h) in list {
                    let Some((_, inner)) = arch::split(&c.dst).filter(|x| x.0 == file) else { continue };
                    let skip = |cx: &Self, why: &str| cx.p.track.close_all(&c.src, Fate::Skipped, why);
                    if *h == Choice::Skip {
                        skip(self, "Se ha dejado el que había");
                        continue;
                    }
                    if let Err(e) = self.fits(&c.src, &file) {
                        self.fail(&c.src, &e);
                        continue;
                    }
                    let (up, name) = inner.rsplit_once('/').map_or((String::new(), &*inner), |(u, n)| (format!("{u}/"), n));
                    let mut name = std::ffi::OsString::from(name);
                    let there = taken.contains(&key(&inner));
                    let dir = c.src.is_dir();
                    match h {
                        Choice::KeepBoth if there => {
                            name = (2..).map(|n| numbered(&name, n, dir)).find(|n| !taken.contains(&key(&format!("{up}{}", n.to_string_lossy())))).unwrap();
                        }
                        // El ZIP guarda la hora de dos en dos segundos.
                        Choice::Newer if there && !newer(&c.src, &c.dst) => {
                            skip(self, "El que había no es más antiguo");
                            continue;
                        }
                        _ => {}
                    }
                    let before = self.errors.len();
                    let from = all.len();
                    self.gather(&c.src, &name, &up, &mut all)?;
                    // El de antes solo se quita si el nuevo se ha podido leer. Con el nombre que tenga alli, que en Windows puede ser con otras mayusculas.
                    if there && *h != Choice::KeepBoth && all.len() > from {
                        drop.extend(have.keys().filter(|k| key(k) == key(&inner)).cloned());
                    }
                    taken.extend(all[from..].iter().map(|e| key(&e.name)));
                    ok += usize::from(self.errors.len() == before);
                }
                Ok(ok)
            });
            ok += self.close_insert(&file, "", r, &drop, all);
        }
        ok
    }

    /// Lo que lleva ahora el comprimido, si se le puede añadir.
    fn ready(&mut self, file: &Path) -> io::Result<HashMap<String, u64>> {
        if core_remote::is_remote(file) {
            return Err(other("está en un servidor: cópialo antes a tu equipo"));
        }
        if fs::metadata(file)?.permissions().readonly() {
            return Err(other("es de solo lectura"));
        }
        let have = arch::files(file)?;
        pack::kind(file)?;
        Ok(have)
    }

    fn fits(&self, src: &Path, file: &Path) -> io::Result<()> {
        if core_remote::is_remote(src) || arch::is_arch(src) {
            return Err(other("solo se puede añadir lo que está en tu equipo: cópialo antes a una carpeta"));
        }
        if src.file_name().is_none() {
            return Err(other("no se puede añadir un disco entero"));
        }
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.into());
        if !fs::symlink_metadata(src)?.is_symlink() && real(file).starts_with(real(src)) {
            return Err(other("un comprimido no cabe dentro de sí mismo"));
        }
        Ok(())
    }

    /// Quita de `all`, desde `from`, lo que ya esta en el comprimido: las carpetas se juntan, y por lo demas se preguntara.
    fn apart(&mut self, have: &HashSet<String>, file: &Path, all: &mut Vec<Entry>, from: usize) {
        let Some(root) = arch::enter(file) else { return };
        let mut out: Option<String> = None;
        for e in all.split_off(from) {
            if out.as_ref().is_some_and(|o| e.name.starts_with(o)) {
                continue;
            }
            if !have.contains(&key(&e.name)) {
                all.push(e);
                continue;
            }
            let dst = root.join(&e.name);
            if e.what == What::Dir {
                if core_remote::stat(&dst).is_ok_and(|i| i.dir) {
                    continue;
                }
                // Una carpeta con el nombre de un archivo: se pregunta por ella entera.
                out = Some(format!("{}/", e.name));
            }
            self.clash(Kind::Copy, &e.path, dst);
        }
    }

    /// Lo escribe y cuenta como ha ido. `r`: cuantos de los pedidos iban a entrar.
    fn close_insert(&mut self, file: &Path, inner: &str, r: io::Result<usize>, drop: &HashSet<String>, all: Vec<Entry>) -> usize {
        let r = r.and_then(|ok| if all.is_empty() { Ok(ok) } else { self.swap(file, drop, &all).map(|()| ok) });
        match r {
            Ok(ok) => {
                if !all.is_empty() {
                    if let Some(root) = arch::enter(file) {
                        self.touched.insert(root.join(inner));
                    }
                }
                ok
            }
            Err(e) => {
                // No ha entrado nada: tampoco hay nada que decidir.
                self.conflicts.clear();
                self.p.asks.store(false, Relaxed);
                if arch::needs_key(&e).is_some() {
                    self.locked = Some(file.into());
                    self.p.track.all(Fate::Skipped, "Falta la contraseña");
                } else if cut(&e) {
                    self.p.track.all(Fate::Skipped, "Se ha cancelado: el comprimido sigue como estaba");
                } else {
                    let why = format!("{}. El comprimido sigue como estaba", explain(&e));
                    self.p.track.all(Fate::Failed, &why);
                    self.wrong(file, &why);
                }
                0
            }
        }
    }

    fn swap(&mut self, file: &Path, drop: &HashSet<String>, all: &[Entry]) -> io::Result<()> {
        self.p.check()?;
        // Si es un enlace, el que cambia es el de verdad.
        let real = file.canonicalize()?;
        #[cfg(windows)]
        let real = if fs::symlink_metadata(file)?.is_symlink() { real } else { file.to_path_buf() };
        let was = fs::metadata(&real)?;
        let how = pack::kind(file)?;
        let mut want: HashMap<String, u64> = arch::files(file)?;
        want.retain(|n, _| !drop.contains(n) && !n.match_indices('/').any(|(i, _)| drop.contains(&n[..i])));
        let (old, new): (u64, u64) = (want.values().sum(), all.iter().map(|e| e.size).sum());
        // Copiar lo de antes, meter lo nuevo, y leerlo todo para comprobarlo.
        let copy = if how.format == Format::TarGz && how.level != Level::Store { old } else { was.len() };
        self.p.total.fetch_add(copy + new + old + new, Relaxed);
        let dir = real.parent().unwrap_or(Path::new("/"));
        let desk = Desk { p: self.p, j: self.j, dir, size: was.len() + new };
        let tmp = pack::add(&real, drop, all, &how, &desk)?;
        self.put(file, &real, &tmp, &was, want, all).inspect_err(|_| {
            if fs::symlink_metadata(&tmp).is_ok() {
                remove_own(&tmp);
            }
        })
    }

    fn put(&mut self, file: &Path, real: &Path, tmp: &Path, was: &fs::Metadata, mut want: HashMap<String, u64>, all: &[Entry]) -> io::Result<()> {
        let p = self.p;
        let got = arch::proof(tmp, file, &|n| {
            p.check()?;
            p.done.fetch_add(n, Relaxed);
            Ok(())
        });
        let got = got.map_err(|e| if cut(&e) || p.check().is_err() { io::ErrorKind::Interrupted.into() } else { other(&format!("al comprobar el nuevo no se lee bien: {}", explain(&e))) })?;
        // Tiene que estar todo lo de antes y todo lo nuevo, con lo que mide. De los enlaces, unos formatos lo dicen y otros no.
        want.extend(all.iter().filter(|e| e.what != What::Link).map(|e| (e.name.clone(), e.size)));
        if let Some((n, _)) = want.iter().find(|(n, s)| got.get(*n) != Some(s)) {
            return Err(other(&format!("al comprobar el nuevo falta «{n}»")));
        }
        sys::flush(&[tmp.to_path_buf()])?;
        #[cfg(target_os = "linux")]
        sys::copy_dir_xattrs(real, tmp);
        fs::set_permissions(tmp, was.permissions())?;
        p.check()?;
        let now = fs::metadata(real)?;
        if now.len() != was.len() || now.modified().ok() != was.modified().ok() {
            return Err(other("otro programa lo ha cambiado mientras tanto"));
        }
        match to_trash(real) {
            Ok(s) => {
                if let Err(e) = rename_new(tmp, real) {
                    let _ = put_back(&s);
                    return Err(e);
                }
                self.steps.extend([s, Step::Created(real.into())]);
            }
            // Un disco sin papelera: se cambia uno por otro de una vez, y no hay vuelta atras.
            Err(_) => {
                fs::rename(tmp, real)?;
                self.lasting = true;
            }
        }
        Ok(())
    }
}

fn newer(src: &Path, dst: &Path) -> bool {
    let (a, b) = (fs::symlink_metadata(src).and_then(|m| m.modified()), core_remote::stat(dst).ok().and_then(|i| i.modified));
    match (a, b) {
        (Ok(a), Some(b)) => a > b + std::time::Duration::from_secs(2),
        (Ok(_), None) => true,
        _ => false,
    }
}
