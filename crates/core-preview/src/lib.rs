//! Lo que se enseña de un archivo sin abrirlo: el principio de un texto, una imagen reducida o lo que hay en una carpeta. Se lee en un
//! hilo aparte, y pedir otro archivo deja a medias el anterior.

mod color;
mod office;
mod tools;
#[cfg(windows)]
mod win;
mod zip;

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use core_vfs::View;
pub use color::Tint;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

/// El hilo que lee. Si falla por un archivo estropeado, no es un fallo del programa.
pub const THREAD: &str = "vista previa";
/// Lado mayor de una imagen ya reducida.
const SIDE: u32 = 1600;
const HEAD: u64 = 64 * 1024;
const LINES: usize = 500;
const NAMES: usize = 300;

/// Lo que ocupa una carpeta con todo lo de dentro.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Sum {
    pub bytes: u64,
    pub files: usize,
    pub dirs: usize,
    /// Aun se esta contando.
    pub busy: bool,
}

#[derive(Clone)]
pub enum What {
    /// `prose`: un documento, para letra normal. Si no, letra de ancho fijo y los trozos con color.
    Text { text: String, tint: Vec<(std::ops::Range<usize>, Tint)>, prose: bool, cut: bool },
    /// Con las medidas del original.
    Image { rgba: Vec<u8>, size: [usize; 2], real: (u32, u32) },
    Folder { names: Vec<(String, bool)>, total: usize, sum: Option<Sum> },
    /// No se puede enseñar, y por que.
    Nothing(String),
}

pub struct Preview {
    pub path: PathBuf,
    pub dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// Paginas, duracion...
    pub extra: String,
    pub what: What,
}

#[derive(Default)]
struct Slot {
    want: Option<(PathBuf, View, bool)>,
    out: Option<Arc<Preview>>,
}

#[derive(Default)]
struct Shared {
    slot: Mutex<Slot>,
    news: Condvar,
    /// Cambia con cada peticion: lo que se este leyendo de antes se corta.
    turn: AtomicU64,
    stop: AtomicBool,
    /// Donde buscar la carpeta `tools`.
    dirs: Vec<PathBuf>,
}

pub struct Previewer {
    s: Arc<Shared>,
    asked: Option<(PathBuf, bool)>,
}

impl Drop for Previewer {
    fn drop(&mut self) {
        self.s.stop.store(true, Relaxed);
        self.s.turn.fetch_add(1, Relaxed);
        drop(self.s.slot.lock().map(|_| self.s.news.notify_all()));
    }
}

impl Previewer {
    /// `dirs`: donde puede haber una carpeta `tools`.
    pub fn new(dirs: Vec<PathBuf>, wake: impl Fn() + Send + 'static) -> Self {
        let s = Arc::new(Shared { dirs, ..Default::default() });
        let t = s.clone();
        let _ = std::thread::Builder::new().name(THREAD.into()).spawn(move || t.work(&wake));
        Self { s, asked: None }
    }
    /// Lo que se quiere ver ahora. Repetirlo no cuesta nada. Con `deep`, de una carpeta se suma todo lo que tiene dentro.
    /// Devuelve si es una peticion nueva.
    pub fn ask(&mut self, p: &Path, view: View, deep: bool) -> bool {
        if self.asked.as_ref().is_some_and(|(a, d)| a == p && (*d || !deep)) {
            return false;
        }
        self.asked = Some((p.into(), deep));
        let mut slot = self.s.slot.lock().unwrap();
        self.s.turn.fetch_add(1, Relaxed);
        slot.want = Some((p.into(), view, deep));
        self.s.news.notify_all();
        true
    }
    /// Ha cambiado algo en el disco: la proxima vez se lee de nuevo.
    pub fn again(&mut self) {
        self.asked = None;
    }
    /// Suelta la memoria de lo ultimo.
    pub fn clear(&mut self) {
        if self.asked.take().is_some() {
            let mut slot = self.s.slot.lock().unwrap();
            self.s.turn.fetch_add(1, Relaxed);
            (slot.want, slot.out) = (None, None);
        }
    }
    /// Lo ultimo que se ha podido leer; puede ser aun lo de la peticion anterior.
    pub fn get(&self) -> Option<Arc<Preview>> {
        self.s.slot.lock().unwrap().out.clone()
    }
}

impl Shared {
    fn work(&self, wake: &dyn Fn()) {
        #[cfg(windows)]
        win::start();
        loop {
            let (path, view, deep, turn) = {
                let mut s = self.slot.lock().unwrap();
                loop {
                    if self.stop.load(Relaxed) {
                        return;
                    }
                    if let Some((p, v, d)) = s.want.take() {
                        break (p, v, d, self.turn.load(Relaxed));
                    }
                    s = self.news.wait(s).unwrap();
                }
            };
            let old = || self.turn.load(Relaxed) != turn;
            let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(&path, view, &self.dirs, &old)));
            let p = got.unwrap_or_else(|_| Preview { path: path.clone(), dir: false, size: 0, modified: None, extra: String::new(), what: What::Nothing("El archivo está dañado".into()) });
            let tell = |p: Preview| {
                let mut s = self.slot.lock().unwrap();
                if !old() {
                    s.out = Some(Arc::new(p));
                    drop(s);
                    wake();
                }
            };
            let count = if let (true, What::Folder { names, total, .. }) = (deep && p.dir, &p.what) { Some((names.clone(), *total)) } else { None };
            let (size, modified) = (p.size, p.modified);
            tell(p);
            if let Some((names, total)) = count {
                weigh(&path, &old, &mut |sum| {
                    tell(Preview { path: path.clone(), dir: true, size, modified, extra: String::new(), what: What::Folder { names: names.clone(), total, sum: Some(sum) } });
                });
            }
        }
    }
}

/// Una lectura que falla en cuanto deja de hacer falta.
struct Guard<'a> {
    f: File,
    old: &'a dyn Fn() -> bool,
}
impl Read for Guard<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if (self.old)() {
            // No vale `Interrupted`: quien lo recibe vuelve a intentarlo.
            return Err(io::Error::other("cancelado"));
        }
        self.f.read(b)
    }
}
impl Seek for Guard<'_> {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
        self.f.seek(p)
    }
}

/// Suma lo que hay en una carpeta y va contando como lleva.
fn weigh(root: &Path, old: &dyn Fn() -> bool, tell: &mut dyn FnMut(Sum)) {
    let mut s = Sum { busy: true, ..Default::default() };
    let mut todo = vec![root.to_path_buf()];
    let mut told = Instant::now();
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if old() {
                return;
            }
            // De los enlaces cuenta el enlace, no aquello a lo que apuntan.
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                s.dirs += 1;
                let p = e.path();
                // Los archivos inventados por el nucleo de Linux dicen medir terabytes.
                if !(cfg!(target_os = "linux") && ["/proc", "/sys"].iter().any(|x| p == Path::new(x))) {
                    todo.push(p);
                }
            } else {
                s.files += 1;
                s.bytes += m.len();
            }
            if told.elapsed() > Duration::from_millis(150) {
                told = Instant::now();
                tell(s);
            }
        }
    }
    s.busy = false;
    tell(s);
}

fn make(path: &Path, view: View, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> Preview {
    let mut p = Preview { path: path.into(), dir: false, size: 0, modified: None, extra: String::new(), what: What::Nothing(String::new()) };
    let m = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            p.what = What::Nothing(why(&e));
            return p;
        }
    };
    (p.dir, p.size, p.modified) = (m.is_dir(), m.len(), m.modified().ok());
    p.what = if m.is_dir() {
        match core_vfs::list_dir(path, view, &AtomicBool::new(false)) {
            Ok(v) => What::Folder { total: v.len(), names: v.iter().take(NAMES).map(|e| (e.label().into_owned(), e.dir)).collect(), sum: None },
            Err(e) => What::Nothing(why(&e)),
        }
    } else if !m.is_file() {
        What::Nothing("No es un archivo normal".into())
    } else if in_the_cloud(&m) {
        // Leerlo lo descargaria entero sin que nadie lo haya pedido.
        What::Nothing("Está solo en la nube. Ábrelo para descargarlo.".into())
    } else {
        match file(path, m.len(), dirs, old) {
            Ok((w, extra)) => {
                p.extra = extra;
                w
            }
            Err(e) => What::Nothing(why(&e)),
        }
    };
    p
}

fn why(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "Ya no existe".into(),
        io::ErrorKind::PermissionDenied => "No tienes permiso para leerlo".into(),
        _ => format!("No se puede leer: {e}"),
    }
}

#[cfg(windows)]
fn in_the_cloud(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // OFFLINE, RECALL_ON_OPEN y RECALL_ON_DATA_ACCESS: OneDrive y similares.
    m.file_attributes() & (0x1000 | 0x4_0000 | 0x40_0000) != 0
}
#[cfg(not(windows))]
fn in_the_cloud(_: &std::fs::Metadata) -> bool {
    false
}

fn file(path: &Path, len: u64, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> io::Result<(What, String)> {
    let plain = |w: What| (w, String::new());
    if len == 0 {
        return Ok(plain(What::Nothing("Archivo vacío".into())));
    }
    let mut f = Guard { f: File::open(path)?, old };
    let mut head = Vec::new();
    (&mut f).take(HEAD).read_to_end(&mut head)?;
    let zero = head.contains(&0);
    match image::guess_format(&head) {
        // Un texto que empiece por «BM» no es una imagen.
        Ok(k) if k.reading_enabled() && (k != ImageFormat::Bmp || zero) => {
            f.seek(SeekFrom::Start(0))?;
            return Ok(plain(picture(BufReader::new(f), k).unwrap_or_else(|e| What::Nothing(format!("No se puede ver la imagen: {e}")))));
        }
        _ => {}
    }
    let ext = path.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase());
    if head.starts_with(b"%PDF") {
        return Ok(pdf(path, dirs, old));
    }
    if head.starts_with(b"PK\x03\x04") {
        if let Ok(items) = zip::list(&mut f) {
            if let Some(t) = office::text(&mut f, &items, &ext) {
                return Ok(plain(match t {
                    Ok(t) if t.trim().is_empty() => What::Nothing("El documento no tiene texto".into()),
                    Ok(t) => page(&t, true, false, ""),
                    Err(e) => What::Nothing(why(&e)),
                }));
            }
            let mut names: Vec<(String, bool)> = items.iter().take(NAMES).map(|i| (i.name.trim_end_matches('/').to_string(), i.name.ends_with('/'))).collect();
            names.sort();
            return Ok(plain(What::Folder { names, total: items.len(), sum: None }));
        }
    }
    if ["mp4", "mkv", "avi", "mov", "webm", "m4v", "mpg", "mpeg", "wmv", "ogv", "3gp"].contains(&ext.as_str()) {
        return Ok(video(path, dirs, old));
    }
    Ok(match text(&head) {
        Some(t) => plain(page(&t, false, len > HEAD, &ext)),
        None => plain(system(path).unwrap_or_else(|| What::Nothing("Este tipo de archivo no tiene vista previa".into()))),
    })
}

fn page(t: &str, prose: bool, more: bool, ext: &str) -> What {
    let short: String = t.lines().take(LINES).collect::<Vec<_>>().join("\n");
    let cut = more || t.lines().nth(LINES).is_some();
    What::Text { tint: color::tint(ext, &short), text: short, prose, cut }
}

/// Lo que sepa dibujar el sistema, si es que sabe.
fn system(_path: &Path) -> Option<What> {
    #[cfg(windows)]
    if let Ok((rgba, size)) = win::thumb(_path, 1024) {
        return Some(What::Image { rgba, size, real: (size[0] as u32, size[1] as u32) });
    }
    None
}

fn pdf(path: &Path, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> (What, String) {
    let pages = |n: u32| if n == 1 { "1 página".into() } else { format!("{n} páginas") };
    let no = |s: String| (What::Nothing(s), String::new());
    let show = |b: Vec<u8>| picture(io::Cursor::new(b), ImageFormat::Png).ok();
    #[cfg(windows)]
    let own = match win::pdf(path, SIDE) {
        Ok((b, n)) => {
            if let Some(w) = show(b) {
                return (w, pages(n));
            }
            String::new()
        }
        Err(e) => e.message(),
    };
    let Some(exe) = tools::find("pdftoppm", dirs) else {
        #[cfg(windows)]
        return no(format!("No se puede ver el PDF. {own}"));
        #[cfg(not(windows))]
        return no("Para ver los PDF hace falta Poppler (pdftoppm)".into());
    };
    let side = SIDE.to_string();
    let args = ["-png", "-f", "1", "-singlefile", "-scale-to", &side].map(OsStr::new);
    let (b, said) = match tools::run(&exe, &[&args[..], &[path.as_os_str()]].concat(), old) {
        Ok(r) => r,
        Err(e) => return no(format!("No se puede ver el PDF: {e}")),
    };
    let Some(w) = show(b) else {
        return no(if said.contains("password") { "El PDF tiene contraseña".into() } else { "El PDF está dañado".into() });
    };
    let info = tools::find("pdfinfo", dirs).and_then(|i| tools::run(&i, &[path.as_os_str()], old).ok());
    let n = info.and_then(|(o, _)| String::from_utf8_lossy(&o).lines().find_map(|l| l.strip_prefix("Pages:")?.trim().parse().ok()));
    (w, n.map_or(String::new(), pages))
}

fn video(path: &Path, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> (What, String) {
    let mut long = String::new();
    if let Some(exe) = tools::find("ffmpeg", dirs) {
        // Al principio suele haber un fundido en negro. Si dura menos de tres segundos, el primer fotograma.
        for at in ["3", "0"] {
            let scale = format!("scale='min({SIDE},iw)':-2");
            let a = ["-hide_banner", "-protocol_whitelist", "file", "-ss", at, "-i"].map(OsStr::new);
            let z = ["-frames:v", "1", "-an", "-vf", &scale, "-c:v", "png", "-f", "image2pipe", "-"].map(OsStr::new);
            let Ok((b, said)) = tools::run(&exe, &[&a[..], &[path.as_os_str()], &z[..]].concat(), old) else { break };
            if let Some(d) = said.split("Duration: ").nth(1).and_then(|s| s.split(['.', ',']).next()).filter(|d| d.starts_with(|c: char| c.is_ascii_digit())) {
                long = d.strip_prefix("00:").unwrap_or(d).into();
            }
            if let Ok(w) = picture(io::Cursor::new(b), ImageFormat::Png) {
                return (w, long);
            }
        }
        return (system(path).unwrap_or_else(|| What::Nothing("No se puede ver el vídeo".into())), long);
    }
    (system(path).unwrap_or_else(|| What::Nothing("Para ver los vídeos hace falta FFmpeg".into())), long)
}

fn picture(f: impl io::BufRead + Seek, k: ImageFormat) -> image::ImageResult<What> {
    let mut r = ImageReader::with_format(f, k);
    let mut l = Limits::default();
    l.max_alloc = Some(400 << 20);
    r.limits(l);
    let mut d = r.into_decoder()?;
    let turn = d.orientation()?;
    let mut i = DynamicImage::from_decoder(d)?;
    let (w, h) = (i.width(), i.height());
    if w.max(h) > SIDE {
        i = i.thumbnail(SIDE, SIDE);
    }
    // Las fotos del movil se guardan tumbadas, con una nota que dice como girarlas.
    i.apply_orientation(turn);
    let swapped = (i.width() > i.height()) != (w > h) && w != h;
    let i = i.into_rgba8();
    let size = [i.width() as usize, i.height() as usize];
    Ok(What::Image { rgba: i.into_raw(), size, real: if swapped { (h, w) } else { (w, h) } })
}

/// El principio de un archivo como texto, o nada si no lo es.
fn text(b: &[u8]) -> Option<String> {
    let s = if let Some(r) = b.strip_prefix(&[0xFF, 0xFE]) {
        utf16(r, u16::from_le_bytes)
    } else if let Some(r) = b.strip_prefix(&[0xFE, 0xFF]) {
        utf16(r, u16::from_be_bytes)
    } else {
        if b.contains(&0) {
            return None;
        }
        let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
        match std::str::from_utf8(b) {
            Ok(s) => s.into(),
            // Solo se ha cortado la ultima letra.
            Err(e) if e.error_len().is_none() => String::from_utf8_lossy(&b[..e.valid_up_to()]).into_owned(),
            Err(_) => b.iter().map(|c| latin(*c)).collect(),
        }
    };
    let odd = s.chars().filter(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{c}')).count();
    if odd * 20 > s.chars().count() {
        return None;
    }
    Some(s.replace("\r\n", "\n").replace('\t', "    ").chars().filter(|c| *c == '\n' || !c.is_control()).collect())
}

fn utf16(b: &[u8], f: fn([u8; 2]) -> u16) -> String {
    let v: Vec<u16> = b.chunks_exact(2).map(|c| f([c[0], c[1]])).collect();
    String::from_utf16_lossy(&v)
}

/// Windows-1252, la de los textos antiguos en espanol.
fn latin(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    if (0x80..0xA0).contains(&b) { HIGH[usize::from(b) - 0x80] } else { char::from(b) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_vfs::SortBy;
    use std::time::{Duration, Instant};

    const V: View = View { by: SortBy::Name, desc: false, hidden: false, dirs_first: true };

    fn see(p: &Path) -> What {
        make(p, V, &[], &|| false).what
    }
    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("prev-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn textos_de_varios_tipos() {
        assert_eq!(text("año\r\n\tx".as_bytes()).unwrap(), "año\n    x");
        assert_eq!(text(b"a\xF1o \x80").unwrap(), "año €");
        assert_eq!(text(&[0xFF, 0xFE, b'h', 0, 0xF1, 0]).unwrap(), "hñ");
        assert_eq!(text(&"ñ".as_bytes()[..1]).unwrap(), "");
        assert!(text(b"PK\x03\x04\0\0").is_none());
        assert!(text(&[1, 2, 3, 4, 5]).is_none());
    }
    #[test]
    fn cada_cosa_como_es() {
        let d = dir("a");
        let w = |n: &str, b: &[u8]| {
            std::fs::write(d.join(n), b).unwrap();
            see(&d.join(n))
        };
        assert!(matches!(w("bm.txt", b"BMW es una marca"), What::Text { cut: false, .. }));
        assert!(matches!(w("largo.txt", "línea\n".repeat(20_000).as_bytes()), What::Text { cut: true, .. }));
        assert!(matches!(w("vacio", b""), What::Nothing(_)));
        assert!(matches!(w("x.zip", b"PK\x03\x04\0\0\0"), What::Nothing(_)));
        assert!(matches!(w("rota.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0"), What::Nothing(m) if m.contains("imagen")));
        // Una foto apaisada y grande, en varios formatos.
        let img = DynamicImage::new_rgb8(3000, 1500);
        for (n, k) in [("f.png", ImageFormat::Png), ("f.jpg", ImageFormat::Jpeg), ("f.bmp", ImageFormat::Bmp), ("f.gif", ImageFormat::Gif), ("f.webp", ImageFormat::WebP)] {
            img.save_with_format(d.join(n), k).unwrap();
            assert!(matches!(see(&d.join(n)), What::Image { size: [1600, 800], real: (3000, 1500), .. }), "{n}");
        }
        assert!(matches!(see(&d), What::Folder { total: 10, .. }));
        assert!(matches!(see(&d.join("no")), What::Nothing(m) if m == "Ya no existe"));
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn solo_cuenta_lo_ultimo_que_se_pide() {
        let d = dir("b");
        for i in 0..50 {
            std::fs::write(d.join(format!("{i}")), format!("texto {i}")).unwrap();
        }
        let mut p = Previewer::new(Vec::new(), || {});
        for i in 0..50 {
            p.ask(&d.join(format!("{i}")), V, false);
        }
        let t = Instant::now();
        while p.get().is_none_or(|x| x.path != d.join("49")) {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(make(&d.join("1"), V, &[], &|| true).what.is_nothing());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn cuanto_ocupa_una_carpeta() {
        let d = dir("c");
        std::fs::create_dir_all(d.join("x/y")).unwrap();
        for (n, l) in [("a", 10), ("x/b", 20), ("x/y/c", 30)] {
            std::fs::write(d.join(n), vec![0; l]).unwrap();
        }
        let mut last = Sum::default();
        weigh(&d, &|| false, &mut |s| last = s);
        assert_eq!(last, Sum { bytes: 60, files: 3, dirs: 2, busy: false });
        std::fs::remove_dir_all(d).unwrap();
    }
    /// Con los archivos de ejemplo de `pruebas/muestras`, si el sistema tiene con que verlos.
    #[test]
    fn documentos() {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pruebas/muestras");
        let see = |n: &str| make(&d.join(n), V, &[], &|| false);
        for n in ["carta.docx", "carta.odt", "charla.pptx", "notas.xlsx"] {
            let What::Text { text, prose: true, .. } = see(n).what else { panic!("{n}") };
            assert!(text.contains("Reunión del año"), "{n}: {text}");
        }
        assert!(matches!(see("cosas.zip").what, What::Folder { total: 2, .. }));
        let p = see("hoja.pdf");
        if cfg!(windows) || tools::find("pdftoppm", &[]).is_some() {
            let What::Image { size, .. } = &p.what else { panic!("{}", if let What::Nothing(s) = &p.what { s } else { "?" }) };
            assert_eq!((size[1], p.extra.as_str()), (1600, "2 páginas"));
        }
        if tools::find("ffmpeg", &[]).is_some() {
            let p = see("clip.mp4");
            assert!(matches!(p.what, What::Image { .. }) && p.extra == "00:01", "{}", p.extra);
        }
        #[cfg(windows)]
        assert!(win::thumb(&d.join("foto.png"), 256).is_ok());
    }
    impl What {
        fn is_nothing(&self) -> bool {
            matches!(self, Self::Nothing(_))
        }
    }
}
