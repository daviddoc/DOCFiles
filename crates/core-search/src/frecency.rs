//! Lo que mas se visita y mas recientemente, al estilo de zoxide. Se guarda en un texto que se puede leer y borrar.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use core_vfs::plain;

use crate::fuzzy;

#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    pub path: PathBuf,
    pub dir: bool,
    count: f32,
    last: u64,
}

pub struct Frecency {
    items: Vec<Visit>,
    file: Option<PathBuf>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Visit {
    fn weight(&self, now: u64) -> f32 {
        self.count
            * match now.saturating_sub(self.last) {
                0..=3_600 => 4.0,
                3_601..=86_400 => 2.0,
                86_401..=604_800 => 0.5,
                _ => 0.25,
            }
    }
}

impl Frecency {
    pub fn load(file: Option<PathBuf>) -> Self {
        let text = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        let items = text
            .lines()
            .filter_map(|l| {
                let mut p = l.splitn(4, '\t');
                Some(Visit { count: p.next()?.parse().ok().filter(|c: &f32| c.is_finite())?, last: p.next()?.parse().ok()?, dir: p.next()? == "d", path: p.next()?.into() })
            })
            .collect();
        Self { items, file }
    }

    pub fn visit(&mut self, path: &Path, dir: bool) {
        self.visit_at(path, dir, now());
        self.save();
    }

    fn visit_at(&mut self, path: &Path, dir: bool, at: u64) {
        // Un salto de linea en el nombre romperia el archivo; un nombre que no es texto no se podria leer de vuelta.
        if path.to_str().is_none_or(|s| s.contains(['\n', '\r'])) {
            return;
        }
        match self.items.iter_mut().find(|v| v.path == path) {
            Some(v) => (v.count, v.last, v.dir) = (v.count + 1.0, at, dir),
            None => self.items.push(Visit { path: path.into(), dir, count: 1.0, last: at }),
        }
        // Lo antiguo se va olvidando.
        if self.items.iter().map(|v| v.count).sum::<f32>() > 2_000.0 {
            self.items.iter_mut().for_each(|v| v.count *= 0.9);
            self.items.retain(|v| v.count >= 0.5);
        }
        if self.items.len() > 1_000 {
            self.items.sort_by(|a, b| b.weight(at).total_cmp(&a.weight(at)));
            self.items.truncate(800);
        }
    }

    pub fn forget(&mut self, path: &Path) {
        self.items.retain(|v| v.path != path);
        self.save();
    }

    /// Lo ultimo visitado: carpetas, o archivos.
    pub fn recent(&self, dir: bool, n: usize) -> Vec<&Path> {
        let mut v: Vec<&Visit> = self.items.iter().filter(|v| v.dir == dir).collect();
        v.sort_by_key(|v| std::cmp::Reverse(v.last));
        v.into_iter().take(n).map(|v| v.path.as_path()).collect()
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.save();
    }

    /// Lo que se visite desde ahora no se apunta.
    pub fn read_only(&mut self) {
        self.file = None;
    }

    fn save(&self) {
        let Some(f) = &self.file else { return };
        let mut s = String::new();
        for v in &self.items {
            s += &format!("{:.2}\t{}\t{}\t{}\n", v.count, v.last, if v.dir { 'd' } else { 'f' }, v.path.display());
        }
        let tmp = f.with_extension("tmp");
        let _ = std::fs::File::create(&tmp).and_then(|mut t| t.write_all(s.as_bytes())).and_then(|()| std::fs::rename(&tmp, f));
    }

    /// Lo que mejor responde a `query` (con una barra al final, solo carpetas), con `more` (favoritos, lugares) entre lo visitado. Sin texto, lo mas frecuente.
    pub fn find(&self, query: &str, more: &[PathBuf]) -> Vec<Visit> {
        let (only, query) = crate::folders(query);
        let (now, q) = (now(), plain(query));
        let extra = more.iter().filter(|p| !self.items.iter().any(|v| v.path == **p)).map(|p| Visit { path: p.clone(), dir: true, count: 0.0, last: 0 });
        let mut v: Vec<(f32, Visit)> = self
            .items
            .iter()
            .cloned()
            .chain(extra)
            .filter(|v| v.dir || !only)
            .filter_map(|v| {
                let mut s = v.weight(now);
                if !q.trim().is_empty() {
                    let name = v.path.file_name().map_or(String::new(), |n| plain(&n.to_string_lossy()));
                    let full = plain(&v.path.to_string_lossy());
                    // Que coincida el propio nombre vale mas que una carpeta de mas arriba.
                    let m = fuzzy(&q, &name).map(|s| s + 20).max(fuzzy(&q, &full))?;
                    s = m as f32 + (1.0 + s).ln() * 3.0;
                }
                Some((s, v))
            })
            .collect();
        v.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.path.as_os_str().len().cmp(&b.1.path.as_os_str().len())));
        v.into_iter().map(|x| x.1).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_frecuente_y_reciente_primero() {
        let f = std::env::temp_dir().join(format!("frec-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&f);
        let mut r = Frecency::load(Some(f.clone()));
        let t = now();
        for _ in 0..5 {
            r.visit_at(Path::new("/a/viejo"), true, t - 2_000_000);
        }
        r.visit_at(Path::new("/a/proyecto año"), true, t - 60);
        r.visit(Path::new("/a/nota.md"), false);
        r.visit(Path::new("/a/nota.md"), false);
        let names = |v: Vec<Visit>| v.iter().map(|v| v.path.display().to_string()).collect::<Vec<_>>();
        // Se lee de vuelta lo guardado.
        let r = Frecency::load(Some(f.clone()));
        assert_eq!(names(r.find("", &["/fav".into()])), ["/a/nota.md", "/a/proyecto año", "/a/viejo", "/fav"]);
        assert_eq!(names(r.find("ano", &[]))[0], "/a/proyecto año");
        assert!(!r.find("nota", &[])[0].dir);
        let mut r = r;
        r.forget(Path::new("/a/nota.md"));
        assert_eq!(Frecency::load(Some(f.clone())).find("nota", &[]), []);
        std::fs::write(&f, "basura\n1\t2\nNaN\t1\td\t/x\n").unwrap();
        assert_eq!(Frecency::load(Some(f.clone())).find("", &[]), []);
        std::fs::remove_file(f).unwrap();
    }
    #[test]
    fn no_crece_sin_limite() {
        let mut r = Frecency::load(None);
        for i in 0..5_000 {
            r.visit_at(Path::new(&format!("/c/{i}")), true, 1_000 + i);
        }
        assert!(r.items.len() <= 1_000);
        assert!(r.items.iter().any(|v| v.path == Path::new("/c/4999")));
    }
}
