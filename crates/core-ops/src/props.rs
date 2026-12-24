//! Lo que se cambia desde el cuadro de propiedades: permisos, atributos, datos y nombre. Y las huellas de un archivo.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use core_meta::Change;
use sha2::Digest;

use crate::sys::{self, rename_new};
use crate::transfer::{remove_own, temp_in, Cx};
use crate::undo::{protected, to_trash, Step};
use crate::{valid_name, Progress};

/// Lo que se pone y lo que se quita; lo demas se queda como este. En Linux son los permisos (`0o644`); en Windows, los atributos.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Bits {
    pub on: u32,
    pub off: u32,
}

impl Bits {
    pub fn is_empty(self) -> bool {
        self.on | self.off == 0
    }
    pub fn over(self, was: u32) -> u32 {
        was & !self.off | self.on
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Set {
    pub bits: Bits,
    /// Ademas, solo a las carpetas: el permiso de entrar.
    pub dirs: Bits,
    /// Tambien a todo lo que haya dentro.
    pub deep: bool,
    /// A cual, y que datos: de una foto y de un documento no se cambia lo mismo.
    pub meta: Vec<(PathBuf, Change)>,
    pub name: Option<String>,
}

impl Set {
    pub fn is_empty(&self) -> bool {
        self.bits.is_empty() && self.dirs.is_empty() && self.meta.is_empty() && self.name.is_none()
    }
}

/// Los permisos o atributos de ahora.
fn get(m: &fs::Metadata) -> u32 {
    #[cfg(unix)]
    return std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o7777;
    #[cfg(windows)]
    std::os::windows::fs::MetadataExt::file_attributes(m)
}

pub(crate) fn put(p: &Path, v: u32) -> io::Result<()> {
    #[cfg(unix)]
    return fs::set_permissions(p, std::os::unix::fs::PermissionsExt::from_mode(v));
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES};
        // Solo se pueden poner a mano estos: solo lectura, oculto, de sistema, por archivar, sin indizar, y fijado o no en la nube.
        let v = v & (0x1 | 0x2 | 0x4 | 0x20 | 0x2000 | 0x8_0000 | 0x10_0000);
        let v = if v == 0 { FILE_ATTRIBUTE_NORMAL } else { FILE_FLAGS_AND_ATTRIBUTES(v) };
        // SAFETY: cadena acabada en cero.
        unsafe { SetFileAttributesW(&windows::core::HSTRING::from(p), v) }.map_err(sys::to_io)
    }
}

impl Cx<'_> {
    pub fn props(&mut self, items: &[PathBuf], set: &Set) -> (usize, Option<PathBuf>) {
        self.p.total.fetch_add(items.len() as u64, Relaxed);
        let (mut ok, mut at) = (0, None);
        for i in items {
            if self.p.check().is_err() {
                break;
            }
            let before = self.errors.len();
            match self.props_one(i, set) {
                Ok(p) => {
                    at = Some(p);
                    ok += usize::from(self.errors.len() == before);
                }
                Err(e) => self.fail(i, &e),
            }
            self.p.done.fetch_add(1, Relaxed);
        }
        (ok, at.filter(|_| items.len() == 1))
    }

    fn props_one(&mut self, p: &Path, set: &Set) -> io::Result<PathBuf> {
        if core_remote::is_remote(p) {
            return Err(io::Error::other("en otro equipo o en un comprimido no se puede cambiar"));
        }
        // Los datos antes que los permisos: podrian quitar el de escribir.
        if let Some((_, c)) = set.meta.iter().find(|m| m.0 == p) {
            self.rewrite(p, c)?;
        }
        if !(set.bits.is_empty() && set.dirs.is_empty()) {
            if set.deep && protected(p) {
                return Err(io::Error::other("es una carpeta principal del sistema: DOCFiles no cambia todo lo que lleva dentro"));
            }
            self.mode(p, set.bits, set.dirs, set.deep)?;
        }
        let Some(name) = &set.name else { return Ok(p.into()) };
        valid_name(name).map_err(io::Error::other)?;
        let to = p.with_file_name(name);
        rename_new(p, &to)?;
        self.steps.push(Step::Moved { from: p.into(), to: to.clone() });
        Ok(to)
    }

    fn mode(&mut self, p: &Path, bits: Bits, dirs: Bits, deep: bool) -> io::Result<()> {
        let m = fs::metadata(p)?;
        let was = get(&m);
        let new = if m.is_dir() { dirs.over(bits.over(was)) } else { bits.over(was) };
        // Por dentro, con los permisos de antes y los nuevos a la vez: si no, al quitar el de entrar ya no se podria seguir.
        let inside = deep && m.is_dir();
        let open = if inside && cfg!(unix) { was | new } else { new };
        if open != was {
            put(p, open)?;
        }
        if new != was {
            self.steps.push(Step::Mode { path: p.into(), was });
        }
        if inside {
            match fs::read_dir(p) {
                Err(e) => self.fail(p, &e),
                Ok(list) => {
                    for e in list.flatten() {
                        self.p.check()?;
                        let path = e.path();
                        // Un enlace no tiene permisos suyos, y lo que hay al otro lado no es de esta carpeta.
                        let Ok(t) = e.file_type() else { continue };
                        if t.is_symlink() || !(t.is_dir() || t.is_file()) {
                            continue;
                        }
                        // Poder entrar en una carpeta no es lo mismo que poder ejecutar un archivo: eso, cada uno el suyo.
                        let b = if cfg!(unix) && t.is_file() { Bits { on: bits.on & 0o666, off: bits.off & 0o666 } } else { bits };
                        match self.mode(&path, b, dirs, true) {
                            Err(e) if crate::transfer::cut(&e) => return Err(e),
                            Err(e) => self.fail(&path, &e),
                            Ok(()) => {}
                        }
                    }
                }
            }
        }
        if open != new { put(p, new) } else { Ok(()) }
    }

    /// El archivo nuevo se escribe entero al lado; el de antes va a la papelera, para poder deshacerlo.
    fn rewrite(&mut self, p: &Path, c: &Change) -> io::Result<()> {
        // Por un enlace se cambia el archivo, no el enlace.
        let p = &fs::canonicalize(p)?;
        let m = fs::metadata(p)?;
        if !m.is_file() {
            return Err(io::Error::other("no es un archivo"));
        }
        if m.permissions().readonly() {
            return Err(io::Error::other("es de solo lectura"));
        }
        #[cfg(target_os = "linux")]
        // SAFETY: solo pregunta quien somos.
        if std::os::unix::fs::MetadataExt::uid(&m) != unsafe { libc::geteuid() } {
            return Err(io::Error::other("es de otro usuario"));
        }
        let Some(new) = core_meta::change(p, c)? else { return Ok(()) };
        let dir = p.parent().ok_or(io::ErrorKind::NotFound)?;
        let tmp = temp_in(dir);
        let write = || -> io::Result<()> {
            // Una copia del de antes, para conservar permisos, etiquetas y demas, con otro contenido.
            sys::copy_file(p, &tmp, &Progress::default())?;
            let mut f = fs::File::options().write(true).truncate(true).open(&tmp)?;
            io::Write::write_all(&mut f, &new)?;
            f.sync_all()?;
            drop(f);
            if fs::read(&tmp)? != new {
                return Err(io::Error::other("no se ha escrito bien, y se ha dejado como estaba"));
            }
            Ok(())
        };
        let r = write().and_then(|()| {
            let now = fs::metadata(p)?;
            if now.len() != m.len() || now.modified().ok() != m.modified().ok() {
                return Err(io::Error::other("otro programa lo acaba de cambiar"));
            }
            to_trash(p)
        });
        let s = r.inspect_err(|_| remove_own(&tmp))?;
        self.steps.push(s);
        if let Err(e) = rename_new(&tmp, p) {
            return Err(io::Error::other(format!("{}; el de antes está en la papelera, y el nuevo se llama {}", crate::explain(&e), tmp.display())));
        }
        self.steps.push(Step::Created(p.into()));
        Ok(())
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Sums {
    pub md5: String,
    pub sha1: String,
    pub sha256: String,
    pub blake3: String,
}

impl Sums {
    /// Cual de ellas es la que se ha pegado. Se admite con espacios, guiones, el nombre del archivo detras o «sha256:» delante.
    pub fn matches(&self, text: &str) -> Option<&'static str> {
        let t = text.trim().to_lowercase();
        let t = t.split_once(':').filter(|x| ["md5", "sha1", "sha-1", "sha256", "sha-256", "blake3"].contains(&x.0.trim())).map_or(t.as_str(), |x| x.1).trim();
        let first = t.split_whitespace().next().unwrap_or("");
        let whole: String = t.chars().filter(|c| !c.is_whitespace() && *c != '-' && *c != ':').collect();
        [("MD5", &self.md5), ("SHA-1", &self.sha1), ("SHA-256", &self.sha256), ("BLAKE3", &self.blake3)].into_iter().find(|s| !s.1.is_empty() && (first == s.1 || whole == *s.1)).map(|s| s.0)
    }
}

/// Todas de una pasada.
pub fn sums(f: &Path, p: &Progress) -> io::Result<Sums> {
    let (mut a, mut b, mut c, mut d) = (md5::Md5::new(), sha1::Sha1::new(), sha2::Sha256::new(), blake3::Hasher::new());
    let mut add = |x: &[u8]| {
        p.check()?;
        a.update(x);
        b.update(x);
        c.update(x);
        d.update(x);
        p.done.fetch_add(x.len() as u64, Relaxed);
        Ok(())
    };
    if core_remote::is_remote(f) {
        core_remote::get(f, 0, &mut add)?;
    } else {
        let mut r = fs::File::open(f)?;
        let mut buf = vec![0; 1 << 20];
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            add(&buf[..n])?;
        }
    }
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    Ok(Sums { md5: hex(&a.finalize()), sha1: hex(&b.finalize()), sha256: hex(&c.finalize()), blake3: d.finalize().to_hex().to_string() })
}
