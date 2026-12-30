//! Carpetas de otros equipos: SMB, FTP y FTP cifrado. Una ruta de red es una ruta corriente que empieza por `smb://`, `ftp://` o `ftps://`,
//! asi que pestañas, favoritos y sesion la tratan como a las demas. En Windows, SMB lo lleva el propio sistema (`\\equipo\carpeta`).
//!
//! Todo se llama desde hilos de trabajo: un servidor apagado puede tardar segundos en no contestar.

mod addr;
pub mod arch;
#[cfg(target_os = "linux")]
pub mod bus;
mod cache;
mod ftp;
pub mod guard;
pub mod near;
pub mod pack;
pub mod phone;
mod pool;
mod secret;
#[cfg(target_os = "linux")]
mod smb;
#[cfg(windows)]
pub mod unc;
#[cfg(target_os = "linux")]
pub mod web;

use std::fmt;
use std::io;
use std::path::Path;
use std::time::SystemTime;

pub use addr::{base, clean, is_remote, is_unc, on_net, spot, uri, up, Addr, Scheme};
pub use ftp::answers;
pub use cache::{desk, fetch, leave, sweep, tray};
pub use pool::{forget, init, keep, login, reset, trust};

/// Una cosa dentro de una carpeta del servidor.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub dir: bool,
    pub link: bool,
    pub hidden: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// Recibe trozos de un archivo; un error suyo corta la transferencia.
pub type Sink<'a> = dyn FnMut(&[u8]) -> io::Result<()> + 'a;
/// Da trozos de un archivo; cero es el final.
pub type Feed<'a> = dyn FnMut(&mut [u8]) -> io::Result<usize> + 'a;

/// Una conexion abierta. Las rutas empiezan por `/`; la raiz es la cadena vacia.
pub(crate) trait Server: Send {
    fn alive(&mut self) -> bool;
    fn list(&mut self, path: &str) -> io::Result<Vec<Item>>;
    fn get(&mut self, path: &str, from: u64, sink: &mut Sink) -> io::Result<()>;
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    /// Un trozo suelto, sin gastar la conexion en ello. `None`: no sabe, y hay que leer seguido con `get`.
    fn piece(&mut self, _path: &str, _from: u64, _len: u64) -> Option<io::Result<Vec<u8>>> {
        None
    }
    /// Escribe el archivo entero, este o no. `sync`: que el servidor lo pase al disco antes de contestar, si sabe hacerlo.
    fn put(&mut self, path: &str, feed: &mut Feed, modified: Option<SystemTime>, sync: bool) -> io::Result<()>;
    /// La fecha exacta, si la de la lista no lo es.
    fn modified(&mut self, _: &str) -> Option<SystemTime> {
        None
    }
    fn mkdir(&mut self, path: &str) -> io::Result<()>;
    fn rmdir(&mut self, path: &str) -> io::Result<()>;
    fn remove(&mut self, path: &str, link: bool) -> io::Result<()>;
    /// `replace`: aunque haya otro archivo con ese nombre.
    fn rename(&mut self, from: &str, to: &str, replace: bool) -> io::Result<()>;
}

/// El servidor pide que alguien se identifique.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Login {
    /// Ya se dio un usuario, y no vale.
    pub wrong: bool,
}
impl fmt::Display for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.wrong { "usuario o contraseña incorrectos" } else { "hace falta usuario y contraseña" })
    }
}
impl std::error::Error for Login {}

/// El certificado de un FTP cifrado que nadie ha dado por bueno todavia.
#[derive(Debug, Clone, PartialEq)]
pub struct Cert {
    pub print: String,
    /// Se acepto uno antes, y ahora es otro.
    pub changed: bool,
}
impl fmt::Display for Cert {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.changed { "el certificado del servidor ha cambiado" } else { "falta dar por bueno el certificado del servidor" })
    }
}
impl std::error::Error for Cert {}

pub(crate) fn need(wrong: bool) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, Login { wrong })
}
pub fn needs_login(e: &io::Error) -> Option<Login> {
    e.get_ref()?.downcast_ref::<Login>().copied()
}
pub fn needs_trust(e: &io::Error) -> Option<Cert> {
    e.get_ref()?.downcast_ref::<Cert>().cloned()
}

/// La conexion se ha cortado: repetirlo con otra puede salir bien.
pub fn broken(e: &io::Error) -> bool {
    use io::ErrorKind::*;
    matches!(e.kind(), ConnectionReset | ConnectionAborted | ConnectionRefused | BrokenPipe | NotConnected | TimedOut | WouldBlock | UnexpectedEof | HostUnreachable | NetworkUnreachable | NetworkDown)
}

pub const READ_ONLY: &str = "Dentro de un comprimido solo se puede mirar, copiar y, si es ZIP, 7Z, TAR o TAR.GZ, añadir";

fn at(p: &Path) -> io::Result<Addr> {
    // Leer ya se ha atendido antes de llegar aqui.
    if arch::is_arch(p) {
        return Err(io::Error::new(io::ErrorKind::ReadOnlyFilesystem, READ_ONLY));
    }
    Addr::parse(p).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "la dirección no es válida"))
}

/// Un nombre que mande el servidor, o que venga en un archivo comprimido, no puede sacar nada de su carpeta. En Windows, `..\x` sube y
/// `C:x` va a otro disco.
fn sane(n: &str) -> bool {
    let b = n.as_bytes();
    let out = cfg!(windows) && (n.contains('\\') || b.get(1) == Some(&b':') && b[0].is_ascii_alphabetic());
    !n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\0']) && !out
}

/// Mas carpetas que estas, una dentro de otra, no las tiene nadie: es un servidor o un archivo hecho para no acabar nunca.
pub const DEEP: usize = 256;
pub(crate) fn too_deep() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("tiene más de {DEEP} carpetas una dentro de otra"))
}

pub fn list(p: &Path) -> io::Result<Vec<Item>> {
    list_until(p, &|| false)
}
/// `old`: ya no hace falta. Solo se mira donde leer una carpeta puede ser muy largo.
pub fn list_until(p: &Path, old: &dyn Fn() -> bool) -> io::Result<Vec<Item>> {
    if arch::is_arch(p) {
        return arch::list(p);
    }
    let a = at(p)?;
    if a.path.matches('/').count() > DEEP {
        return Err(too_deep());
    }
    let mut v = if a.scheme == Scheme::Mtp { phone::list(&a, &mut || if old() { Err(io::ErrorKind::Interrupted.into()) } else { Ok(()) })? } else { pool::with(&a, true, |s| s.list(&a.path))? };
    v.retain(|i| sane(&i.name));
    Ok(v)
}

/// Lo que se sabe de una ruta. La raiz de un servidor es siempre una carpeta.
pub fn stat(p: &Path) -> io::Result<Item> {
    if arch::is_arch(p) {
        return arch::stat(p);
    }
    let a = at(p)?;
    let (up, name) = a.path.rsplit_once('/').unwrap_or(("", ""));
    let dir = |name: &str| Item { name: name.into(), dir: true, link: false, hidden: false, size: 0, modified: None };
    if a.scheme == Scheme::Mtp {
        if name.is_empty() {
            return phone::list(&a, &mut || Ok(())).map(|_| dir(&a.host));
        }
        return phone::list(&Addr { path: up.into(), ..a.clone() }, &mut || Ok(()))?.into_iter().find(|i| i.name == name).ok_or_else(|| io::ErrorKind::NotFound.into());
    }
    if name.is_empty() {
        pool::with(&a, true, |s| s.list(""))?;
        return Ok(dir(&a.host));
    }
    let found = pool::with(&a, true, |s| s.list(up)).map(|v| v.into_iter().find(|i| i.name == name));
    match found {
        Ok(Some(i)) => Ok(i),
        Err(e) if needs_login(&e).is_some() || needs_trust(&e).is_some() || broken(&e) => Err(e),
        // La de encima no se puede leer, o esconde lo que tiene: puede ser una carpeta y estar ahi.
        _ => pool::with(&a, true, |s| s.list(&a.path)).map(|_| dir(name)).map_err(|e| if needs_login(&e).is_some() || broken(&e) { e } else { io::ErrorKind::NotFound.into() }),
    }
}

pub fn get(p: &Path, from: u64, sink: &mut Sink) -> io::Result<()> {
    if arch::is_arch(p) {
        return arch::get(p, from, sink);
    }
    let a = at(p)?;
    if a.scheme == Scheme::Mtp {
        return phone::get(&a, from, sink);
    }
    pool::with(&a, false, |s| s.get(&a.path, from, sink))
}
/// Manda a un telefono un archivo de aqui sin leerlo nosotros. `tick`: los octetos que van llegando.
pub fn send(p: &Path, src: &std::fs::File, tick: &mut dyn FnMut(u64) -> io::Result<()>) -> io::Result<()> {
    phone::send(&at(p)?, src, tick)
}
/// La fecha de un archivo ya listado, con toda la precision que tenga el servidor.
pub fn modified(p: &Path, i: &Item) -> Option<SystemTime> {
    let Some(a) = at(p).ok().filter(|a| a.scheme != Scheme::Mtp) else { return i.modified };
    pool::with(&a, true, |s| Ok(s.modified(&a.path))).ok().flatten().or(i.modified)
}
pub fn put(p: &Path, feed: &mut Feed, modified: Option<SystemTime>, sync: bool) -> io::Result<()> {
    let a = at(p)?;
    if a.scheme == Scheme::Mtp {
        return phone::put(&a, feed);
    }
    pool::with(&a, false, |s| s.put(&a.path, feed, modified, sync))
}
pub fn mkdir(p: &Path) -> io::Result<()> {
    let a = at(p)?;
    if a.scheme == Scheme::Mtp {
        return phone::mkdir(&a);
    }
    pool::with(&a, false, |s| s.mkdir(&a.path))
}
pub fn rmdir(p: &Path) -> io::Result<()> {
    let a = at(p)?;
    if a.scheme == Scheme::Mtp {
        return phone::remove(&a);
    }
    pool::with(&a, false, |s| s.rmdir(&a.path))
}
pub fn remove(p: &Path, link: bool) -> io::Result<()> {
    let a = at(p)?;
    if a.scheme == Scheme::Mtp {
        return phone::remove(&a);
    }
    pool::with(&a, false, |s| s.remove(&a.path, link))
}
/// Dentro del mismo servidor.
pub fn rename(from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    let (a, b) = (at(from)?, at(to)?);
    if a.scheme == Scheme::Mtp {
        return phone::rename(&a, &b);
    }
    pool::with(&a, false, |s| s.rename(&a.path, &b.path, replace))
}

#[cfg(test)]
mod tests;
