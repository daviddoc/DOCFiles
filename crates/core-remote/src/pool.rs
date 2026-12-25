//! Las conexiones abiertas, que se reaprovechan, y las cuentas con que se abren.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::{addr, broken, ftp, need, needs_login, needs_trust, secret, Addr, Scheme, Server};

/// Conexiones a la vez con un servidor.
const MAX: usize = 4;
/// Tras tanto sin usarse, se pregunta antes de fiarse de una conexion.
const FRESH: Duration = Duration::from_secs(4);
/// Un servidor que acaba de no contestar no contesta tampoco a las demas peticiones que ya estaban en camino.
const DEAD: Duration = Duration::from_secs(3);

struct Host {
    idle: Vec<(Box<dyn Server>, Instant)>,
    open: usize,
    max: usize,
    dead: Option<(Instant, io::ErrorKind, String)>,
    /// Cambia al cambiar de cuenta: lo abierto con la anterior ya no vale.
    turn: u64,
}

#[derive(Default)]
struct State {
    hosts: HashMap<String, Host>,
    /// `None`: se ha mirado en el almacen del sistema y no hay nada.
    accounts: HashMap<String, Option<(String, String)>>,
    dir: Option<PathBuf>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static FREE: Condvar = Condvar::new();

fn state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(STATE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(State::default))
}

/// Donde apuntar los certificados aceptados.
pub fn init(dir: Option<&Path>) {
    state(|s| s.dir = dir.map(Path::to_path_buf));
    crate::near::init(dir);
}

fn account(a: &Addr) -> Option<(String, String)> {
    if let Some(x) = state(|s| s.accounts.get(&a.key).cloned()) {
        return x;
    }
    // Puede abrir el dialogo que pide la clave de la cartera: sin nada bloqueado mientras.
    let x = secret::load(&a.key);
    state(|s| s.accounts.entry(a.key.clone()).or_insert(x).clone())
}

fn connect(a: &Addr) -> io::Result<Box<dyn Server>> {
    let acc = account(a);
    if acc.is_none() && a.user.is_some() {
        return Err(need(false));
    }
    match a.scheme {
        #[cfg(target_os = "linux")]
        Scheme::Smb => crate::smb::connect(a, acc),
        #[cfg(not(target_os = "linux"))]
        Scheme::Smb => Err(io::Error::new(io::ErrorKind::Unsupported, "escríbelo como \\\\equipo\\carpeta")),
        // Estos van por su lado.
        Scheme::Mtp => Err(io::ErrorKind::Unsupported.into()),
        _ => ftp::connect(a, acc),
    }
}

/// Hace algo con una conexion. `again`: si se corta, se puede repetir con otra sin consecuencias.
pub(crate) fn with<T>(a: &Addr, again: bool, mut f: impl FnMut(&mut dyn Server) -> io::Result<T>) -> io::Result<T> {
    let (mut s, turn, reused) = take(a)?;
    let r = f(&mut *s);
    let bad = r.as_ref().is_err_and(|e| !clean(e));
    give(a, turn, (!bad).then_some(s));
    match r {
        Err(e) if again && reused && broken(&e) => with(a, false, f),
        r => r,
    }
}

/// El servidor ha dicho que no, pero la conexion sigue entera.
fn clean(e: &io::Error) -> bool {
    use io::ErrorKind::*;
    matches!(e.kind(), NotFound | PermissionDenied | AlreadyExists | DirectoryNotEmpty | IsADirectory | NotADirectory | StorageFull | InvalidFilename | Unsupported | ResourceBusy)
}

fn take(a: &Addr) -> io::Result<(Box<dyn Server>, u64, bool)> {
    let until = Instant::now() + Duration::from_secs(30);
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let h = g.get_or_insert_with(State::default).hosts.entry(a.key.clone()).or_insert_with(|| Host { idle: Vec::new(), open: 0, max: MAX, dead: None, turn: 0 });
        let turn = h.turn;
        if let Some((mut s, since)) = h.idle.pop() {
            drop(g);
            if since.elapsed() < FRESH || s.alive() {
                return Ok((s, turn, true));
            }
            give(a, turn, None);
            g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            continue;
        }
        if let Some((_, k, m)) = h.dead.as_ref().filter(|d| d.0.elapsed() < DEAD) {
            return Err(io::Error::new(*k, m.clone()));
        }
        if h.open < h.max {
            h.open += 1;
            drop(g);
            match connect(a) {
                Ok(s) => return Ok((s, turn, false)),
                Err(e) => {
                    g = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    let h = g.as_mut().unwrap().hosts.get_mut(&a.key).unwrap();
                    if h.turn != turn {
                        return Err(e);
                    }
                    h.open -= 1;
                    FREE.notify_all();
                    if needs_login(&e).is_some() || needs_trust(&e).is_some() {
                        return Err(e);
                    }
                    if h.open == 0 {
                        h.dead = Some((Instant::now(), e.kind(), e.to_string()));
                        return Err(e);
                    }
                    // Hay otras abiertas: el servidor no admite mas. Se espera a que quede una libre.
                    h.max = h.open;
                    continue;
                }
            }
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::ResourceBusy, "el servidor no admite más conexiones a la vez"));
        }
        g = FREE.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
    }
}

fn give(a: &Addr, turn: u64, s: Option<Box<dyn Server>>) {
    let mut gone = Vec::new();
    let old = state(|st| {
        let h = st.hosts.get_mut(&a.key)?;
        if h.turn != turn {
            return s;
        }
        match s {
            Some(s) => {
                h.dead = None;
                h.idle.push((s, Instant::now()));
                None
            }
            None => {
                // Si una se ha cortado, las que esperaban seguramente tambien.
                h.open -= 1 + h.idle.len();
                gone = std::mem::take(&mut h.idle);
                None
            }
        }
    });
    drop(gone);
    FREE.notify_all();
    drop(old);
}

/// Cierra lo que hay abierto con un servidor.
pub fn reset(p: &Path) {
    let Some(a) = Addr::parse(p) else { return };
    let old = state(|s| s.hosts.get_mut(&a.key).map(|h| {
        (h.open, h.max, h.dead) = (0, MAX, None);
        h.turn += 1;
        std::mem::take(&mut h.idle)
    }));
    drop(old);
}

/// Prueba una cuenta y, si vale, la usa desde ahora.
pub fn login(p: &Path, user: &str, pass: &str) -> io::Result<()> {
    #[cfg(windows)]
    if addr::is_unc(p) {
        return crate::unc::login(p, user, pass);
    }
    let a = addr::Addr::parse(p).ok_or(io::ErrorKind::InvalidInput)?;
    let acc = (!user.is_empty()).then(|| (user.to_string(), pass.to_string()));
    let before = state(|s| s.accounts.insert(a.key.clone(), acc));
    reset(p);
    if let Err(e) = with(&a, false, |s| s.list(&a.path).map(|_| ())) {
        // Que la carpeta no exista no quita que la cuenta valga.
        if needs_login(&e).is_some() || needs_trust(&e).is_some() || broken(&e) {
            state(|s| match before {
                Some(b) if needs_trust(&e).is_none() => drop(s.accounts.insert(a.key.clone(), b)),
                _ if needs_trust(&e).is_none() => drop(s.accounts.remove(&a.key)),
                _ => {}
            });
            reset(p);
            return Err(e);
        }
    }
    Ok(())
}

/// Guarda la cuenta en el almacen del sistema, que puede preguntar antes. Devuelve si ha podido.
pub fn keep(p: &Path, user: &str, pass: &str) -> bool {
    #[cfg(windows)]
    if addr::is_unc(p) {
        return crate::unc::keep(p, user, pass);
    }
    addr::Addr::parse(p).is_some_and(|a| secret::save(&a.key, user, pass))
}

/// Olvida la cuenta y cierra las conexiones.
pub fn forget(p: &Path) {
    #[cfg(windows)]
    if addr::is_unc(p) {
        return crate::unc::forget(p);
    }
    let Some(a) = addr::Addr::parse(p) else { return };
    secret::remove(&a.key);
    state(|s| s.accounts.insert(a.key.clone(), None));
    reset(p);
}

fn known(dir: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(dir.join("certificados.txt")).unwrap_or_default().lines().filter_map(|l| l.split_once(' ').map(|(a, b)| (a.into(), b.into()))).collect()
}
fn spot(a: &Addr) -> String {
    format!("{}:{}", a.host, a.port.unwrap_or(21))
}

/// El certificado aceptado para ese servidor.
pub(crate) fn trusted(a: &Addr) -> Option<String> {
    let k = format!("cert {}", spot(a));
    state(|s| {
        if let Some(Some((_, p))) = s.accounts.get(&k) {
            return Some(p.clone());
        }
        known(s.dir.as_deref()?).into_iter().find(|(h, _)| *h == spot(a)).map(|(_, p)| p)
    })
}

/// Da por bueno un certificado.
pub fn trust(p: &Path, print: &str) {
    let Some(a) = addr::Addr::parse(p) else { return };
    state(|s| {
        s.accounts.insert(format!("cert {}", spot(&a)), Some((String::new(), print.into())));
        if let Some(d) = &s.dir {
            let mut v = known(d);
            v.retain(|(h, _)| *h != spot(&a));
            v.push((spot(&a), print.into()));
            let _ = std::fs::write(d.join("certificados.txt"), v.iter().map(|(h, p)| format!("{h} {p}\n")).collect::<String>());
        }
    });
    reset(p);
}
