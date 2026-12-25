//! El servicio de KDE que lleva los moviles (`kmtpd`, del paquete kio-extras), por D-Bus. Es el mismo que usa Dolphin.

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant, UNIX_EPOCH};

use super::{clean_name, locked, Go, Phone};
use crate::bus::{Bus, Message, Refused, Value};
use crate::{Item, Sink};

const NAME: &str = "org.kde.kmtpd5";
const TOP: &str = "/modules/kmtpd";
const DAEMON: &str = "org.kde.kmtp.Daemon";
const DEVICE: &str = "org.kde.kmtp.Device";
const STORAGE: &str = "org.kde.kmtp.Storage";
const LISTER: &str = "org.kde.kmtp.Lister";
const TICK: Duration = Duration::from_millis(200);

/// Donde lo apunta el sistema. En las pruebas, una carpeta que se le parece.
fn base() -> PathBuf {
    std::env::var_os("DOCFILES_USB").map_or_else(|| "/".into(), PathBuf::from)
}

pub fn plugged() -> Vec<Phone> {
    look(&base())
}

fn look(base: &Path) -> Vec<Phone> {
    let text = |p: PathBuf| std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default();
    let mut v: Vec<Phone> = Vec::new();
    let mut all: Vec<PathBuf> = std::fs::read_dir(base.join("sys/bus/usb/devices")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    all.sort();
    for d in all {
        // `1-2:1.0` es una parte de `1-2`.
        let port = d.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (Ok(bus), Ok(dev)) = (text(d.join("busnum")).parse::<u32>(), text(d.join("devnum")).parse::<u32>()) else { continue };
        let seen = text(base.join(format!("run/udev/data/c189:{}", (bus.max(1) - 1) * 128 + dev.max(1) - 1)));
        if !seen.lines().any(|l| l == "E:ID_MTP_DEVICE=1") {
            continue;
        }
        let name = [text(d.join("product")), text(d.join("manufacturer"))].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
        let name = clean_name(&name);
        let n = v.iter().filter(|p| p.host == name || p.host.strip_prefix(name.as_str()).is_some_and(|r| r.strip_prefix(' ').is_some_and(|r| r.parse::<u32>().is_ok()))).count();
        let host = if n == 0 { name } else { format!("{name} {}", n + 1) };
        v.push(Phone { host, id: format!("{port} {dev}"), ..Phone::default() });
    }
    v
}

/// Como llama KDE a ese aparato.
fn udi(p: &Phone) -> String {
    let base = base();
    let port = p.id.split(' ').next().unwrap_or("");
    let real = std::fs::canonicalize(base.join("sys/bus/usb/devices").join(port)).unwrap_or_default();
    let real = real.strip_prefix(&base).unwrap_or(&real);
    format!("/org/kde/solid/udev/{}", real.display())
}

struct Open {
    host: String,
    id: String,
    device: String,
    /// El nombre de cada memoria y su sitio en el servicio.
    stores: Vec<(String, String)>,
}

pub struct Link {
    bus: Bus,
    open: Option<Open>,
}

fn refused(e: &io::Error) -> &str {
    e.get_ref().and_then(|e| e.downcast_ref::<Refused>()).map_or("", |r| &r.name)
}

/// El servicio ya no es el de antes, o se ha cortado la conexion con el.
pub fn lost(e: &io::Error) -> bool {
    matches!(refused(e), "org.freedesktop.DBus.Error.UnknownObject" | "org.freedesktop.DBus.Error.NoReply") || matches!(e.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset)
}

/// Un hueco vacio donde estaba lo ya leido: lo que esta de paso no ocupa.
fn punch(f: &File, len: u64) {
    // SAFETY: descriptor nuestro. Si el disco no sabe, no pasa nada.
    unsafe { libc::fallocate(f.as_raw_fd(), libc::FALLOC_FL_PUNCH_HOLE | libc::FALLOC_FL_KEEP_SIZE, 0, len as i64) };
}

impl Link {
    pub fn new() -> io::Result<Self> {
        let mut bus = Bus::session()?;
        bus.dbus("AddMatch", vec![Value::Str(format!("type='signal',sender='{NAME}',path_namespace='{TOP}'"))])?;
        Ok(Self { bus, open: None })
    }
    pub fn id(&self) -> &str {
        self.open.as_ref().map_or("", |o| &o.id)
    }
    pub fn host(&self) -> &str {
        self.open.as_ref().map_or("", |o| &o.host)
    }
    pub fn stores(&self) -> Vec<String> {
        self.open.iter().flat_map(|o| &o.stores).map(|s| s.0.clone()).collect()
    }

    fn call(&mut self, path: &str, iface: &str, member: &str, body: Vec<Value>, go: &mut Go) -> io::Result<Vec<Value>> {
        self.ask(Message::call(NAME, path, iface, member, body), go)
    }
    fn ask(&mut self, m: Message, go: &mut Go) -> io::Result<Vec<Value>> {
        // Lo que quedara de lo anterior ya no interesa.
        self.bus.drop_late();
        self.bus.ask_while(&m, go).map_err(|e| match refused(&e) {
            "org.freedesktop.DBus.Error.ServiceUnknown" => io::Error::new(io::ErrorKind::Unsupported, "falta el servicio de KDE para teléfonos: instala el paquete kio-extras"),
            _ => e,
        })
    }
    fn value(&mut self, path: &str, iface: &str, name: &str, go: &mut Go) -> io::Result<Value> {
        self.call(path, "org.freedesktop.DBus.Properties", "Get", vec![Value::Str(iface.into()), Value::Str(name.into())], go)?.pop().ok_or_else(odd)
    }
    fn text(&mut self, path: &str, iface: &str, name: &str, go: &mut Go) -> io::Result<String> {
        self.value(path, iface, name, go).map(|v| v.str().unwrap_or("").to_string())
    }

    /// Da con el movil en el servicio, que es quien lo abre. Bloqueado, o no sale o sale sin memorias.
    pub fn open(&mut self, p: &Phone, go: &mut Go) -> io::Result<()> {
        if self.open.as_ref().is_some_and(|o| o.id == p.id && o.host == p.host) {
            return Ok(());
        }
        self.open = None;
        let all = paths(&self.call(TOP, DAEMON, "listDevices", Vec::new(), go)?);
        let want = udi(p);
        let mut device = None;
        for d in &all {
            if self.text(d, DEVICE, "udi", go)? == want {
                device = Some(d.clone());
            }
        }
        // Si solo hay uno, es ese, lo llame como lo llame.
        let device = device.or_else(|| all.first().filter(|_| all.len() == 1 && plugged().len() == 1).cloned()).ok_or_else(locked)?;
        let mut stores: Vec<(String, String)> = Vec::new();
        for s in paths(&self.call(&device, DEVICE, "listStorages", Vec::new(), go)?) {
            let name = clean_name(&self.text(&s, STORAGE, "description", go)?);
            let n = stores.iter().filter(|x| x.0 == name || x.0.starts_with(&format!("{name} "))).count();
            stores.push((if n == 0 { name } else { format!("{name} {}", n + 1) }, s));
        }
        if stores.is_empty() {
            return Err(locked());
        }
        self.open = Some(Open { host: p.host.clone(), id: p.id.clone(), device, stores });
        Ok(())
    }

    /// Su nombre, lo libre y lo que cabe entre todas sus memorias.
    pub fn about(&mut self, go: &mut Go) -> io::Result<(String, u64, u64)> {
        let Some(o) = &self.open else { return Err(locked()) };
        let (d, s): (String, Vec<String>) = (o.device.clone(), o.stores.iter().map(|s| s.1.clone()).collect());
        let name = self.text(&d, DEVICE, "friendlyName", go)?;
        let (mut free, mut total) = (0, 0);
        for s in s {
            free += self.value(&s, STORAGE, "freeSpaceInBytes", go)?.u64().unwrap_or(0);
            total += self.value(&s, STORAGE, "maxCapacity", go)?.u64().unwrap_or(0);
        }
        Ok((name, free, total))
    }

    fn store(&self, name: &str) -> io::Result<String> {
        self.open.iter().flat_map(|o| &o.stores).find(|s| s.0 == name).map(|s| s.1.clone()).ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    pub fn list(&mut self, store: &str, path: &str, go: &mut Go, count: &AtomicUsize) -> io::Result<Vec<Item>> {
        let s = self.store(store)?;
        let l = match self.call(&s, STORAGE, "getFilesAndFolders2", vec![Value::Str(path.into())], go) {
            Ok(v) => paths_one(&v)?,
            Err(e) => match refused(&e) {
                "org.kde.kmtp.Error.NoEntry" => return Err(io::ErrorKind::NotFound.into()),
                "org.kde.kmtp.Error.NotDirectory" => return Err(io::ErrorKind::NotADirectory.into()),
                // Las versiones de antes de 2023 lo dan todo junto al final.
                "org.kde.kmtp.Error.NotImplemented" | "org.freedesktop.DBus.Error.UnknownMethod" => return self.list_old(&s, path, go),
                _ => return Err(e),
            },
        };
        self.bus.out.send(&Message::call(NAME, &l, LISTER, "run", Vec::new()))?;
        let mut v = Vec::new();
        let mut asked = Instant::now();
        loop {
            let m = self.bus.next(Some(TICK))?;
            if m.is_none() || asked.elapsed() > TICK {
                asked = Instant::now();
                if let Err(e) = go() {
                    let _ = self.bus.out.send(&Message::call(NAME, &l, LISTER, "abort", Vec::new()));
                    return Err(e);
                }
            }
            let Some(m) = m.filter(|m| m.path == l && m.iface == LISTER) else { continue };
            match m.member.as_str() {
                "entry" => {
                    v.extend(m.body.first().and_then(item));
                    count.store(v.len(), Relaxed);
                }
                "finished" => return Ok(v),
                _ => {}
            }
        }
    }
    fn list_old(&mut self, s: &str, path: &str, go: &mut Go) -> io::Result<Vec<Item>> {
        let r = self.call(s, STORAGE, "getFilesAndFolders", vec![Value::Str(path.into())], go)?;
        match r.get(1).and_then(Value::i32) {
            Some(0) => Ok(r[0].items().iter().filter_map(item).collect()),
            Some(2) => Err(io::ErrorKind::NotADirectory.into()),
            _ => Err(io::ErrorKind::NotFound.into()),
        }
    }

    /// Espera a que acabe la copia en marcha. `each`: a cada aviso, con lo que va; un error suyo deja de esperar.
    fn copying(&mut self, s: &str, go: &mut Go, each: &mut dyn FnMut(Option<u64>) -> io::Result<()>) -> io::Result<()> {
        let mut asked = Instant::now();
        loop {
            let m = self.bus.next(Some(TICK))?;
            if m.is_none() || asked.elapsed() > TICK {
                asked = Instant::now();
                go()?;
            }
            let Some(m) = m.filter(|m| m.path == s && m.iface == STORAGE) else {
                each(None)?;
                continue;
            };
            match m.member.as_str() {
                "copyFinished" => return if m.body.first().and_then(Value::i32) == Some(0) { Ok(()) } else { Err(io::Error::other("el teléfono ha cortado la copia")) },
                "copyProgress" => each(m.body.first().and_then(Value::u64))?,
                _ => {}
            }
        }
    }

    /// El servicio escribe en un archivo sin nombre, y de ahi se va sacando. Si quien lo pedia deja de quererlo, hay que esperar con `finish`
    /// a que el movil termine: no se le puede decir que pare.
    pub fn get(&mut self, store: &str, path: &str, from: u64, sink: &mut Sink, go: &mut Go) -> (io::Result<()>, Option<Rest>) {
        let start = |me: &mut Self, go: &mut Go| -> io::Result<Rest> {
            let (s, f) = (me.store(store)?, crate::cache::scrap()?);
            let m = Message { fds: vec![f.as_raw_fd()], ..Message::call(NAME, &s, STORAGE, "getFileToFileDescriptor", vec![Value::Fd(0), Value::Str(path.into())]) };
            match me.ask(m, go)?.first().and_then(Value::i32) {
                Some(0) => Ok(Rest { s, f }),
                _ => Err(io::ErrorKind::NotFound.into()),
            }
        };
        let rest = match start(self, go) {
            Ok(x) => x,
            Err(e) => return (Err(e), None),
        };
        let f = &rest.f;
        let (mut at, mut hole, mut b) = (0u64, 0u64, vec![0; 1 << 18]);
        let mut unwanted = false;
        let mut pull = || -> io::Result<()> {
            loop {
                let n = f.read_at(&mut b, at)?;
                let skip = from.saturating_sub(at).min(n as u64) as usize;
                // Aunque no haya nada nuevo, se pregunta si aun lo quieren.
                sink(&b[skip..n]).inspect_err(|_| unwanted = true)?;
                if n == 0 {
                    return Ok(());
                }
                at += n as u64;
                if at - hole > 32 << 20 {
                    punch(f, at);
                    hole = at;
                }
            }
        };
        let r = self.copying(&rest.s, go, &mut |_| pull()).and_then(|()| pull());
        (r, unwanted.then_some(rest))
    }

    /// Deja que acabe una copia que ya no se quiere, tirando lo que llega.
    pub fn finish(&mut self, r: &Rest, go: &mut Go) -> io::Result<()> {
        self.copying(&r.s, go, &mut |n| {
            punch(&r.f, n.unwrap_or(0));
            Ok(())
        })
    }

    /// Una copia empezada no se puede parar: si dejan de quererla, se espera al final igual.
    pub fn put(&mut self, store: &str, path: &str, src: &File, size: u64, tick: &mut dyn FnMut(u64) -> io::Result<()>, go: &mut Go) -> io::Result<()> {
        let s = self.store(store)?;
        let free = self.value(&s, STORAGE, "freeSpaceInBytes", go)?.u64().unwrap_or(u64::MAX);
        if free < size {
            return Err(io::Error::new(io::ErrorKind::StorageFull, "no cabe en el teléfono"));
        }
        let m = Message { fds: vec![src.as_raw_fd()], ..Message::call(NAME, &s, STORAGE, "sendFileFromFileDescriptor", vec![Value::Fd(0), Value::Str(path.into())]) };
        match self.ask(m, go)?.first().and_then(Value::i32) {
            Some(0) => {}
            Some(2) => return Err(io::ErrorKind::NotFound.into()),
            _ => return Err(no("no lo admite")),
        }
        let (mut sent, mut stop) = (0, None);
        let r = self.copying(&s, go, &mut |n| {
            if stop.is_none() {
                let n = n.unwrap_or(sent).clamp(sent, size);
                stop = tick(n - sent).err();
                sent = n;
            }
            Ok(())
        });
        if let Some(e) = stop {
            return Err(e);
        }
        r?;
        tick(size - sent)
    }

    pub fn mkdir(&mut self, store: &str, path: &str, go: &mut Go) -> io::Result<()> {
        let s = self.store(store)?;
        match self.call(&s, STORAGE, "createFolder", vec![Value::Str(path.into())], go)?.first().and_then(Value::i32) {
            None | Some(0) => Err(no("no ha creado la carpeta")),
            Some(-1 | -2) => Err(io::ErrorKind::AlreadyExists.into()),
            _ => Ok(()),
        }
    }

    pub fn remove(&mut self, store: &str, path: &str, go: &mut Go) -> io::Result<()> {
        let s = self.store(store)?;
        // El servicio, si no lo encuentra, manda borrar «nada», y cada movil entiende eso a su manera.
        if self.call(&s, STORAGE, "getFileMetadata", vec![Value::Str(path.into())], go)?.first().is_none_or(|f| f.items().first().and_then(Value::u32).unwrap_or(0) == 0) {
            return Err(io::ErrorKind::NotFound.into());
        }
        match self.call(&s, STORAGE, "deleteObject", vec![Value::Str(path.into())], go)?.first().and_then(Value::i32) {
            Some(0) => Ok(()),
            _ => Err(no("no deja borrarlo")),
        }
    }

    pub fn rename(&mut self, store: &str, path: &str, name: &str, go: &mut Go) -> io::Result<()> {
        let s = self.store(store)?;
        match self.call(&s, STORAGE, "setFileName", vec![Value::Str(path.into()), Value::Str(name.into())], go)?.first().and_then(Value::i32) {
            Some(0) => Ok(()),
            _ => Err(no("no deja cambiarle el nombre")),
        }
    }
}

/// Lo que queda de una copia que ya no se quiere.
pub struct Rest {
    s: String,
    f: File,
}

fn no(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, format!("el teléfono {what}"))
}
fn odd() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "el servicio de teléfonos contesta algo raro")
}
fn paths(v: &[Value]) -> Vec<String> {
    v.first().iter().flat_map(|v| v.items()).filter_map(Value::str).map(String::from).collect()
}
fn paths_one(v: &[Value]) -> io::Result<String> {
    v.first().and_then(Value::str).map(String::from).ok_or_else(odd)
}
/// Numero, carpeta, memoria, nombre, tamaño, fecha y tipo.
fn item(v: &Value) -> Option<Item> {
    let [Value::U32(1..), _, _, name, size, Value::I64(when), kind] = v.items() else { return None };
    let (name, dir) = (name.str()?.to_string(), kind.str()? == "inode/directory");
    Some(Item { hidden: name.starts_with('.'), name, dir, link: false, size: if dir { 0 } else { size.u64()? }, modified: u64::try_from(*when).ok().filter(|t| *t > 0).map(|t| UNIX_EPOCH + Duration::from_secs(t)) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enchufados() {
        let base = std::env::temp_dir().join(format!("usb-{}", std::process::id()));
        let put = |f: &str, t: &str| {
            let f = base.join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        };
        for (port, dev, name, mtp) in [("1-1", 3, "Raton", false), ("1-2", 130, "Pixel 7\n", true), ("1-3", 4, "Pixel 7", true), ("1-4", 7, "A/B", true), ("1-5", 8, "", true)] {
            put(&format!("sys/bus/usb/devices/{port}/busnum"), "2\n");
            put(&format!("sys/bus/usb/devices/{port}/devnum"), &dev.to_string());
            put(&format!("sys/bus/usb/devices/{port}/product"), name);
            put(&format!("run/udev/data/c189:{}", 128 + dev - 1), if mtp { "S:x\nE:ID_MTP_DEVICE=1\n" } else { "E:ID_MODEL=x\n" });
        }
        put("sys/bus/usb/devices/1-2:1.0/interface", "MTP");
        let v: Vec<(String, String)> = look(&base).into_iter().map(|p| (p.host, p.id)).collect();
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(v, [("Pixel 7", "1-2 130"), ("Pixel 7 2", "1-3 4"), ("A-B", "1-4 7"), ("Teléfono", "1-5 8")].map(|(a, b)| (a.to_string(), b.to_string())));
    }

    /// Con el telefono de pega de `pruebas/telefono.py`: su direccion en `DOCFILES_TELEFONO` y su carpeta en `DOCFILES_TELEFONO_DIR`.
    #[test]
    fn de_pega() {
        use super::super::{here, list, plugged, settle, stale};
        use crate::Addr;
        let (Ok(at), Ok(dir)) = (std::env::var("DOCFILES_TELEFONO"), std::env::var("DOCFILES_TELEFONO_DIR")) else { return };
        let dir = PathBuf::from(dir);
        let order = |s: &str| {
            std::fs::write(dir.join(".orden"), s).unwrap();
            std::thread::sleep(Duration::from_millis(700));
        };
        let put = |n: &str, b: &[u8]| std::fs::write(dir.join("interna").join(n), b).unwrap();
        std::fs::create_dir_all(dir.join("interna/muchas")).unwrap();
        for i in 0..1500 {
            put(&format!("muchas/{i}.txt"), b"x");
        }
        let big: Vec<u8> = (0..30_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        put("gordo", &big);
        let root = crate::clean(&at).unwrap().0;
        let root = crate::up(&root).unwrap_or(root);
        let a = |p: &str| Addr::parse(&root.join(p)).unwrap();
        // Bloqueado se nota, y se arregla solo al desbloquearlo.
        order("bloqueado");
        let e = crate::list(&a("").root()).unwrap_err();
        assert!(e.get_ref().unwrap().downcast_ref::<super::super::Locked>().is_some(), "{e}");
        order("lento");
        assert_eq!(crate::list(&a("").root()).unwrap().len(), 2);
        // Con el nombre que le ha puesto su dueño, que es el que usan los programas de KDE.
        assert_eq!(plugged()[0].label, "Galaxy de David");
        let own = crate::clean("mtp:/Galaxy de David/Tarjeta SD").unwrap().0;
        assert_eq!((settle(&own), own.starts_with(a("").root()), crate::uri(&own)), (own.clone(), true, "mtp:/Galaxy%20de%20David/Tarjeta%20SD".into()));
        // Una lista larga se puede dejar, y no estorba a la siguiente.
        let t = Instant::now();
        assert!(list(&a("muchas"), &mut || if t.elapsed() > Duration::from_millis(400) { Err(io::ErrorKind::Interrupted.into()) } else { Ok(()) }).is_err());
        assert!(crate::list(&root).unwrap().iter().any(|i| i.name == "muchas") && t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        assert_eq!(crate::list(&root.join("muchas")).unwrap().len(), 1500);
        let t = Instant::now();
        assert!(crate::list(&root.join("muchas")).unwrap().len() == 1500 && t.elapsed() < Duration::from_millis(50));
        // De un archivo grande que se deja a medias, lo siguiente espera a que el telefono acabe.
        let mut n = 0;
        let t = Instant::now();
        assert!(crate::get(&root.join("gordo"), 0, &mut |b| { n += b.len(); if n > 1 << 20 { Err(io::Error::other("ya no")) } else { Ok(()) } }).is_err());
        assert!(t.elapsed() < Duration::from_secs(2));
        order("");
        let mut got = Vec::new();
        crate::get(&root.join("gordo"), 0, &mut |b| Ok(got.extend_from_slice(b))).unwrap();
        assert!(got == big);
        got.clear();
        crate::get(&root.join("gordo"), 29_000_000, &mut |b| Ok(got.extend_from_slice(b))).unwrap();
        assert!(got == big[29_000_000..]);
        assert_eq!(crate::get(&root.join("nada"), 0, &mut |_| Ok(())).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(crate::remove(&root.join("nada"), false).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(crate::list(&root.join("nada")).unwrap_err().kind(), io::ErrorKind::NotFound);
        // El servicio de antes de 2023.
        order("viejo");
        stale(&root.join("muchas"));
        assert_eq!(crate::list(&root.join("muchas")).unwrap().len(), 1500);
        // Desenchufado a mitad.
        order("lento");
        let d = dir.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            std::fs::write(d.join(".orden"), "suelto").unwrap();
        });
        let t = Instant::now();
        assert!(crate::get(&root.join("gordo"), 0, &mut |_| Ok(())).is_err() && t.elapsed() < Duration::from_secs(3));
        assert!(!here(&root));
        assert_eq!(crate::list(&root).unwrap_err().kind(), io::ErrorKind::NotConnected);
        order("");
        assert_eq!(crate::list(&root.join("muchas")).unwrap().len(), 1500);
        let _ = std::fs::remove_dir_all(dir.join("interna/muchas"));
        let _ = std::fs::remove_file(dir.join("interna/gordo"));
    }
}
