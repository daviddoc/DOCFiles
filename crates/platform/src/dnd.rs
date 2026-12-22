//! Arrastrar y soltar con otras aplicaciones, igual para la interfaz en todos los sistemas.

use std::path::{Path, PathBuf};

pub const URI: &str = "text/uri-list";

/// Posiciones en puntos de la ventana en Wayland y en pixeles en Windows: `Dnd::pixels` dice cual.
pub enum Ev {
    Enter { mimes: Vec<String>, x: f32, y: f32 },
    Motion { x: f32, y: f32 },
    Leave,
    /// Se solto algo: en que formato llego y sus bytes.
    Drop { x: f32, y: f32, mime: String, data: Vec<u8>, own: bool },
    DropFailed(String),
    /// Nuestro arrastre termino; `true` si alguien lo acepto.
    SourceEnd(bool),
}

pub fn to_uri(p: &Path) -> String {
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

/// Las rutas locales de una lista de URI, y las direcciones que no son archivos (las de un navegador).
pub fn parse_uris(data: &[u8]) -> (Vec<PathBuf>, Vec<String>) {
    let (mut files, mut other) = (Vec::new(), Vec::new());
    for l in String::from_utf8_lossy(data).lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let Some(rest) = l.strip_prefix("file://") else {
            other.push(l.to_string());
            continue;
        };
        let raw = rest.find('/').map_or("", |i| &rest[i..]).as_bytes();
        let mut out = Vec::with_capacity(raw.len());
        let mut i = 0;
        while i < raw.len() {
            let hex = (raw[i] == b'%').then(|| raw.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
            out.push(hex.unwrap_or(raw[i]));
            i += if hex.is_some() { 3 } else { 1 };
        }
        #[cfg(unix)]
        files.push(PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(out)));
        #[cfg(windows)]
        files.push(PathBuf::from({ let s = String::from_utf8_lossy(&out); s.strip_prefix('/').unwrap_or(&s).replace('/', "\\") }));
    }
    (files, other)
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
    pub fn new(w: &(impl raw_window_handle::HasDisplayHandle + raw_window_handle::HasWindowHandle), wake: impl Fn() + Send + 'static) -> Self {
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
    }
}
