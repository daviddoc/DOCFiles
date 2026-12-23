//! SMB 2 y 3 en Linux.

use std::collections::HashMap;
use std::io;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use smb2::{ClientConfig, ErrorKind as K, FileTimes, RenameOptions, SmbClient, Tree};

use crate::{ftp, need, Addr, Feed, Item, Server, Sink};

fn rt() -> &'static tokio::runtime::Runtime {
    static R: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    R.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(1).thread_name("smb").enable_all().build().expect("sin hilos para la red"))
}

struct Smb {
    c: Option<SmbClient>,
    trees: HashMap<String, Tree>,
    guest: bool,
}

impl Drop for Smb {
    fn drop(&mut self) {
        // Lo que cierre necesita su entorno.
        let _g = rt().enter();
        self.trees.clear();
        self.c = None;
    }
}

pub fn connect(a: &Addr, acc: Option<(String, String)>) -> io::Result<Box<dyn Server>> {
    // La direccion se resuelve aqui: dentro se quedaria esperando sin limite.
    let at = {
        let s = ftp::dial(&a.host, a.port.unwrap_or(445))?;
        s.peer_addr()?.to_string()
    };
    let guest = acc.is_none();
    let (user, pass) = acc.unwrap_or_default();
    let (domain, user) = user.split_once('\\').map_or((String::new(), user.clone()), |(d, u)| (d.into(), u.into()));
    let conf = ClientConfig { addr: at, timeout: Duration::from_secs(8), username: user, password: pass, domain, compression: false, ..Default::default() };
    let c = rt().block_on(SmbClient::connect(conf)).map_err(|e| match e.kind() {
        K::AuthRequired | K::GuestSessionRefused | K::AccessDenied | K::SigningRequired => need(!guest),
        K::ConnectionLost | K::InvalidData | K::Unsupported => io::Error::new(io::ErrorKind::Unsupported, format!("«{}» no habla SMB 2 ni 3 ({e})", a.host)),
        _ => error(e),
    })?;
    Ok(Box::new(Smb { c: Some(c), trees: HashMap::new(), guest }))
}

fn error(e: smb2::Error) -> io::Error {
    use io::ErrorKind::*;
    let k = match e.kind() {
        K::AuthRequired => return need(true),
        K::AccessDenied => PermissionDenied,
        K::NotFound => NotFound,
        K::AlreadyExists => AlreadyExists,
        K::SharingViolation => ResourceBusy,
        K::IsADirectory => IsADirectory,
        K::NotADirectory => NotADirectory,
        K::DiskFull => StorageFull,
        K::InvalidName => InvalidFilename,
        K::TimedOut => return io::Error::new(TimedOut, "el servidor ha dejado de contestar"),
        K::ConnectionLost | K::SessionExpired => return io::Error::new(ConnectionAborted, "se ha cortado la conexión con el servidor"),
        _ if e.status().is_some_and(|s| s.0 == 0xC000_0101) => DirectoryNotEmpty,
        _ => return io::Error::other(e.to_string()),
    };
    k.into()
}

/// `/carpeta compartida/a/b` en sus dos partes.
fn split(p: &str) -> io::Result<(&str, &str)> {
    let p = p.trim_start_matches('/');
    let (s, r) = p.split_once('/').unwrap_or((p, ""));
    if s.is_empty() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "aquí solo hay carpetas compartidas, y las crea el propio equipo"));
    }
    Ok((s, r))
}

macro_rules! at {
    ($self:ident, $path:expr, |$c:ident, $t:ident, $p:ident| $body:expr) => {{
        let (share, $p) = split($path)?;
        rt().block_on(async {
            let $c = $self.c.as_mut().unwrap();
            if !$self.trees.contains_key(share) {
                let t = $c.connect_share(share).await?;
                $self.trees.insert(share.into(), t);
            }
            let $t = $self.trees.get_mut(share).unwrap();
            $body
        })
        .map_err(|e: smb2::Error| $self.why(e))
    }};
}

impl Smb {
    fn why(&self, e: smb2::Error) -> io::Error {
        let e = error(e);
        if self.guest && e.kind() == io::ErrorKind::PermissionDenied { need(false) } else { e }
    }
}

const PART: u64 = 1 << 20;

impl Server for Smb {
    fn alive(&mut self) -> bool {
        // Cualquier pregunta con respuesta vale; la lista de carpetas compartidas no siempre se puede pedir.
        let Some((share, _)) = self.trees.iter().next() else { return self.list("").is_ok() };
        let p = format!("/{share}");
        let ask = |s: &mut Self| at!(s, &p, |c, t, p| c.stat(t, p).await);
        ask(self).is_ok()
    }

    fn list(&mut self, path: &str) -> io::Result<Vec<Item>> {
        if path.is_empty() {
            let v = rt().block_on(self.c.as_mut().unwrap().list_shares()).map_err(|e| self.why(e))?;
            return Ok(v.into_iter().map(|s| Item { hidden: s.name.ends_with('$'), name: s.name, dir: true, link: false, size: 0, modified: None }).collect());
        }
        let v = at!(self, path, |c, t, p| c.list_directory(t, p).await)?;
        Ok(v.into_iter()
            .map(|e| Item { hidden: e.name.starts_with('.') || e.attributes.is_hidden(), dir: e.is_directory, link: e.is_link(), size: if e.is_directory { 0 } else { e.size }, modified: e.modified.to_system_time(), name: e.name })
            .collect())
    }

    fn get(&mut self, path: &str, from: u64, sink: &mut Sink) -> io::Result<()> {
        if from == 0 {
            // Pide por adelantado cada vez mas, segun lo que de de si la red.
            let mut d = at!(self, path, |c, t, p| c.open_file_download(t, p).await)?;
            while let Some(b) = rt().block_on(d.next_chunk()) {
                sink(&b.map_err(|e| self.why(e))?)?;
            }
            return Ok(());
        }
        let r = at!(self, path, |c, t, p| c.open_file_reader(t, p).await)?;
        let (size, mut pos) = (r.size(), from);
        while pos < size {
            // Cuatro trozos en camino: de uno en uno, casi todo el tiempo seria esperar.
            let v = rt().block_on(async { tokio::join!(r.read_at(pos, PART), r.read_at(pos + PART, PART), r.read_at(pos + 2 * PART, PART), r.read_at(pos + 3 * PART, PART)) });
            for b in [v.0, v.1, v.2, v.3] {
                let b = b.map_err(|e| self.why(e))?;
                sink(&b)?;
                pos += b.len() as u64;
                if (b.len() as u64) < PART && pos < size {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "el archivo se ha acortado mientras se leía"));
                }
                if pos == size {
                    break;
                }
            }
        }
        let _ = rt().block_on(r.close());
        Ok(())
    }

    fn piece(&mut self, path: &str, from: u64, len: u64) -> Option<io::Result<Vec<u8>>> {
        let mut go = || {
            let r = at!(self, path, |c, t, p| c.open_file_reader(t, p).await)?;
            let end = r.size().min(from.saturating_add(len));
            let mut out = Vec::with_capacity(end.saturating_sub(from) as usize);
            while from + (out.len() as u64) < end {
                let pos = from + out.len() as u64;
                let n = |i: u64| PART.min(end.saturating_sub(pos + i * PART));
                let part = async |i: u64| if n(i) == 0 { Ok(Vec::new()) } else { r.read_at(pos + i * PART, n(i)).await.map(|b| b.to_vec()) };
                let v = rt().block_on(async { tokio::join!(part(0), part(1), part(2), part(3)) });
                for (i, b) in [v.0, v.1, v.2, v.3].into_iter().enumerate() {
                    let b = b.map_err(|e| self.why(e))?;
                    if b.len() as u64 != n(i as u64) {
                        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "el archivo se ha acortado mientras se leía"));
                    }
                    out.extend_from_slice(&b);
                }
            }
            let _ = rt().block_on(r.close());
            Ok(out)
        };
        Some(go())
    }

    fn put(&mut self, path: &str, feed: &mut Feed, modified: Option<SystemTime>, sync: bool) -> io::Result<()> {
        let mut w = at!(self, path, |c, t, p| c.create_file_writer(t, p).await)?;
        let mut b = vec![0; PART as usize];
        loop {
            match feed(&mut b) {
                Ok(0) => break,
                Ok(n) => rt().block_on(w.write_chunk(&b[..n])).map_err(|e| self.why(e))?,
                Err(e) => {
                    let _ = rt().block_on(w.abort());
                    return Err(e);
                }
            }
        }
        // Poner la fecha espera a que el servidor confirme todo lo escrito. Cerrar despues sin `finish` ahorra obligarle a pasarlo al disco,
        // que con archivos pequeños es casi todo el tiempo; hace falta solo si a continuacion se va a borrar el original.
        if let (Some(m), false) = (modified, sync) {
            if rt().block_on(w.set_times(FileTimes::new().set_modified(m))).is_ok() {
                return rt().block_on(w.abort()).map(|_| ()).map_err(|e| self.why(e));
            }
        } else if let Some(m) = modified {
            let _ = rt().block_on(w.set_times(FileTimes::new().set_modified(m)));
        }
        rt().block_on(w.finish()).map(|_| ()).map_err(|e| self.why(e))
    }

    fn mkdir(&mut self, path: &str) -> io::Result<()> {
        // Sin esto, crear una carpeta compartida pareceria no encontrarla.
        if split(path)?.1.is_empty() {
            return Err(split("").unwrap_err());
        }
        at!(self, path, |c, t, p| c.create_directory(t, p).await)
    }
    fn rmdir(&mut self, path: &str) -> io::Result<()> {
        at!(self, path, |c, t, p| c.delete_directory(t, p).await)
    }
    fn remove(&mut self, path: &str, link: bool) -> io::Result<()> {
        at!(self, path, |c, t, p| if link { c.delete_link(t, p).await } else { c.delete_file(t, p).await })
    }
    fn rename(&mut self, from: &str, to: &str, replace: bool) -> io::Result<()> {
        let (a, b) = (split(from)?, split(to)?);
        if a.0 != b.0 {
            return Err(io::ErrorKind::CrossesDevices.into());
        }
        let to = b.1.to_string();
        at!(self, from, |c, t, p| c.rename_with(t, p, &to, RenameOptions::new().replace_if_exists(replace)).await)
    }
}
