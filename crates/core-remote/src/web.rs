//! Un archivo de un servidor, servido a trozos dentro de este equipo: un reproductor lo abre como una direccion web y pide solo lo que va a enseñar.
//! Nada sale de aqui: se escucha en 127.0.0.1, y cada archivo tiene una direccion que no se puede adivinar.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::{at, pool, Addr};

/// Lo que se pide al servidor de una vez, y lo que se junta cuando se lee seguido.
const PART: u64 = 1 << 20;
const RUN: u64 = 4;
/// La imagen y el sonido de una vista previa se leen por separado, y casi a la vez: con esto solo se piden una vez.
const KEEP: usize = 16;
/// Un reproductor no abre tantas; otra cosa, quiza.
const MOST: usize = 24;
const IDLE: Duration = Duration::from_secs(5);

struct Shared {
    token: String,
    path: PathBuf,
    addr: Addr,
    size: u64,
    /// Lo mira otro programa, que se quedaria sin ello al cerrar este.
    outside: bool,
}

type Block = (Arc<Shared>, u64, Arc<Vec<u8>>);
static FILES: Mutex<Vec<Arc<Shared>>> = Mutex::new(Vec::new());
static BLOCKS: Mutex<VecDeque<Block>> = Mutex::new(VecDeque::new());
static OPEN: AtomicUsize = AtomicUsize::new(0);
/// Todos los que leen, tambien las vistas previas.
static READERS: AtomicUsize = AtomicUsize::new(0);
static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Da una direccion para leer `p`, que mide `size`. Vale mientras el programa este abierto.
pub fn share(p: &Path, size: u64, outside: bool) -> io::Result<String> {
    let addr = at(p)?;
    let port = port()?;
    let mut v = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let f = match v.iter().find(|f| f.path == p && f.size == size && f.outside == outside) {
        Some(f) => f.clone(),
        None => {
            let mut b = [0u8; 16];
            std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
            let f = Arc::new(Shared { token: b.iter().map(|b| format!("{b:02x}")).collect(), path: p.into(), addr, size, outside });
            v.push(f.clone());
            f
        }
    };
    // Con el nombre detras, que es lo que enseña el reproductor.
    let name: String = crate::base(p).unwrap_or_default().to_string_lossy().bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect();
    Ok(format!("http://127.0.0.1:{port}/{}/{name}", f.token))
}

/// Otro programa esta leyendo algo, o lo hacia hace un momento.
pub fn watched() -> bool {
    OPEN.load(Relaxed) > 0 || LAST.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < IDLE)
}

fn port() -> io::Result<u16> {
    static P: OnceLock<u16> = OnceLock::new();
    static ONE: Mutex<()> = Mutex::new(());
    let _g = ONE.lock();
    if let Some(p) = P.get() {
        return Ok(*p);
    }
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let p = l.local_addr()?.port();
    std::thread::Builder::new().name("servir".into()).spawn(move || {
        let live = Arc::new(());
        for s in l.incoming().flatten() {
            if Arc::strong_count(&live) > MOST {
                continue;
            }
            let own = live.clone();
            let _ = std::thread::Builder::new().name("servir".into()).spawn(move || {
                let _own = own;
                let _ = answer(s);
            });
        }
    })?;
    Ok(*P.get_or_init(|| p))
}

/// Cuenta quien esta leyendo, acabe como acabe.
struct Seat(bool);
impl Seat {
    fn new(outside: bool) -> Self {
        READERS.fetch_add(1, Relaxed);
        if outside {
            OPEN.fetch_add(1, Relaxed);
        }
        Self(outside)
    }
}
impl Drop for Seat {
    fn drop(&mut self) {
        if self.0 {
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            OPEN.fetch_sub(1, Relaxed);
        }
        if READERS.fetch_sub(1, Relaxed) == 1 {
            // Al saltar por el video se corta y se vuelve a pedir. Si en un rato no vuelve nadie, se suelta la memoria.
            let _ = std::thread::Builder::new().name("soltar".into()).spawn(|| {
                std::thread::sleep(IDLE);
                if READERS.load(Relaxed) == 0 {
                    BLOCKS.lock().unwrap_or_else(|e| e.into_inner()).clear();
                }
            });
        }
    }
}

/// El trozo pedido, ya recortado al archivo. `None`: no se entiende y se da entero. `Err`: cae fuera.
fn range(h: &str, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some((a, b)) = h.trim().strip_prefix("bytes=").filter(|r| !r.contains(',')).and_then(|r| r.split_once('-')) else { return Ok(None) };
    let (from, to) = match (a.trim().parse::<u64>(), b.trim().parse::<u64>()) {
        (Ok(a), Ok(b)) if b >= a => (a, b.saturating_add(1).min(size)),
        (Ok(a), Err(_)) if b.trim().is_empty() => (a, size),
        (Err(_), Ok(n)) if a.trim().is_empty() && n > 0 => (size.saturating_sub(n), size),
        _ => return Ok(None),
    };
    if from >= size { Err(()) } else { Ok(Some((from, to))) }
}

fn answer(s: TcpStream) -> io::Result<()> {
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    // Un reproductor en pausa deja de leer: se le espera, sin prisa.
    s.set_write_timeout(None)?;
    let mut r = BufReader::new(s.try_clone()?).take(16 << 10);
    let mut out = s;
    let (mut first, mut line, mut want) = (String::new(), String::new(), None);
    r.read_line(&mut first)?;
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Ok(());
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some((_, v)) = line.split_once(':').filter(|h| h.0.eq_ignore_ascii_case("range")) {
            want = Some(v.to_string());
        }
    }
    let mut w = first.split_whitespace();
    let (verb, path) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
    let token = path.trim_start_matches('/').split('/').next().unwrap_or("");
    let f = FILES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|f| f.token == token).cloned();
    let Some(f) = f.filter(|_| verb == "GET" || verb == "HEAD") else {
        return out.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    };
    let part = match want.map(|w| range(&w, f.size)).unwrap_or(Ok(None)) {
        Ok(p) => p,
        Err(()) => return write!(out, "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", f.size),
    };
    let (from, to) = part.unwrap_or((0, f.size));
    let mut head = format!("HTTP/1.1 {}\r\nContent-Type: {}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n", if part.is_some() { "206 Partial Content" } else { "200 OK" }, kind(&f.path), to - from);
    if part.is_some() {
        head += &format!("Content-Range: bytes {from}-{}/{}\r\n", to - 1, f.size);
    }
    out.write_all((head + "\r\n").as_bytes())?;
    if verb == "HEAD" {
        return Ok(());
    }
    let _seat = Seat::new(f.outside);
    send(&f, from, to, &mut out)
}

fn kind(p: &Path) -> &'static str {
    match p.extension().unwrap_or_default().to_string_lossy().to_lowercase().as_str() {
        "mkv" | "mka" => "video/x-matroska",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "mpg" | "mpeg" => "video/mpeg",
        "ts" | "mts" | "m2ts" => "video/mp2t",
        _ => "application/octet-stream",
    }
}

fn send(f: &Arc<Shared>, from: u64, to: u64, out: &mut impl Write) -> io::Result<()> {
    let mut at = from;
    let mut run = 1;
    while at < to {
        let n = at / PART;
        let b = match block(f, n, run)? {
            Some(b) => b,
            // Este servidor no sabe dar trozos sueltos: todo seguido, hasta que se deje de leer.
            None => {
                let mut left = to - at;
                let end = "ya basta";
                let r = crate::get(&f.path, at, &mut |b| {
                    let b = &b[..b.len().min(left as usize)];
                    out.write_all(b)?;
                    left -= b.len() as u64;
                    // Cortar cuesta la conexion: si ya era el final, no hace falta.
                    if left == 0 && to < f.size { Err(io::Error::other(end)) } else { Ok(()) }
                });
                return if left == 0 { Ok(()) } else { r };
            }
        };
        let a = (at % PART) as usize;
        let z = b.len().min((to - n * PART) as usize);
        if a >= z {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        out.write_all(&b[a..z])?;
        at += (z - a) as u64;
        run = RUN;
    }
    Ok(())
}

/// El trozo `n`; si hay que pedirlo, con los `run - 1` siguientes.
fn block(f: &Arc<Shared>, n: u64, run: u64) -> io::Result<Option<Arc<Vec<u8>>>> {
    let have = |q: &VecDeque<Block>, n| q.iter().find(|b| b.1 == n && Arc::ptr_eq(&b.0, f)).map(|b| b.2.clone());
    if let Some(b) = have(&BLOCKS.lock().unwrap_or_else(|e| e.into_inner()), n) {
        return Ok(Some(b));
    }
    let from = n * PART;
    let len = (run * PART).min(f.size - from);
    let Some(got) = pool::with(&f.addr, true, |s| s.piece(&f.addr.path, from, len).transpose())? else { return Ok(None) };
    if got.is_empty() {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let mut q = BLOCKS.lock().unwrap_or_else(|e| e.into_inner());
    let mut first = None;
    for (i, c) in got.chunks(PART as usize).enumerate() {
        let b = Arc::new(c.to_vec());
        first.get_or_insert(b.clone());
        if have(&q, n + i as u64).is_none() {
            q.push_back((f.clone(), n + i as u64, b));
        }
    }
    while q.len() > KEEP {
        q.pop_front();
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trozos_pedidos() {
        assert_eq!(range("bytes=0-", 100), Ok(Some((0, 100))));
        assert_eq!(range(" bytes=10-19", 100), Ok(Some((10, 20))));
        assert_eq!(range("bytes=90-900", 100), Ok(Some((90, 100))));
        assert_eq!(range("bytes=-10", 100), Ok(Some((90, 100))));
        assert_eq!(range("bytes=-900", 100), Ok(Some((0, 100))));
        assert_eq!(range("bytes=100-", 100), Err(()));
        for odd in ["bytes=5-1", "bytes=0-1,4-5", "cosas", "bytes=-", "bytes=a-b"] {
            assert_eq!(range(odd, 100), Ok(None), "{odd}");
        }
    }
}
