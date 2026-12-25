//! Arrastrar, soltar, copiar y pegar con otras aplicaciones, igual para la interfaz en todos los sistemas.

use std::path::{Path, PathBuf};

pub const URI: &str = "text/uri-list";

/// Posiciones en puntos de la ventana en Wayland y en pixeles en Windows: `Dnd::pixels` dice cual.
pub enum Ev {
    Enter { mimes: Vec<String>, x: f32, y: f32 },
    Motion { x: f32, y: f32 },
    Leave,
    /// Se solto algo: en que formato llego y sus bytes. `mv`: el usuario ha elegido con Mayus (mover) o Ctrl (copiar).
    Drop { x: f32, y: f32, mime: String, data: Vec<u8>, mv: Option<bool> },
    /// Lo que habia en el portapapeles. `cut`: se corto, asi que hay que moverlo.
    Paste { mime: String, data: Vec<u8>, cut: bool },
    PasteEmpty,
    /// Otro programa ha puesto lo suyo en el portapapeles.
    ClipLost,
    DropFailed(String),
    /// Nuestro arrastre termino; `true` si alguien lo acepto.
    SourceEnd(bool),
}

pub fn to_uri(p: &Path) -> String {
    if core_remote::is_remote(p) {
        return core_remote::uri(p);
    }
    let mut s = String::from("file://");
    #[cfg(windows)]
    let raw = format!("/{}", p.display().to_string().replace('\\', "/"));
    #[cfg(windows)]
    let raw = raw.as_bytes();
    #[cfg(unix)]
    let raw = std::os::unix::ffi::OsStrExt::as_bytes(p.as_os_str());
    for &b in raw {
        if b.is_ascii_alphanumeric() || b"/-._~:".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// Deshace los `%20`.
fn decode(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex = (raw[i] == b'%').then(|| raw.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(raw[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    out
}

/// Las rutas locales de una lista de URI, y las direcciones que no son archivos (las de un navegador).
pub fn parse_uris(data: &[u8]) -> (Vec<PathBuf>, Vec<String>) {
    let (mut files, mut other) = (Vec::new(), Vec::new());
    for l in String::from_utf8_lossy(data).lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if core_remote::is_remote(Path::new(l)) || l.starts_with("mtp:") {
            // Las del explorador de archivos de KDE, y las nuestras.
            files.extend(core_remote::clean(&String::from_utf8_lossy(&decode(l.as_bytes()))).map(|c| c.0));
            continue;
        }
        let Some(rest) = l.strip_prefix("file://") else {
            other.push(l.to_string());
            continue;
        };
        let raw = rest.find('/').map_or("", |i| &rest[i..]).as_bytes();
        let out = decode(raw);
        #[cfg(unix)]
        files.push(PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(out)));
        #[cfg(windows)]
        files.push(PathBuf::from({ let s = String::from_utf8_lossy(&out); s.strip_prefix('/').unwrap_or(&s).replace('/', "\\") }));
    }
    (files, other)
}

/// Una direccion con sus signos escapados, como texto.
pub fn unescape(s: &str) -> String {
    String::from_utf8_lossy(&decode(s.as_bytes())).into_owned()
}

/// El formato que se pide de entre los que ofrece quien arrastra: archivos, luego una imagen, luego texto.
pub fn choose(m: &[String]) -> Option<String> {
    let has = |w: &str| m.iter().find(|x| x.as_str() == w).cloned();
    has(URI)
        // Chromium (Vivaldi, Chrome) manda asi el archivo de la imagen arrastrada, con su nombre.
        .or_else(|| m.iter().find(|x| file_name(x).is_some()).cloned())
        .or_else(|| has("image/png"))
        .or_else(|| m.iter().find(|x| x.starts_with("image/")).cloned())
        .or_else(|| has("text/plain;charset=utf-8"))
        .or_else(|| has("text/plain"))
}

/// Lo mismo para el portapapeles, donde el texto va antes que la imagen: las hojas de calculo ofrecen las dos cosas.
pub fn choose_paste(m: &[String]) -> Option<String> {
    let has = |w: &str| m.iter().find(|x| x.as_str() == w).cloned();
    has(URI).or_else(|| has("text/plain;charset=utf-8")).or_else(|| has("text/plain")).or_else(|| has("UTF8_STRING")).or_else(|| choose(m))
}

/// Lo que se ofrece en el portapapeles.
#[derive(Clone)]
pub enum Clip {
    Files { paths: Vec<PathBuf>, cut: bool },
    Text(String),
}

impl Clip {
    /// Los formatos, del mas concreto al mas general. Los de KDE y GNOME son los que distinguen cortar de copiar.
    pub fn mimes(&self) -> &'static [&'static str] {
        match self {
            Self::Files { .. } => &[URI, KDE, GNOME, "text/plain;charset=utf-8", "text/plain"],
            Self::Text(_) => &["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"],
        }
    }
    pub fn data(&self, mime: &str) -> String {
        if let Some(c) = self.outside() {
            return c.data(mime);
        }
        match self {
            Self::Text(s) => s.clone(),
            Self::Files { paths, cut } => match mime {
                URI => paths.iter().map(|p| to_uri(p) + "\r\n").collect(),
                KDE => if *cut { "1" } else { "0" }.into(),
                GNOME => paths.iter().fold(if *cut { "cut" } else { "copy" }.to_string(), |s, p| s + "\n" + &to_uri(p)),
                _ => paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"),
            },
        }
    }
}

/// Lo elegido dentro de archivos comprimidos, y las copias que se han sacado para otros programas. Sin copias: no se han podido sacar.
type Given = (Vec<PathBuf>, Vec<PathBuf>);
static GIVEN: std::sync::Mutex<Vec<Given>> = std::sync::Mutex::new(Vec::new());

pub fn given(asked: Vec<PathBuf>, got: Vec<PathBuf>) {
    let mut g = GIVEN.lock().unwrap();
    g.retain(|x| x.0 != asked);
    if g.len() >= 4 {
        g.remove(0);
    }
    g.push((asked, got));
}

/// Si son copias sacadas de un comprimido, lo que se eligio alli: asi se saca directamente a su destino.
pub fn asked(files: Vec<PathBuf>) -> Vec<PathBuf> {
    GIVEN.lock().unwrap().iter().find(|g| !files.is_empty() && g.1 == files).map_or(files, |g| g.0.clone())
}

impl Clip {
    /// Otro programa no sabe entrar en un comprimido: se le dan las copias. Se piden al elegirlo, y suelen estar ya; si no, se esperan.
    fn outside(&self) -> Option<Self> {
        let Self::Files { paths, .. } = self else { return None };
        if !paths.iter().any(|p| core_remote::arch::is_arch(p)) {
            return None;
        }
        for _ in 0..60 {
            if let Some(g) = GIVEN.lock().unwrap().iter().find(|g| g.0 == *paths) {
                return (!g.1.is_empty()).then(|| Self::Files { paths: g.1.clone(), cut: false });
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        None
    }
}

pub const KDE: &str = "application/x-kde-cutselection";
pub const GNOME: &str = "x-special/gnome-copied-files";

/// Un mapa de bits del portapapeles de Windows, como PNG.
#[cfg(any(windows, test))]
pub fn dib_to_png(d: &[u8]) -> Option<Vec<u8>> {
    let u = |at: usize| d.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let (head, w, h) = (u(0)? as usize, u(4)? as i32, u(8)? as i32);
    let (bpp, packing) = (u(12)? >> 16, u(16)?);
    // Los demas formatos no se ven desde los años noventa.
    if !matches!((bpp, packing), (24, 0) | (32, 0) | (32, 3)) || w <= 0 || h == 0 || w > 32_768 || h.unsigned_abs() > 32_768 {
        return None;
    }
    let (w, rows) = (w as usize, h.unsigned_abs() as usize);
    let from = head + if packing == 3 && head == 40 { 12 } else { 0 };
    let n = bpp as usize / 8;
    let stride = (w * n).div_ceil(4) * 4;
    let px = d.get(from..from + stride * rows)?;
    let mut rgb = Vec::with_capacity(w * rows * 3);
    for y in 0..rows {
        // Con alto positivo, la primera fila es la de abajo.
        let line = &px[stride * if h > 0 { rows - 1 - y } else { y }..][..w * n];
        rgb.extend(line.chunks_exact(n).flat_map(|p| [p[2], p[1], p[0]]));
    }
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w as u32, rows as u32);
    e.set_color(png::ColorType::Rgb);
    e.write_header().ok()?.write_image_data(&rgb).ok()?;
    Some(out)
}

/// El nombre de `application/octet-stream;name="foto.png"`.
pub fn file_name(mime: &str) -> Option<&str> {
    let n = mime.strip_prefix("application/octet-stream;name=")?.trim_matches('"');
    (!n.is_empty()).then_some(n)
}

enum Back {
    #[cfg(target_os = "linux")]
    Wayland(crate::wl::Dnd),
    #[cfg(windows)]
    Windows(crate::win::Dnd),
    None(String),
}

pub struct Dnd(Back);

impl Dnd {
    pub fn new(w: &(impl raw_window_handle::HasDisplayHandle + raw_window_handle::HasWindowHandle), wake: impl Fn() + Send + Sync + 'static) -> Self {
        #[cfg(target_os = "linux")]
        let b = crate::wl::Dnd::new(w, wake).map_or_else(Back::None, Back::Wayland);
        #[cfg(windows)]
        let b = crate::win::Dnd::new(w, wake).map_or_else(Back::None, Back::Windows);
        Self(b)
    }
    pub fn error(&self) -> Option<&str> {
        match &self.0 {
            Back::None(e) => Some(e),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }
    /// Pone la ventana delante de la de otro programa, por el nombre que da el portal.
    #[cfg(target_os = "linux")]
    pub fn parent(&self, name: &str) {
        if let (Back::Wayland(d), Some(n)) = (&self.0, name.strip_prefix("wayland:")) {
            d.parent(n);
        }
    }
    /// Pasa delante, con el permiso que traiga quien lo pide. Fuera de Wayland lo hace la ventana.
    pub fn raise(&self, _token: &str) {
        #[cfg(target_os = "linux")]
        if let Back::Wayland(d) = &self.0 {
            d.raise(_token);
        }
    }
    pub fn pixels(&self) -> bool {
        cfg!(windows)
    }
    /// En Wayland el arrastre del sistema sirve tambien dentro de la ventana. En los demas, dentro se arrastra con egui y el del sistema
    /// empieza al salir de ella.
    pub fn from_the_start(&self) -> bool {
        #[cfg(target_os = "linux")]
        return matches!(self.0, Back::Wayland(_));
        #[cfg(not(target_os = "linux"))]
        false
    }
    /// Hay que llamarlo con el boton del raton aun pulsado. En Windows no vuelve hasta que se suelta.
    pub fn start(&self, paths: &[PathBuf]) {
        match &self.0 {
            #[cfg(target_os = "linux")]
            Back::Wayland(d) => d.start(paths),
            #[cfg(windows)]
            Back::Windows(d) => d.start(paths),
            Back::None(_) => {}
        }
    }
    /// Pone algo en el portapapeles del sistema. `false` si aqui no se puede (X11).
    pub fn copy(&self, c: Clip) -> bool {
        match &self.0 {
            #[cfg(target_os = "linux")]
            Back::Wayland(d) => d.copy(Some(c)),
            #[cfg(windows)]
            Back::Windows(d) => d.copy(c),
            Back::None(_) => return false,
        }
        true
    }
    /// Vacia el portapapeles, si lo que tiene es nuestro.
    pub fn forget(&self) {
        match &self.0 {
            #[cfg(target_os = "linux")]
            Back::Wayland(d) => d.copy(None),
            #[cfg(windows)]
            Back::Windows(d) => d.forget(),
            Back::None(_) => {}
        }
    }
    /// Pide lo que haya en el portapapeles: llega como `Ev::Paste`. `false` si aqui no se puede.
    pub fn paste(&self) -> bool {
        match &self.0 {
            #[cfg(target_os = "linux")]
            Back::Wayland(d) => d.paste(),
            #[cfg(windows)]
            Back::Windows(d) => d.paste(),
            Back::None(_) => return false,
        }
        true
    }
    /// Al salir del programa.
    pub fn close(&self) {
        #[cfg(windows)]
        if let Back::Windows(d) = &self.0 {
            d.close();
        }
    }
    pub fn events(&self) -> Vec<Ev> {
        match &self.0 {
            #[cfg(target_os = "linux")]
            Back::Wayland(d) => d.rx.try_iter().collect(),
            #[cfg(windows)]
            Back::Windows(d) => d.rx.try_iter().collect(),
            Back::None(_) => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rutas_con_acentos_espacios_y_almohadillas_van_y_vuelven() {
        let p = PathBuf::from(if cfg!(windows) { r"C:\Año 2026\#-ABIERT·cur 100%.md" } else { "/tmp/Año 2026/#-ABIERT·cur 100%.md" });
        let (f, o) = parse_uris(format!("# nota\r\n{}\r\nhttps://ejemplo.es/a.png\r\n", to_uri(&p)).as_bytes());
        assert_eq!(f, vec![p]);
        assert_eq!(o, vec!["https://ejemplo.es/a.png".to_string()]);
    }
    #[test]
    fn se_prefieren_los_archivos() {
        let m: Vec<String> = ["text/plain", "image/jpeg", URI].iter().map(|s| s.to_string()).collect();
        assert_eq!(choose(&m).as_deref(), Some(URI));
        assert_eq!(file_name("application/octet-stream;name=\"web.png\""), Some("web.png"));
        assert_eq!(file_name("text/plain"), None);
        // Una hoja de calculo ofrece texto e imagen; una captura, solo imagen.
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(choose_paste(&v(&["image/png", "text/plain"])).as_deref(), Some("text/plain"));
        assert_eq!(choose_paste(&v(&["image/bmp", "image/png"])).as_deref(), Some("image/png"));
    }
    #[test]
    fn cortar_se_distingue_de_copiar() {
        let c = Clip::Files { paths: vec!["/a b".into(), "/c".into()], cut: true };
        assert_eq!(c.data(KDE), "1");
        assert_eq!(c.data(GNOME).lines().next(), Some("cut"));
        assert!(!c.data(GNOME).ends_with('\n') && c.data(URI).ends_with("\r\n"));
    }
    #[test]
    fn mapa_de_bits_a_png() {
        // 2x2 de 24 bits, de abajo arriba: rojo y verde arriba, azul y blanco abajo.
        let mut d = vec![0u8; 40];
        (d[0], d[4], d[8], d[12], d[14]) = (40, 2, 2, 1, 24);
        d.extend([255, 0, 0, 255, 255, 255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 0]);
        let p = dib_to_png(&d).unwrap();
        let mut r = png::Decoder::new(std::io::Cursor::new(p)).read_info().unwrap();
        let mut b = vec![0; r.output_buffer_size().unwrap()];
        r.next_frame(&mut b).unwrap();
        assert_eq!(b, [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255]);
        assert!(dib_to_png(&d[..50]).is_none());
    }
}
