//! Las miniaturas de la vista de iconos. Se piden las que hacen falta en cada momento, y lo que deja de verse se olvida.
//! Primero se mira si el escritorio ya tiene una hecha: Dolphin y los demas guardan las suyas en `~/.cache/thumbnails`, y Windows en su propio
//! almacen. Aqui no se escribe ninguna.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;

use image::{DynamicImage, ImageDecoder, ImageFormat};

use crate::{ext, picture, raster, tools, video_at, Fit, What, THREAD, VIDEOS};

#[derive(Clone, PartialEq, Debug)]
pub struct Want {
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// El lado, en pixeles.
    pub px: u32,
}

pub struct Thumb {
    pub want: Want,
    /// `None`: no se puede hacer.
    pub image: Option<([usize; 2], Vec<u8>)>,
}

const PICTURES: [&str; 9] = ["jpg", "jpeg", "png", "gif", "webp", "bmp", "svg", "svgz", "jfif"];
/// Las de los moviles, que se leen aparte.
const HEIFS: [&str; 4] = ["heic", "heif", "hif", "avif"];
/// Lo que se lee de una imagen que no se puede ir reduciendo segun se lee.
const PIXELS: u64 = 40_000_000;
/// Lo que se trae de un servidor para una miniatura.
const FAR: u64 = 20 << 20;

/// Si tiene sentido pedirla.
pub fn has(p: &Path) -> bool {
    let e = ext(p);
    let e = e.as_str();
    PICTURES.contains(&e) || HEIFS.contains(&e) || VIDEOS.contains(&e) || e == "pdf" || e == "stl" || cfg!(windows) && ["tif", "tiff", "docx", "pptx", "xlsx", "psd"].contains(&e)
}

#[derive(Default)]
struct Shared {
    /// Por orden, y las que se estan haciendo.
    todo: Mutex<(Vec<Want>, Vec<Want>)>,
    out: Mutex<Vec<Thumb>>,
    news: Condvar,
    stop: AtomicBool,
    dirs: Vec<PathBuf>,
    /// Las grandes se abren de una en una: enteras ocupan mucho.
    big: Mutex<()>,
}

pub struct Thumbs(Arc<Shared>);

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.0.stop.store(true, Relaxed);
        drop(self.0.todo.lock().map(|mut t| {
            t.0.clear();
            self.0.news.notify_all();
        }));
    }
}

impl Thumbs {
    pub fn new(dirs: Vec<PathBuf>, wake: impl Fn() + Send + Clone + 'static) -> Self {
        let s = Arc::new(Shared { dirs, ..Default::default() });
        for _ in 0..2 {
            let (s, wake) = (s.clone(), wake.clone());
            let _ = std::thread::Builder::new().name(THREAD.into()).stack_size(16 << 20).spawn(move || s.work(&wake));
        }
        Self(s)
    }
    /// Lo que hace falta ahora, lo mas urgente primero. Lo de antes que no este aqui se deja.
    pub fn want(&self, v: Vec<Want>) {
        let mut t = self.0.todo.lock().unwrap();
        t.0 = v;
        self.0.news.notify_all();
    }
    pub fn take(&self) -> Vec<Thumb> {
        std::mem::take(&mut self.0.out.lock().unwrap())
    }
}

impl Shared {
    fn work(&self, wake: &dyn Fn()) {
        #[cfg(windows)]
        crate::win::start();
        loop {
            let want = {
                let mut t = self.todo.lock().unwrap();
                loop {
                    if self.stop.load(Relaxed) {
                        return;
                    }
                    let (todo, busy) = &mut *t;
                    if let Some(i) = todo.iter().position(|w| !busy.contains(w)) {
                        let w = todo.remove(i);
                        busy.push(w.clone());
                        break w;
                    }
                    t = self.news.wait(t).unwrap();
                }
            };
            let old = || self.stop.load(Relaxed);
            let image = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.make(&want, &old))).ok().flatten();
            self.out.lock().unwrap().push(Thumb { want: want.clone(), image });
            self.todo.lock().unwrap().1.retain(|w| *w != want);
            wake();
        }
    }

    fn make(&self, w: &Want, old: &dyn Fn() -> bool) -> Option<([usize; 2], Vec<u8>)> {
        let e = ext(&w.path);
        let mut file = w.path.clone();
        if core_remote::is_remote(&file) {
            // De un servidor, solo lo que se puede traer en un momento.
            if w.size > FAR || !PICTURES.contains(&e.as_str()) && !HEIFS.contains(&e.as_str()) && e != "stl" {
                return None;
            }
            let i = core_remote::stat(&file).ok()?;
            file = core_remote::fetch(&file, &i, old).ok()?;
        } else {
            let m = std::fs::metadata(&file).ok()?;
            if !m.is_file() || m.len() == 0 || crate::in_the_cloud(&m) {
                return None;
            }
            #[cfg(windows)]
            if let Ok((b, s)) = crate::win::thumb(&file, w.px as i32) {
                return fit(DynamicImage::ImageRgba8(image::RgbaImage::from_raw(s[0] as u32, s[1] as u32, b)?), w.px);
            }
            #[cfg(not(windows))]
            if let Some(i) = cached(&file, w) {
                return Some(i);
            }
        }
        if PICTURES.contains(&e.as_str()) {
            return self.photo(&file, w.px);
        }
        if HEIFS.contains(&e.as_str()) {
            let _one = self.big.lock();
            return crate::heif::read(&file, w.px, true).ok().map(|h| (h.size, h.rgba));
        }
        let png = |b: Vec<u8>| fit(image::load_from_memory_with_format(&b, ImageFormat::Png).ok()?, w.px);
        if VIDEOS.contains(&e.as_str()) {
            let exe = tools::find("ffmpeg", &self.dirs)?;
            return ["3", "0"].iter().find_map(|at| png(video_at(&exe, &file, at, w.px, old).ok()?.0));
        }
        if e == "stl" {
            // Una pieza muy pesada se deja para la vista previa.
            let n = std::fs::metadata(&file).ok()?.len();
            let _one = (n > 5 << 20).then(|| self.big.lock());
            let m = core_solid::stl(File::open(&file).ok().filter(|_| n < 100 << 20)?, n).ok()?;
            let px = w.px as usize;
            return Some(([px, px], core_solid::draw(&m, &core_solid::Eye::new([px, px]))));
        }
        if e == "pdf" {
            return png(raster::first(&file, w.px, &self.dirs, old)?);
        }
        None
    }

    fn photo(&self, f: &Path, px: u32) -> Option<([usize; 2], Vec<u8>)> {
        let mut head = [0; 32];
        let n = File::open(f).ok()?.read(&mut head).ok()?;
        let kind = image::guess_format(&head[..n]).ok();
        let open = || File::open(f).map(BufReader::new);
        if kind == Some(ImageFormat::Jpeg) {
            if let Some(i) = jpeg(f, px) {
                return fit(i, px);
            }
        }
        let Some(kind) = kind.filter(|k| k.reading_enabled()) else {
            return match raster::svg_in(&std::fs::read(f).ok().filter(|b| b.len() < 10 << 20)?, px) {
                Ok(What::Image { rgba, size, .. }) => Some((size, rgba)),
                _ => None,
            };
        };
        let (a, b) = image::ImageReader::with_format(open().ok()?, kind).into_dimensions().ok()?;
        let n = u64::from(a) * u64::from(b);
        if n > PIXELS {
            return None;
        }
        let _one = (n > 2_000_000).then(|| self.big.lock());
        match picture(open().ok()?, kind, Fit::Side(px)).ok()? {
            What::Image { rgba, size, .. } => Some((size, rgba)),
            _ => None,
        }
    }
}

/// Reducida a ese lado como mucho.
fn fit(i: DynamicImage, px: u32) -> Option<([usize; 2], Vec<u8>)> {
    let i = if i.width().max(i.height()) > px { i.thumbnail(px, px) } else { i }.into_rgba8();
    Some(([i.width() as usize, i.height() as usize], i.into_raw()))
}

/// Una foto que entera no cabe en la memoria que se le deja.
pub fn huge(f: &Path, side: u32) -> Option<What> {
    let real = image::ImageReader::with_format(BufReader::new(File::open(f).ok()?), ImageFormat::Jpeg).into_dimensions().ok()?;
    let (size, rgba) = fit(jpeg(f, side)?, side)?;
    let turned = (size[0] > size[1]) != (real.0 > real.1);
    Some(What::Image { rgba, size, real: if turned { (real.1, real.0) } else { real }, vector: false })
}

/// Un JPEG se puede leer ya reducido a la mitad, la cuarta o la octava parte: una foto de 24 megapixeles no llega a ocuparlos nunca.
fn jpeg(f: &Path, px: u32) -> Option<DynamicImage> {
    let turn = image::codecs::jpeg::JpegDecoder::new(BufReader::new(File::open(f).ok()?)).ok().and_then(|mut d| d.orientation().ok());
    let mut d = jpeg_decoder::Decoder::new(BufReader::new(File::open(f).ok()?));
    // Con el doble de lo que hace falta, reducirlo despues no deja dientes.
    let side = (px * 2).min(4096) as u16;
    d.read_info().ok()?;
    // Leido a la octava parte ocupa poco; los progresivos, en cambio, hay que tenerlos enteros.
    let whole = d.info().map(|i| (u64::from(i.width) * u64::from(i.height), i.coding_process == jpeg_decoder::CodingProcess::DctProgressive))?;
    if whole.0 > if whole.1 { PIXELS } else { PIXELS * 8 } {
        return None;
    }
    d.scale(side, side).ok()?;
    let b = d.decode().ok()?;
    let i = d.info()?;
    let (w, h) = (u32::from(i.width), u32::from(i.height));
    use jpeg_decoder::PixelFormat::*;
    let mut out = match i.pixel_format {
        L8 => DynamicImage::ImageLuma8(image::GrayImage::from_raw(w, h, b)?),
        RGB24 => DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, b)?),
        _ => return None,
    };
    if let Some(t) = turn {
        out.apply_orientation(t);
    }
    Some(out)
}

/// La que haya hecho ya el escritorio, si sigue valiendo.
#[cfg(not(windows))]
fn cached(f: &Path, w: &Want) -> Option<([usize; 2], Vec<u8>)> {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    let secs = w.modified?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    in_cache(&base.join("thumbnails"), f, secs, w.px)
}

#[cfg(not(windows))]
fn in_cache(base: &Path, f: &Path, secs: u64, px: u32) -> Option<([usize; 2], Vec<u8>)> {
    use md5::Digest;
    use std::os::unix::ffi::OsStrExt;
    // Los mismos caracteres que deja sin tocar GLib, que son los del estandar.
    let mut uri = String::from("file://");
    for b in f.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()/&=:@+$,".contains(b) {
            uri.push(*b as char);
        } else {
            uri += &format!("%{b:02X}");
        }
    }
    let name: String = md5::Md5::digest(uri.as_bytes()).iter().map(|b| format!("{b:02x}")).chain([".png".to_string()]).collect();
    // La primera que sea bastante grande; si no, la mayor que haya se veria borrosa y se hace una.
    for (dir, side) in [("normal", 128), ("large", 256), ("x-large", 512), ("xx-large", 1024)] {
        // Un poco mas pequeña que lo pedido no se nota.
        if side * 5 < px * 4 {
            continue;
        }
        let Ok(b) = std::fs::read(base.join(dir).join(&name)) else { continue };
        if noted(&b, b"Thumb::MTime") == Some(secs) {
            if let Ok(i) = image::load_from_memory_with_format(&b, ImageFormat::Png) {
                return fit(i, px);
            }
        }
    }
    None
}

/// Un numero apuntado en un PNG.
#[cfg(not(windows))]
fn noted(b: &[u8], key: &[u8]) -> Option<u64> {
    let mut b = b.get(8..)?;
    while b.len() > 12 {
        let n = u32::from_be_bytes(b[..4].try_into().ok()?) as usize;
        let data = b.get(8..8 + n)?;
        if &b[4..8] == b"tEXt" {
            if let Some(v) = data.strip_prefix(key).and_then(|v| v.strip_prefix(b"\0")) {
                return std::str::from_utf8(v).ok()?.split('.').next()?.parse().ok();
            }
        }
        b = b.get(12 + n..)?;
    }
    None
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mini-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn want(p: &Path, px: u32) -> Want {
        let m = std::fs::metadata(p).unwrap();
        Want { path: p.into(), size: m.len(), modified: m.modified().ok(), px }
    }
    fn wait(t: &Thumbs, n: usize) -> Vec<Thumb> {
        let (mut v, at) = (Vec::new(), Instant::now());
        while v.len() < n {
            v.extend(t.take());
            assert!(at.elapsed() < Duration::from_secs(30), "no llega");
            std::thread::sleep(Duration::from_millis(2));
        }
        v
    }

    #[test]
    fn fotos_y_dibujos() {
        let d = dir("a");
        let foto = image::RgbImage::from_fn(3000, 2000, |x, _| if x < 1500 { image::Rgb([250, 0, 0]) } else { image::Rgb([0, 0, 250]) });
        foto.save(d.join("a.jpg")).unwrap();
        image::RgbaImage::from_pixel(40, 20, image::Rgba([1, 2, 3, 255])).save(d.join("b.png")).unwrap();
        std::fs::write(d.join("c.svg"), "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='20'><path d='M0 0h10v20H0z'/></svg>").unwrap();
        std::fs::write(d.join("d.png"), "no es una imagen").unwrap();
        let t = Thumbs::new(vec![], || {});
        t.want(["a.jpg", "b.png", "c.svg", "d.png"].iter().map(|n| want(&d.join(n), 96)).collect());
        let mut v = wait(&t, 4);
        v.sort_by(|a, b| a.want.path.cmp(&b.want.path));
        let size = |i: usize| v[i].image.as_ref().map(|i| i.0);
        assert_eq!(size(0), Some([96, 64]));
        let px = &v[0].image.as_ref().unwrap().1;
        assert!(px[0] > 200 && px[2] < 50 && px[95 * 4] < 50 && px[95 * 4 + 2] > 200);
        // Lo pequeño no se agranda en Linux; el Explorador puede hacerlo.
        if !cfg!(windows) {
            assert_eq!((size(1), size(2)), (Some([40, 20]), Some([48, 96])));
        }
        assert!(size(3).is_none());
        assert!(has(Path::new("x.JPG")) && has(Path::new("x.pdf")) && !has(Path::new("x.txt")));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn las_del_escritorio() {
        let d = dir("b");
        // Del propio estandar: file:///home/jens/photos/me.png es c6ee772d9e49320e97ec29a7eb5b1697.
        std::fs::create_dir_all(d.join("normal")).unwrap();
        let mut b = Vec::new();
        image::RgbaImage::from_pixel(128, 100, image::Rgba([9, 9, 9, 255])).write_to(&mut std::io::Cursor::new(&mut b), ImageFormat::Png).unwrap();
        // El apunte va detras de la cabecera, que ocupa 33 bytes.
        let data = b"Thumb::MTime\x001234";
        let mut c = (data.len() as u32).to_be_bytes().to_vec();
        c.extend(b"tEXt");
        c.extend(data);
        let mut crc = !0u32;
        for x in &c[4..] {
            crc ^= u32::from(*x);
            for _ in 0..8 {
                crc = if crc & 1 == 1 { crc >> 1 ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        c.extend((!crc).to_be_bytes());
        b.splice(33..33, c);
        std::fs::write(d.join("normal/c6ee772d9e49320e97ec29a7eb5b1697.png"), &b).unwrap();
        let f = Path::new("/home/jens/photos/me.png");
        assert_eq!(in_cache(&d, f, 1234, 96).unwrap().0, [96, 75]);
        // Si el archivo ha cambiado o hace falta mas grande, no vale.
        assert!(in_cache(&d, f, 1235, 96).is_none() && in_cache(&d, f, 1234, 256).is_none());
        std::fs::remove_dir_all(d).unwrap();
    }
}
