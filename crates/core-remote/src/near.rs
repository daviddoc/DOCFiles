//! Los equipos de la red de casa que comparten algo. Se pregunta de las dos maneras que hay: mDNS (los NAS, los Mac y muchos Linux) y
//! WS-Discovery (Windows y los NAS recientes). Solo contestan los que se anuncian: no se prueban direcciones una a una.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::Scheme;

/// Un equipo que comparte algo.
#[derive(Clone, PartialEq, Debug)]
pub struct Near {
    /// Como se llama el mismo.
    pub name: String,
    /// Con que se llega a el.
    pub host: String,
    pub ip: Ipv4Addr,
    pub scheme: Scheme,
}

impl Near {
    pub fn root(&self) -> String {
        let s = match self.scheme {
            Scheme::Smb => "smb",
            Scheme::Ftp => "ftp",
            Scheme::Ftps => "ftps",
            Scheme::Mtp => "mtp",
        };
        format!("{s}://{}", self.host)
    }
}

const MDNS: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);
const WSD: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 3702);
const SERVICES: [(&str, Scheme); 2] = [("_smb._tcp.local", Scheme::Smb), ("_ftp._tcp.local", Scheme::Ftp)];
/// Cuanto se espera a los rezagados.
const WAIT: Duration = Duration::from_millis(4500);

/// Donde esta cada equipo que el sistema no sabe encontrar por su nombre: se aprende al buscarlos.
static KNOWN: Mutex<(Option<PathBuf>, BTreeMap<String, Ipv4Addr>)> = Mutex::new((None, BTreeMap::new()));

pub(crate) fn init(dir: Option<&Path>) {
    let f = dir.map(|d| d.join("equipos.txt"));
    let old = f.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    let m = old.lines().filter_map(|l| l.split_once(' ')).filter_map(|(h, i)| Some((h.to_string(), i.trim().parse().ok()?))).collect();
    *KNOWN.lock().unwrap() = (f, m);
}

pub(crate) fn known(host: &str) -> Option<Ipv4Addr> {
    KNOWN.lock().unwrap().1.get(&host.to_lowercase()).copied()
}

fn learn(n: &Near) {
    let mut k = KNOWN.lock().unwrap();
    // Sin el puerto, si lo lleva.
    let host = n.host.split(':').next().unwrap_or("").to_string();
    if host.parse::<IpAddr>().is_ok() || k.1.insert(host, n.ip) == Some(n.ip) {
        return;
    }
    if let Some(f) = &k.0 {
        let _ = std::fs::write(f, k.1.iter().map(|(h, i)| format!("{h} {i}\n")).collect::<String>());
    }
}

/// Busca otra vez un equipo que ha cambiado de sitio.
pub(crate) fn again(host: &str) -> Option<Ipv4Addr> {
    let mut at = None;
    find(&mut |n| {
        if n.host.split(':').next().is_some_and(|h| h.eq_ignore_ascii_case(host)) {
            at = Some(n.ip);
        }
        at.is_none()
    });
    at
}

/// Busca durante unos segundos y va contando lo que encuentra. `found` devuelve si hay que seguir.
pub fn find(found: &mut dyn FnMut(Near) -> bool) {
    let mut here = locals();
    if here.is_empty() {
        here.push(Ipv4Addr::UNSPECIFIED);
    }
    // Un enchufe por cada red a la que se esta conectado: asi se pregunta en todas.
    let socks: Vec<(UdpSocket, bool)> = here
        .iter()
        .flat_map(|a| [(*a, true), (*a, false)])
        .filter_map(|(a, dns)| {
            let s = UdpSocket::bind((a, 0)).ok()?;
            s.set_nonblocking(true).ok()?;
            Some((s, dns))
        })
        .collect();
    let ask = |dns: bool, b: &[u8]| {
        for (s, _) in socks.iter().filter(|s| s.1 == dns) {
            let _ = s.send_to(b, if dns { MDNS } else { WSD });
        }
    };
    let ask_all = || {
        ask(true, &query(&SERVICES.map(|s| (s.0.to_string(), PTR))));
        ask(false, probe().as_bytes());
    };
    let (tx, rx) = std::sync::mpsc::channel::<Near>();
    let (mut names, mut seen, mut met) = (Names::default(), HashSet::new(), HashSet::new());
    let t = Instant::now();
    ask_all();
    let mut repeated = false;
    let mut b = vec![0; 65536];
    // Lo mismo dicho de las dos maneras es un solo equipo.
    let mut tell = |n: Near| -> bool {
        if n.ip.is_loopback() || !seen.insert((n.ip, n.scheme as u8)) {
            return true;
        }
        learn(&n);
        found(n)
    };
    while t.elapsed() < WAIT {
        if !repeated && t.elapsed() > Duration::from_millis(900) {
            // Los avisos de la red se pierden a veces.
            repeated = true;
            ask_all();
        }
        let mut any = false;
        for (s, dns) in &socks {
            while let Ok((n, from)) = s.recv_from(&mut b) {
                any = true;
                let IpAddr::V4(ip) = from.ip() else { continue };
                if *dns {
                    let more = names.read(&b[..n]);
                    if !more.is_empty() {
                        ask(true, &query(&more));
                    }
                    for n in names.ready() {
                        if !tell(n) {
                            return;
                        }
                    }
                } else {
                    let x = String::from_utf8_lossy(&b[..n]);
                    let Some(id) = tag(&x, "Address").filter(|i| !i.contains("anonymous")).map(String::from) else { continue };
                    match tag(&x, "XAddrs").map(String::from) {
                        Some(at) if met.insert(id.clone()) => {
                            // Falta preguntarle como se llama, y si es un ordenador: tambien contestan las impresoras.
                            let tx = tx.clone();
                            std::thread::spawn(move || {
                                if let Some(name) = computer(&at, ip, &id) {
                                    let host = name.to_lowercase();
                                    let _ = tx.send(Near { name, host, ip, scheme: Scheme::Smb });
                                }
                            });
                        }
                        Some(_) => {}
                        None => drop(s.send_to(resolve(&id).as_bytes(), WSD)),
                    }
                }
            }
        }
        while let Ok(n) = rx.try_recv() {
            any = true;
            if !tell(n) {
                return;
            }
        }
        if !any {
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

/// Las direcciones de este equipo, una por cada red.
fn locals() -> Vec<Ipv4Addr> {
    let mut v: Vec<Ipv4Addr> = Vec::new();
    #[cfg(target_os = "linux")]
    // SAFETY: la lista la da el sistema, se recorre entera y se devuelve.
    unsafe {
        let mut list = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) == 0 {
            let mut i = list;
            while let Some(a) = i.as_ref() {
                if let Some(s) = a.ifa_addr.as_ref().filter(|s| i32::from(s.sa_family) == libc::AF_INET && a.ifa_flags & libc::IFF_UP as u32 != 0) {
                    v.push(u32::from_be((*std::ptr::from_ref(s).cast::<libc::sockaddr_in>()).sin_addr.s_addr).into());
                }
                i = a.ifa_next;
            }
            libc::freeifaddrs(list);
        }
    }
    #[cfg(windows)]
    {
        use std::net::ToSocketAddrs;
        let name = std::env::var("COMPUTERNAME").unwrap_or_default();
        v.extend((name.as_str(), 0).to_socket_addrs().into_iter().flatten().filter_map(|a| if let IpAddr::V4(i) = a.ip() { Some(i) } else { None }));
    }
    v.retain(|a| !a.is_loopback() && !a.is_unspecified());
    v.sort();
    v.dedup();
    v
}

const A: u16 = 1;
const PTR: u16 = 12;
const SRV: u16 = 33;

fn query(v: &[(String, u16)]) -> Vec<u8> {
    let mut b = vec![0, 0, 0, 0, 0, v.len() as u8, 0, 0, 0, 0, 0, 0];
    for (n, kind) in v {
        for l in labels(n).iter().filter(|l| l.len() < 64) {
            b.push(l.len() as u8);
            b.extend(l.bytes());
        }
        b.push(0);
        b.extend(kind.to_be_bytes());
        // Que contesten solo a quien pregunta.
        b.extend([0x80, 1]);
    }
    b
}

/// Un punto que sea parte de un nombre lleva delante una barra.
fn labels(n: &str) -> Vec<String> {
    let (mut v, mut now, mut c) = (Vec::new(), String::new(), n.chars());
    while let Some(x) = c.next() {
        match x {
            '\\' => now.extend(c.next()),
            '.' => v.push(std::mem::take(&mut now)),
            x => now.push(x),
        }
    }
    v.push(now);
    v.retain(|l| !l.is_empty());
    v
}

/// Lo que se va sabiendo por mDNS: quien ofrece algo, en que equipo esta, y donde esta el equipo.
#[derive(Default)]
struct Names {
    offers: Vec<(String, Scheme)>,
    hosts: HashMap<String, (String, u16)>,
    ips: HashMap<String, Ipv4Addr>,
    asked: HashSet<(String, u16)>,
    told: HashSet<String>,
}

impl Names {
    /// Apunta una respuesta y devuelve lo que falta por preguntar.
    fn read(&mut self, b: &[u8]) -> Vec<(String, u16)> {
        let _ = self.records(b);
        let mut v = Vec::new();
        for (o, _) in &self.offers {
            match self.hosts.get(o) {
                None => v.push((o.clone(), SRV)),
                Some((h, _)) if !self.ips.contains_key(h) => v.push((h.clone(), A)),
                _ => {}
            }
        }
        v.retain(|q| self.asked.insert(q.clone()));
        v
    }
    fn records(&mut self, b: &[u8]) -> Option<()> {
        let n = |i: usize| Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]));
        // Solo respuestas.
        if n(2)? & 0x8000 == 0 {
            return None;
        }
        let mut at = 12;
        for _ in 0..n(4)? {
            at = name(b, at)?.1 + 4;
        }
        for _ in 0..n(6)?.checked_add(n(8)?)?.checked_add(n(10)?)? {
            let (who, i) = name(b, at)?;
            let (kind, len) = (n(i)?, n(i + 8)? as usize);
            let d = i + 10;
            let data = b.get(d..d + len)?;
            match kind {
                PTR => {
                    let what = name(b, d)?.0;
                    if let Some((_, s)) = SERVICES.iter().find(|s| s.0.eq_ignore_ascii_case(&who)) {
                        if self.offers.len() < 500 && !self.offers.iter().any(|o| o.0 == what) {
                            self.offers.push((what, *s));
                        }
                    }
                }
                SRV => drop(self.hosts.insert(who, (name(b, d + 6)?.0.to_lowercase(), n(d + 4)?))),
                A if len == 4 => drop(self.ips.insert(who.to_lowercase(), Ipv4Addr::new(data[0], data[1], data[2], data[3]))),
                _ => {}
            }
            at = d + len;
        }
        Some(())
    }
    /// Los que ya se conocen enteros y aun no se han contado.
    fn ready(&mut self) -> Vec<Near> {
        let mut v = Vec::new();
        for (o, s) in &self.offers {
            let Some((h, port)) = self.hosts.get(o) else { continue };
            let Some(ip) = self.ips.get(h) else { continue };
            if self.told.insert(o.clone()) {
                let normal = if *s == Scheme::Smb { 445 } else { 21 };
                let host = if *port == normal { h.clone() } else { format!("{h}:{port}") };
                v.push(Near { name: labels(o).swap_remove(0), host, ip: *ip, scheme: *s });
            }
        }
        v
    }
}

/// Un nombre, que puede seguir en otro sitio del mensaje, y donde acaba.
fn name(b: &[u8], mut at: usize) -> Option<(String, usize)> {
    let (mut s, mut end, mut hops) = (String::new(), None, 0);
    loop {
        let n = *b.get(at)? as usize;
        if n >= 0xC0 {
            end = end.or(Some(at + 2));
            at = (n & 0x3F) << 8 | *b.get(at + 1)? as usize;
            hops += 1;
            if hops > 20 {
                return None;
            }
        } else if n == 0 {
            return Some((s, end.unwrap_or(at + 1)));
        } else {
            let l = String::from_utf8_lossy(b.get(at + 1..at + 1 + n)?).into_owned();
            if !s.is_empty() {
                s.push('.');
            }
            s += &l.replace('\\', "\\\\").replace('.', "\\.");
            if s.len() > 1000 {
                return None;
            }
            at += 1 + n;
        }
    }
}

/// Un identificador distinto cada vez.
fn uuid() -> String {
    use std::hash::{BuildHasher, Hasher};
    let r = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    let (a, b) = (r(), r());
    format!("urn:uuid:{:08x}-{:04x}-4{:03x}-a{:03x}-{:012x}", a >> 32, a >> 16 & 0xffff, a & 0xfff, b >> 48 & 0xfff, b & 0xffff_ffff_ffff)
}

fn soap(to: &str, action: &str, more: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><soap:Envelope xmlns:soap=\"http://www.w3.org/2003/05/soap-envelope\" xmlns:wsa=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\" xmlns:wsd=\"http://schemas.xmlsoap.org/ws/2005/04/discovery\" xmlns:wsdp=\"http://schemas.xmlsoap.org/ws/2006/02/devprof\"><soap:Header><wsa:To>{to}</wsa:To><wsa:Action>{action}</wsa:Action><wsa:MessageID>{}</wsa:MessageID>{more}</soap:Header><soap:Body>{body}</soap:Body></soap:Envelope>",
        uuid()
    )
}
const ALL: &str = "urn:schemas-xmlsoap-org:ws:2005:04:discovery";
const DISCOVERY: &str = "http://schemas.xmlsoap.org/ws/2005/04/discovery";

fn probe() -> String {
    soap(ALL, &format!("{DISCOVERY}/Probe"), "", "<wsd:Probe><wsd:Types>wsdp:Device</wsd:Types></wsd:Probe>")
}
fn resolve(id: &str) -> String {
    soap(ALL, &format!("{DISCOVERY}/Resolve"), "", &format!("<wsd:Resolve><wsa:EndpointReference><wsa:Address>{id}</wsa:Address></wsa:EndpointReference></wsd:Resolve>"))
}

/// El texto de una etiqueta, lleve el prefijo que lleve.
fn tag<'t>(x: &'t str, name: &str) -> Option<&'t str> {
    let mut rest = x;
    loop {
        let i = rest.find('<')?;
        rest = &rest[i + 1..];
        let end = rest.find('>')?;
        let full = rest[..end].split_whitespace().next().unwrap_or("");
        if full.rsplit(':').next() == Some(name) && !full.starts_with('/') && !rest[..end].ends_with('/') {
            let t = &rest[end + 1..];
            return Some(t[..t.find('<')?].trim()).filter(|t| !t.is_empty());
        }
    }
}

/// Le pregunta a un equipo como se llama. `None`: no es un ordenador, o no contesta.
fn computer(at: &str, ip: Ipv4Addr, id: &str) -> Option<String> {
    let mine = format!("http://{ip}");
    // De las direcciones que da, la de la red por la que ha contestado: las demas pueden no llegar hasta aqui, y no se pregunta a terceros.
    let url = at.split_whitespace().find(|u| u.strip_prefix(&mine).is_some_and(|r| r.is_empty() || r.starts_with([':', '/'])))?;
    let rest = &url["http://".len()..];
    let (auth, path) = rest.split_once('/').unwrap_or((rest, ""));
    let port = auth.rsplit_once(':').map_or(Some(80), |p| p.1.parse().ok())?;
    let body = soap(id, "http://schemas.xmlsoap.org/ws/2004/09/transfer/Get", &format!("<wsa:ReplyTo><wsa:Address>http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous</wsa:Address></wsa:ReplyTo><wsa:From><wsa:Address>{}</wsa:Address></wsa:From>", uuid()), "");
    let limit = Duration::from_secs(2);
    let mut s = TcpStream::connect_timeout(&SocketAddr::from((ip, port)), limit).ok()?;
    s.set_read_timeout(Some(limit)).ok()?;
    s.set_write_timeout(Some(limit)).ok()?;
    write!(s, "POST /{path} HTTP/1.1\r\nHost: {auth}\r\nContent-Type: application/soap+xml\r\nUser-Agent: DOCFiles\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).ok()?;
    let (mut b, mut part) = (Vec::new(), [0; 4096]);
    let t = Instant::now();
    while b.len() < 256 << 10 && t.elapsed() < limit * 2 {
        match s.read(&mut part) {
            Ok(n) if n > 0 => b.extend(&part[..n]),
            _ => break,
        }
        if tag(&String::from_utf8_lossy(&b), "Computer").is_some() {
            break;
        }
    }
    // «PC-DE-ANA/Workgroup:CASA», o con «\» y un dominio delante.
    let x = String::from_utf8_lossy(&b);
    let c = tag(&x, "Computer")?.split('/').next()?;
    let c = c.rsplit('\\').next()?.trim();
    (!c.is_empty() && c.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c))).then(|| c.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(b: &mut Vec<u8>, n: &str) {
        for l in labels(n) {
            b.push(l.len() as u8);
            b.extend(l.bytes());
        }
        b.push(0);
    }

    #[test]
    fn respuestas_de_mdns() {
        // Una respuesta con el nombre de la segunda parte apuntando a la primera, y lo demas en otra.
        let mut b = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        put(&mut b, "_smb._tcp.local");
        b.extend([0, 12, 0, 1, 0, 0, 0, 9]);
        let own = "NAS v1.2";
        b.extend([0, own.len() as u8 + 3, own.len() as u8]);
        b.extend(own.bytes());
        b.extend([0xC0, 12]);
        let mut n = Names::default();
        let full = "NAS v1\\.2._smb._tcp.local".to_string();
        assert_eq!(n.read(&b), [(full.clone(), SRV)]);
        assert!(n.read(&b).is_empty() && n.ready().is_empty());
        let mut b = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 1];
        put(&mut b, &full);
        b.extend([0, 33, 0x80, 1, 0, 0, 0, 9, 0, 6 + 11, 0, 0, 0, 0, 0x01, 0xBD]);
        put(&mut b, "Nas.local");
        put(&mut b, "nas.LOCAL");
        b.extend([0, 1, 0x80, 1, 0, 0, 0, 9, 0, 4, 192, 168, 1, 5]);
        assert!(n.read(&b).is_empty());
        let v = n.ready();
        assert_eq!(v, [Near { name: "NAS v1.2".into(), host: "nas.local".into(), ip: Ipv4Addr::new(192, 168, 1, 5), scheme: Scheme::Smb }]);
        assert_eq!(v[0].root(), "smb://nas.local");
        assert!(n.ready().is_empty());
        // La pregunta se puede volver a leer, y nada cortado o roto lo hace fallar.
        assert_eq!(name(&query(&[(full.clone(), SRV)]), 12).unwrap().0, full);
        for i in 0..b.len() {
            Names::default().read(&b[..i]);
        }
        assert_eq!(name(&[0xC0, 0], 0), None);
    }

    #[test]
    fn etiquetas() {
        let x = "<?xml?><a:E xmlns=\"z\"><a:XAddrs/><b:Computer x=\"1\"> PC-ANA/Workgroup:CASA </b:Computer></a:E>";
        assert_eq!(tag(x, "Computer"), Some("PC-ANA/Workgroup:CASA"));
        assert_eq!((tag(x, "XAddrs"), tag(x, "Nada"), tag("<", "x")), (None, None, None));
        assert_ne!(uuid(), uuid());
        assert_eq!(uuid().len(), "urn:uuid:".len() + 36);
    }

    /// Lo que haya en la red de verdad.
    #[test]
    #[ignore]
    fn en_la_red() {
        let t = Instant::now();
        find(&mut |n| {
            println!("{:?} {n:?}", t.elapsed());
            true
        });
    }
}
