//! Un movil conectado por USB. Para el resto del programa es un servidor mas: `mtp://Pixel 7/Almacenamiento interno/DCIM`.
//!
//! Un movil solo atiende a uno, y de una cosa en una. En KDE lo lleva un servicio suyo, que es el que usa Dolphin: aqui se le pide todo a
//! ese servicio, para que los dos puedan estar abiertos a la vez. Aun asi las peticiones van en fila, y mirar carpetas se cuela.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::{Addr, Feed, Item, Scheme, Sink};

#[cfg(target_os = "linux")]
mod kde;
#[cfg(target_os = "linux")]
use kde::Link;

/// Pregunta si sigue haciendo falta lo pedido.
pub(crate) type Go<'a> = dyn FnMut() -> io::Result<()> + 'a;

/// Un movil enchufado.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Phone {
    /// Con que nombre se escribe su direccion. No cambia aunque aun no se haya entrado en el.
    pub host: String,
    /// Cambia cada vez que se conecta, y tambien al darle permiso en su pantalla.
    pub id: String,
    /// Como lo llama su dueño, si ya se sabe.
    pub label: String,
    pub free: u64,
    pub total: u64,
}

impl Phone {
    pub fn root(&self) -> PathBuf {
        PathBuf::from(format!("mtp://{}", self.host))
    }
}

pub fn is(p: &Path) -> bool {
    !crate::arch::is_arch(p) && p.to_str().is_some_and(|s| s.starts_with("mtp:/"))
}

/// Esta conectado, pero no deja ver nada.
#[derive(Debug, Clone, Copy)]
pub struct Locked;
impl std::fmt::Display for Locked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("desbloquea el teléfono y toca «Permitir» si lo pregunta. Si no pregunta nada, elige «Transferir archivos» en su aviso de USB")
    }
}
impl std::error::Error for Locked {}
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn locked() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, Locked)
}

struct Shelf {
    /// El movil conectado cuando se leyo.
    id: String,
    until: Instant,
    items: Vec<Item>,
}

#[derive(Default)]
struct State {
    line: VecDeque<u64>,
    next: u64,
    busy: bool,
    link: Option<Link>,
    /// Lo que hay en cada carpeta ya leida. El movil da los datos de los archivos de uno en uno: leer otra vez una de miles seria lento.
    shelves: HashMap<String, Shelf>,
    /// De cada `host`: `id`, nombre, libre y total.
    known: HashMap<String, (String, String, u64, u64)>,
    plugged: Vec<Phone>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static FREE: Condvar = Condvar::new();
/// Lo que se lleva leido de la carpeta que se esta leyendo.
static COUNT: AtomicUsize = AtomicUsize::new(0);

fn state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(STATE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(State::default))
}

/// Cuantos elementos se llevan leidos.
pub fn count() -> usize {
    COUNT.load(Relaxed)
}

/// Los que hay enchufados ahora. Solo mira lo que dice el sistema: no les pregunta nada.
pub fn plugged() -> Vec<Phone> {
    #[cfg(target_os = "linux")]
    let mut v = kde::plugged();
    #[cfg(not(target_os = "linux"))]
    let mut v: Vec<Phone> = Vec::new();
    state(|s| {
        for p in &mut v {
            if let Some((_, n, free, total)) = s.known.get(&p.host).filter(|k| k.0 == p.id) {
                (p.label, p.free, p.total) = (n.clone(), *free, *total);
            }
        }
        s.shelves.retain(|_, x| v.iter().any(|p| p.id == x.id));
        s.plugged = v.clone();
    });
    v
}

/// El que se enchufo con ese nombre, y si sigue siendo el mismo.
fn at(host: &str) -> Option<Phone> {
    let find = |v: &[Phone]| v.iter().find(|p| p.host == host).or_else(|| v.iter().find(|p| p.label == host)).cloned();
    find(&plugged())
}

/// Si ese movil esta enchufado.
pub fn here(p: &Path) -> bool {
    Addr::parse(p).is_some_and(|a| a.scheme == Scheme::Mtp && at(&a.host).is_some())
}

/// Como se llama, para enseñarlo.
pub fn label(host: &str) -> String {
    state(|s| s.known.get(host).map(|k| k.1.clone())).filter(|n| !n.is_empty()).unwrap_or_else(|| host.replace('_', " "))
}

/// La direccion que entienden los programas de KDE, que usan el nombre que le ha puesto su dueño.
pub(crate) fn outside(a: &Addr) -> String {
    let known = state(|s| s.known.get(&a.host).map(|k| k.1.clone())).unwrap_or_else(|| a.host.clone());
    format!("/{}{}", clean_name(&known), a.path)
}

/// Un nombre que cabe en una direccion.
pub(crate) fn clean_name(n: &str) -> String {
    let n = n.trim().replace(['/', '\\'], "-");
    if n.is_empty() || n == "." || n == ".." { "Teléfono".into() } else { n }
}

/// Lo que va detras de `mtp:`, como lo escriben KDE o una persona.
pub(crate) fn read(rest: &str) -> Option<PathBuf> {
    if let Some(udi) = rest.strip_prefix("udi=") {
        // El aviso de KDE al conectarlo da el sitio donde esta enchufado.
        let port = udi.trim_end_matches('/').rsplit('/').next()?;
        let v = plugged();
        let p = v.iter().find(|p| p.id.split(' ').next() == Some(port)).or(v.first().filter(|_| v.len() == 1))?;
        return Some(p.root());
    }
    let mut parts = Vec::new();
    for x in rest.split('/').filter(|x| !x.is_empty() && *x != ".") {
        if x == ".." {
            parts.pop();
        } else {
            parts.push(x);
        }
    }
    let (host, path) = parts.split_first()?;
    let host = state(|s| s.known.iter().find(|k| clean_name(&k.1 .1) == **host).map(|k| k.0.clone())).unwrap_or_else(|| host.to_string());
    Some(PathBuf::from(format!("mtp://{host}{}", path.iter().flat_map(|x| ["/", x]).collect::<String>())))
}

/// Lo mismo que esa direccion, con el nombre que se usa aqui: fuera pueden haberla escrito con el que le ha puesto su dueño.
pub fn settle(p: &Path) -> PathBuf {
    let Some(a) = Addr::parse(p).filter(|a| a.scheme == Scheme::Mtp) else { return p.into() };
    let v = plugged();
    if v.is_empty() || v.iter().any(|p| p.host == a.host) {
        return p.into();
    }
    if v.iter().all(|p| p.label.is_empty()) {
        for x in &v {
            let _ = list(&Addr { host: x.host.clone(), key: format!("mtp://{}", x.host), path: String::new(), ..a.clone() }, &mut || Ok(()));
        }
    }
    read(&format!("/{}{}", a.host, a.path)).unwrap_or_else(|| p.into())
}

/// Olvida lo leido de esa carpeta, para volver a preguntarlo.
pub fn stale(p: &Path) {
    if let Some(a) = Addr::parse(p).filter(|a| a.scheme == Scheme::Mtp) {
        state(|s| s.shelves.remove(&shelf(&a.host, &a.path)));
    }
}

fn shelf(host: &str, path: &str) -> String {
    format!("{host}{path}")
}

fn edit(a: &Addr, f: impl FnOnce(&mut Vec<Item>, &str)) {
    let Some((up, name)) = a.path.rsplit_once('/') else { return };
    state(|s| {
        if let Some(x) = s.shelves.get_mut(&shelf(&a.host, up)) {
            f(&mut x.items, name);
        }
    });
}
/// Esa carpeta y lo de dentro ya no estan ahi.
fn unshelve(a: &Addr) {
    let k = shelf(&a.host, &a.path);
    state(|s| s.shelves.retain(|n, _| n.strip_prefix(k.as_str()).is_none_or(|r| !r.is_empty() && !r.starts_with('/'))));
}

/// El turno para hablar con el movil. Se suelta solo.
struct Turn {
    link: Option<Link>,
}
impl Turn {
    /// `first`: se pone delante de los que esperan.
    fn wait(first: bool, go: &mut Go) -> io::Result<Self> {
        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let s = g.get_or_insert_with(State::default);
        s.next += 1;
        let me = s.next;
        if first { s.line.push_front(me) } else { s.line.push_back(me) }
        loop {
            let s = g.as_mut().unwrap();
            if !s.busy && s.line.front() == Some(&me) {
                s.line.pop_front();
                s.busy = true;
                return Ok(Self { link: s.link.take() });
            }
            drop(g);
            let r = go();
            g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = r {
                g.as_mut().unwrap().line.retain(|x| *x != me);
                FREE.notify_all();
                return Err(e);
            }
            // Si se ha soltado mientras se preguntaba, se mira ya; si no, al avisar.
            let s = g.as_ref().unwrap();
            if s.busy || s.line.front() != Some(&me) {
                g = FREE.wait_timeout(g, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
            }
        }
    }
    fn link(&mut self) -> io::Result<&mut Link> {
        if self.link.is_none() {
            self.link = Some(Link::new()?);
        }
        Ok(self.link.as_mut().unwrap())
    }
    /// Hace algo con el movil. Si el servicio se ha reiniciado, lo que se sabia de el no vale y se repite.
    fn with<T>(&mut self, host: &str, go: &mut Go, f: &mut dyn FnMut(&mut Link, &mut Go) -> io::Result<T>) -> io::Result<T> {
        let me = at(host).ok_or_else(|| gone(host))?;
        let mut n = 0u32;
        let mut go = || {
            go()?;
            n += 1;
            // Mirarlo cuesta poco, pero no para cada octeto.
            if n.is_multiple_of(4) && at(&me.host).is_none_or(|p| p.id != me.id) { Err(gone(host)) } else { Ok(()) }
        };
        let mut again = true;
        loop {
            let l = self.link()?;
            let r = l.open(&me, &mut go).and_then(|()| f(l, &mut go));
            match r {
                Err(e) if kde_lost(&e) => {
                    self.link = None;
                    if !std::mem::take(&mut again) {
                        return Err(e);
                    }
                }
                r => return r,
            }
        }
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        let l = self.link.take();
        state(|s| {
            s.busy = false;
            s.link = l;
        });
        FREE.notify_all();
    }
}

#[cfg(target_os = "linux")]
fn kde_lost(e: &io::Error) -> bool {
    kde::lost(e)
}
#[cfg(not(target_os = "linux"))]
fn kde_lost(_: &io::Error) -> bool {
    false
}

fn gone(host: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotConnected, format!("«{}» no está conectado", label(host)))
}

/// Las dos partes de `/memoria/a/b`.
fn split(p: &str) -> io::Result<(&str, &str)> {
    let r = p.strip_prefix('/').filter(|r| !r.is_empty()).ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "aquí solo están las memorias del teléfono: entra antes en una"))?;
    Ok(r.find('/').map_or((r, ""), |i| r.split_at(i)))
}
/// Algo de dentro de una memoria, no la memoria misma.
fn inside(p: &str) -> io::Result<(&str, &str)> {
    split(p).and_then(|(s, r)| if r.is_empty() { Err(io::Error::new(io::ErrorKind::PermissionDenied, "es la memoria entera del teléfono")) } else { Ok((s, r)) })
}

pub(crate) fn list(a: &Addr, go: &mut Go) -> io::Result<Vec<Item>> {
    let key = shelf(&a.host, &a.path);
    let kept = || state(|s| s.shelves.get(&key).filter(|x| x.until > Instant::now()).map(|x| x.items.clone()));
    if at(&a.host).is_none() {
        return Err(gone(&a.host));
    }
    if let Some(v) = kept() {
        return Ok(v);
    }
    let mut t = Turn::wait(true, go)?;
    // Puede haberla leido el que iba delante.
    if let Some(v) = kept() {
        return Ok(v);
    }
    COUNT.store(0, Relaxed);
    let t0 = Instant::now();
    let v = t.with(&a.host, go, &mut |l, go| {
        if a.path.is_empty() {
            let (label, free, total) = l.about(go)?;
            state(|s| s.known.insert(l.host().into(), (l.id().into(), label, free, total)));
            return Ok(l.stores().into_iter().map(|name| Item { name, dir: true, link: false, hidden: false, size: 0, modified: None }).collect());
        }
        let (store, path) = split(&a.path)?;
        l.list(store, path, go, &COUNT)
    });
    let v = v?;
    let id = t.link()?.id().to_string();
    // Lo que se haga desde aqui se apunta. Lo que haga el movil por su cuenta se ve al rato, o al actualizar.
    let keep = Duration::from_secs(60).max(t0.elapsed() * 60);
    state(|s| s.shelves.insert(key, Shelf { id, until: Instant::now() + keep, items: v.clone() }));
    Ok(v)
}

pub(crate) fn get(a: &Addr, from: u64, sink: &mut Sink) -> io::Result<()> {
    let (store, path) = inside(&a.path)?;
    // Un trozo vacio no lleva nada: solo pregunta si aun lo quieren.
    let mut t = Turn::wait(false, &mut || sink(&[]))?;
    let mut left = None;
    let r = t.with(&a.host, &mut || Ok(()), &mut |l, go| {
        let (r, rest) = l.get(store, path, from, sink, go);
        left = rest;
        r
    });
    if let Some(rest) = left {
        // Que acabe por su cuenta, y mientras el turno sigue cogido.
        let host = a.host.clone();
        std::thread::spawn(move || {
            let _ = t.with(&host, &mut || Ok(()), &mut |l, go| l.finish(&rest, go));
        });
    }
    r
}

/// Manda un archivo de este equipo. `tick`: lo que va, en octetos.
pub(crate) fn send(a: &Addr, src: &std::fs::File, tick: &mut dyn FnMut(u64) -> io::Result<()>) -> io::Result<()> {
    let (store, path) = inside(&a.path)?;
    let size = src.metadata()?.len();
    let mut t = Turn::wait(false, &mut || tick(0))?;
    let r = t.with(&a.host, &mut || Ok(()), &mut |l, go| l.put(store, path, src, size, tick, go));
    let ok = r.is_ok();
    edit(a, |v, n| {
        v.retain(|i| i.name != n);
        if ok {
            v.push(Item { name: n.into(), dir: false, link: false, hidden: n.starts_with('.'), size, modified: Some(SystemTime::now()) });
        }
    });
    if !ok {
        // No se sabe que ha quedado alli.
        if let Some((up, _)) = a.path.rsplit_once('/') {
            state(|s| s.shelves.remove(&shelf(&a.host, up)));
        }
    }
    r
}

/// Lo que no es un archivo de aqui se junta antes: hay que decirle cuanto ocupa antes de empezar.
pub(crate) fn put(a: &Addr, feed: &mut Feed) -> io::Result<()> {
    use std::io::Write;
    inside(&a.path)?;
    let mut f = crate::cache::scrap()?;
    let mut b = vec![0; 1 << 18];
    loop {
        let n = feed(&mut b)?;
        if n == 0 {
            break;
        }
        f.write_all(&b[..n])?;
    }
    f.flush()?;
    send(a, &f, &mut |_| Ok(()))
}

fn simple(a: &Addr, f: &mut dyn FnMut(&mut Link, &str, &str, &mut Go) -> io::Result<()>) -> io::Result<()> {
    let (store, path) = inside(&a.path)?;
    let mut t = Turn::wait(false, &mut || Ok(()))?;
    t.with(&a.host, &mut || Ok(()), &mut |l, go| f(l, store, path, go))
}

pub(crate) fn mkdir(a: &Addr) -> io::Result<()> {
    simple(a, &mut |l, s, p, go| l.mkdir(s, p, go))?;
    edit(a, |v, n| {
        if !v.iter().any(|i| i.name == n) {
            v.push(Item { name: n.into(), dir: true, link: false, hidden: n.starts_with('.'), size: 0, modified: Some(SystemTime::now()) });
        }
    });
    Ok(())
}

pub(crate) fn remove(a: &Addr) -> io::Result<()> {
    simple(a, &mut |l, s, p, go| l.remove(s, p, go))?;
    edit(a, |v, n| v.retain(|i| i.name != n));
    unshelve(a);
    Ok(())
}

/// Solo cambia el nombre: a otra carpeta hay que copiar y borrar.
pub(crate) fn rename(a: &Addr, b: &Addr) -> io::Result<()> {
    let (up, new) = b.path.rsplit_once('/').unwrap_or(("", ""));
    if a.path.rsplit_once('/').map(|x| x.0) != Some(up) {
        return Err(io::ErrorKind::CrossesDevices.into());
    }
    // Hay moviles que dejarian dos con el mismo nombre.
    if list(&Addr { path: up.into(), ..b.clone() }, &mut || Ok(()))?.iter().any(|i| i.name == new) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    simple(a, &mut |l, s, p, go| l.rename(s, p, new, go))?;
    edit(a, |v, n| {
        if let Some(i) = v.iter_mut().find(|i| i.name == n) {
            (i.name, i.hidden) = (new.into(), new.starts_with('.'));
        }
    });
    unshelve(a);
    Ok(())
}

/// Donde el movil aun no se sabe usar.
#[cfg(not(target_os = "linux"))]
struct Link;
#[cfg(not(target_os = "linux"))]
#[allow(clippy::unused_self)]
impl Link {
    fn new() -> io::Result<Self> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "los teléfonos, de momento, solo en Linux"))
    }
    fn open(&mut self, _: &Phone, _: &mut Go) -> io::Result<()> {
        Ok(())
    }
    fn id(&self) -> &str {
        ""
    }
    fn host(&self) -> &str {
        ""
    }
    fn stores(&self) -> Vec<String> {
        Vec::new()
    }
    fn about(&mut self, _: &mut Go) -> io::Result<(String, u64, u64)> {
        Self::new().map(|_| Default::default())
    }
    fn list(&mut self, _: &str, _: &str, _: &mut Go, _: &AtomicUsize) -> io::Result<Vec<Item>> {
        Self::new().map(|_| Vec::new())
    }
    fn get(&mut self, _: &str, _: &str, _: u64, _: &mut Sink, _: &mut Go) -> (io::Result<()>, Option<()>) {
        (Self::new().map(drop), None)
    }
    fn finish(&mut self, _: &(), _: &mut Go) -> io::Result<()> {
        Ok(())
    }
    fn put(&mut self, _: &str, _: &str, _: &std::fs::File, _: u64, _: &mut dyn FnMut(u64) -> io::Result<()>, _: &mut Go) -> io::Result<()> {
        Self::new().map(drop)
    }
    fn mkdir(&mut self, _: &str, _: &str, _: &mut Go) -> io::Result<()> {
        Self::new().map(drop)
    }
    fn remove(&mut self, _: &str, _: &str, _: &mut Go) -> io::Result<()> {
        Self::new().map(drop)
    }
    fn rename(&mut self, _: &str, _: &str, _: &str, _: &mut Go) -> io::Result<()> {
        Self::new().map(drop)
    }
}
