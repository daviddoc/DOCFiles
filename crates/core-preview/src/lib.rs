//! Lo que se enseña de un archivo sin abrirlo: textos, imagenes, documentos, hojas de calculo, PDF, audio, y lo que hay en una carpeta
//! o en un archivo comprimido. Se lee en un hilo aparte, y pedir otro archivo deja a medias el anterior.

mod archive;
mod color;
pub mod pdftext;
mod heif;
mod raster;
mod sheet;
mod facts;
pub mod thumb;
mod tools;
mod weigh;
#[cfg(windows)]
mod win;

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;

pub use color::Tint;
pub use core_audio::Player;
pub use core_solid::{Eye, Mesh, Stage};
pub use core_video::Video;
pub use core_docs::{Block, Document, Image, Span};
use core_vfs::View;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
pub use raster::{images, Raster, Rasters, Source};
pub use sheet::Sheet;
pub use facts::{details, Details};
pub use weigh::{weigh, Sum, KINDS};

/// Una imagen de las que lleva el programa: ancho y alto, y sus puntos.
pub fn decode(b: &[u8]) -> Option<([usize; 2], Vec<u8>)> {
    let i = image::load_from_memory(b).ok()?.into_rgba8();
    Some(([i.width() as usize, i.height() as usize], i.into_raw()))
}

/// El hilo que lee. Si falla por un archivo estropeado, no es un fallo del programa.
pub const THREAD: &str = "vista previa";
/// Lado mayor de una imagen ya reducida.
const SIDE: u32 = 1600;
const HEAD: u64 = 64 * 1024;
/// La memoria que puede pedir una imagen, sin reducir.
const PIXELS: u64 = 400 << 20;
/// Lo que se lee de un texto como mucho.
const TEXT: u64 = 50 << 20;
/// Hasta donde se colorea: con mas, tardaria en verse.
const TINTED: usize = 4 << 20;
const DOC: u64 = 200 << 20;
/// Lo que se trae de un servidor solo para mirarlo.
const FAR: u64 = 100 << 20;
const NAMES: usize = 5_000;

/// Los nombres de una carpeta o de un archivo comprimido.
#[derive(Default, Clone)]
pub struct Names {
    pub list: Vec<(String, bool)>,
    pub total: usize,
    pub dirs: usize,
    /// Lo que ocuparia fuera, si es un archivo comprimido.
    pub bytes: u64,
    /// Pide contraseña para sacar algo.
    pub locked: bool,
}

impl Names {
    fn add(&mut self, name: &str, dir: bool, size: u64) {
        self.total += 1;
        self.dirs += usize::from(dir);
        self.bytes += size;
        if self.list.len() < NAMES {
            self.list.push((name.trim_end_matches('/').to_string(), dir));
        }
    }
}

pub enum What {
    /// En trozos de unas decenas de lineas, para dibujar solo los que se ven.
    Text { text: String, parts: Vec<Range<usize>>, tint: Vec<(Range<usize>, Tint)>, cut: bool },
    Doc(Arc<Document>),
    Sheets(Vec<Sheet>),
    /// `real`: las medidas del original. `vector`: se puede ampliar sin limite.
    Image { rgba: Vec<u8>, size: [usize; 2], real: (u32, u32), vector: bool },
    /// Un PDF, con las medidas de cada pagina.
    Pages { sizes: Vec<(f32, f32)> },
    /// Una pieza en 3D.
    Solid(Arc<Mesh>),
    Audio { secs: Option<f64>, title: String, artist: String, album: String, cover: Option<(Vec<u8>, [usize; 2])> },
    /// `archive`: lo que lleva dentro un archivo comprimido.
    Folder { names: Names, sum: Option<Sum>, archive: bool },
    /// No se puede enseñar, y por que.
    Nothing(String),
}

pub struct Preview {
    pub path: PathBuf,
    /// Donde se puede leer: lo mismo, o una copia local si esta en un servidor.
    pub file: PathBuf,
    pub dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// Duracion...
    pub extra: String,
    /// Es un dibujo hecho con texto: se puede ver tambien el codigo.
    pub code: bool,
    /// Es un video: la imagen es la de portada.
    pub video: bool,
    pub what: What,
}

/// Lo que se pide. `deep`: de una carpeta, sumar todo lo que tiene dentro. `code`: el codigo de un dibujo, no el dibujo.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct How {
    pub deep: bool,
    pub code: bool,
}

#[derive(Default)]
struct Slot {
    want: Option<(PathBuf, View, How)>,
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
    asked: Option<(PathBuf, How)>,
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
        let _ = std::thread::Builder::new().name(THREAD.into()).stack_size(64 << 20).spawn(move || t.work(&wake));
        Self { s, asked: None }
    }
    /// Lo que se quiere ver ahora. Repetirlo no cuesta nada. Devuelve si es una peticion nueva.
    pub fn ask(&mut self, p: &Path, view: View, how: How) -> bool {
        if self.asked.as_ref().is_some_and(|(a, h)| a == p && h.code == how.code && (h.deep || !how.deep)) {
            return false;
        }
        self.asked = Some((p.into(), how));
        let mut slot = self.s.slot.lock().unwrap();
        self.s.turn.fetch_add(1, Relaxed);
        slot.want = Some((p.into(), view, how));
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
            let (path, view, how, turn) = {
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
            let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(&path, view, how, &self.dirs, &old)));
            let p = got.unwrap_or_else(|_| Preview { path: path.clone(), file: path.clone(), dir: false, size: 0, modified: None, extra: String::new(), code: false, video: false, what: What::Nothing("El archivo está dañado".into()) });
            let tell = |p: Preview| {
                let mut s = self.slot.lock().unwrap();
                if !old() {
                    s.out = Some(Arc::new(p));
                    drop(s);
                    wake();
                }
            };
            // Lo que tarda va despues, con lo primero ya a la vista.
            let more = match &p.what {
                What::Folder { names, archive: false, .. } if how.deep => Some(names.clone()),
                What::Text { cut: true, .. } => Some(Names::default()),
                _ => None,
            };
            let (dir, size, modified, code, file) = (p.dir, p.size, p.modified, p.code, p.file.clone());
            tell(p);
            let then = |what: What| tell(Preview { path: path.clone(), file: file.clone(), dir, size, modified, extra: String::new(), code, video: false, what });
            match more {
                Some(names) if dir => weigh::weigh(&path, &old, &mut |sum| then(What::Folder { names: names.clone(), sum: Some(sum), archive: false })),
                Some(_) => {
                    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| whole(&file, &old)));
                    if let Ok(Ok(w)) = got {
                        then(w);
                    }
                }
                None => {}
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

fn make(path: &Path, view: View, how: How, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> Preview {
    let mut p = Preview { path: path.into(), file: path.into(), dir: false, size: 0, modified: None, extra: String::new(), code: false, video: false, what: What::Nothing(String::new()) };
    if core_remote::is_remote(path) {
        p.what = far(&mut p, view, how, dirs, old).unwrap_or_else(|e| What::Nothing(why(&e)));
        return p;
    }
    let m = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            p.what = What::Nothing(why(&e));
            return p;
        }
    };
    (p.dir, p.size, p.modified) = (m.is_dir(), m.len(), m.modified().ok());
    p.what = if m.is_dir() {
        folder(path, view).unwrap_or_else(|e| What::Nothing(why(&e)))
    } else if !m.is_file() {
        What::Nothing("No es un archivo normal".into())
    } else if in_the_cloud(&m) {
        // Leerlo lo descargaria entero sin que nadie lo haya pedido.
        What::Nothing("Está solo en la nube. Ábrelo para descargarlo.".into())
    } else {
        file(&mut p, how, dirs, old).unwrap_or_else(|e| What::Nothing(why(&e)))
    };
    p
}

fn folder(path: &Path, view: View) -> io::Result<What> {
    let mut names = Names::default();
    core_vfs::list_dir(path, view, &AtomicBool::new(false))?.iter().for_each(|e| names.add(&e.label(), e.dir, 0));
    Ok(What::Folder { names, sum: None, archive: false })
}

/// De un servidor: se trae el archivo entero y se mira la copia.
fn far(p: &mut Preview, view: View, how: How, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> io::Result<What> {
    let i = core_remote::stat(&p.path)?;
    (p.dir, p.size, p.modified) = (i.dir, i.size, i.modified);
    if i.dir {
        return folder(&p.path, view);
    }
    // Un video se mira desde el servidor: traerlo entero para ver un fotograma podrian ser gigas.
    #[cfg(target_os = "linux")]
    if i.size > 0 && VIDEOS.contains(&ext(&p.path).as_str()) && !core_remote::arch::is_arch(&p.path) && !core_remote::phone::is(&p.path) && ffmpeg(dirs).is_some() {
        p.file = core_remote::web::share(&p.path, i.size, false)?.into();
        return Ok(movie(p, dirs, old));
    }
    if i.size > FAR {
        return Ok(What::Nothing(format!("Pesa más de {} MB: {}", FAR >> 20, if core_remote::arch::is_arch(&p.path) { "sácalo para verlo" } else { "ábrelo para traerlo" })));
    }
    if i.size > 0 {
        p.file = core_remote::fetch(&p.path, &i, old)?;
    }
    file(p, how, dirs, old)
}

fn why(e: &io::Error) -> String {
    match e.kind() {
        _ if e.get_ref().is_some() => format!("No se puede leer: {e}"),
        io::ErrorKind::NotFound => "Ya no existe".into(),
        io::ErrorKind::PermissionDenied => "No tienes permiso para leerlo".into(),
        _ => format!("No se puede leer: {e}"),
    }
}

#[cfg(windows)]
pub fn in_the_cloud(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // OFFLINE, RECALL_ON_OPEN y RECALL_ON_DATA_ACCESS: OneDrive y similares.
    m.file_attributes() & (0x1000 | 0x4_0000 | 0x40_0000) != 0
}
#[cfg(not(windows))]
pub fn in_the_cloud(_: &std::fs::Metadata) -> bool {
    false
}

fn file(p: &mut Preview, how: How, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> io::Result<What> {
    let path = p.file.clone();
    let path = path.as_path();
    if p.size == 0 {
        return Ok(What::Nothing("Archivo vacío".into()));
    }
    let open = || File::open(path).map(|f| Guard { f, old });
    let mut head = Vec::new();
    open()?.take(HEAD).read_to_end(&mut head)?;
    let zero = head.contains(&0);
    let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().to_lowercase());
    let ext = ext(path);
    if heif::is(&head) {
        return Ok(match heif::read(path, SIDE, false) {
            Ok(h) => What::Image { rgba: h.rgba, size: h.size, real: h.real, vector: false },
            Err(e) => What::Nothing(e),
        });
    }
    match image::guess_format(&head) {
        // Un texto que empiece por «BM» no es una imagen.
        Ok(k) if k.reading_enabled() && (k != ImageFormat::Bmp || zero) => {
            return Ok(match picture(BufReader::new(open()?), k, Fit::Side(SIDE)) {
                Ok(w) => w,
                // Un JPEG enorme se puede leer ya reducido.
                Err(image::ImageError::Limits(_)) => (k == ImageFormat::Jpeg).then(|| thumb::huge(path, SIDE)).flatten().unwrap_or_else(|| What::Nothing("La imagen es demasiado grande para verla aquí. Ábrela con su programa.".into())),
                Err(e) => What::Nothing(format!("No se puede ver la imagen: {e}")),
            });
        }
        _ => {}
    }
    if ext == "stl" {
        return Ok(match core_solid::stl(open()?, p.size) {
            Ok(m) => What::Solid(Arc::new(m)),
            Err(e) => What::Nothing(format!("No se puede ver la pieza: {e}")),
        });
    }
    p.code = ext == "svg";
    if (p.code || ext == "svgz") && !how.code && p.size < 30 << 20 {
        // Si no se puede dibujar, al menos se ve el codigo.
        if let Ok(w) = raster::svg(&std::fs::read(path)?, None) {
            return Ok(w);
        }
        p.code = false;
    }
    if head.starts_with(b"%PDF") {
        return Ok(raster::pdf(path, dirs, old));
    }
    if ["xlsx", "xlsm", "xlsb", "xls", "ods"].contains(&ext.as_str()) && zero {
        if p.size > 60 << 20 {
            return Ok(What::Nothing("La hoja es demasiado grande para la vista previa".into()));
        }
        let s = sheet::book(path)?;
        return Ok(if s.iter().all(|s| s.rows.is_empty()) { What::Nothing("La hoja está vacía".into()) } else { What::Sheets(s) });
    }
    if ["csv", "tsv"].contains(&ext.as_str()) && !how.code {
        p.code = true;
        return sheet::csv(open()?, &ext).map(What::Sheets);
    }
    if head.starts_with(b"PK\x03\x04") && p.size < DOC {
        // La extension decide: un EPUB o un DOCX son tambien ZIP.
        if ["docx", "docm", "dotx", "odt", "ott", "odp", "epub", "pptx", "pptm", "ppsx"].contains(&ext.as_str()) {
            let mut b = Vec::new();
            open()?.read_to_end(&mut b)?;
            return Ok(match core_docs::read(&ext, &b) {
                Some(Ok(d)) if d.blocks.is_empty() => What::Nothing("El documento está vacío".into()),
                Some(Ok(d)) => What::Doc(Arc::new(d)),
                _ => What::Nothing("No se puede leer el documento: está dañado, tiene contraseña o es demasiado grande".into()),
            });
        }
    }
    if let Some(r) = archive::list(path, &name, &head, open()?) {
        return Ok(match r {
            Ok(mut names) => {
                names.list.sort();
                What::Folder { names, sum: None, archive: true }
            }
            Err(e) => What::Nothing(format!("No se puede ver lo que lleva dentro: {e}")),
        });
    }
    if core_audio::EXTS.contains(&ext.as_str()) || ["opus", "wma", "amr", "mka", "ac3", "ape"].contains(&ext.as_str()) {
        let own = core_audio::info(path).map(|i| {
            let cover = image::guess_format(&i.cover).ok().and_then(|k| picture(io::Cursor::new(i.cover), k, Fit::Side(500)).ok());
            let cover = cover.and_then(|w| if let What::Image { rgba, size, .. } = w { Some((rgba, size)) } else { None });
            What::Audio { secs: i.secs, title: i.title, artist: i.artist, album: i.album, cover }
        });
        // Las notas de voz de WhatsApp (Opus) y otros que no conoce nuestro reproductor de audio.
        return Ok(own.unwrap_or_else(|e| match core_video::info(path, ffmpeg(dirs).as_deref()) {
            Ok(i) if i.audio => What::Audio { secs: i.secs, title: String::new(), artist: String::new(), album: String::new(), cover: None },
            Ok(_) => What::Nothing(e),
            Err(e) => What::Nothing(e),
        }));
    }
    if VIDEOS.contains(&ext.as_str()) {
        return Ok(movie(p, dirs, old));
    }
    Ok(match text(&head) {
        Some(t) => page(t, p.size > HEAD, &ext),
        None => system(path).unwrap_or_else(|| What::Nothing("Este tipo de archivo no tiene vista previa".into())),
    })
}

pub const VIDEOS: [&str; 14] = ["mp4", "mkv", "avi", "mov", "webm", "m4v", "mpg", "mpeg", "wmv", "ogv", "3gp", "m2ts", "mts", "flv"];

pub fn ext(p: &Path) -> String {
    p.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase())
}

/// La portada de un video, que esta en `p.file`.
fn movie(p: &mut Preview, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> What {
    let (w, long) = video(&p.file, dirs, old);
    (p.extra, p.video) = (long, true);
    let What::Nothing(why) = w else { return w };
    // Sin portada tambien se puede reproducir, si alguien sabe.
    match core_video::info(&p.file, ffmpeg(dirs).as_deref()) {
        Ok(i) if i.video => {
            p.extra = i.secs.map_or(String::new(), |s| format!("{:02}:{:02}", s as u64 / 60, s as u64 % 60));
            What::Image { rgba: [18, 18, 20, 255].repeat(16 * 9), size: [16, 9], real: (1280, 720), vector: false }
        }
        _ => {
            p.video = false;
            What::Nothing(why)
        }
    }
}

/// El texto entero, cuando no cabia en lo primero que se leyo.
fn whole(path: &Path, old: &dyn Fn() -> bool) -> io::Result<What> {
    let mut b = Vec::new();
    Guard { f: File::open(path)?, old }.take(TEXT).read_to_end(&mut b)?;
    let cut = b.len() as u64 == TEXT;
    let ext = ext(path);
    let t = clean(core_docs::decode_text(&b));
    drop(b);
    if old() {
        return Err(io::Error::other("cancelado"));
    }
    Ok(page(t, cut, &ext))
}

fn page(text: String, cut: bool, ext: &str) -> What {
    let tint = if text.len() <= TINTED { color::tint(ext, &text) } else { Vec::new() };
    What::Text { parts: parts(&text), tint, text, cut }
}

/// Corta en trozos de unas 60 lineas. Una linea larguisima (un JSON en una sola) tambien se corta.
fn parts(s: &str) -> Vec<Range<usize>> {
    const LONG: usize = 8 << 10;
    let (mut v, mut from, mut lines) = (Vec::new(), 0, 0);
    let mut at = 0;
    for l in s.split_inclusive('\n') {
        let end = at + l.len();
        while end - from > LONG && l.len() > LONG / 2 {
            let mut c = from + LONG;
            while !s.is_char_boundary(c) {
                c += 1;
            }
            v.push(from..c);
            (from, lines) = (c, 0);
        }
        at = end;
        lines += 1;
        if lines >= 60 || at - from > LONG {
            v.push(from..at);
            (from, lines) = (at, 0);
        }
    }
    if from < s.len() {
        v.push(from..s.len());
    }
    v
}

/// Lo que sepa dibujar el sistema, si es que sabe.
fn system(_path: &Path) -> Option<What> {
    #[cfg(windows)]
    if let Ok((rgba, size)) = win::thumb(_path, 1024) {
        return Some(What::Image { rgba, size, real: (size[0] as u32, size[1] as u32), vector: false });
    }
    None
}

pub fn ffmpeg(dirs: &[PathBuf]) -> Option<PathBuf> {
    tools::find("ffmpeg", dirs)
}

fn video(path: &Path, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> (What, String) {
    let mut long = String::new();
    if let Some(exe) = tools::find("ffmpeg", dirs) {
        // Al principio suele haber un fundido en negro. Si dura menos de tres segundos, el primer fotograma.
        for at in ["3", "0"] {
            let Ok((b, said)) = video_at(&exe, path, at, SIDE, old) else { break };
            if let Some(d) = said.split("Duration: ").nth(1).and_then(|s| s.split(['.', ',']).next()).filter(|d| d.starts_with(|c: char| c.is_ascii_digit())) {
                long = d.strip_prefix("00:").unwrap_or(d).into();
            }
            if let Ok(w) = picture(io::Cursor::new(b), ImageFormat::Png, Fit::Side(SIDE)) {
                return (w, long);
            }
        }
        return (system(path).unwrap_or_else(|| What::Nothing("No se puede ver el vídeo".into())), long);
    }
    (system(path).unwrap_or_else(|| What::Nothing("Para ver los vídeos hace falta FFmpeg".into())), long)
}

/// Un fotograma en PNG, y lo que dice FFmpeg del video.
fn video_at(exe: &Path, path: &Path, at: &str, side: u32, old: &dyn Fn() -> bool) -> io::Result<(Vec<u8>, String)> {
    let scale = format!("scale='min({side},iw)':-2");
    let a = ["-hide_banner", "-protocol_whitelist", core_video::allowed(path), "-ss", at, "-i"].map(OsStr::new);
    let z = ["-frames:v", "1", "-an", "-vf", &scale, "-c:v", "png", "-f", "image2pipe", "-"].map(OsStr::new);
    tools::run(exe, &[&a[..], &[&*core_video::name(path)], &z[..]].concat(), old)
}

/// Hasta donde se reduce una imagen; nunca se agranda.
enum Fit {
    Side(u32),
    Width(u32),
}

/// Un icono en SVG, dibujado a ese ancho.
pub fn svg_icon(b: &[u8], px: u32) -> Option<([usize; 2], Vec<u8>)> {
    match raster::svg(b, Some(px)) {
        Ok(What::Image { rgba, size, .. }) => Some((size, rgba)),
        _ => None,
    }
}

/// Las letras instaladas, por orden, y si todas sus letras son igual de anchas.
pub fn font_families() -> Vec<(String, bool)> {
    let mut db = resvg::usvg::fontdb::Database::new();
    db.load_system_fonts();
    let mut v: Vec<(String, bool)> = db.faces().filter(|f| f.style == resvg::usvg::fontdb::Style::Normal).filter_map(|f| Some((f.families.first()?.0.clone(), f.monospaced))).filter(|f| !f.0.starts_with('.')).collect();
    v.sort_by_cached_key(|f| (f.0.to_lowercase(), !f.1));
    v.dedup_by(|a, b| a.0 == b.0);
    v
}

/// Si se puede escribir con ella.
pub fn font_ok(b: &[u8], index: u32) -> bool {
    let mut db = resvg::usvg::fontdb::Database::new();
    db.load_font_data(b.to_vec());
    let ok = db.faces().any(|f| f.index == index);
    ok
}

/// El archivo de una letra, y cual es de las que lleva dentro.
pub fn font_file(family: &str) -> Option<(PathBuf, u32)> {
    use resvg::usvg::fontdb::{Database, Family, Query, Source};
    let mut db = Database::new();
    db.load_system_fonts();
    let id = db.query(&Query { families: &[Family::Name(family)], ..Query::default() })?;
    let f = db.face(id)?;
    match &f.source {
        Source::File(p) | Source::SharedFile(p, _) => Some((p.clone(), f.index)),
        Source::Binary(_) => None,
    }
}

/// Un PNG del propio programa, ya en puntos.
pub fn png(b: &[u8]) -> Option<([usize; 2], Vec<u8>)> {
    match picture(io::Cursor::new(b), ImageFormat::Png, Fit::Side(u32::MAX)) {
        Ok(What::Image { rgba, size, .. }) => Some((size, rgba)),
        _ => None,
    }
}

fn picture(f: impl io::BufRead + Seek, k: ImageFormat, fit: Fit) -> image::ImageResult<What> {
    let mut r = ImageReader::with_format(f, k);
    let mut l = Limits::default();
    l.max_alloc = Some(PIXELS);
    r.limits(l);
    let mut d = r.into_decoder()?;
    // Ese limite es para lo que gaste al leer; la imagen entera hay que mirarla aparte. Unos bytes bastan para pedir gigas.
    if d.total_bytes() > PIXELS {
        return Err(image::ImageError::Limits(image::error::LimitError::from_kind(image::error::LimitErrorKind::InsufficientMemory)));
    }
    let turn = d.orientation()?;
    let mut i = DynamicImage::from_decoder(d)?;
    // Las fotos del movil se guardan tumbadas, con una nota que dice como girarlas.
    i.apply_orientation(turn);
    let real = (i.width(), i.height());
    match fit {
        Fit::Side(m) if real.0.max(real.1) > m => i = i.thumbnail(m, m),
        Fit::Width(m) if real.0 > m => i = i.thumbnail(m, u32::MAX),
        _ => {}
    }
    let i = i.into_rgba8();
    let size = [i.width() as usize, i.height() as usize];
    Ok(What::Image { rgba: i.into_raw(), size, real, vector: false })
}

/// El principio de un archivo como texto, o nada si no lo es.
fn text(b: &[u8]) -> Option<String> {
    let wide = b.starts_with(&[0xFF, 0xFE]) || b.starts_with(&[0xFE, 0xFF]);
    if !wide && b.contains(&0) {
        return None;
    }
    // Solo se ha cortado la ultima letra: se quita.
    let b = std::str::from_utf8(b).err().filter(|e| e.error_len().is_none()).map_or(b, |e| &b[..e.valid_up_to()]);
    let s = core_docs::decode_text(b);
    let odd = s.chars().filter(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{c}')).count();
    if odd * 20 > s.chars().count() {
        return None;
    }
    Some(clean(s))
}

fn clean(s: String) -> String {
    if !s.contains(|c: char| c.is_control() && c != '\n') {
        return s;
    }
    s.replace("\r\n", "\n").replace('\t', "    ").chars().filter(|c| *c == '\n' || !c.is_control()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_vfs::SortBy;
    use std::time::{Duration, Instant};

    const V: View = View { by: SortBy::Name, desc: false, hidden: false, dirs_first: true, dirs_az: false, days: core_vfs::Days::No };

    fn see(p: &Path) -> What {
        make(p, V, How::default(), &[], &|| false).what
    }
    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("prev-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn piezas() {
        let d = dir("stl");
        let f = d.join("Pieza.STL");
        std::fs::write(&f, "solid x\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 40 0 0\nvertex 0 20.5 3\nendloop\nendfacet\nendsolid\n").unwrap();
        assert!(matches!(see(&f), What::Solid(m) if m.size == [40.0, 20.5, 3.0]));
        std::fs::write(&f, "no es").unwrap();
        assert!(matches!(see(&f), What::Nothing(s) if s.contains("pieza")));
        std::fs::remove_dir_all(d).unwrap();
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
        assert!(matches!(see(&d), What::Folder { names: Names { total: 10, .. }, .. }));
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
            p.ask(&d.join(format!("{i}")), V, How::default());
        }
        let t = Instant::now();
        while p.get().is_none_or(|x| x.path != d.join("49")) {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(make(&d.join("1"), V, How::default(), &[], &|| true).what.is_nothing());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn un_texto_largo_llega_entero() {
        let d = dir("t");
        let t: String = (0..30_000).map(|i| format!("línea {i} ñ\n")).collect::<String>() + &"x".repeat(100_000);
        std::fs::write(d.join("a.txt"), &t).unwrap();
        let mut p = Previewer::new(Vec::new(), || {});
        p.ask(&d.join("a.txt"), V, How::default());
        let w = Instant::now();
        loop {
            if let Some(What::Text { text, parts, cut: false, .. }) = p.get().as_deref().map(|p| &p.what) {
                assert_eq!(*text, t);
                assert!(parts.windows(2).all(|w| w[0].end == w[1].start) && parts[0].start == 0 && parts.last().unwrap().end == t.len());
                assert!(parts.iter().all(|r| r.len() <= 17 << 10 && t.is_char_boundary(r.end)));
                break;
            }
            assert!(w.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn cuentas_de_una_carpeta() {
        let d = dir("c");
        std::fs::create_dir_all(d.join("x/y")).unwrap();
        std::fs::create_dir_all(d.join("nada")).unwrap();
        for (n, l) in [("a.JPG", 10), ("x/b.pdf", 20), ("x/y/c", 30)] {
            std::fs::write(d.join(n), vec![0; l]).unwrap();
        }
        let mut s = Sum::default();
        weigh::weigh(&d, &|| false, &mut |x| s = x);
        assert_eq!((s.bytes, s.files, s.dirs, s.empty, s.busy), (60, 3, 3, 1, false));
        assert_eq!((s.kinds[0], s.kinds[3], s.kinds[7]), ((1, 10), (1, 20), (1, 30)));
        assert_eq!((s.big.len(), s.big[0].0, s.big[2].1.as_str()), (3, 30, "a.JPG"));
        assert!(s.newest.is_some());
        std::fs::remove_dir_all(d).unwrap();
    }
    /// Con los archivos de ejemplo de `pruebas/muestras`, si el sistema tiene con que verlos.
    /// Archivos diminutos que piden gigas o minutos.
    #[test]
    fn trampas() {
        let d = dir("trampas");
        std::fs::create_dir_all(&d).unwrap();
        let said = |n: &str, b: &[u8]| {
            let f = d.join(n);
            std::fs::write(&f, b).unwrap();
            let t = Instant::now();
            let w = see(&f);
            assert!(t.elapsed() < Duration::from_secs(5), "{n}: {:?}", t.elapsed());
            if let What::Nothing(s) = w { s } else { panic!("{n}") }
        };
        // Un PNG de 60000 x 60000 sin nada dentro.
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\xea\x60\0\0\xea\x60\x08\x06\0\0\0".to_vec();
        png.extend(b"\x80\xd2\x75\x42");
        png.extend(b"\0\0\0\0IDAT\x35\xaf\x06\x1e\0\0\0\0IEND\xaeB\x60\x82");
        assert!(said("a.png", &png).contains("demasiado grande"));
        let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='3000' height='3000'><filter id='f'><feTurbulence numOctaves='1000' baseFrequency='1'/></filter>{}</svg>", "<rect width='3000' height='3000' filter='url(#f)'/>".repeat(30));
        std::fs::write(d.join("a.svg"), svg).unwrap();
        // De este se enseña el codigo.
        let t = Instant::now();
        assert!(matches!(see(&d.join("a.svg")), What::Text { .. }) && t.elapsed() < Duration::from_secs(5));
        let blur = "<svg xmlns='http://www.w3.org/2000/svg' width='900' height='600'><filter id='f'><feGaussianBlur stdDeviation='20'/></filter><rect width='900' height='600' filter='url(#f)'/><text x='9' y='90'>Hola</text></svg>";
        std::fs::write(d.join("b.svg"), blur).unwrap();
        assert!(matches!(see(&d.join("b.svg")), What::Image { .. }));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn documentos() {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pruebas/muestras");
        let see = |n: &str| make(&d.join(n), V, How::default(), &[], &|| false);
        for (n, style) in [("carta.docx", true), ("carta.odt", true), ("charla.pptx", true)] {
            let What::Doc(x) = see(n).what else { panic!("{n}") };
            let title = x.blocks.iter().any(|b| matches!(b, Block::Heading(_, s) if s.iter().map(|s| s.text.as_str()).collect::<String>() == "Reunión del año"));
            assert_eq!(title, style, "{n}: {:?}", x.blocks);
        }
        let What::Sheets(s) = see("notas.xlsx").what else { panic!() };
        assert_eq!((s[0].rows[1][0].as_str(), s[0].rows[1][1].as_str(), s[0].right[1]), ("Reunión del año", "7", true));
        for n in ["cosas.zip", "cosas.7z", "cosas.tar", "cosas.tar.gz", "cosas.tar.xz", "cosas.tar.bz2", "cosas.tar.zst"] {
            match see(n).what {
                What::Folder { names, archive: true, .. } => assert_eq!((names.total, names.dirs, names.list[1].0.as_str(), names.bytes), (2, 1, "carpeta/ñ.txt", 4), "{n}"),
                What::Nothing(e) => panic!("{n}: {e}"),
                _ => panic!("{n}"),
            }
        }
        // Un RAR con contraseña: los nombres se ven y se avisa.
        let zip = std::fs::read(d.join("cosas.zip")).unwrap();
        let t = std::env::temp_dir().join(format!("prev-trozos-{}", std::process::id()));
        std::fs::create_dir_all(&t).unwrap();
        let part = |n: &str| make(&t.join(n), V, How::default(), &[], &|| false).what;
        for (n, b) in [("p.zip.001", &zip[..100]), ("p.zip.002", &zip[100..]), ("q.zip.002", &zip[..100])] {
            std::fs::write(t.join(n), b).unwrap();
        }
        for n in ["p.zip.001", "p.zip.002"] {
            assert!(matches!(part(n), What::Folder { names, archive: true, .. } if names.total == 2), "{n}");
        }
        assert!(matches!(part("q.zip.002"), What::Nothing(s) if s.contains("q.zip.001")));
        let _ = std::fs::remove_dir_all(&t);
        assert!(matches!(see("cosas.rar").what, What::Folder { names, archive: true, .. } if names.total > 1 && names.locked));
        let p = see("dibujo.svg");
        assert!(p.code && matches!(p.what, What::Image { vector: true, real: (200, 100), .. }));
        assert!(matches!(make(&d.join("dibujo.svg"), V, How { code: true, ..Default::default() }, &[], &|| false).what, What::Text { .. }));
        if cfg!(windows) || tools::find("pdftoppm", &[]).is_some() {
            match see("hoja.pdf").what {
                What::Pages { sizes } => assert!(sizes.len() == 2 && sizes[0].1 > sizes[0].0),
                What::Nothing(e) => panic!("{e}"),
                _ => panic!(),
            }
        }
        assert!(matches!(see("tono.mp3").what, What::Audio { secs: Some(_), .. }));
        if tools::find("ffmpeg", &[]).is_some() {
            let p = see("clip.mp4");
            assert!(matches!(p.what, What::Image { .. }) && p.video && p.extra == "00:01", "{}", p.extra);
            assert!(matches!(see("nota.opus").what, What::Audio { secs: Some(s), .. } if (s - 2.0).abs() < 0.1));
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
