//! Comprimir lo elegido en un archivo nuevo, entero o en volumenes.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::{self, File, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use core_remote::arch;
use core_remote::pack::{pack, Entry, Format, How, What, Work, MOST};

use crate::journal::Journal;
use crate::transfer::{clean_name, cut, numbered, remove_own, temp_in, Cx};
use crate::{explain, sys, Done, Fate, Progress, Step};

pub(crate) struct Desk<'a> {
    pub p: &'a Progress,
    pub j: &'a Journal,
    pub dir: &'a Path,
    pub size: u64,
}
impl Work for Desk<'_> {
    fn tick(&self, n: u64) -> io::Result<()> {
        self.p.check()?;
        self.p.done.fetch_add(n, Relaxed);
        Ok(())
    }
    fn start(&self, e: &Entry) {
        self.p.track.start(&e.path, e.size);
    }
    fn end(&self, e: &Entry) {
        self.p.track.end(&e.path, Fate::Done, "");
    }
    fn temp(&self) -> PathBuf {
        let t = temp_in(self.dir);
        self.j.temp(&t, self.size);
        t
    }
}

#[cfg(unix)]
fn mode(m: &Metadata) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&m.permissions())
}
#[cfg(not(unix))]
fn mode(m: &Metadata) -> u32 {
    if m.is_dir() { 0o40755 } else { 0o100644 }
}

impl Cx<'_> {
    pub(crate) fn pack(&mut self, items: &[PathBuf], dir: &Path, name: &str, how: &How, check: bool, d: &mut Done) {
        let r = self.packed(items, dir, name, how, check, d);
        match r {
            Ok(made) => {
                d.select = made.first().cloned();
                if !check || self.verified(&made[0], how) {
                    d.ok = 1;
                }
            }
            Err(e) if cut(&e) => self.p.track.all(Fate::Skipped, "Se ha cancelado: no hay comprimido"),
            Err(e) => {
                let why = explain(&e);
                // Leidos o no, ninguno esta en un comprimido.
                self.p.track.all(Fate::Failed, &why);
                self.errors.push(why);
            }
        }
    }

    /// Lo recien hecho se lee entero, como si se fuera a extraer.
    fn verified(&mut self, first: &Path, how: &How) -> bool {
        let p = self.p;
        let r = (|| {
            if !how.password.is_empty() {
                arch::unlock(&arch::enter(first).ok_or(io::ErrorKind::InvalidInput)?, &how.password)?;
            }
            arch::test(first, &|k| {
                p.check()?;
                p.done.fetch_add(k, Relaxed);
                Ok(())
            })
        })();
        if let Err(e) = &r {
            if p.check().is_err() {
                self.errors.push("está hecho, pero no se ha terminado de comprobar".into());
            } else {
                self.errors.push(format!("está hecho, pero al comprobarlo no se lee bien: {}. No te fíes de él", explain(e)));
            }
        }
        r.is_ok()
    }

    fn packed(&mut self, items: &[PathBuf], dir: &Path, name: &str, how: &How, check: bool, d: &mut Done) -> io::Result<Vec<PathBuf>> {
        if core_remote::is_remote(dir) || arch::is_arch(dir) || items.iter().any(|i| core_remote::is_remote(i) || arch::is_arch(i)) {
            return Err(io::Error::other("solo se puede comprimir dentro de este equipo"));
        }
        let mut all = Vec::new();
        let mut names = HashSet::new();
        for i in items {
            // Lo que ya va dentro de otra carpeta elegida no se mete dos veces.
            if items.iter().any(|o| o != i && i.starts_with(o)) {
                continue;
            }
            let base = i.file_name().ok_or_else(|| io::Error::other("no se puede comprimir un disco entero"))?;
            // Dos con el mismo nombre, de carpetas distintas.
            let own = (1..).map(|n| if n == 1 { base.to_owned() } else { numbered(base, n, i.is_dir()) }).find(|n| names.insert(n.to_string_lossy().to_lowercase())).unwrap();
            self.gather(i, &own, "", &mut all)?;
        }
        if all.is_empty() {
            return Err(io::Error::other("no hay nada que se pueda comprimir"));
        }
        let total: u64 = all.iter().map(|e| e.size).sum();
        // Comprobarlo es leerlo todo otra vez.
        self.p.total.fetch_add(if check { total * 2 } else { total }, Relaxed);
        let volume = how.volume.filter(|_| how.format != Format::TarGz);
        if volume.is_some_and(|v| v == 0 || total / v >= MOST) {
            return Err(io::Error::other(format!("podrían salir más de {MOST} volúmenes: elige un tamaño mayor")));
        }
        fs::create_dir_all(dir)?;
        let desk = Desk { p: self.p, j: self.j, dir, size: total };
        let tmp = pack(&all, how, &desk)?;
        let r = self.p.check().and_then(|()| sys::flush(&tmp)).and_then(|()| self.name(&tmp, dir, &clean_name(name), how.ext()));
        if r.is_err() {
            tmp.iter().for_each(|t| remove_own(t));
        }
        let made = r?;
        self.steps.extend(made.iter().cloned().map(Step::Created));
        d.volumes = made.len();
        Ok(made)
    }

    /// El nombre definitivo. Nunca pisa nada: si alguno esta cogido, se numera el juego entero.
    fn name(&self, tmp: &[PathBuf], dir: &Path, name: &str, ext: &str) -> io::Result<Vec<PathBuf>> {
        for n in 1..1000 {
            let base = if n == 1 { format!("{name}{ext}") } else { format!("{name} ({n}){ext}") };
            // Si al final ha cabido en uno, va sin numero.
            let to: Vec<PathBuf> = if tmp.len() == 1 { vec![dir.join(&base)] } else { (1..=tmp.len()).map(|v| dir.join(format!("{base}.{v:03}"))).collect() };
            if [dir.join(&base), dir.join(format!("{base}.001"))].iter().chain(&to).any(|t| fs::symlink_metadata(t).is_ok()) {
                continue;
            }
            for (i, (a, b)) in tmp.iter().zip(&to).enumerate() {
                if let Err(e) = sys::rename_new(a, b) {
                    // Los que ya tenian nombre vuelven a ser temporales, y se quitan.
                    to[..i].iter().zip(tmp).for_each(|(b, a)| drop(fs::rename(b, a)));
                    return Err(e);
                }
            }
            return Ok(to);
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    pub(crate) fn gather(&mut self, path: &Path, name: &OsStr, up: &str, all: &mut Vec<Entry>) -> io::Result<()> {
        self.p.check()?;
        let m = match fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) => {
                self.fail(path, &e);
                return Ok(());
            }
        };
        let name = format!("{up}{}", name.to_string_lossy());
        let t = m.file_type();
        let what = if t.is_symlink() { What::Link } else if t.is_dir() { What::Dir } else { What::File };
        // Lo que no se pueda leer se dice ahora, y no a medio hacer.
        let odd = match what {
            What::Link if cfg!(windows) => Some("es un enlace, y se ha dejado fuera".into()),
            What::File if !t.is_file() => Some("no es un archivo normal, y se ha dejado fuera".into()),
            What::File => File::open(path).err().map(|e| format!("{}, y se ha dejado fuera", explain(&e))),
            _ => None,
        };
        let size = if what == What::File { m.len() } else { 0 };
        if what != What::Dir {
            self.p.track.plan(path, size);
        }
        if let Some(why) = odd {
            self.wrong(path, &why);
            return Ok(());
        }
        let below = format!("{name}/");
        all.push(Entry { path: path.into(), name, what, size, when: m.modified().ok(), mode: mode(&m) });
        if what == What::Dir {
            let kids = fs::read_dir(path).and_then(|d| d.collect::<Result<Vec<_>, _>>());
            match kids {
                Ok(mut kids) => {
                    kids.sort_by_key(|k| k.file_name());
                    for k in kids {
                        self.gather(&k.path(), &k.file_name(), &below, all)?;
                    }
                }
                Err(e) => self.fail(path, &e),
            }
        }
        Ok(())
    }
}
