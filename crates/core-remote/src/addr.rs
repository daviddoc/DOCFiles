//! Las direcciones: escribirlas, leerlas y subir por ellas.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scheme {
    Smb,
    Ftp,
    /// Cifrado. Por el puerto 990, desde el principio; por cualquier otro, tras pedirlo.
    Ftps,
    /// Un telefono por USB: el equipo es su nombre, tal cual.
    Mtp,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Addr {
    pub scheme: Scheme,
    /// `smb://usuario@equipo:puerto`, sin contraseña: identifica la cuenta.
    pub key: String,
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
    /// Vacia en la raiz; si no, empieza por `/`.
    pub path: String,
}

const SCHEMES: [(&str, Scheme); 4] = [("smb:", Scheme::Smb), ("ftp:", Scheme::Ftp), ("ftps:", Scheme::Ftps), ("mtp:", Scheme::Mtp)];

fn scheme(s: &str) -> Option<(&'static str, Scheme, &str)> {
    SCHEMES.iter().find_map(|(n, k)| s.strip_prefix(n).filter(|r| r.is_empty() || r.starts_with(['/', '\\'])).map(|r| (*n, *k, r)))
}

/// No lo lee el sistema, sino nosotros: un servidor o el interior de un archivo comprimido.
pub fn is_remote(p: &Path) -> bool {
    crate::arch::is_arch(p) || p.to_str().is_some_and(|s| scheme(s).is_some())
}

/// `\\equipo` o `\\equipo\carpeta`, en Windows.
pub fn is_unc(p: &Path) -> bool {
    cfg!(windows) && p.to_str().is_some_and(|s| s.starts_with(r"\\") && !s.starts_with(r"\\?\") && !s.starts_with(r"\\.\"))
}

/// Esta en otro equipo, lo lleve quien lo lleve.
pub fn on_net(p: &Path) -> bool {
    if crate::phone::is(p) {
        // Tampoco lo lee el sistema, y tarda como si estuviera lejos.
        return true;
    }
    if let Some((f, _)) = crate::arch::split(p) {
        return on_net(&f);
    }
    if is_remote(p) || is_unc(p) {
        return true;
    }
    #[cfg(windows)]
    return crate::unc::mapped(p);
    #[cfg(not(windows))]
    false
}

/// El equipo y el puerto a los que hay que llamar para saber si sigue ahi. Nada, si no esta en un servidor.
pub fn spot(p: &Path) -> Option<(String, u16)> {
    #[cfg(windows)]
    if let Some(h) = crate::unc::server(p) {
        return Some((h, 445));
    }
    let a = Addr::parse(p)?;
    let port = match a.scheme {
        Scheme::Smb => 445,
        Scheme::Ftp | Scheme::Ftps => 21,
        Scheme::Mtp => return None,
    };
    Some((a.host, a.port.unwrap_or(port)))
}

impl Addr {
    pub fn parse(p: &Path) -> Option<Self> {
        let s = p.to_str()?;
        let s = if cfg!(windows) { s.replace('\\', "/") } else { s.into() };
        let (name, scheme, rest) = scheme(&s)?;
        let mut parts = rest.split('/').filter(|x| !x.is_empty());
        let auth = parts.next()?;
        let path: String = parts.flat_map(|x| ["/", x]).collect();
        if scheme == Scheme::Mtp {
            return Some(Self { scheme, key: format!("{name}//{auth}"), user: None, host: auth.into(), port: None, path });
        }
        let (user, hp) = auth.rsplit_once('@').map_or((None, auth), |(u, h)| (Some(u.to_string()), h));
        let (host, port) = match hp.rsplit_once(':') {
            // En una direccion IPv6, los dos puntos de dentro de los corchetes no son del puerto.
            Some((h, n)) if !n.contains(']') => (h, Some(n.parse().ok()?)),
            _ => (hp, None),
        };
        let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
        (!host.is_empty()).then(|| Self { scheme, key: format!("{name}//{auth}"), user, host, port, path })
    }
    pub fn root(&self) -> PathBuf {
        PathBuf::from(&self.key)
    }
}

/// La carpeta de encima. En la raiz de un servidor no hay.
pub fn up(p: &Path) -> Option<PathBuf> {
    if crate::arch::is_arch(p) {
        return crate::arch::up(p);
    }
    if is_remote(p) {
        let a = Addr::parse(p)?;
        let (up, _) = a.path.rsplit_once('/')?;
        return Some(PathBuf::from(a.key + up));
    }
    if is_unc(p) {
        let s = p.to_str()?.trim_end_matches('\\');
        // `\\equipo` no tiene nada encima; encima de `\\equipo\carpeta` esta `\\equipo`.
        let n = s[2..].matches('\\').count();
        return match n {
            0 => None,
            1 => Some(PathBuf::from(&s[..2 + s[2..].find('\\')?])),
            _ => p.parent().map(Path::to_path_buf),
        };
    }
    p.parent().map(Path::to_path_buf)
}

/// El nombre dentro de la carpeta de encima; `None` en la raiz de un disco o de un servidor.
pub fn base(p: &Path) -> Option<OsString> {
    if crate::arch::is_arch(p) {
        return crate::arch::base(p);
    }
    if is_remote(p) {
        let a = Addr::parse(p)?;
        return a.path.rsplit_once('/').map(|(_, n)| n.into());
    }
    if is_unc(p) {
        let s = p.to_str()?.trim_end_matches('\\');
        return s[2..].rsplit_once('\\').map(|(_, n)| n.into());
    }
    p.file_name().map(OsString::from)
}

/// Para el portapapeles y el arrastre.
pub fn uri(p: &Path) -> String {
    if crate::arch::is_arch(p) {
        // Solo lo entendemos nosotros. El `%` se escapa porque al leerlo se deshace.
        return p.to_str().unwrap_or("").replace('%', "%25");
    }
    let Some(a) = Addr::parse(p) else { return String::new() };
    let (mut s, path) = if a.scheme == Scheme::Mtp { ("mtp:".into(), crate::phone::outside(&a)) } else { (a.key, a.path) };
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            s.push(b as char);
        } else {
            s += &format!("%{b:02X}");
        }
    }
    s
}

/// Lo que alguien ha escrito, como ruta de red; con su usuario y su contraseña si venian dentro.
pub fn clean(text: &str) -> Option<(PathBuf, Option<(String, String)>)> {
    let t = text.trim().trim_matches('"');
    if crate::arch::split(Path::new(t)).is_some() {
        return Some((PathBuf::from(t), None));
    }
    let slashed = t.replace('\\', "/");
    let low = slashed.to_ascii_lowercase();
    if low.starts_with("mtp:") {
        return crate::phone::read(&slashed[4..]).map(|p| (p, None));
    }
    let (name, rest) = if let Some(r) = slashed.strip_prefix("//") {
        ("smb:", r)
    } else {
        let (n, _) = SCHEMES.iter().find(|(n, _)| low.starts_with(&format!("{n}//")))?;
        (*n, &slashed[n.len() + 2..])
    };
    let (auth, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (who, host) = auth.rsplit_once('@').map_or((None, auth), |(w, h)| (Some(w), h));
    let host = host.to_lowercase();
    let mut parts: Vec<&str> = Vec::new();
    for x in path.split('/').filter(|x| !x.is_empty() && *x != ".") {
        if x == ".." {
            parts.pop();
        } else {
            parts.push(x);
        }
    }
    let (user, pass) = match who.map(|w| w.split_once(':').unwrap_or((w, ""))) {
        Some((u, p)) => (Some(u), p),
        None => (None, ""),
    };
    let login = user.filter(|_| !pass.is_empty()).map(|u| (u.to_string(), pass.to_string()));
    if cfg!(windows) && name == "smb:" {
        if host.is_empty() || host.contains(':') {
            return None;
        }
        let tail: String = parts.iter().flat_map(|x| [r"\", x]).collect();
        return Some((PathBuf::from(format!(r"\\{host}{tail}")), login));
    }
    let user = user.map_or(String::new(), |u| format!("{u}@"));
    let p = PathBuf::from(format!("{name}//{user}{host}{}", parts.iter().flat_map(|x| ["/", x]).collect::<String>()));
    Addr::parse(&p).map(|_| (p, login))
}
