//! Diario: cada trabajo largo tiene un archivo mientras dura. Si el programa se corta, al volver se sabe que quedo a medias y se
//! retiran sus temporales. El archivo esta bloqueado mientras el trabajo vive, asi otra ventana de DOCFiles no lo confunde con uno roto.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Delante de la ruta de uno pequeño.
const SMALL: char = '~';

pub struct Journal(Option<(Mutex<File>, PathBuf)>);

/// Por debajo de esto no se espera a que lo apuntado llegue al disco: costaria mas que copiarlo.
const BIG: u64 = 8 << 20;
/// De los pequeños solo pueden haber quedado a medias los ultimos: uno por cada hilo.
const LAST: usize = 32;

impl Journal {
    pub fn none() -> Self {
        Self(None)
    }
    pub fn start(dir: Option<&Path>, id: u64, title: &str) -> Self {
        let open = || {
            let d = dir?.join("trabajos");
            fs::create_dir_all(&d).ok()?;
            let p = d.join(format!("{}-{id}.txt", std::process::id()));
            let mut f = File::options().read(true).write(true).create(true).truncate(true).open(&p).ok()?;
            f.try_lock().ok()?;
            writeln!(f, "{title}").ok()?;
            f.sync_data().ok()?;
            Some((Mutex::new(f), p))
        };
        Self(open())
    }
    pub fn temp(&self, p: &Path, size: u64) {
        let Some((f, _)) = &self.0 else { return };
        let mut f = f.lock().unwrap();
        if size >= BIG {
            let _ = writeln!(f, "{}", p.display()).and_then(|()| f.sync_data());
        } else {
            let _ = writeln!(f, "{SMALL}{}", p.display());
        }
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        if let Some((f, p)) = self.0.take() {
            drop(f);
            let _ = fs::remove_file(p);
        }
    }
}

/// Un temporal nuestro, por su nombre. Es la unica cosa que se borra sin que nadie lo pida.
pub fn is_temp(p: &Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(".docfiles-") && n.ends_with(".part"))
}

/// Los trabajos que se cortaron la ultima vez. Retira sus temporales y sus apuntes.
pub fn orphans(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir.join("trabajos")).into_iter().flatten().flatten() {
        let Ok(mut f) = File::options().read(true).write(true).open(e.path()) else { continue };
        if f.try_lock().is_err() {
            continue;
        }
        let mut s = String::new();
        if f.read_to_string(&mut s).is_err() {
            continue;
        }
        let mut l = s.lines();
        if let Some(t) = l.next().filter(|t| !t.is_empty()) {
            out.push(t.to_string());
        }
        let (small, big): (Vec<&str>, Vec<&str>) = l.partition(|l| l.starts_with(SMALL));
        let small = small.iter().rev().take(LAST).map(|l| &l[SMALL.len_utf8()..]);
        let (far, near): (Vec<&Path>, Vec<&Path>) = big.into_iter().chain(small).map(Path::new).filter(|p| is_temp(p)).partition(|p| core_remote::is_remote(p));
        if !far.is_empty() {
            let far: Vec<PathBuf> = far.into_iter().map(Path::to_path_buf).collect();
            std::thread::spawn(move || far.iter().for_each(|p| drop(core_remote::remove(p, false))));
        }
        for p in near {
            crate::sys::writable(p);
            let _ = fs::remove_file(p);
        }
        drop(f);
        let _ = fs::remove_file(e.path());
    }
    out
}
