//! Lo que se enseña de un archivo sin abrirlo: el principio de un texto, una imagen reducida o lo que hay en una carpeta. Se lee en un
//! hilo aparte, y pedir otro archivo deja a medias el anterior.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;

use core_vfs::View;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

/// El hilo que lee. Si falla por un archivo estropeado, no es un fallo del programa.
pub const THREAD: &str = "vista previa";
/// Lado mayor de una imagen ya reducida.
const SIDE: u32 = 1280;
const HEAD: u64 = 64 * 1024;
const LINES: usize = 500;
const NAMES: usize = 300;

pub enum What {
    Text { text: String, cut: bool },
    /// Con las medidas del original.
    Image { rgba: Vec<u8>, size: [usize; 2], real: (u32, u32) },
    Folder { names: Vec<(String, bool)>, total: usize },
    /// No se puede enseñar, y por que.
    Nothing(String),
}

pub struct Preview {
    pub path: PathBuf,
    pub dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub what: What,
}

#[derive(Default)]
struct Slot {
    want: Option<(PathBuf, View)>,
    out: Option<Arc<Preview>>,
}

#[derive(Default)]
struct Shared {
    slot: Mutex<Slot>,
    news: Condvar,
    /// Cambia con cada peticion: lo que se este leyendo de antes se corta.
    turn: AtomicU64,
    stop: AtomicBool,
}

pub struct Previewer {
    s: Arc<Shared>,
    asked: Option<PathBuf>,
}

impl Drop for Previewer {
    fn drop(&mut self) {
        self.s.stop.store(true, Relaxed);
        self.s.turn.fetch_add(1, Relaxed);
        drop(self.s.slot.lock().map(|_| self.s.news.notify_all()));
    }
}

impl Previewer {
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let s = Arc::new(Shared::default());
        let t = s.clone();
        let _ = std::thread::Builder::new().name(THREAD.into()).spawn(move || t.work(&wake));
        Self { s, asked: None }
    }
    /// Lo que se quiere ver ahora. Repetirlo no cuesta nada.
    pub fn ask(&mut self, p: &Path, view: View) {
        if self.asked.as_deref() == Some(p) {
            return;
        }
        self.asked = Some(p.into());
        let mut slot = self.s.slot.lock().unwrap();
        self.s.turn.fetch_add(1, Relaxed);
        slot.want = Some((p.into(), view));
        self.s.news.notify_all();
    }
    /// Ha cambiado algo en el disco: la proxima vez se lee de nuevo.
    pub fn again(&mut self) {
        self.asked = None;
    }
    /// Lo ultimo que se ha podido leer; puede ser aun lo de la peticion anterior.
    pub fn get(&self) -> Option<Arc<Preview>> {
        self.s.slot.lock().unwrap().out.clone()
    }
}

impl Shared {
    fn work(&self, wake: &dyn Fn()) {
        loop {
            let (path, view, turn) = {
                let mut s = self.slot.lock().unwrap();
                loop {
                    if self.stop.load(Relaxed) {
                        return;
                    }
                    if let Some((p, v)) = s.want.take() {
                        break (p, v, self.turn.load(Relaxed));
                    }
                    s = self.news.wait(s).unwrap();
                }
            };
            let old = || self.turn.load(Relaxed) != turn;
            let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(&path, view, &old)));
            let p = got.unwrap_or_else(|_| Preview { path: path.clone(), dir: false, size: 0, modified: None, what: What::Nothing("El archivo está dañado".into()) });
            let mut s = self.slot.lock().unwrap();
            if !old() {
                s.out = Some(Arc::new(p));
                drop(s);
                wake();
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

fn make(path: &Path, view: View, old: &dyn Fn() -> bool) -> Preview {
    let mut p = Preview { path: path.into(), dir: false, size: 0, modified: None, what: What::Nothing(String::new()) };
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
            Ok(v) => What::Folder { total: v.len(), names: v.iter().take(NAMES).map(|e| (e.label().into_owned(), e.dir)).collect() },
            Err(e) => What::Nothing(why(&e)),
        }
    } else if !m.is_file() {
        What::Nothing("No es un archivo normal".into())
    } else if in_the_cloud(&m) {
        // Leerlo lo descargaria entero sin que nadie lo haya pedido.
        What::Nothing("Está solo en la nube. Ábrelo para descargarlo.".into())
    } else {
        file(path, m.len(), old).unwrap_or_else(|e| What::Nothing(why(&e)))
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

fn file(path: &Path, len: u64, old: &dyn Fn() -> bool) -> io::Result<What> {
    if len == 0 {
        return Ok(What::Nothing("Archivo vacío".into()));
    }
    let mut f = Guard { f: File::open(path)?, old };
    let mut head = Vec::new();
    (&mut f).take(HEAD).read_to_end(&mut head)?;
    let zero = head.contains(&0);
    match image::guess_format(&head) {
        // Un texto que empiece por «BM» no es una imagen.
        Ok(k) if k.reading_enabled() && (k != ImageFormat::Bmp || zero) => {
            f.seek(SeekFrom::Start(0))?;
            return Ok(picture(f, k).unwrap_or_else(|e| What::Nothing(format!("No se puede ver la imagen: {e}"))));
        }
        _ => {}
    }
    Ok(match text(&head) {
        Some(t) => {
            let short: String = t.lines().take(LINES).collect::<Vec<_>>().join("\n");
            let cut = len > HEAD || t.lines().count() > LINES;
            What::Text { text: short, cut }
        }
        None => What::Nothing("Este tipo de archivo no tiene vista previa".into()),
    })
}

fn picture(f: Guard<'_>, k: ImageFormat) -> image::ImageResult<What> {
    let mut r = ImageReader::with_format(BufReader::new(f), k);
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
        make(p, V, &|| false).what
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
            assert!(matches!(see(&d.join(n)), What::Image { size: [1280, 640], real: (3000, 1500), .. }), "{n}");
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
        let mut p = Previewer::new(|| {});
        for i in 0..50 {
            p.ask(&d.join(format!("{i}")), V);
        }
        let t = Instant::now();
        while p.get().is_none_or(|x| x.path != d.join("49")) {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(make(&d.join("1"), V, &|| true).what.is_nothing());
        std::fs::remove_dir_all(d).unwrap();
    }
    impl What {
        fn is_nothing(&self) -> bool {
            matches!(self, Self::Nothing(_))
        }
    }
}
