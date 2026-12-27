//! Lo que deja de estar mientras se mira: una memoria USB o un telefono que se sacan, y un servidor que deja de contestar.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use core_remote::{phone::Phone, Addr, Scheme};
use platform::Drive;

use crate::app::{home, App};
use crate::tab::name_of;

/// Un telefono sale y vuelve a entrar cuando se le da permiso en su pantalla.
const PATIENCE: Duration = Duration::from_secs(6);

/// El equipo y el puerto de lo que esta en un servidor.
pub type Spot = (String, u16);

/// Donde esta de verdad: el interior de un comprimido, donde el comprimido.
fn real(p: &Path) -> PathBuf {
    core_remote::arch::split(p).map_or_else(|| p.into(), |x| x.0)
}

pub fn spot(p: &Path) -> Option<Spot> {
    core_remote::spot(&real(p))
}

/// Si esa carpeta estaba en algo que ya no esta.
fn inside(p: &Path, root: &Path) -> bool {
    let p = real(p);
    match (Addr::parse(&p), Addr::parse(root)) {
        (Some(a), Some(b)) => a.scheme == Scheme::Mtp && b.scheme == Scheme::Mtp && a.host == b.host,
        (None, None) => p.starts_with(root),
        _ => false,
    }
}

/// Las que estaban y ya no. Un lector de tarjetas conserva su letra en Windows, pero sin nada dentro.
fn lost(was: &[Drive], now: &[Drive]) -> Vec<PathBuf> {
    let there = |d: &&Drive| !d.path.as_os_str().is_empty() && !(d.path == Path::new("/"));
    was.iter()
        .filter(there)
        .filter(|d| now.iter().find(|n| n.path == d.path).is_none_or(|n| !d.device.is_empty() && d.total > 0 && n.total == 0))
        .map(|d| d.path.clone())
        .collect()
}

/// Que no sea de una unidad que ahora no esta. Lo demas no se mira: solo se sabria preguntando al disco.
pub fn there(p: &Path, now: &[Drive]) -> bool {
    let p = real(p);
    if now.is_empty() || core_remote::is_remote(&p) || core_remote::is_unc(&p) {
        return true;
    }
    let out = if cfg!(windows) { true } else { ["/media", "/run/media", "/mnt"].iter().any(|d| p.starts_with(d)) };
    !out || now.iter().any(|d| !d.path.as_os_str().is_empty() && d.path != Path::new("/") && p.starts_with(&d.path))
}

/// Pregunta de vez en cuando si siguen ahi a los servidores que estan a la vista. Sin ninguno, duerme.
pub fn watch(tell: impl Fn(Spot, bool) -> bool + Send + 'static) -> Sender<Vec<Spot>> {
    struct One {
        spot: Spot,
        fails: u32,
        at: Instant,
    }
    let (tx, rx) = channel::<Vec<Spot>>();
    std::thread::spawn(move || {
        let mut all: Vec<One> = Vec::new();
        loop {
            let next = all.iter().map(|o| o.at).min();
            let got = match next {
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
            };
            match got {
                Ok(v) => {
                    all.retain(|o| v.contains(&o.spot));
                    for s in v {
                        if !all.iter().any(|o| o.spot == s) {
                            all.push(One { spot: s, fails: 0, at: Instant::now() + Duration::from_secs(4) });
                        }
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            for o in all.iter_mut().filter(|o| o.at <= now) {
                let ok = core_remote::answers(&o.spot.0, o.spot.1);
                let was = o.fails;
                o.fails = if ok { 0 } else { was + 1 };
                // Una vez puede ser el wifi, o que esta muy ocupado copiando.
                if (ok && was >= 2 || o.fails == 2) && !tell(o.spot.clone(), ok) {
                    return;
                }
                o.at = Instant::now() + Duration::from_secs(match o.fails { 0 => 10, 1 => 2, _ => 5 });
            }
        }
    });
    tx
}

impl App {
    pub fn drives_now(&mut self, now: Vec<Drive>) {
        let gone = lost(&self.drives, &now);
        let names: Vec<_> = gone.iter().map(|p| self.drives.iter().find(|d| d.path == *p).map_or_else(|| name_of(p), |d| d.name.clone())).collect();
        self.drives = now;
        for (p, n) in gone.iter().zip(names) {
            self.vanish(p, Some(&n));
        }
    }

    pub fn phones_now(&mut self, now: &[Phone]) {
        self.unplugged.retain(|(p, _)| !now.iter().any(|n| n.root() == *p));
        for p in &self.phones {
            let r = p.root();
            if !now.iter().any(|n| n.root() == r) && !self.unplugged.iter().any(|u| u.0 == r) {
                self.unplugged.push((r, Instant::now()));
            }
        }
    }

    /// En cada vuelta: los telefonos que no han vuelto, y los servidores que hay que vigilar.
    pub fn watch_units(&mut self) {
        let (late, wait) = std::mem::take(&mut self.unplugged).into_iter().partition::<Vec<_>, _>(|u| u.1.elapsed() >= PATIENCE);
        self.unplugged = wait;
        for (p, _) in late {
            self.vanish(&p, Some(&name_of(&p)));
        }
        if let Some(u) = self.unplugged.first() {
            self.ctx.request_repaint_after(PATIENCE.saturating_sub(u.1.elapsed()));
        }
        let mut v: Vec<Spot> = Vec::new();
        for s in self.layout.groups().iter().filter_map(|g| spot(g.tabs[g.active].dir())) {
            if !v.contains(&s) {
                v.push(s);
            }
        }
        if v != self.asking {
            let _ = self.net.send(v.clone());
            self.asking = v;
        }
    }

    /// Cierra lo que se estuviera viendo de una unidad que ya no esta. `name`: para decirlo.
    pub fn vanish(&mut self, root: &Path, name: Option<&str>) {
        self.compare_gone(|p| inside(p, root));
        self.dupes_gone(|p| inside(p, root));
        if inside(self.layout.group(self.focus.min(self.layout.count() - 1)).tab().dir(), root) {
            self.quick = false;
        }
        let mut any = false;
        // Nunca mas vueltas que pestañas.
        for _ in 0..self.layout.tabs_mut().count() {
            let Some((side, i)) = self.layout.groups().iter().enumerate().find_map(|(s, g)| g.tabs.iter().position(|t| inside(t.dir(), root)).map(|i| (s, i))) else { break };
            any = true;
            self.shut(side, i);
        }
        if let (true, Some(n)) = (any, name) {
            self.note(format!("«{n}» ya no está: se ha cerrado lo que tenías abierto de ahí"));
        }
    }

    /// Cierra una pestaña aunque este fijada. La ultima que queda va a la carpeta personal.
    pub fn shut(&mut self, side: usize, i: usize) {
        if !self.layout.is_split() && self.layout.group(0).tabs.len() == 1 {
            let h = home();
            let t = &mut self.layout.group(0).tabs[0];
            t.pinned = false;
            t.go(&h, &h, &self.loader);
            return;
        }
        let g = self.layout.group(side);
        let front = g.active == i;
        let t = g.take(i);
        if front && !g.tabs.is_empty() {
            // Las de detras no se vigilaban.
            g.tab().cols.iter_mut().for_each(|c| c.reload(&self.loader));
        }
        if self.closed.len() == 30 {
            self.closed.remove(0);
        }
        self.closed.push((side, i, t.cols[0].dir.clone(), t.dir().to_path_buf(), t.mode));
        if front {
            // Lo que se estuviera escribiendo era para ella.
            (self.edit, self.input) = (None, None);
        }
        (self.menu, self.tab_drag) = (None, None);
        if self.layout.collapse() {
            self.focus = 0;
        }
    }

    pub fn server_said(&mut self, s: Spot, up: bool) {
        let l = &self.loader;
        for c in self.layout.tabs_mut().flat_map(|t| &mut t.cols) {
            if spot(&c.dir).as_ref() != Some(&s) {
                continue;
            }
            if !up {
                c.cut(format!("Sin conexión con «{}»", s.0));
            } else if c.error.is_some() && c.ask.is_none() {
                core_remote::reset(&real(&c.dir));
                c.reload(l);
            }
        }
        if !up {
            self.quick = false;
        }
    }

    pub fn retry(&mut self, side: usize) {
        let l = &self.loader;
        let t = self.layout.group(side).tab();
        core_remote::reset(&real(t.dir()));
        for c in t.cols.iter_mut().filter(|c| c.error.is_some()) {
            c.again_from_zero(l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(p: &str, total: u64, device: &str) -> Drive {
        Drive { name: p.into(), path: p.into(), free: 0, total, device: device.into(), eject: !device.is_empty() }
    }
    #[test]
    fn lo_que_ya_no_esta() {
        let was = [d("/", 9, "/dev/a"), d("/media/usb", 5, "/dev/b"), d("/media/otro", 5, "/dev/c"), d("", 0, "/dev/d"), d("/red", 7, "")];
        assert!(lost(&was, &was).is_empty());
        // Desmontada sigue en la lista, sin carpeta.
        assert_eq!(lost(&was, &[was[0].clone(), d("", 5, "/dev/b"), was[2].clone(), was[4].clone()]), [PathBuf::from("/media/usb")]);
        // El lector, con su letra y sin tarjeta. Uno de red que no dice lo que ocupa sigue estando.
        assert_eq!(lost(&was, &[was[0].clone(), was[1].clone(), d("/media/otro", 0, "/dev/c"), d("/red", 0, "")]), [PathBuf::from("/media/otro")]);
        if cfg!(not(windows)) {
            let there = |p: &str| there(Path::new(p), &was);
            assert!(there("/media/usb/fotos") && there("/home/ana") && there("ftp://nas/a") && !there("/media/viejo/fotos"));
        }
        assert!(lost(&[], &was).is_empty() && lost(&was[..1], &[]).is_empty());
    }
    #[test]
    fn de_quien_es_cada_carpeta() {
        let i = |a: &str, b: &str| inside(Path::new(a), Path::new(b));
        assert!(i("/media/usb/a/b", "/media/usb") && !i("/media/usb2", "/media/usb"));
        assert!(i("mtp:/Galaxy de David/DCIM", "mtp://Galaxy de David") && !i("mtp:/Otro/DCIM", "mtp://Galaxy de David"));
        assert!(!i("smb://nas/a", "/") && !i("/a", "mtp://x"));
        let z = core_remote::arch::enter(Path::new("/media/usb/x.zip")).unwrap();
        assert!(inside(&z, Path::new("/media/usb")));
        assert_eq!(spot(Path::new("smb://ana@nas/a")), Some(("nas".into(), 445)));
        assert_eq!(spot(Path::new("ftp://nas:2121/a")), Some(("nas".into(), 2121)));
        assert_eq!((spot(Path::new("/a")), spot(Path::new("mtp:/x"))), (None, None));
    }
    #[test]
    fn se_entera_de_que_no_contesta() {
        let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = s.local_addr().unwrap().port();
        assert!(core_remote::answers("127.0.0.1", port));
        let (tx, rx) = channel();
        let net = watch(move |s, up| tx.send((s, up)).is_ok());
        drop(s);
        net.send(vec![("127.0.0.1".into(), port)]).unwrap();
        let got = rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(got, (("127.0.0.1".into(), port), false));
        let _s = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(20)).unwrap().1);
    }
}
