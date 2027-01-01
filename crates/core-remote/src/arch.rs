//! Un archivo comprimido como si fuera una carpeta de solo lectura. La ruta es `comprimido:/home/ana/cosas.zip/dentro/a.txt`: la del
//! archivo y, a continuacion, la de dentro. Encima de su raiz esta la carpeta de verdad donde vive.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::{guard, sane, too_deep, Item, Sink, DEEP};

const MARK: &str = "comprimido:";
const EXTS: [&str; 16] = [".zip", ".7z", ".rar", ".cbz", ".cbr", ".tar", ".tar.gz", ".tgz", ".tar.bz2", ".tbz2", ".tbz", ".tar.xz", ".txz", ".tar.zst", ".tzst", ".cb7"];
/// Lo que se trae de un servidor para poder mirar dentro.
const FAR: u64 = 300 << 20;

/// Lo que mide como mucho una ruta de dentro.
const LONG: usize = 16 << 10;

/// Falta la contraseña del archivo, o no es esa.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub wrong: bool,
}
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.wrong { "la contraseña no es esa" } else { "tiene contraseña" })
    }
}
impl std::error::Error for Key {}
fn key(wrong: bool) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, Key { wrong })
}
pub fn needs_key(e: &io::Error) -> Option<Key> {
    e.get_ref()?.downcast_ref::<Key>().copied()
}

/// Por el nombre, si se puede entrar en el.
pub fn known(name: &str) -> bool {
    let n = name.to_lowercase();
    EXTS.iter().any(|e| n.len() > e.len() && n.ends_with(e)) || volume(name).is_some()
}

/// Un volumen de un comprimido partido.
struct Volume {
    /// El nombre del que se abre para leerlos todos.
    first: String,
    /// El nombre del volumen `n`, contando desde 1.
    name: Box<dyn Fn(u32) -> String>,
    n: u32,
}

/// Por el nombre: `x.7z.002`, `x.zip.002`, `x.part2.rar`, `x.r00` o `x.z01`. Los `x.rar` y `x.zip` con que
/// empiezan o acaban algunos juegos no se distinguen por el nombre de los que van enteros.
fn volume(name: &str) -> Option<Volume> {
    let (base, ext) = name.rsplit_once('.').filter(|x| !x.0.is_empty())?;
    let num = |s: &str| (!s.is_empty() && s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u32>().ok()).flatten();
    let of = |first: String, n: u32, name: Box<dyn Fn(u32) -> String>| Some(Volume { first, n, name });
    let (base_s, ext_s) = (base.to_string(), ext.to_string());
    if let Some(n) = num(ext).filter(|n| *n > 0 && ext.len() >= 3) {
        let low = base.to_lowercase();
        if !low.ends_with(".7z") && !low.ends_with(".zip") {
            return None;
        }
        let w = ext.len();
        return of(format!("{base}.{:0w$}", 1), n, Box::new(move |k| format!("{base_s}.{k:0w$}")));
    }
    if ext.eq_ignore_ascii_case("rar") {
        let at = base.to_ascii_lowercase().rfind(".part")?;
        let (head, digits) = (base[..at + 5].to_string(), &base[at + 5..]);
        let (n, w) = (num(digits).filter(|n| *n > 0)?, digits.len());
        return of(format!("{head}{:0w$}.{ext}", 1), n, Box::new(move |k| format!("{head}{k:0w$}.{ext_s}")));
    }
    // `x.r00` va detras de `x.rar`; `x.z01` va delante de `x.zip`.
    let letter = ext.chars().next()?;
    let n = num(&ext[letter.len_utf8()..]).filter(|_| ext.len() == 3)?;
    let up = letter.is_ascii_uppercase();
    match letter.to_ascii_lowercase() {
        'r' => {
            let main = format!("{base}.{}", if up { "RAR" } else { "rar" });
            let first = main.clone();
            of(first, n + 2, Box::new(move |k| if k == 1 { main.clone() } else { format!("{base_s}.{letter}{:02}", k - 2) }))
        }
        'z' if n > 0 => of(format!("{base}.{}", if up { "ZIP" } else { "zip" }), n, Box::new(move |k| format!("{base_s}.{letter}{k:02}"))),
        _ => None,
    }
}

/// Si es un trozo de uno partido, el archivo por el que se abre el juego. Falla si falta alguno.
pub fn joined(f: &Path) -> Option<io::Result<PathBuf>> {
    f.file_name()?.to_str().and_then(volume).map(|_| whole(f))
}

/// El que representa a su juego de volumenes, para no sacar dos veces lo mismo.
pub fn first(f: &Path) -> PathBuf {
    f.file_name().and_then(|n| n.to_str()).and_then(volume).map_or_else(|| f.into(), |v| f.with_file_name(v.first))
}

/// Todos los archivos que lo forman: el solo, o los volumenes de su juego que hay en la carpeta.
pub fn set(f: &Path) -> Vec<PathBuf> {
    let first = first(f);
    let dir = f.parent().unwrap_or_else(|| Path::new(""));
    let name = first.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n == name || volume(n).is_some_and(|o| o.first == name && (o.name)(o.n) == n)))
        .map(|e| e.path())
        .collect();
    if !v.iter().any(|p| p == f) {
        v.push(f.into());
    }
    v.sort();
    v
}

/// El nombre sin lo que lo hace comprimido: el de la carpeta en la que sacarlo.
pub fn stem(f: &Path) -> String {
    let all = first(f).file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut n = all.as_str();
    if let Some((base, d)) = n.rsplit_once('.').filter(|x| x.1.len() >= 3 && x.1.bytes().all(|b| b.is_ascii_digit())) {
        n = if d.is_empty() { n } else { base };
    }
    let low = n.to_ascii_lowercase();
    if let Some(e) = EXTS.iter().filter(|e| low.ends_with(**e)).max_by_key(|e| e.len()) {
        n = &n[..n.len() - e.len()];
    }
    if let Some((base, part)) = n.rsplit_once('.') {
        let low = part.to_ascii_lowercase();
        if low.strip_prefix("part").is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())) {
            n = base;
        }
    }
    let n = n.trim_end_matches([' ', '.']);
    // Sin nada que quitar no puede llamarse como el propio archivo.
    if n.is_empty() || n == all { format!("{all} (extraído)") } else { n.into() }
}

/// Lo que ocupa lo de dentro.
pub fn size(f: &Path) -> io::Result<u64> {
    Ok(index(f)?.dirs.values().flatten().map(|i| i.size).sum())
}

/// Lee entero `new`, que va a sustituir a `f`, y dice lo que lleva dentro: cada ruta, con lo que mide.
pub fn proof(new: &Path, f: &Path, tick: &(dyn Fn(u64) -> io::Result<()> + Sync)) -> io::Result<HashMap<String, u64>> {
    guard::guard(|| {
        let x = read_index(new, f)?;
        tested(new, f, tick)?;
        Ok(x.files())
    })
    .unwrap_or_else(|| Err(broken()))
}

/// Lo que lleva dentro, como `proof`, sin leerlo entero.
pub fn files(f: &Path) -> io::Result<HashMap<String, u64>> {
    Ok(index(f)?.files())
}

/// Lee el archivo entero sin escribir nada: comprueba que se puede sacar todo. `tick`: lo que va saliendo.
pub fn test(f: &Path, tick: &(dyn Fn(u64) -> io::Result<()> + Sync)) -> io::Result<()> {
    // Antes, por lo que se sabe sin descomprimir: la clave, y lo que falte.
    index(f)?;
    guard::guard(|| tested(&here(f)?, f, tick)).unwrap_or_else(|| Err(broken()))
}

fn tested(file: &Path, f: &Path, tick: &(dyn Fn(u64) -> io::Result<()> + Sync)) -> io::Result<()> {
    struct Null<'a>(&'a (dyn Fn(u64) -> io::Result<()> + Sync));
    impl rarchive::Sink for Null<'_> {
        fn begin(&mut self, e: &rarchive::Entry) -> io::Result<bool> {
            Ok(!e.is_dir)
        }
        fn data(&mut self, b: &[u8]) -> io::Result<()> {
            (self.0)(b.len() as u64)
        }
        fn end(&mut self, _: &rarchive::Entry) -> io::Result<()> {
            Ok(())
        }
    }
    match open(file, f)? {
        Kind::Packed(a) => a.extract(&mut Null(tick)).map(|_| ()).map_err(|e| match e {
            rarchive::Error::BadChecksum(n) => io::Error::new(io::ErrorKind::InvalidData, format!("«{n}» está dañado")),
            e => error(e),
        }),
        Kind::Tar(r) => {
            let mut a = tar::Archive::new(r);
            let mut b = vec![0; 1 << 17];
            for e in a.entries()? {
                let mut e = e?;
                loop {
                    let n = e.read(&mut b)?;
                    if n == 0 {
                        break;
                    }
                    tick(n as u64)?;
                }
            }
            // La suma de un gzip o un xz esta al final: hay que llegar.
            let mut rest = a.into_inner();
            while rest.read(&mut b)? > 0 {
                tick(0)?;
            }
            Ok(())
        }
    }
}

/// El archivo que hay que abrir: el mismo, o el primero de su juego. Si se sabe que falta alguno, cual.
fn whole(file: &Path) -> io::Result<PathBuf> {
    let Some(v) = file.file_name().and_then(|n| n.to_str()).and_then(volume) else { return Ok(file.into()) };
    let dir = file.parent().unwrap_or_else(|| Path::new(""));
    // El mayor que hay en la carpeta: por debajo de el no puede faltar ninguno.
    let mut last = v.n;
    let of = (v.name)(v.n);
    for e in std::fs::read_dir(dir)?.flatten() {
        let name = e.file_name();
        if let Some(o) = name.to_str().and_then(volume) {
            if o.first == v.first && (v.name)(o.n) == *name.to_string_lossy() && (o.name)(v.n) == of {
                last = last.max(o.n);
            }
        }
    }
    let gone = |n: String| Err(io::Error::new(io::ErrorKind::NotFound, format!("falta el volumen «{n}»")));
    for k in 1..=last {
        let n = (v.name)(k);
        if !dir.join(&n).exists() {
            return gone(n);
        }
    }
    let first = dir.join(&v.first);
    if !first.exists() {
        return gone(v.first);
    }
    Ok(first)
}

pub fn is_arch(p: &Path) -> bool {
    p.to_str().is_some_and(|s| s.starts_with(MARK))
}

/// La raiz de un archivo comprimido.
pub fn enter(p: &Path) -> Option<PathBuf> {
    let s = p.to_str()?;
    // Uno dentro de otro no: hay que sacarlo antes.
    (!is_arch(p) && known(s)).then(|| PathBuf::from(format!("{MARK}{s}")))
}

/// El archivo, y lo de dentro (`a/b`, o vacio en la raiz).
pub fn split(p: &Path) -> Option<(PathBuf, String)> {
    let s = p.to_str()?.strip_prefix(MARK)?;
    let sep = |c: char| c == '/' || (cfg!(windows) && c == '\\');
    let ends = s.char_indices().filter(|(_, c)| sep(*c)).map(|x| x.0).chain([s.len()]);
    let mut last = None;
    for n in ends {
        if !known(s[..n].rsplit(sep).next().unwrap_or("")) {
            continue;
        }
        let f = Path::new(&s[..n]);
        let inner: Vec<&str> = s[n..].split(sep).filter(|x| !x.is_empty()).collect();
        last = Some((f.to_path_buf(), inner.join("/")));
        // Una carpeta tambien puede llamarse «cosas.zip».
        if crate::is_remote(f) || !f.is_dir() {
            break;
        }
    }
    last
}

pub fn up(p: &Path) -> Option<PathBuf> {
    let (f, inner) = split(p)?;
    match inner.rsplit_once('/') {
        _ if inner.is_empty() => crate::up(&f),
        None => enter(&f),
        Some((d, _)) => Some(PathBuf::from(format!("{}/{d}", enter(&f)?.to_str()?))),
    }
}
pub fn base(p: &Path) -> Option<std::ffi::OsString> {
    let (f, inner) = split(p)?;
    if inner.is_empty() { crate::base(&f) } else { Some(inner.rsplit('/').next()?.into()) }
}

static KEYS: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

/// La que hace falta para añadir a este, si tiene.
pub(crate) fn key_of(f: &Path) -> Option<String> {
    let locked = match open(f, f).ok()? {
        Kind::Packed(a) => a.needs_password() || rarchive::Archive::open(f).is_err(),
        Kind::Tar(_) => false,
    };
    password(f).filter(|_| locked)
}

/// Por el nombre, si se le puede añadir algo.
pub fn takes(f: &Path) -> bool {
    let Some(n) = f.file_name().and_then(|n| n.to_str()).map(str::to_lowercase) else { return false };
    [".zip", ".cbz", ".7z", ".cb7", ".tar", ".tar.gz", ".tgz"].iter().any(|e| n.len() > e.len() && n.ends_with(e)) && !is_arch(f) && !crate::is_remote(f)
}

/// Si es un trozo de un juego, tambien si es el que no lo parece (`x.zip` con `x.z01`).
pub fn in_parts(f: &Path) -> bool {
    f.file_name().and_then(|n| n.to_str()).is_some_and(|n| volume(n).is_some()) || ["z01", "Z01"].iter().any(|e| f.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip")) && f.with_extension(e).exists())
}

fn password(f: &Path) -> Option<String> {
    KEYS.lock().unwrap().iter().find(|k| k.0 == f).map(|k| k.1.clone())
}

/// Prueba la contraseña de un archivo y, si vale, la recuerda hasta cerrar el programa.
pub fn unlock(p: &Path, pass: &str) -> io::Result<()> {
    let (f, _) = split(p).ok_or(io::ErrorKind::InvalidInput)?;
    let old = {
        let mut k = KEYS.lock().unwrap();
        let old = k.iter().position(|k| k.0 == f).map(|n| k.remove(n));
        k.push((f.clone(), pass.into()));
        old
    };
    SEEN.lock().unwrap().retain(|s| s.0 != f);
    index(&f).map(|_| ()).inspect_err(|_| {
        let mut k = KEYS.lock().unwrap();
        k.retain(|k| k.0 != f);
        k.extend(old);
    })
}

#[derive(Default)]
struct Index {
    /// Lo que hay en cada carpeta; la raiz es la cadena vacia.
    dirs: HashMap<String, Vec<Item>>,
    /// Trae una ruta imposible.
    deep: bool,
    /// Los que tenian permiso para ejecutarse.
    exec: HashSet<String>,
    links: HashMap<String, Link>,
    /// De los que un `tar` trae varias veces, cuantas: vale la ultima.
    times: HashMap<String, usize>,
    /// Lo que no se va a sacar, y por que.
    left: Vec<(String, &'static str)>,
}

/// A donde apunta un enlace.
#[derive(Clone, PartialEq, Debug)]
pub enum Link {
    /// A esta ruta, tal como esta escrita.
    Soft(String),
    /// Es otro nombre de este archivo de dentro.
    Hard(String),
    /// Lo dice su contenido: hay que leerlo.
    Inside,
}

/// Lo que se sabe de cada cosa de dentro y no cabe en `Item`.
pub struct Extras(Arc<Index>);
impl Extras {
    pub fn exec(&self, inner: &str) -> bool {
        self.0.exec.contains(inner)
    }
    pub fn link(&self, inner: &str) -> Option<&Link> {
        self.0.links.get(inner)
    }
    /// Lo que se queda dentro sin sacar.
    pub fn left(&self) -> &[(String, &'static str)] {
        &self.0.left
    }
}
pub fn extras(f: &Path) -> io::Result<Extras> {
    index(f).map(Extras)
}

/// Lee a donde apuntan los enlaces que lo llevan en su contenido.
pub fn targets(f: &Path, want: &[String], tick: &dyn Fn() -> io::Result<()>) -> io::Result<HashMap<String, String>> {
    struct Aims<'a> {
        want: HashSet<&'a str>,
        tick: &'a dyn Fn() -> io::Result<()>,
        cur: Option<(String, Vec<u8>)>,
        got: HashMap<String, String>,
    }
    impl rarchive::Sink for Aims<'_> {
        fn begin(&mut self, e: &rarchive::Entry) -> io::Result<bool> {
            self.cur = tidy(&e.name).filter(|n| e.is_link && e.size < 4096 && self.want.contains(n.as_str())).map(|n| (n, Vec::new()));
            Ok(self.cur.is_some())
        }
        fn data(&mut self, b: &[u8]) -> io::Result<()> {
            if let Some((_, v)) = self.cur.as_mut().filter(|c| c.1.len() < 4096) {
                v.extend(b);
            }
            (self.tick)()
        }
        fn end(&mut self, _: &rarchive::Entry) -> io::Result<()> {
            if let Some((n, v)) = self.cur.take() {
                if let Some(t) = String::from_utf8(v).ok().filter(|t| !t.is_empty()) {
                    self.got.insert(n, t);
                }
            }
            if self.got.len() == self.want.len() { Err(io::Error::other("ya está")) } else { Ok(()) }
        }
    }
    guard::guard(|| {
        let mut s = Aims { want: want.iter().map(String::as_str).collect(), tick, cur: None, got: HashMap::new() };
        if let Kind::Packed(a) = open(&here(f)?, f)? {
            // Los que no se puedan leer se notan en que faltan.
            let _ = a.extract(&mut s);
            tick()?;
        }
        Ok(s.got)
    })
    .unwrap_or_else(|| Err(broken()))
}

/// Si su dueño podia ejecutarlo. Los permisos de Unix van arriba en un ZIP o un 7Z, y tal cual en un RAR.
fn runs(attr: u64) -> bool {
    [attr >> 16 & 0xFFFF, attr].iter().any(|m| m & !0xFFFF == 0 && m & 0o170000 == 0o100000 && m & 0o111 != 0)
}

/// Lo que cuenta de un `tar`: lo demas son notas suyas o dispositivos.
fn real(t: tar::EntryType) -> bool {
    t.is_file() || t.is_dir() || t.is_symlink() || t.is_hard_link() || t.is_contiguous() || t.is_gnu_sparse()
}

impl Index {
    fn add(&mut self, raw: &str, dir: bool, link: Option<Link>, exec: bool, size: u64, modified: Option<SystemTime>) {
        let Some(p) = tidy(raw) else {
            // Un «./» suelto no es nada.
            if raw.split(['/', '\\']).any(|x| !x.is_empty() && x != ".") {
                self.left.push((raw.chars().take(200).collect(), "su ruta se sale de la carpeta, y se ha dejado fuera por seguridad"));
            }
            return;
        };
        // Cada carpeta guarda su ruta entera: con miles una dentro de otra, un archivo de nada ocuparia gigas.
        if p.len() > LONG || p.matches('/').count() > DEEP {
            self.deep = true;
            return;
        }
        let (mut at, mut rest) = (String::new(), p.as_str());
        // Muchos archivos no apuntan sus carpetas.
        while let Some((d, r)) = rest.split_once('/') {
            self.put(&at, Item { name: d.into(), dir: true, link: false, hidden: d.starts_with('.'), size: 0, modified: None });
            at = if at.is_empty() { d.into() } else { format!("{at}/{d}") };
            rest = r;
        }
        if !dir {
            // Si viene dos veces, vale lo de la ultima.
            if exec { self.exec.insert(p.clone()); } else { self.exec.remove(&p); }
            match &link {
                Some(l) => self.links.insert(p.clone(), l.clone()),
                None => self.links.remove(&p),
            };
        }
        self.put(&at, Item { name: rest.into(), dir, link: link.is_some(), hidden: rest.starts_with('.'), size: if dir { 0 } else { size }, modified });
        if dir {
            self.dirs.entry(p).or_default();
        }
    }
    fn put(&mut self, at: &str, i: Item) {
        // Las carpetas vacias tambien existen.
        let full = if at.is_empty() { i.name.clone() } else { format!("{at}/{}", i.name) };
        if i.dir {
            if self.dirs.contains_key(&full) {
                return;
            }
            self.dirs.insert(full, Vec::new());
        }
        self.dirs.entry(at.into()).or_default().push(i);
    }
    /// Un `tar` puede traer varias veces el mismo archivo, si se le ha ido añadiendo: vale el ultimo. En los demas es raro, y se dice.
    fn end(mut self, tar: bool) -> Self {
        for (at, v) in &mut self.dirs {
            let mut have = HashSet::with_capacity(v.len());
            let twice: HashSet<String> = v.iter().filter(|i| !have.insert(i.name.as_str())).map(|i| i.name.clone()).collect();
            if twice.is_empty() {
                continue;
            }
            for n in twice {
                let full = if at.is_empty() { n.clone() } else { format!("{at}/{n}") };
                if tar {
                    self.times.insert(full, v.iter().filter(|i| i.name == n).count());
                } else {
                    self.left.push((format!("{full} (repetido)"), "viene más de una vez con el mismo nombre, y solo ha salido uno"));
                }
            }
            let mut have = HashSet::new();
            v.reverse();
            v.retain(|i| have.insert(i.name.clone()));
            v.reverse();
        }
        self
    }
    fn files(&self) -> HashMap<String, u64> {
        self.dirs.iter().flat_map(|(at, v)| v.iter().map(move |i| (if at.is_empty() { i.name.clone() } else { format!("{at}/{}", i.name) }, if i.dir { 0 } else { i.size }))).collect()
    }
}

/// La ruta de un elemento, limpia. `None`: intenta salirse, o no vale.
pub(crate) fn tidy(raw: &str) -> Option<String> {
    let s = raw.replace('\\', "/");
    let v: Vec<&str> = s.split('/').filter(|x| !x.is_empty() && *x != ".").collect();
    (!v.is_empty() && v.iter().all(|x| sane(x))).then(|| v.join("/"))
}

type Mark = (u64, Option<SystemTime>);
static SEEN: Mutex<Vec<(PathBuf, Mark, Arc<Index>)>> = Mutex::new(Vec::new());

/// El archivo en este equipo: el mismo, o una copia si esta en un servidor.
fn here(f: &Path) -> io::Result<PathBuf> {
    if !crate::is_remote(f) {
        return whole(f);
    }
    // De un servidor solo se traeria este trozo.
    if f.file_name().and_then(|n| n.to_str()).and_then(volume).is_some() {
        return Err(io::Error::other("está partido en volúmenes: cópialos antes todos a tu equipo"));
    }
    let i = crate::stat(f)?;
    if i.size > FAR {
        return Err(io::Error::other(format!("pesa más de {} MB: cópialo antes a tu equipo para mirar dentro", FAR >> 20)));
    }
    crate::fetch(f, &i, &|| false)
}

fn index(f: &Path) -> io::Result<Arc<Index>> {
    guard::guard(|| indexed(f)).unwrap_or_else(|| Err(broken()))
}

fn short() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "falta algún volumen")
}

fn broken() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "está dañado, o falta algún volumen")
}

fn indexed(f: &Path) -> io::Result<Arc<Index>> {
    let file = here(f)?;
    let m = std::fs::metadata(&file)?;
    let mark = (m.len(), m.modified().ok());
    if let Some(s) = SEEN.lock().unwrap().iter().find(|s| s.0 == f && s.1 == mark) {
        return Ok(s.2.clone());
    }
    let x = Arc::new(read_index(&file, f)?);
    let mut s = SEEN.lock().unwrap();
    s.retain(|s| s.0 != f);
    if s.len() >= 6 {
        s.remove(0);
    }
    s.push((f.into(), mark, x.clone()));
    Ok(x)
}

/// `file`: el que se lee; `f`: el que es, por su nombre y su contraseña.
fn read_index(file: &Path, f: &Path) -> io::Result<Index> {
    let mut x = Index::default();
    let mut tar = false;
    match open(file, f)? {
        Kind::Packed(a) => {
            if a.needs_password() && password(f).is_none() {
                return Err(key(false));
            }
            a.verify_password().map_err(error)?;
            for e in a.entries() {
                x.add(&e.name, e.is_dir, e.is_link.then_some(Link::Inside), runs(e.attributes), e.size, e.mtime.or_else(|| dos(e.dos_time?)));
            }
        }
        Kind::Tar(r) => {
            tar = true;
            let mut a = tar::Archive::new(r);
            for e in a.entries()? {
                let e = match e {
                    Ok(e) => e,
                    // Cortado o dañado: vale lo leido hasta aqui, si hay algo.
                    Err(e) if x.dirs.is_empty() => return Err(e),
                    Err(_) => break,
                };
                let t = e.header().entry_type();
                if real(t) {
                    let to = || e.link_name_bytes().map(|n| String::from_utf8_lossy(&n).into_owned()).unwrap_or_default();
                    let link = if t.is_symlink() { Some(Link::Soft(to())) } else { t.is_hard_link().then(|| Link::Hard(tidy(&to()).unwrap_or_default())) };
                    let exec = e.header().mode().is_ok_and(|m| m & 0o111 != 0);
                    let when = e.header().mtime().ok().map(|s| UNIX_EPOCH + Duration::from_secs(s));
                    x.add(&String::from_utf8_lossy(&e.path_bytes()), t.is_dir(), link, exec, e.size(), when);
                }
            }
        }
    }
    if x.deep {
        return Err(too_deep());
    }
    Ok(x.end(tar))
}

/// La fecha de MS-DOS de los ZIP, que es la hora local de quien lo hizo; se toma por la de aqui.
fn dos(d: u32) -> Option<SystemTime> {
    use chrono::TimeZone;
    let b = |at: u32, n: u32| d >> at & ((1 << n) - 1);
    let t = chrono::Local.with_ymd_and_hms(1980 + b(25, 7) as i32, b(21, 4), b(16, 5), b(11, 5), b(5, 6), (b(0, 5) * 2).min(59)).earliest()?;
    Some(t.into())
}

enum Kind {
    Packed(rarchive::Archive),
    Tar(Box<dyn Read>),
}

fn error(e: rarchive::Error) -> io::Error {
    use rarchive::Error::*;
    match e {
        Io(e) => e,
        NeedPassword => key(false),
        BadPassword => key(true),
        Corrupt(m) if m.contains("volume") => short(),
        Unsupported(m) if m.contains("volume") => short(),
        BadChecksum(_) | Corrupt(_) => broken(),
        e => io::Error::other(format!("no se sabe leer: {e}")),
    }
}

/// `named`: el que escribio el usuario, que es el de la contraseña.
fn open(file: &Path, named: &Path) -> io::Result<Kind> {
    let mut f = File::open(file)?;
    let mut head = [0; 512];
    let mut n = 0;
    while n < head.len() {
        match f.read(&mut head[n..])? {
            0 => break,
            k => n += k,
        }
    }
    if let Some(r) = tar_stream(f, &head[..n], &named.to_string_lossy().to_lowercase()) {
        return r.map(Kind::Tar);
    }
    let mut a = rarchive::Archive::open_with_password(file, password(named).as_deref()).map_err(error)?;
    a.set_priority(rarchive::Priority::Normal);
    a.set_memory_budget(256 << 20);
    Ok(Kind::Packed(a))
}

/// El contenido de un `tar`, descomprimido si hace falta. `None`: no es un `tar`.
pub fn tar_stream<'a>(mut f: impl Read + Seek + 'a, head: &[u8], name: &str) -> Option<io::Result<Box<dyn Read + 'a>>> {
    let tar = head.get(257..262) == Some(b"ustar") || name.ends_with(".tar");
    let inner = [".tar.gz", ".tgz", ".tar.bz2", ".tbz2", ".tbz", ".tar.xz", ".txz", ".tar.zst", ".tzst"].iter().any(|e| name.ends_with(e));
    if !tar && !inner {
        return None;
    }
    if let Err(e) = f.seek(SeekFrom::Start(0)) {
        return Some(Err(e));
    }
    let f = BufReader::with_capacity(1 << 17, f);
    Some(match head {
        _ if head.get(257..262) == Some(b"ustar") => Ok(Box::new(f)),
        [0x1F, 0x8B, ..] => Ok(Box::new(flate2::read::MultiGzDecoder::new(f))),
        [b'B', b'Z', b'h', ..] => Ok(Box::new(bzip2::read::MultiBzDecoder::new(f))),
        [0xFD, b'7', b'z', b'X', ..] => Ok(Box::new(lzma_rust2::XzReader::new(f, true))),
        [0x28, 0xB5, 0x2F, 0xFD, ..] => zstd::Decoder::with_buffer(f).map(|d| Box::new(d) as Box<dyn Read>),
        _ if tar => Ok(Box::new(f)),
        _ => Err(io::Error::other("no tiene la forma esperada")),
    })
}

pub fn list(p: &Path) -> io::Result<Vec<Item>> {
    let (f, inner) = split(p).ok_or(io::ErrorKind::InvalidInput)?;
    let x = index(&f)?;
    match x.dirs.get(&inner) {
        Some(v) => Ok(v.clone()),
        None if inner.is_empty() => Ok(Vec::new()),
        None => Err(io::ErrorKind::NotFound.into()),
    }
}

pub fn stat(p: &Path) -> io::Result<Item> {
    let (f, inner) = split(p).ok_or(io::ErrorKind::InvalidInput)?;
    let (at, name) = inner.rsplit_once('/').unwrap_or(("", &inner));
    let x = index(&f)?;
    if inner.is_empty() {
        let name = base(p).unwrap_or_default().to_string_lossy().into_owned();
        return Ok(Item { name, dir: true, link: false, hidden: false, size: 0, modified: None });
    }
    x.dirs.get(at).and_then(|v| v.iter().find(|i| i.name == name)).cloned().ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// Lee un solo archivo, desde `from`.
pub fn get(p: &Path, from: u64, sink: &mut Sink) -> io::Result<()> {
    guard::guard(|| got(p, from, sink)).unwrap_or_else(|| Err(broken()))
}

fn got(p: &Path, from: u64, sink: &mut Sink) -> io::Result<()> {
    struct One<'a, 'b> {
        want: &'a str,
        size: u64,
        skip: u64,
        sink: &'a mut Sink<'b>,
        on: bool,
        done: bool,
    }
    impl One<'_, '_> {
        fn feed(&mut self, b: &[u8]) -> io::Result<()> {
            let n = self.skip.min(b.len() as u64);
            self.skip -= n;
            (self.sink)(&b[n as usize..])
        }
    }
    impl rarchive::Sink for One<'_, '_> {
        fn begin(&mut self, e: &rarchive::Entry) -> io::Result<bool> {
            self.on = !self.done && !e.is_dir && e.size == self.size && tidy(&e.name).as_deref() == Some(self.want);
            Ok(self.on)
        }
        fn data(&mut self, b: &[u8]) -> io::Result<()> {
            // Vacio, mientras se descomprime lo de delante: sirve para poder cancelar.
            if self.on { self.feed(b) } else { (self.sink)(&[]) }
        }
        fn end(&mut self, _: &rarchive::Entry) -> io::Result<()> {
            self.done |= std::mem::take(&mut self.on);
            // No hace falta seguir con los demas.
            if self.done { Err(io::Error::other("ya está")) } else { Ok(()) }
        }
    }
    let (f, inner) = split(p).ok_or(io::ErrorKind::InvalidInput)?;
    let i = stat(p)?;
    if i.dir || i.link {
        return Err(io::Error::other("es un enlace y no se puede sacar"));
    }
    let mut one = One { want: &inner, size: i.size, skip: from, sink, on: false, done: false };
    match open(&here(&f)?, &f)? {
        Kind::Packed(a) => {
            let r = a.extract(&mut one).map_err(error);
            if one.done { Ok(()) } else { r.and(Err(io::ErrorKind::NotFound.into())) }
        }
        Kind::Tar(r) => {
            let mut a = tar::Archive::new(r);
            let mut b = vec![0; 1 << 17];
            let mut before = index(&f)?.times.get(&inner).map_or(0, |n| n - 1);
            for e in a.entries()? {
                let mut e = e?;
                (one.sink)(&[])?;
                let t = e.header().entry_type();
                if t.is_dir() || !real(t) || tidy(&String::from_utf8_lossy(&e.path_bytes())).as_deref() != Some(&inner) {
                    continue;
                }
                if before > 0 {
                    before -= 1;
                    continue;
                }
                if e.size() != i.size {
                    continue;
                }
                loop {
                    let n = e.read(&mut b)?;
                    if n == 0 {
                        return Ok(());
                    }
                    one.feed(&b[..n])?;
                }
            }
            Err(io::ErrorKind::NotFound.into())
        }
    }
}

/// Lo que hay que hacer con cada archivo que se saca. Se llama desde varios hilos.
pub trait Out: Sync {
    /// Donde escribir el elemento `n`. Puede pedirse otra vez, si hubo que repetir.
    fn open(&self, n: usize) -> io::Result<File>;
    /// Han salido estos bytes del elemento `n`; con `None`, sigue trabajando. Un error lo corta todo.
    fn tick(&self, n: Option<usize>, b: &[u8]) -> io::Result<()>;
    fn done(&self, n: usize, r: io::Result<File>);
}

/// Saca varios de una pasada: en un 7Z o un TAR.GZ, sacarlos de uno en uno seria descomprimirlo entero cada vez.
/// `want`: la ruta de dentro y el tamaño de cada uno. Devuelve error solo si no se ha podido seguir.
pub fn extract(f: &Path, want: &[(String, u64)], out: &dyn Out) -> io::Result<()> {
    guard::guard(|| taken(f, want, out)).unwrap_or_else(|| Err(broken()))
}

fn taken(f: &Path, want: &[(String, u64)], out: &dyn Out) -> io::Result<()> {
    let left: Mutex<HashMap<&str, usize>> = Mutex::new(want.iter().enumerate().map(|(n, w)| (w.0.as_str(), n)).collect());
    let file = here(f)?;
    struct Many<'a> {
        left: &'a Mutex<HashMap<&'a str, usize>>,
        want: &'a [(String, u64)],
        out: &'a dyn Out,
        cur: Option<(usize, File)>,
        bad: &'a Mutex<Vec<usize>>,
        /// Los que esta escribiendo algun hilo: con un nombre repetido, dos querrian el mismo.
        busy: &'a Mutex<HashSet<usize>>,
    }
    impl rarchive::Sink for Many<'_> {
        fn begin(&mut self, e: &rarchive::Entry) -> io::Result<bool> {
            let Some(p) = tidy(&e.name).filter(|_| !e.is_dir && !e.is_link) else { return Ok(false) };
            let n = self.left.lock().unwrap().get(p.as_str()).copied().filter(|n| self.want[*n].1 == e.size).filter(|n| self.busy.lock().unwrap().insert(*n));
            self.cur = n.map(|n| self.out.open(n).map(|f| (n, f))).transpose()?;
            Ok(self.cur.is_some())
        }
        fn data(&mut self, b: &[u8]) -> io::Result<()> {
            if let Some((_, f)) = &mut self.cur {
                f.write_all(b)?;
            }
            self.out.tick(self.cur.as_ref().map(|c| c.0), b)
        }
        fn end(&mut self, _: &rarchive::Entry) -> io::Result<()> {
            if let Some((n, f)) = self.cur.take() {
                self.left.lock().unwrap().remove(self.want[n].0.as_str());
                self.out.done(n, Ok(f));
            }
            Ok(())
        }
    }
    impl Drop for Many<'_> {
        fn drop(&mut self) {
            // Se quedo a medias: o es el estropeado, o lo ha cortado otro.
            self.bad.lock().unwrap().extend(self.cur.take().map(|c| c.0));
        }
    }
    let (bad, busy) = (Mutex::new(Vec::new()), Mutex::new(HashSet::new()));
    match open(&file, f)? {
        Kind::Packed(a) => loop {
            bad.lock().unwrap().clear();
            busy.lock().unwrap().clear();
            let (l, b, busy) = (&left, &bad, &busy);
            let r = a.extract_parallel(rarchive::threads().min(4), move || Many { left: l, want, out, cur: None, bad: b, busy });
            let Err(e) = r else { break };
            // Uno estropeado no impide sacar los demas: se aparta y se repite con lo que falta.
            let name = match &e {
                rarchive::Error::BadChecksum(n) => tidy(n),
                rarchive::Error::Corrupt(_) => bad.lock().unwrap().first().map(|n| want[*n].0.clone()),
                _ => None,
            };
            let e = error(e);
            let Some(n) = name.and_then(|n| left.lock().unwrap().remove(n.as_str())) else { return Err(e) };
            out.done(n, Err(e));
            if left.lock().unwrap().is_empty() {
                break;
            }
        },
        Kind::Tar(r) => {
            let mut a = tar::Archive::new(r);
            let mut b = vec![0; 1 << 17];
            let mut times = index(f)?.times.clone();
            for e in a.entries()? {
                let mut e = e?;
                out.tick(None, &[])?;
                let Some(p) = tidy(&String::from_utf8_lossy(&e.path_bytes())) else { continue };
                let t = e.header().entry_type();
                // Todavia vendra otro igual, mas nuevo.
                if let Some(k) = times.get_mut(&p).filter(|_| real(t) && !t.is_dir()) {
                    *k = k.saturating_sub(1);
                    if *k > 0 {
                        continue;
                    }
                }
                let Some(n) = left.lock().unwrap().get(p.as_str()).copied().filter(|n| want[*n].1 == e.size() && !t.is_dir() && !t.is_symlink() && !t.is_hard_link()) else { continue };
                let mut f = out.open(n)?;
                loop {
                    let k = e.read(&mut b)?;
                    if k == 0 {
                        break;
                    }
                    f.write_all(&b[..k])?;
                    out.tick(Some(n), &b[..k])?;
                }
                left.lock().unwrap().remove(p.as_str());
                out.done(n, Ok(f));
                if left.lock().unwrap().is_empty() {
                    break;
                }
            }
        }
    }
    let left: Vec<usize> = left.lock().unwrap().values().copied().collect();
    for n in left {
        out.done(n, Err(io::Error::other("no está en el archivo, o es un enlace")));
    }
    Ok(())
}
