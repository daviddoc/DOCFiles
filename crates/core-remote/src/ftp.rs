//! FTP, con cifrado o sin el.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{ring, verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned, SupportedProtocolVersion};

use crate::{broken, near, need, pool, Addr, Cert, Feed, Item, Scheme, Server, Sink};

const CONNECT: Duration = Duration::from_secs(8);
const ANSWER: Duration = Duration::from_secs(30);

struct Ftp {
    s: Wire,
    /// La carpeta donde deja el servidor al entrar: la raiz de la direccion.
    home: String,
    mlsd: bool,
    mfmt: bool,
    /// Se entro sin cuenta.
    guest: bool,
}

enum Stream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Plain(s) => s,
            Self::Tls(s) => &s.sock,
        }
    }
    /// Dice que no va a escribir mas.
    fn end(&mut self) -> io::Result<()> {
        self.flush()?;
        if let Self::Tls(s) = self {
            s.conn.send_close_notify();
            s.flush()?;
        }
        self.tcp().shutdown(Shutdown::Write)
    }
}
impl Read for Stream {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(b),
            // Hay servidores que cuelgan sin despedirse. Si llego entero lo dicen la respuesta y el tamaño.
            Self::Tls(s) => s.read(b).or_else(|e| if e.kind() == io::ErrorKind::UnexpectedEof { Ok(0) } else { Err(e) }),
        }
    }
}
impl Write for Stream {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(b),
            Self::Tls(s) => s.write(b),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

struct Reply {
    code: u16,
    text: String,
}

/// La conversacion con el servidor.
struct Wire {
    c: Stream,
    buf: Vec<u8>,
    tls: Option<(Arc<ClientConfig>, ServerName<'static>)>,
    peer: IpAddr,
    /// No entiende `EPSV`.
    old: bool,
    /// Manda los nombres en la codificacion antigua, no en UTF-8.
    latin: bool,
}

impl Wire {
    fn new(s: TcpStream) -> io::Result<Self> {
        Ok(Self { peer: s.peer_addr()?.ip(), c: Stream::Plain(s), buf: Vec::new(), tls: None, old: false, latin: false })
    }
    fn wrap(s: TcpStream, t: &(Arc<ClientConfig>, ServerName<'static>)) -> io::Result<Stream> {
        let mut s = StreamOwned::new(ClientConnection::new(t.0.clone(), t.1.clone()).map_err(io::Error::other)?, s);
        while s.conn.is_handshaking() {
            s.conn.complete_io(&mut s.sock)?;
        }
        Ok(Stream::Tls(Box::new(s)))
    }
    /// Cifra desde aqui.
    fn secure(mut self, t: (Arc<ClientConfig>, ServerName<'static>)) -> io::Result<Self> {
        if let Stream::Plain(s) = self.c {
            self.c = Self::wrap(s, &t)?;
            self.tls = Some(t);
            // Lo que hubiera llegado de mas lo pudo colar cualquiera: se descarta.
            self.buf.clear();
        }
        Ok(self)
    }
    fn words(&mut self, b: &[u8]) -> String {
        std::str::from_utf8(b).map(String::from).unwrap_or_else(|_| {
            self.latin = true;
            b.iter().map(|b| *b as char).collect()
        })
    }
    fn line(&mut self) -> io::Result<String> {
        loop {
            if let Some(n) = self.buf.iter().position(|b| *b == b'\n') {
                let l: Vec<u8> = self.buf.drain(..=n).collect();
                return Ok(self.words(l.trim_ascii_end()));
            }
            let mut b = [0; 4096];
            let n = self.c.read(&mut b)?;
            if n == 0 || self.buf.len() > 1 << 20 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "el servidor ha colgado"));
            }
            self.buf.extend_from_slice(&b[..n]);
        }
    }
    fn reply(&mut self) -> io::Result<Reply> {
        let first = self.line()?;
        let code = first.get(..3).and_then(|c| c.parse().ok()).ok_or_else(|| io::Error::new(io::ErrorKind::ConnectionAborted, "no contesta como un FTP"))?;
        let mut text = first.get(4..).unwrap_or("").to_string();
        // «211-» abre una respuesta de varias lineas, que cierra «211 ».
        if first.as_bytes().get(3) == Some(&b'-') {
            let end = format!("{code:03} ");
            for n in 0.. {
                let l = self.line()?;
                if l.starts_with(&end) || l == end.trim_end() || n > 10_000 {
                    break;
                }
                text = text + "\n" + &l;
            }
        }
        Ok(Reply { code, text })
    }
    fn send(&mut self, cmd: &str) -> io::Result<()> {
        // Un salto de linea en un nombre seria otra orden.
        if cmd.contains(['\r', '\n']) {
            return Err(io::Error::new(io::ErrorKind::InvalidFilename, "el nombre no vale en un FTP"));
        }
        let mut b: Vec<u8> = if self.latin && cmd.chars().all(|c| (c as u32) < 256) { cmd.chars().map(|c| c as u8).collect() } else { cmd.into() };
        b.extend_from_slice(b"\r\n");
        self.c.write_all(&b)?;
        self.c.flush()
    }
    /// Manda una orden y exige que salga bien.
    fn ask(&mut self, cmd: &str) -> io::Result<Reply> {
        self.send(cmd)?;
        self.good()
    }
    fn good(&mut self) -> io::Result<Reply> {
        let r = self.reply()?;
        if (200..400).contains(&r.code) { Ok(r) } else { Err(error(&r)) }
    }
    fn port(&mut self) -> io::Result<u16> {
        let odd = || io::Error::new(io::ErrorKind::ConnectionAborted, "el servidor no dice por dónde mandar los datos");
        if !self.old {
            self.send("EPSV")?;
            let r = self.reply()?;
            if r.code == 229 {
                return r.text.rsplit('(').next().and_then(|s| s.trim_start_matches('|').split('|').next()?.parse().ok()).ok_or_else(odd);
            }
            self.old = true;
        }
        let r = self.ask("PASV")?;
        // De la direccion que da solo se usa el puerto: detras de un router suele ser la de dentro, y podria ser la de otro.
        let v: Vec<u16> = r.text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
        let [.., a, b] = v[..] else { return Err(odd()) };
        if a > 255 || b > 255 { Err(odd()) } else { Ok(a << 8 | b) }
    }
    /// Abre la conexion de datos de una orden.
    fn data(&mut self, cmd: &str, from: u64) -> io::Result<Stream> {
        let to = SocketAddr::new(self.peer, self.port()?);
        let s = TcpStream::connect_timeout(&to, CONNECT)?;
        timed(&s);
        if from > 0 {
            self.ask(&format!("REST {from}"))?;
        }
        self.send(cmd)?;
        let r = self.reply()?;
        if !(100..200).contains(&r.code) {
            return Err(error(&r));
        }
        match &self.tls {
            Some(t) => Self::wrap(s, t),
            None => Ok(Stream::Plain(s)),
        }
    }
    fn lines(&mut self, cmd: &str) -> io::Result<Vec<String>> {
        let mut s = self.data(cmd, 0)?;
        let mut b = Vec::new();
        s.read_to_end(&mut b)?;
        drop(s);
        self.good()?;
        Ok(b.split(|c| *c == b'\n').map(|l| l.trim_ascii_end()).filter(|l| !l.is_empty()).map(|l| self.words(l)).collect())
    }
}

/// Compara el certificado con el que el usuario dio por bueno, como hace SSH. Ninguna autoridad firma los de casa.
#[derive(Debug)]
struct Known {
    want: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
    p: Arc<CryptoProvider>,
}

fn print(der: &[u8]) -> String {
    let rustls::SupportedCipherSuite::Tls13(c) = ring::cipher_suite::TLS13_AES_128_GCM_SHA256 else { unreachable!() };
    c.common.hash_provider.hash(der).as_ref().iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

impl ServerCertVerifier for Known {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let p = print(cert);
        if self.want.as_ref() == Some(&p) {
            return Ok(ServerCertVerified::assertion());
        }
        *self.seen.lock().unwrap() = Some(p);
        Err(rustls::Error::General("certificado desconocido".into()))
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(m, c, d, &self.p.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(m, c, d, &self.p.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.p.signature_verification_algorithms.supported_schemes()
    }
}

/// Las direcciones de un equipo por su nombre o, si nadie lo conoce, por su nombre en la red de casa.
pub fn resolve(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    let v = |h: &str| (h, port).to_socket_addrs().map(Vec::from_iter).ok().filter(|v| !v.is_empty());
    v(host)
        .or_else(|| (!host.contains(['.', ':'])).then(|| v(&format!("{host}.local"))).flatten())
        .or_else(|| near::known(host).map(|i| vec![(i, port).into()]))
        .ok_or_else(|| io::Error::new(io::ErrorKind::HostUnreachable, format!("no se encuentra ningún equipo llamado «{host}»")))
}

pub fn dial(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::from(io::ErrorKind::HostUnreachable);
    for a in resolve(host, port)? {
        match TcpStream::connect_timeout(&a, CONNECT) {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    // Un equipo que solo conocemos por haberlo buscado puede tener ya otra direccion.
    let lost = last.kind() != io::ErrorKind::ConnectionRefused;
    if let Some(i) = near::known(host).filter(|_| lost).and_then(|old| near::again(host).filter(|i| *i != old)) {
        if let Ok(s) = TcpStream::connect_timeout(&(i, port).into(), CONNECT) {
            return Ok(s);
        }
    }
    Err(silent(last, host))
}

/// Si acepta que se le llame. No dice nada mas, ni entra.
pub fn answers(host: &str, port: u16) -> bool {
    resolve(host, port).is_ok_and(|v| v.iter().any(|a| TcpStream::connect_timeout(a, Duration::from_secs(5)).is_ok()))
}

pub fn silent(e: io::Error, host: &str) -> io::Error {
    let why = match e.kind() {
        io::ErrorKind::ConnectionRefused => format!("«{host}» está encendido pero no ofrece ese servicio"),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::HostUnreachable | io::ErrorKind::NetworkUnreachable => format!("«{host}» no contesta"),
        _ => format!("no se puede conectar con «{host}»: {e}"),
    };
    io::Error::new(e.kind(), why)
}

fn timed(s: &TcpStream) {
    let _ = s.set_read_timeout(Some(ANSWER));
    let _ = s.set_write_timeout(Some(ANSWER));
    let _ = s.set_nodelay(true);
}

pub fn connect(a: &Addr, acc: Option<(String, String)>) -> io::Result<Box<dyn Server>> {
    if a.scheme == Scheme::Ftp {
        return enter(a, acc, &[]);
    }
    // Muchos servidores exigen que las conexiones de datos continuen la sesion de la principal. Con TLS 1.3 cada pase vale una vez y se
    // acaban; con el 1.2 dura. El 1.3, solo si el otro no admite el 1.2.
    match enter(a, acc.clone(), &[&rustls::version::TLS12]) {
        Err(e) if e.kind() == io::ErrorKind::InvalidData || e.kind() == io::ErrorKind::ConnectionAborted => enter(a, acc, &[&rustls::version::TLS13]).map_err(|_| e),
        r => r,
    }
}

fn enter(a: &Addr, acc: Option<(String, String)>, tls_versions: &[&'static SupportedProtocolVersion]) -> io::Result<Box<dyn Server>> {
    let tcp = dial(&a.host, a.port.unwrap_or(21))?;
    timed(&tcp);
    let mut s = Wire::new(tcp)?;
    if a.scheme == Scheme::Ftps {
        let seen = Arc::new(Mutex::new(None));
        let want = pool::trusted(a);
        #[allow(deprecated)]
        let p = Arc::new(ring::default_provider());
        let c = ClientConfig::builder_with_provider(p.clone())
            .with_protocol_versions(tls_versions)
            .map_err(io::Error::other)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Known { want: want.clone(), seen: seen.clone(), p }))
            .with_no_client_auth();
        let name = ServerName::try_from(a.host.clone()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "el nombre del servidor no vale"))?;
        let t = (Arc::new(c), name);
        // Por el puerto 990 se habla cifrado desde el principio.
        let now = a.port == Some(990);
        if !now {
            s.good()?;
            s.send("AUTH TLS")?;
            if s.reply()?.code != 234 {
                return Err(io::Error::new(io::ErrorKind::Unsupported, "este servidor no admite cifrado: escríbelo con ftp:// en vez de ftps://"));
            }
        }
        s = s.secure(t).map_err(|e| match seen.lock().unwrap().take() {
            Some(print) => io::Error::new(io::ErrorKind::PermissionDenied, Cert { print, changed: want.is_some() }),
            None => e,
        })?;
        if now {
            s.good()?;
        }
        s.ask("PBSZ 0")?;
        s.ask("PROT P")?;
    } else {
        s.good()?;
    }
    let guest = acc.is_none();
    let (user, pass) = acc.unwrap_or_else(|| ("anonymous".into(), "docfiles@".into()));
    let no = |e: io::Error| if broken(&e) { e } else { need(!guest) };
    // 331: falta la contraseña. 230: con el usuario basta.
    if s.ask(&format!("USER {user}")).map_err(no)?.code == 331 {
        s.ask(&format!("PASS {pass}")).map_err(no)?;
    }
    s.send("FEAT")?;
    let f = s.reply().map(|r| r.text.to_uppercase())?;
    let has = |k: &str| f.lines().any(|x| x.trim().split(' ').next() == Some(k));
    if has("UTF8") {
        s.send("OPTS UTF8 ON")?;
        s.reply()?;
    }
    s.ask("TYPE I")?;
    // «257 "/home/ana" es la carpeta actual»; una comilla del nombre viene doble.
    let r = s.ask("PWD")?.text;
    let home = r.split_once('"').and_then(|(_, r)| r.rsplit_once('"')).map_or(String::new(), |(h, _)| h.replace("\"\"", "\"")).trim_end_matches('/').to_string();
    Ok(Box::new(Ftp { s, home, mlsd: has("MLST") || has("MLSD"), mfmt: has("MFMT"), guest }))
}

fn error(r: &Reply) -> io::Error {
    use io::ErrorKind::*;
    let text = r.text.trim();
    let low = text.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| low.contains(w));
    let gone = has(&["no such", "not found", "not exist", "n't exist", "cannot find", "no existe"]);
    let k = match r.code {
        421 | 425 | 426 => ConnectionAborted,
        452 | 552 => StorageFull,
        530 | 532 => return need(true),
        500..=504 => Unsupported,
        _ if has(&["permission", "denied", "not allowed", "permiso"]) => PermissionDenied,
        _ if gone => NotFound,
        _ if has(&["not empty"]) => DirectoryNotEmpty,
        _ if has(&["exist"]) => AlreadyExists,
        553 => PermissionDenied,
        // Sirve para todo: se enseña lo que ha dicho.
        550 => NotFound,
        _ => return io::Error::other(format!("el servidor responde: {text}")),
    };
    if k == NotFound && !gone || matches!(k, ConnectionAborted | Unsupported) {
        return io::Error::new(k, format!("el servidor responde: {text}"));
    }
    k.into()
}

/// `type=file;size=12;modify=20260102030405; nombre con espacios`
fn mlsd(l: &str) -> Option<Item> {
    let (facts, name) = l.split_once(' ')?;
    let mut i = Item { name: name.into(), dir: false, link: false, hidden: name.starts_with('.'), size: 0, modified: None };
    for f in facts.split(';') {
        let Some((k, v)) = f.split_once('=') else { continue };
        match k.to_lowercase().as_str() {
            "type" => {
                let v = v.to_lowercase();
                if v == "cdir" || v == "pdir" {
                    return None;
                }
                i.dir = v == "dir";
                i.link = v.contains("link");
            }
            "size" => i.size = v.parse().unwrap_or(0),
            "modify" => i.modified = stamp(v),
            _ => {}
        }
    }
    Some(i)
}

/// Los dias desde 1970, segun el calendario.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1 - 719_468
}

fn stamp(v: &str) -> Option<SystemTime> {
    let n = |r: std::ops::Range<usize>| v.get(r)?.parse::<i64>().ok();
    let s = days(n(0..4)?, n(4..6)?, n(6..8)?) * 86_400 + n(8..10)? * 3600 + n(10..12)? * 60 + n(12..14)?;
    Some(UNIX_EPOCH + Duration::from_secs(u64::try_from(s).ok()?))
}

/// Lo contrario de `stamp`.
fn text(t: SystemTime) -> Option<String> {
    let s = t.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    let z = s / 86_400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    Some(format!("{y:04}{m:02}{:02}{:02}{:02}{:02}", doy - (153 * mp + 2) / 5 + 1, s / 3600 % 24, s / 60 % 60, s % 60))
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// Las palabras de una linea y donde empieza cada una.
fn split(l: &str) -> Vec<(usize, &str)> {
    let mut v = Vec::new();
    let mut from = None;
    for (i, c) in l.char_indices().chain([(l.len(), ' ')]) {
        match (from, c == ' ') {
            (None, false) => from = Some(i),
            (Some(f), true) => {
                v.push((f, &l[f..i]));
                from = None;
            }
            _ => {}
        }
    }
    v
}

/// Una linea de `LIST`, que nadie ha normalizado nunca: la de Unix, `drwxr-xr-x 2 ana ana 4096 Nov  5 13:46 nombre`, y la de Windows,
/// `11-05-26  01:46PM  <DIR>  nombre`. `now`: para saber de que año es «Nov 5».
fn list(l: &str, now: SystemTime) -> Option<Item> {
    let w = split(l);
    let item = |name: &str, dir, link, size, modified| (!name.is_empty() && name != "." && name != "..").then(|| Item { name: name.into(), dir, link, hidden: name.starts_with('.'), size, modified });
    let hm = |s: &str| s.split_once(':').and_then(|(h, m)| Some((h.parse::<i64>().ok()?, m.get(..2)?.parse::<i64>().ok()?)));
    let at = |y, m, d, (h, n): (i64, i64)| u64::try_from(days(y, m, d) * 86_400 + h * 3600 + n * 60).ok().map(|s| UNIX_EPOCH + Duration::from_secs(s));
    if l.starts_with(|c: char| c.is_ascii_digit()) {
        let d: Vec<i64> = w.first()?.1.split('-').filter_map(|n| n.parse().ok()).collect();
        let [m, d, y] = d[..] else { return None };
        let (t, kind, name) = (w.get(1)?.1, w.get(2)?.1, w.get(3)?.0);
        let (mut h, n) = hm(t)?;
        if t.ends_with("PM") && h < 12 {
            h += 12;
        } else if t.ends_with("AM") && h == 12 {
            h = 0;
        }
        let y = if y < 70 { y + 2000 } else if y < 100 { y + 1900 } else { y };
        return item(&l[name..], kind == "<DIR>", false, kind.parse().unwrap_or(0), at(y, m, d, (h, n)));
    }
    if !l.starts_with(['d', '-', 'l']) {
        return None;
    }
    // Hay servidores que no ponen el grupo: se cuenta desde la fecha.
    let (i, size, when) = (3..w.len().min(8)).find_map(|i| {
        let x = w[i].1;
        if let Some(m) = MONTHS.iter().position(|m| x.eq_ignore_ascii_case(m)) {
            let (m, d, t) = (m as i64 + 1, w.get(i + 1)?.1.parse().ok()?, w.get(i + 2)?.1);
            let when = match hm(t) {
                None => at(t.parse().ok()?, m, d, (0, 0)),
                Some(t) => {
                    let y: i64 = text(now)?[..4].parse().ok()?;
                    at(y, m, d, t).filter(|s| *s <= now + Duration::from_secs(86_400)).or_else(|| at(y - 1, m, d, t))
                }
            };
            return Some((i + 3, w[i - 1].1, when));
        }
        let d: Vec<i64> = x.split('-').filter_map(|n| n.parse().ok()).collect();
        let [y, m, d] = d[..] else { return None };
        Some((i + 2, w[i - 1].1, at(y, m, d, hm(w.get(i + 1)?.1)?)))
    })?;
    // El nombre empieza un espacio despues de la fecha: puede empezar el mismo por espacios.
    let last = w[i - 1];
    let name = l.get(last.0 + last.1.len() + 1..)?;
    let link = l.starts_with('l');
    let name = if link { name.split(" -> ").next()? } else { name };
    let dir = l.starts_with('d');
    item(name, dir, link, if dir { 0 } else { size.parse().unwrap_or(0) }, when)
}

impl Ftp {
    fn full(&self, p: &str) -> String {
        let s = format!("{}{p}", self.home);
        if s.is_empty() { "/".into() } else { s }
    }
    /// Entro sin cuenta y no le dejan: con una cuenta quiza si.
    fn why<T>(&self, r: io::Result<T>) -> io::Result<T> {
        r.map_err(|e| if self.guest && e.kind() == io::ErrorKind::PermissionDenied { need(false) } else { e })
    }
    fn exists(&mut self, full: &str) -> bool {
        if self.mlsd { self.s.ask(&format!("MLST {full}")).is_ok() } else { self.s.ask(&format!("SIZE {full}")).is_ok() || self.s.ask(&format!("CWD {full}")).is_ok() }
    }
    fn act(&mut self, cmd: &str, path: &str) -> io::Result<()> {
        let c = format!("{cmd} {}", self.full(path));
        let r = self.s.ask(&c).map(|_| ());
        self.why(r)
    }
}

impl Server for Ftp {
    fn alive(&mut self) -> bool {
        let _ = self.s.c.tcp().set_read_timeout(Some(Duration::from_secs(5)));
        let ok = self.s.ask("NOOP").is_ok();
        let _ = self.s.c.tcp().set_read_timeout(Some(ANSWER));
        ok
    }

    fn list(&mut self, path: &str) -> io::Result<Vec<Item>> {
        // Entrando antes en ella, sin nombre en la orden: hay servidores que se lian con los espacios.
        self.act("CWD", path)?;
        let v = self.s.lines(if self.mlsd { "MLSD" } else { "LIST" });
        let v = self.why(v)?;
        let now = SystemTime::now();
        let mut v: Vec<Item> = v.iter().filter_map(|l| if self.mlsd { mlsd(l) } else { list(l, now) }).collect();
        // De un enlace no se sabe si lleva a una carpeta hasta que se intenta entrar.
        for i in v.iter_mut().filter(|i| i.link && !i.dir).take(40) {
            i.dir = self.act("CWD", &format!("{path}/{}", i.name)).is_ok();
        }
        Ok(v)
    }

    fn get(&mut self, path: &str, from: u64, sink: &mut Sink) -> io::Result<()> {
        let t = self.s.data(&format!("RETR {}", self.full(path)), from);
        let mut t = self.why(t)?;
        let mut b = vec![0; 256 << 10];
        loop {
            let n = t.read(&mut b)?;
            if n == 0 {
                break;
            }
            sink(&b[..n])?;
        }
        drop(t);
        let r = self.s.good().map(|_| ());
        self.why(r)
    }

    fn put(&mut self, path: &str, feed: &mut Feed, modified: Option<SystemTime>, _: bool) -> io::Result<()> {
        let p = self.full(path);
        let t = self.s.data(&format!("STOR {p}"), 0);
        let mut t = self.why(t)?;
        let mut b = vec![0; 256 << 10];
        loop {
            let n = feed(&mut b)?;
            if n == 0 {
                break;
            }
            t.write_all(&b[..n])?;
        }
        t.end()?;
        drop(t);
        let r = self.s.good().map(|_| ());
        self.why(r)?;
        if let Some(d) = modified.and_then(text) {
            // `MDTM` con fecha no es de la norma, pero lo entienden vsftpd y otros; los demas contestan que no.
            let _ = self.s.ask(&format!("{} {d} {p}", if self.mfmt { "MFMT" } else { "MDTM" }));
        }
        Ok(())
    }

    fn modified(&mut self, path: &str) -> Option<SystemTime> {
        // La lista de los servidores antiguos solo da el dia, o la hora sin segundos.
        if self.mlsd {
            return None;
        }
        let r = self.s.ask(&format!("MDTM {}", self.full(path))).ok()?;
        r.text.split_whitespace().rev().find_map(stamp)
    }

    fn mkdir(&mut self, path: &str) -> io::Result<()> {
        self.act("MKD", path).map_err(|e| if !broken(&e) && self.exists(&self.full(path)) { io::ErrorKind::AlreadyExists.into() } else { e })
    }
    fn rmdir(&mut self, path: &str) -> io::Result<()> {
        // Hay servidores que no quitan la carpeta en la que se esta.
        let _ = self.act("CWD", "");
        self.act("RMD", path)
    }
    fn remove(&mut self, path: &str, _: bool) -> io::Result<()> {
        self.act("DELE", path)
    }
    fn rename(&mut self, from: &str, to: &str, replace: bool) -> io::Result<()> {
        // El servidor sobrescribiria sin avisar.
        if !replace && self.exists(&self.full(to)) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let go = |s: &mut Self| s.act("RNFR", from).and_then(|()| s.act("RNTO", to));
        match go(self) {
            Err(e) if replace && !broken(&e) && self.exists(&self.full(to)) => {
                self.act("DELE", to)?;
                go(self)
            }
            r => r,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fechas_y_listas() {
        for s in ["19700101000000", "20000229235959", "20261223101112", "20240301000000"] {
            assert_eq!(text(stamp(s).unwrap()).unwrap(), s);
        }
        let i = mlsd("type=file;size=12;modify=20260102030405;UNIX.mode=0644; acta; de hoy.txt").unwrap();
        assert_eq!((i.name.as_str(), i.size, i.dir), ("acta; de hoy.txt", 12, false));
        assert!(mlsd("type=OS.unix=slink:/x;modify=20260102030405; enlace").unwrap().link);
        assert!(mlsd("type=cdir;modify=20260102030405; .").is_none());
        assert!(mlsd("basura").is_none());
        let now = stamp("20261223101112").unwrap();
        let l = |s: &str| list(s, now).map(|i| (i.name, i.dir, i.link, i.size, i.modified.and_then(text).unwrap_or_default()));
        let v = |n: &str, d, k, s, t: &str| Some((n.to_string(), d, k, s, t.to_string()));
        assert_eq!(l("-rw-r--r--    1 1001     1001      9437187 Nov 14  2023 b 'x'.bin"), v("b 'x'.bin", false, false, 9437187, "20231114000000"));
        assert_eq!(l("drwxr-xr-x 2 ana  ana 4096 Dec 24 13:46  espacios  dobles"), v(" espacios  dobles", true, false, 0, "20251224134600"));
        assert_eq!(l("-rw-r--r-- 1 ana 12 Dec 23 09:05 sin grupo"), v("sin grupo", false, false, 12, "20261223090500"));
        assert_eq!(l("lrwxrwxrwx 1 a b 7 Jan  5 00:01 atajo -> ../x y"), v("atajo", false, true, 7, "20260105000100"));
        assert_eq!(l("-rw-r--r-- 1 a b 7 2026-03-02 10:20 iso"), v("iso", false, false, 7, "20260302102000"));
        assert_eq!(l("11-05-26  01:46PM       <DIR>          Mis cosas"), v("Mis cosas", true, false, 0, "20261105134600"));
        assert_eq!(l("11-05-2026  12:06AM             1234 a b.txt"), v("a b.txt", false, false, 1234, "20261105000600"));
        for s in ["total 12", "", "-rw", "d 1 2 3 4", "1", "-rw-r--r-- 1 a b 7 Jan"] {
            assert_eq!(l(s), None, "{s}");
        }
    }
}
