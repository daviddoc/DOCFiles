//! Paginas de PDF, fotos de un documento e imagenes ampliadas: se dibujan solo las que se ven y al tamaño al que se ven.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use core_docs::{Block, Document, Image};
use resvg::{tiny_skia, usvg};

use crate::{picture, tools, Fit, What};

pub enum Source {
    Pdf { path: PathBuf, dirs: Vec<PathBuf> },
    Image(PathBuf),
    Svg(PathBuf),
    /// Sus fotos, en el orden de `images`.
    Doc(Arc<Document>),
}

/// Las fotos de un documento en orden de lectura.
pub fn images(d: &Document) -> Vec<&Image> {
    fn go<'a>(b: &'a [Block], out: &mut Vec<&'a Image>) {
        for b in b {
            match b {
                Block::Image(i) => out.push(i),
                Block::Quote(q) => go(q, out),
                Block::List { items, .. } => items.iter().for_each(|i| go(i, out)),
                _ => {}
            }
        }
    }
    let mut v = Vec::new();
    go(&d.blocks, &mut v);
    v
}

pub struct Raster {
    pub index: usize,
    /// El ancho que se pidio.
    pub width: u32,
    pub rgba: Vec<u8>,
    pub size: [usize; 2],
}

#[derive(Default)]
struct State {
    want: Vec<(usize, u32)>,
    have: HashMap<usize, u32>,
    out: Vec<Raster>,
}

struct Shared {
    src: Source,
    state: Mutex<State>,
    news: Condvar,
    stop: AtomicBool,
    turn: AtomicU64,
}

pub struct Rasters(Arc<Shared>);

impl Drop for Rasters {
    fn drop(&mut self) {
        self.0.stop.store(true, Relaxed);
        drop(self.0.state.lock().map(|_| self.0.news.notify_all()));
    }
}

impl Rasters {
    pub fn new(src: Source, wake: impl Fn() + Send + 'static) -> Self {
        let s = Arc::new(Shared { src, state: Mutex::default(), news: Condvar::new(), stop: AtomicBool::new(false), turn: AtomicU64::new(0) });
        let t = s.clone();
        let _ = std::thread::Builder::new().name(crate::THREAD.into()).stack_size(16 << 20).spawn(move || t.work(&wake));
        Self(s)
    }
    /// Lo que se ve ahora y a que ancho, en pixeles. Lo que ya no este aqui se olvida.
    pub fn want(&self, w: &[(usize, u32)]) {
        let mut s = self.0.state.lock().unwrap();
        if s.want != w {
            s.want = w.to_vec();
            s.have.retain(|i, _| w.iter().any(|x| x.0 == *i));
            self.0.turn.fetch_add(1, Relaxed);
            self.0.news.notify_all();
        }
    }
    pub fn take(&self) -> Vec<Raster> {
        std::mem::take(&mut self.0.state.lock().unwrap().out)
    }
}

impl Shared {
    fn work(&self, wake: &dyn Fn()) {
        #[cfg(windows)]
        crate::win::start();
        #[cfg(windows)]
        let pdf = if let Source::Pdf { path, .. } = &self.src { crate::win::Pdf::open(path).ok() } else { None };
        loop {
            let (i, w) = {
                let mut s = self.state.lock().unwrap();
                loop {
                    if self.stop.load(Relaxed) {
                        return;
                    }
                    if let Some(x) = s.want.iter().copied().find(|(i, w)| s.have.get(i) != Some(w)) {
                        break x;
                    }
                    s = self.news.wait(s).unwrap();
                }
            };
            // Se corta si se cierra, o si ya no se quiere.
            let turn = self.turn.load(Relaxed);
            let old = || self.stop.load(Relaxed) || self.turn.load(Relaxed) != turn && !self.state.lock().unwrap().want.contains(&(i, w));
            let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                #[cfg(windows)]
                if let Some(p) = &pdf {
                    return p.page(i as u32, w).ok().and_then(png);
                }
                self.draw(i, w, &old)
            }));
            let mut s = self.state.lock().unwrap();
            if !s.want.contains(&(i, w)) {
                continue;
            }
            // Tambien si ha fallado: no se intenta sin parar.
            s.have.insert(i, w);
            if let Ok(Some((rgba, size))) = got {
                s.out.push(Raster { index: i, width: w, rgba, size });
                drop(s);
                wake();
            }
        }
    }

    fn draw(&self, i: usize, w: u32, old: &dyn Fn() -> bool) -> Option<(Vec<u8>, [usize; 2])> {
        match &self.src {
            Source::Pdf { path, dirs } => {
                let exe = tools::find("pdftoppm", dirs)?;
                let (n, w) = ((i + 1).to_string(), w.to_string());
                let a = ["-png", "-f", &n, "-singlefile", "-scale-to-x", &w, "-scale-to-y", "-1"].map(OsStr::new);
                png(tools::run(&exe, &[&a[..], &[path.as_os_str()]].concat(), old).ok()?.0)
            }
            Source::Image(p) => {
                let mut head = [0; 12];
                if std::fs::File::open(p).and_then(|mut f| io::Read::read_exact(&mut f, &mut head)).is_ok() && crate::heif::is(&head) {
                    return crate::heif::read(p, w, false).ok().map(|h| (h.rgba, h.size));
                }
                let f = crate::Guard { f: std::fs::File::open(p).ok()?, old };
                let k = image::ImageReader::open(p).ok()?.with_guessed_format().ok()?.format()?;
                rgba(picture(BufReader::new(f), k, Fit::Width(w)).ok()?)
            }
            Source::Svg(p) => svg(&std::fs::read(p).ok()?, Some(w)).ok().and_then(rgba),
            Source::Doc(d) => {
                let img = *images(d).get(i)?;
                let k = if img.ext == "png" { image::ImageFormat::Png } else { image::ImageFormat::Jpeg };
                rgba(picture(io::Cursor::new(&img.data), k, Fit::Width(w)).ok()?)
            }
        }
    }
}

fn rgba(w: What) -> Option<(Vec<u8>, [usize; 2])> {
    if let What::Image { rgba, size, .. } = w { Some((rgba, size)) } else { None }
}

fn png(b: Vec<u8>) -> Option<(Vec<u8>, [usize; 2])> {
    rgba(picture(io::Cursor::new(b), image::ImageFormat::Png, Fit::Width(u32::MAX)).ok()?)
}

/// Dibuja un SVG con ese ancho, o a un tamaño razonable.
pub fn svg(b: &[u8], width: Option<u32>) -> Result<What, String> {
    draw(b, width, 1600.0)
}

/// Un SVG metido en un cuadrado de ese lado.
pub fn svg_in(b: &[u8], side: u32) -> Result<What, String> {
    draw(b, None, side as f32)
}

/// La primera pagina de un PDF, en PNG.
pub fn first(path: &Path, side: u32, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> Option<Vec<u8>> {
    #[cfg(windows)]
    if let Ok(b) = crate::win::Pdf::open(path).and_then(|p| p.page(0, side)) {
        return Some(b);
    }
    let exe = tools::find("pdftoppm", dirs)?;
    let side = side.to_string();
    let a = ["-f", "1", "-l", "1", "-singlefile", "-scale-to", &side, "-png"].map(OsStr::new);
    tools::run(&exe, &[&a[..], &[path.as_os_str()]].concat(), old).ok().map(|r| r.0)
}

fn draw(b: &[u8], width: Option<u32>, side: f32) -> Result<What, String> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let mut o = usvg::Options::default();
    // Las letras del sistema se leen la primera vez que un dibujo tiene texto.
    if b.starts_with(&[0x1F, 0x8B]) || b.windows(5).any(|w| w == b"<text") || b.windows(5).any(|w| w == b":text") {
        o.fontdb = FONTS.get_or_init(|| {
            let mut d = usvg::fontdb::Database::new();
            d.load_system_fonts();
            Arc::new(d)
        }).clone();
    }
    // Nada de fuera: ni otros archivos ni la red.
    o.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let t = usvg::Tree::from_data(b, &o).map_err(|_| "El SVG está dañado".to_string())?;
    let s = t.size();
    let long = s.width().max(s.height());
    let k = width.map_or(side / long, |w| w as f32 / s.width()).min(6000.0 / long);
    let (w, h) = ((s.width() * k).ceil().max(1.0) as u32, (s.height() * k).ceil().max(1.0) as u32);
    let mut p = tiny_skia::Pixmap::new(w, h).ok_or("El SVG no tiene medidas")?;
    if work(t.root(), k, f64::from(w) * f64::from(h)) > MOST {
        return Err("El dibujo es demasiado complejo para verlo aquí. Ábrelo con su programa.".into());
    }
    resvg::render(&t, tiny_skia::Transform::from_scale(k, k), &mut p.as_mut());
    Ok(What::Image { rgba: p.take_demultiplied(), size: [w as usize, h as usize], real: (s.width().ceil() as u32, s.height().ceil() as u32), vector: true })
}

/// Los puntos que se dejan calcular a los efectos de un dibujo: unos segundos.
const MOST: f64 = 4e8;

/// Lo que costaran los efectos de un dibujo, en puntos. Dibujar, una vez empezado, no se puede cortar.
fn work(g: &usvg::Group, k: f32, all: f64) -> f64 {
    use usvg::filter::Kind;
    let own: f64 = g.filters().iter().map(|f| {
        let r = f.rect();
        let area = (f64::from(r.width()) * f64::from(r.height()) * f64::from(k * k)).min(all);
        let each = |p: &usvg::filter::Primitive| match p.kind() {
            Kind::Turbulence(t) => 8.0 * f64::from(t.num_octaves()),
            Kind::Morphology(m) => 1.0 + f64::from((m.radius_x().get() + m.radius_y().get()) * k) / 8.0,
            Kind::ConvolveMatrix(m) => f64::from(m.matrix().columns() * m.matrix().rows()),
            Kind::GaussianBlur(_) | Kind::DropShadow(_) | Kind::DiffuseLighting(_) | Kind::SpecularLighting(_) => 5.0,
            _ => 1.0,
        };
        area * f.primitives().iter().map(each).sum::<f64>()
    }).sum();
    own + g.children().iter().map(|n| if let usvg::Node::Group(g) = n { work(g, k, all) } else { 0.0 }).sum::<f64>()
}

/// Cuantas paginas y como son de grandes.
pub fn pdf(path: &Path, dirs: &[PathBuf], old: &dyn Fn() -> bool) -> What {
    #[cfg(windows)]
    let own = match crate::win::Pdf::open(path).and_then(|p| p.sizes()) {
        Ok(sizes) => return What::Pages { sizes },
        Err(e) => e.message(),
    };
    if tools::find("pdftoppm", dirs).is_none() {
        #[cfg(windows)]
        return What::Nothing(format!("No se puede ver el PDF. {own}"));
        #[cfg(not(windows))]
        return What::Nothing("Para ver los PDF hace falta Poppler (pdftoppm)".into());
    }
    let Some(exe) = tools::find("pdfinfo", dirs) else { return What::Nothing("Para ver los PDF hace falta Poppler (pdfinfo)".into()) };
    let a = ["-f", "1", "-l", "-1"].map(OsStr::new);
    let (out, said) = match tools::run(&exe, &[&a[..], &[path.as_os_str()]].concat(), old) {
        Ok(r) => r,
        Err(e) => return What::Nothing(format!("No se puede ver el PDF: {e}")),
    };
    let sizes = sizes(&String::from_utf8_lossy(&out));
    if sizes.is_empty() {
        return What::Nothing(if said.contains("password") { "El PDF tiene contraseña".into() } else { "El PDF está dañado".into() });
    }
    What::Pages { sizes }
}

/// De las lineas «Page    1 size: 595 x 842 pts (A4)» y «Page    1 rot:  90».
fn sizes(s: &str) -> Vec<(f32, f32)> {
    let mut v: Vec<(f32, f32)> = Vec::new();
    for l in s.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        match w[..] {
            ["Page", _, "size:", a, "x", b, ..] => v.push((a.parse().unwrap_or(595.0), b.parse().unwrap_or(842.0))),
            ["Page", _, "rot:", "90" | "270"] => {
                if let Some(x) = v.last_mut() {
                    *x = (x.1, x.0);
                }
            }
            _ => {}
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn medidas_de_las_paginas() {
        assert_eq!(sizes("Title: x\nPages: 2\nPage    1 size:  595.2 x 841.8 pts (A4)\nPage    1 rot:   0\nPage    2 size:  100 x 200 pts\nPage    2 rot:   90\n"), [(595.2, 841.8), (200.0, 100.0)]);
    }
    #[test]
    fn se_dibuja_lo_que_se_pide() {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pruebas/muestras");
        let wait = |r: &Rasters| {
            let t = Instant::now();
            loop {
                if let Some(x) = r.take().pop() {
                    return x;
                }
                assert!(t.elapsed() < Duration::from_secs(20), "no llega");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let r = Rasters::new(Source::Svg(d.join("dibujo.svg")), || {});
        for w in [200, 1000] {
            r.want(&[(0, w)]);
            assert_eq!(wait(&r).size[0], w as usize);
        }
        if cfg!(windows) || tools::find("pdftoppm", &[]).is_some() {
            let r = Rasters::new(Source::Pdf { path: d.join("hoja.pdf"), dirs: vec![] }, || {});
            r.want(&[(1, 500)]);
            let x = wait(&r);
            assert_eq!((x.index, x.size[0]), (1, 500));
        }
    }
}
