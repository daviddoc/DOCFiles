//! Lo justo de D-Bus para atender al portal del escritorio: conectar, leer mensajes y contestar. Las librerias que hay traen un motor
//! asincrono entero para esto.

use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(String),
    Path(String),
    Sig(String),
    /// Un archivo abierto: su puesto entre los que acompañan al mensaje.
    Fd(u32),
    /// La firma de sus elementos, y los elementos. En un diccionario son parejas.
    Array(String, Vec<Value>),
    Struct(Vec<Value>),
    Pair(Box<(Value, Value)>),
    Any(Box<Value>),
}

impl Value {
    pub fn str(&self) -> Option<&str> {
        match self {
            Value::Str(s) | Value::Path(s) => Some(s),
            Value::Any(v) => v.str(),
            _ => None,
        }
    }
    pub fn u32(&self) -> Option<u32> {
        match self {
            Value::U32(n) => Some(*n),
            Value::Any(v) => v.u32(),
            _ => None,
        }
    }
    pub fn bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            Value::Any(v) => v.bool(),
            _ => None,
        }
    }
    pub fn i32(&self) -> Option<i32> {
        match self {
            Value::I32(n) => Some(*n),
            Value::Any(v) => v.i32(),
            _ => None,
        }
    }
    pub fn u64(&self) -> Option<u64> {
        match self {
            Value::U64(n) => Some(*n),
            Value::Any(v) => v.u64(),
            _ => None,
        }
    }
    /// Los elementos de una lista o de una estructura.
    pub fn items(&self) -> &[Value] {
        match self {
            Value::Array(_, v) | Value::Struct(v) => v,
            Value::Any(v) => v.items(),
            _ => &[],
        }
    }
    /// Una lista de octetos: asi van las rutas, que pueden no ser texto. Acaban en un cero.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        let Value::Array(t, v) = (match self {
            Value::Any(v) => v,
            v => v,
        }) else {
            return None;
        };
        let mut b: Vec<u8> = v.iter().filter_map(|x| if let Value::Byte(b) = x { Some(*b) } else { None }).collect();
        while b.last() == Some(&0) {
            b.pop();
        }
        (t == "y").then_some(b)
    }
    /// Lo que hay con ese nombre en un diccionario.
    pub fn get(&self, k: &str) -> Option<&Value> {
        self.items().iter().find_map(|x| if let Value::Pair(p) = x { (p.0.str() == Some(k)).then_some(&p.1) } else { None })
    }
    /// Un diccionario de nombres a cualquier cosa.
    pub fn dict(v: Vec<(&str, Value)>) -> Value {
        Value::Array("{sv}".into(), v.into_iter().map(|(k, v)| Value::Pair(Box::new((Value::Str(k.into()), Value::Any(Box::new(v)))))).collect())
    }
    fn sig(&self) -> String {
        match self {
            Value::Byte(_) => "y".into(),
            Value::Bool(_) => "b".into(),
            Value::I16(_) => "n".into(),
            Value::U16(_) => "q".into(),
            Value::I32(_) => "i".into(),
            Value::U32(_) => "u".into(),
            Value::I64(_) => "x".into(),
            Value::U64(_) => "t".into(),
            Value::F64(_) => "d".into(),
            Value::Str(_) => "s".into(),
            Value::Path(_) => "o".into(),
            Value::Sig(_) => "g".into(),
            Value::Fd(_) => "h".into(),
            Value::Array(t, _) => format!("a{t}"),
            Value::Struct(v) => format!("({})", v.iter().map(Value::sig).collect::<String>()),
            Value::Pair(p) => format!("{{{}{}}}", p.0.sig(), p.1.sig()),
            Value::Any(_) => "v".into(),
        }
    }
    fn write(&self, o: &mut Vec<u8>) {
        fn pad(o: &mut Vec<u8>, n: usize) {
            while o.len() % n != 0 {
                o.push(0);
            }
        }
        macro_rules! num {
            ($n:expr, $size:expr) => {{
                pad(o, $size);
                o.extend($n.to_le_bytes());
            }};
        }
        match self {
            Value::Byte(b) => o.push(*b),
            Value::Bool(b) => num!((*b as u32), 4),
            Value::I16(n) => num!(n, 2),
            Value::U16(n) => num!(n, 2),
            Value::I32(n) => num!(n, 4),
            Value::U32(n) | Value::Fd(n) => num!(n, 4),
            Value::I64(n) => num!(n, 8),
            Value::U64(n) => num!(n, 8),
            Value::F64(n) => num!(n, 8),
            Value::Str(s) | Value::Path(s) => {
                num!((s.len() as u32), 4);
                o.extend(s.as_bytes());
                o.push(0);
            }
            Value::Sig(s) => {
                o.push(s.len() as u8);
                o.extend(s.as_bytes());
                o.push(0);
            }
            Value::Array(t, v) => {
                num!(0u32, 4);
                let at = o.len() - 4;
                pad(o, align(t.as_bytes().first().copied().unwrap_or(b'y')));
                let from = o.len();
                v.iter().for_each(|x| x.write(o));
                let n = (o.len() - from) as u32;
                o[at..at + 4].copy_from_slice(&n.to_le_bytes());
            }
            Value::Struct(v) => {
                pad(o, 8);
                v.iter().for_each(|x| x.write(o));
            }
            Value::Pair(p) => {
                pad(o, 8);
                p.0.write(o);
                p.1.write(o);
            }
            Value::Any(v) => {
                Value::Sig(v.sig()).write(o);
                v.write(o);
            }
        }
    }
}

fn align(t: u8) -> usize {
    match t {
        b'y' | b'g' | b'v' => 1,
        b'n' | b'q' => 2,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 4,
    }
}

fn bad(s: &str) -> Error {
    Error::new(ErrorKind::InvalidData, s.to_string())
}

/// Lo que ocupa el primer tipo de una firma.
fn one(sig: &[u8]) -> Result<usize> {
    match sig.first() {
        None => Err(bad("firma vacía")),
        Some(b'a') => Ok(1 + one(&sig[1..])?),
        Some(b'(' | b'{') => {
            let mut deep = 0;
            for (i, c) in sig.iter().enumerate() {
                match c {
                    b'(' | b'{' => deep += 1,
                    b')' | b'}' => deep -= 1,
                    _ => {}
                }
                if deep == 0 {
                    return Ok(i + 1);
                }
            }
            Err(bad("firma sin cerrar"))
        }
        Some(_) => Ok(1),
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    big: bool,
}

impl Reader<'_> {
    fn pad(&mut self, n: usize) {
        self.at = self.at.next_multiple_of(n);
    }
    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.pad(N);
        let mut v: [u8; N] = self.slice(N)?.try_into().unwrap();
        if self.big {
            v.reverse();
        }
        Ok(v)
    }
    fn slice(&mut self, n: usize) -> Result<&[u8]> {
        let v = self.at.checked_add(n).and_then(|end| self.b.get(self.at..end)).ok_or_else(|| bad("mensaje cortado"))?;
        self.at += n;
        Ok(v)
    }
    fn text(&mut self, n: usize) -> Result<String> {
        let s = String::from_utf8_lossy(self.slice(n)?).into_owned();
        self.slice(1)?;
        Ok(s)
    }
    fn all(&mut self, mut sig: &[u8], deep: usize) -> Result<Vec<Value>> {
        let mut v = Vec::new();
        while !sig.is_empty() {
            let n = one(sig)?;
            v.push(self.value(&sig[..n], deep)?);
            sig = &sig[n..];
        }
        Ok(v)
    }
    fn value(&mut self, sig: &[u8], deep: usize) -> Result<Value> {
        if deep > 32 {
            return Err(bad("demasiado hondo"));
        }
        Ok(match sig[0] {
            b'y' => Value::Byte(self.slice(1)?[0]),
            b'b' => Value::Bool(u32::from_le_bytes(self.take()?) != 0),
            b'n' => Value::I16(i16::from_le_bytes(self.take()?)),
            b'q' => Value::U16(u16::from_le_bytes(self.take()?)),
            b'i' => Value::I32(i32::from_le_bytes(self.take()?)),
            b'u' | b'h' => Value::U32(u32::from_le_bytes(self.take()?)),
            b'x' => Value::I64(i64::from_le_bytes(self.take()?)),
            b't' => Value::U64(u64::from_le_bytes(self.take()?)),
            b'd' => Value::F64(f64::from_le_bytes(self.take()?)),
            c @ (b's' | b'o') => {
                let n = u32::from_le_bytes(self.take()?) as usize;
                let s = self.text(n)?;
                if c == b's' { Value::Str(s) } else { Value::Path(s) }
            }
            b'g' => {
                let n = self.slice(1)?[0] as usize;
                Value::Sig(self.text(n)?)
            }
            b'a' => {
                let t = &sig[1..];
                let n = u32::from_le_bytes(self.take()?) as usize;
                self.pad(align(t[0]));
                let end = self.at + n;
                let mut v = Vec::new();
                while self.at < end {
                    v.push(self.value(t, deep + 1)?);
                }
                Value::Array(String::from_utf8_lossy(t).into_owned(), v)
            }
            b'(' => {
                self.pad(8);
                Value::Struct(self.all(&sig[1..sig.len() - 1], deep + 1)?)
            }
            b'{' => {
                self.pad(8);
                let mut v = self.all(&sig[1..sig.len() - 1], deep + 1)?;
                let b = v.pop().ok_or_else(|| bad("pareja vacía"))?;
                Value::Pair(Box::new((v.pop().ok_or_else(|| bad("pareja a medias"))?, b)))
            }
            b'v' => {
                let Value::Sig(s) = self.value(b"g", deep + 1)? else { unreachable!() };
                if one(s.as_bytes())? != s.len() {
                    return Err(bad("firma de más"));
                }
                Value::Any(Box::new(self.value(s.as_bytes(), deep + 1)?))
            }
            _ => return Err(bad("tipo desconocido")),
        })
    }
}

pub const CALL: u8 = 1;
pub const REPLY: u8 = 2;
pub const FAIL: u8 = 3;
/// Un aviso para quien escuche.
pub const SIGNAL: u8 = 4;

#[derive(Clone, Debug, Default)]
pub struct Message {
    pub kind: u8,
    pub flags: u8,
    pub serial: u32,
    /// A que mensaje contesta.
    pub to: u32,
    pub path: String,
    pub iface: String,
    pub member: String,
    pub error: String,
    pub dest: String,
    pub sender: String,
    pub body: Vec<Value>,
    /// Solo al mandar: los archivos que van con el mensaje. Siguen siendo de quien los abrio.
    pub fds: Vec<RawFd>,
}

impl Message {
    pub fn call(dest: &str, path: &str, iface: &str, member: &str, body: Vec<Value>) -> Self {
        Self { kind: CALL, dest: dest.into(), path: path.into(), iface: iface.into(), member: member.into(), body, ..Self::default() }
    }
    pub fn reply(&self, body: Vec<Value>) -> Self {
        Self { kind: REPLY, flags: 1, to: self.serial, dest: self.sender.clone(), body, ..Self::default() }
    }
    pub fn fail(&self, name: &str, text: &str) -> Self {
        Self { kind: FAIL, flags: 1, to: self.serial, dest: self.sender.clone(), error: name.into(), body: vec![Value::Str(text.into())], ..Self::default() }
    }
    fn write(&self, serial: u32) -> Vec<u8> {
        let mut body = Vec::new();
        self.body.iter().for_each(|v| v.write(&mut body));
        let mut f = Vec::new();
        let mut put = |n: u8, v: Value| f.push(Value::Struct(vec![Value::Byte(n), Value::Any(Box::new(v))]));
        for (n, s) in [(2, &self.iface), (3, &self.member), (4, &self.error), (6, &self.dest)] {
            if !s.is_empty() {
                put(n, Value::Str(s.clone()));
            }
        }
        if !self.path.is_empty() {
            put(1, Value::Path(self.path.clone()));
        }
        if !self.fds.is_empty() {
            put(9, Value::U32(self.fds.len() as u32));
        }
        if self.to != 0 {
            put(5, Value::U32(self.to));
        }
        let sig: String = self.body.iter().map(Value::sig).collect();
        if !sig.is_empty() {
            put(8, Value::Sig(sig));
        }
        let mut o = vec![b'l', self.kind, self.flags, 1];
        o.extend((body.len() as u32).to_le_bytes());
        o.extend(serial.to_le_bytes());
        Value::Array("(yv)".into(), f).write(&mut o);
        o.resize(o.len().next_multiple_of(8), 0);
        o.extend(body);
        o
    }
    fn read(s: &mut impl Read) -> Result<Self> {
        let mut head = [0; 16];
        s.read_exact(&mut head)?;
        let big = head[0] == b'B';
        let n = |i: usize| {
            let b: [u8; 4] = head[i..i + 4].try_into().unwrap();
            (if big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }) as usize
        };
        let (body, fields) = (n(4), n(12));
        if body + fields > 128 << 20 {
            return Err(bad("mensaje enorme"));
        }
        let start = (16 + fields).next_multiple_of(8);
        let mut b = head.to_vec();
        b.resize(start + body, 0);
        s.read_exact(&mut b[16..])?;
        let Value::Array(_, f) = Reader { b: &b[..start], at: 12, big }.value(b"a(yv)", 0)? else { unreachable!() };
        let mut m = Self { kind: b[1], flags: b[2], serial: n(8) as u32, ..Self::default() };
        let mut sig = String::new();
        for x in &f {
            let [Value::Byte(n), Value::Any(v)] = x.items() else { continue };
            match (n, &**v) {
                (1, Value::Path(s)) => m.path = s.clone(),
                (2, Value::Str(s)) => m.iface = s.clone(),
                (3, Value::Str(s)) => m.member = s.clone(),
                (4, Value::Str(s)) => m.error = s.clone(),
                (5, Value::U32(n)) => m.to = *n,
                (6, Value::Str(s)) => m.dest = s.clone(),
                (7, Value::Str(s)) => m.sender = s.clone(),
                (8, Value::Sig(s)) => sig = s.clone(),
                _ => {}
            }
        }
        m.body = Reader { b: &b[start..], at: 0, big }.all(sig.as_bytes(), 0)?;
        Ok(m)
    }
}

/// Para escribir desde cualquier hilo.
#[derive(Clone)]
pub struct Sender {
    s: Arc<Mutex<UnixStream>>,
    next: Arc<AtomicU32>,
}

impl Sender {
    /// Devuelve el numero que lleva, que es el que traera la respuesta.
    pub fn send(&self, m: &Message) -> Result<u32> {
        let n = self.next.fetch_add(1, Relaxed);
        let b = m.write(n);
        let mut s = self.s.lock().unwrap();
        let sent = if m.fds.is_empty() { 0 } else { pass(&s, &b, &m.fds)? };
        s.write_all(&b[sent..])?;
        Ok(n)
    }
}

/// Manda el principio del mensaje con sus archivos. Devuelve cuantos octetos han salido.
fn pass(s: &UnixStream, b: &[u8], fds: &[RawFd]) -> Result<usize> {
    let size = std::mem::size_of_val(fds) as u32;
    // SAFETY: los punteros son a memoria viva durante la llamada, y el hueco de `ctl` es el que pide CMSG_SPACE.
    let n = unsafe {
        let mut ctl = vec![0u64; (libc::CMSG_SPACE(size) as usize).div_ceil(8)];
        let mut io = libc::iovec { iov_base: b.as_ptr() as *mut _, iov_len: b.len() };
        let mut h: libc::msghdr = std::mem::zeroed();
        (h.msg_iov, h.msg_iovlen) = (&mut io, 1);
        h.msg_control = ctl.as_mut_ptr().cast();
        h.msg_controllen = libc::CMSG_SPACE(size) as _;
        let c = libc::CMSG_FIRSTHDR(&h);
        ((*c).cmsg_level, (*c).cmsg_type, (*c).cmsg_len) = (libc::SOL_SOCKET, libc::SCM_RIGHTS, libc::CMSG_LEN(size) as _);
        std::ptr::copy_nonoverlapping(fds.as_ptr().cast::<u8>(), libc::CMSG_DATA(c), size as usize);
        libc::sendmsg(s.as_raw_fd(), &h, libc::MSG_NOSIGNAL)
    };
    if n < 0 { Err(Error::last_os_error()) } else { Ok(n as usize) }
}

pub struct Bus {
    s: UnixStream,
    pub out: Sender,
    /// Lo que ha llegado mientras se esperaba otra cosa.
    late: std::collections::VecDeque<Message>,
}

/// El otro lado contesta que no.
#[derive(Debug)]
pub struct Refused {
    pub name: String,
    pub text: String,
}
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}
impl std::error::Error for Refused {}

pub const DBUS: &str = "org.freedesktop.DBus";

impl Bus {
    /// El de la sesion del usuario.
    pub fn session() -> Result<Self> {
        let at = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().filter(|a| !a.is_empty()).or_else(|| Some(format!("unix:path={}/bus", std::env::var("XDG_RUNTIME_DIR").ok()?))).ok_or_else(|| bad("no hay sesión de D-Bus"))?;
        let mut last = bad("dirección de D-Bus desconocida");
        for a in at.split(';') {
            let Some(a) = a.strip_prefix("unix:") else { continue };
            let get = |k: &str| a.split(',').find_map(|p| p.strip_prefix(k)).map(unescape);
            let s = if let Some(p) = get("path=") {
                UnixStream::connect(p)
            } else if let Some(p) = get("abstract=") {
                use std::os::linux::net::SocketAddrExt;
                std::os::unix::net::SocketAddr::from_abstract_name(p).and_then(|a| UnixStream::connect_addr(&a))
            } else {
                continue;
            };
            match s.and_then(Self::start) {
                Ok(b) => return Ok(b),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
    fn start(mut s: UnixStream) -> Result<Self> {
        // SAFETY: no toca memoria.
        let uid = unsafe { libc::getuid() }.to_string();
        let hex: String = uid.bytes().map(|b| format!("{b:02x}")).collect();
        write!(s, "\0AUTH EXTERNAL {hex}\r\n")?;
        let line = || -> Result<Vec<u8>> {
            let mut line = Vec::new();
            while !line.ends_with(b"\r\n") {
                let mut b = [0];
                (&s).read_exact(&mut b)?;
                line.push(b[0]);
                if line.len() > 4096 {
                    return Err(bad("D-Bus contesta algo raro"));
                }
            }
            Ok(line)
        };
        if !line()?.starts_with(b"OK ") {
            return Err(Error::new(ErrorKind::PermissionDenied, "D-Bus no deja entrar"));
        }
        // Si no deja pasar archivos, contesta otra cosa y se sigue sin ellos.
        (&s).write_all(b"NEGOTIATE_UNIX_FD\r\n")?;
        line()?;
        s.write_all(b"BEGIN\r\n")?;
        let out = Sender { s: Arc::new(Mutex::new(s.try_clone()?)), next: Arc::new(AtomicU32::new(1)) };
        let mut b = Self { s, out, late: Default::default() };
        b.ask(&Message::call(DBUS, "/org/freedesktop/DBus", DBUS, "Hello", Vec::new()))?;
        Ok(b)
    }
    /// El siguiente mensaje. `None`: ha pasado ese tiempo sin ninguno.
    pub fn next(&mut self, wait: Option<std::time::Duration>) -> Result<Option<Message>> {
        if let Some(m) = self.late.pop_front() {
            return Ok(Some(m));
        }
        let ms = wait.map_or(-1, |w| w.as_millis().min(i32::MAX as u128) as i32);
        let mut p = libc::pollfd { fd: self.s.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: un solo descriptor, que es nuestro.
        match unsafe { libc::poll(&mut p, 1, ms) } {
            0 => Ok(None),
            n if n < 0 => {
                let e = Error::last_os_error();
                if e.kind() == ErrorKind::Interrupted { Ok(None) } else { Err(e) }
            }
            _ => Message::read(&mut self.s).map(Some),
        }
    }
    /// Manda una señal, y espera a que el bus la tenga: cerrando antes, podria perderse.
    pub fn tell(&mut self, m: &Message) -> Result<()> {
        self.out.send(m)?;
        self.dbus("GetId", Vec::new()).map(drop)
    }
    /// Pregunta algo y espera la respuesta. Lo demas que llegue se guarda para `next`.
    pub fn ask(&mut self, m: &Message) -> Result<Vec<Value>> {
        let n = self.out.send(m)?;
        loop {
            let r = Message::read(&mut self.s)?;
            if r.to != n || r.kind == CALL {
                self.late.push_back(r);
            } else if r.kind == REPLY {
                return Ok(r.body);
            } else {
                return Err(Error::other(r.body.first().and_then(Value::str).unwrap_or(&r.error).to_string()));
            }
        }
    }
    /// Como `ask`, mirando a cada poco si aun hace falta esperar: la respuesta puede tardar minutos.
    pub fn ask_while(&mut self, m: &Message, go: &mut dyn FnMut() -> Result<()>) -> Result<Vec<Value>> {
        let n = self.out.send(m)?;
        loop {
            // De lo guardado, no: ahi no puede estar.
            let late = std::mem::take(&mut self.late);
            let r = self.next(Some(std::time::Duration::from_millis(200)));
            self.late = late;
            match r? {
                None => go()?,
                Some(r) if r.to != n || r.kind == CALL => self.late.push_back(r),
                Some(r) if r.kind == REPLY => return Ok(r.body),
                Some(r) => return Err(Error::other(Refused { name: r.error.clone(), text: r.body.first().and_then(Value::str).unwrap_or(&r.error).to_string() })),
            }
        }
    }
    /// Olvida lo que ha llegado sin pedirlo.
    pub fn drop_late(&mut self) {
        self.late.clear();
    }
    /// Una de las preguntas al propio D-Bus.
    pub fn dbus(&mut self, member: &str, body: Vec<Value>) -> Result<Vec<Value>> {
        self.ask(&Message::call(DBUS, "/org/freedesktop/DBus", DBUS, member, body))
    }
}

/// Las direcciones llevan los signos raros como «%2f».
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        match (b[i], s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(c)) => {
                out.push(c);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        let body = vec![
            Value::Path("/a/b".into()),
            Value::Str("ñ".into()),
            Value::Byte(7),
            Value::dict(vec![
                ("filters", Value::Array("(sa(us))".into(), vec![Value::Struct(vec![Value::Str("Fotos".into()), Value::Array("(us)".into(), vec![Value::Struct(vec![Value::U32(0), Value::Str("*.png".into())])])])])),
                ("folder", Value::Array("y".into(), b"/tmp\0".iter().map(|b| Value::Byte(*b)).collect())),
                ("multiple", Value::Bool(true)),
                ("nada", Value::Array("(ss)".into(), Vec::new())),
                ("n", Value::F64(1.5)),
            ]),
            Value::I64(-3),
        ];
        let m = Message { sender: ":1.2".into(), ..Message::call("a.b", "/x", "a.b.C", "Haz", body.clone()) };
        let b = m.write(42);
        let r = Message::read(&mut &b[..]).unwrap();
        assert_eq!((r.serial, r.path.as_str(), r.iface.as_str(), r.member.as_str(), r.dest.as_str()), (42, "/x", "a.b.C", "Haz", "a.b"));
        assert_eq!(r.body, body);
        let o = &r.body[3];
        assert_eq!((o.get("multiple").and_then(Value::bool), o.get("folder").and_then(Value::bytes)), (Some(true), Some(b"/tmp".to_vec())));
        // Cortado por cualquier sitio, un error y nada mas.
        for n in 0..b.len() {
            assert!(Message::read(&mut &b[..n]).is_err());
        }
        // Y con octetos cambiados, lo que sea menos caerse.
        for i in 16..b.len() {
            let mut c = b.clone();
            c[i] ^= 0x41;
            let _ = Message::read(&mut &c[..]);
        }
    }

    #[test]
    fn direcciones() {
        assert_eq!(unescape("/tmp/a%20b%2fc"), "/tmp/a b/c");
        assert_eq!(unescape("/%zz%"), "/%zz%");
    }
}
