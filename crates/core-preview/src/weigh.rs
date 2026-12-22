//! Las cuentas de una carpeta con todo lo que tiene dentro.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

pub const KINDS: [&str; 8] = ["Imágenes", "Vídeo", "Audio", "Documentos", "Código", "Comprimidos", "Programas", "Otros"];
const TOP: usize = 5;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Sum {
    pub bytes: u64,
    pub files: usize,
    pub dirs: usize,
    /// Carpetas que no tienen nada.
    pub empty: usize,
    pub hidden: usize,
    /// Cuantos y cuanto, en el orden de `KINDS`.
    pub kinds: [(usize, u64); 8],
    /// Los mas grandes, con su ruta desde la carpeta.
    pub big: Vec<(u64, String)>,
    pub newest: Option<(SystemTime, String)>,
    pub oldest: Option<(SystemTime, String)>,
    /// Aun se esta contando.
    pub busy: bool,
}

fn kind(name: &str) -> usize {
    let e = name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase());
    match e.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "tif" | "tiff" | "heic" | "avif" | "ico" | "raw" | "cr2" | "nef" | "arw" | "dng" | "psd" | "xcf" | "kra" | "ai" => 0,
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "m4v" | "mpg" | "mpeg" | "wmv" | "ogv" | "3gp" | "flv" => 1,
        "mp3" | "m4a" | "aac" | "flac" | "wav" | "ogg" | "oga" | "opus" | "wma" | "aif" | "aiff" | "mid" => 2,
        "pdf" | "doc" | "docx" | "odt" | "rtf" | "xls" | "xlsx" | "ods" | "csv" | "ppt" | "pptx" | "odp" | "txt" | "md" | "log" | "epub" | "tex" => 3,
        "rs" | "c" | "h" | "cpp" | "cs" | "java" | "kt" | "js" | "ts" | "jsx" | "tsx" | "py" | "sh" | "ps1" | "html" | "htm" | "css" | "scss" | "json" | "xml" | "toml" | "yaml" | "yml" | "sql" | "php" | "go" | "rb" | "lua" => 4,
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "iso" | "jar" | "deb" | "rpm" => 5,
        "exe" | "msi" | "dll" | "so" | "appimage" | "apk" | "dmg" | "bat" | "cmd" => 6,
        _ => 7,
    }
}

/// Suma lo que hay en una carpeta y va contando como lleva.
pub fn weigh(root: &Path, old: &dyn Fn() -> bool, tell: &mut dyn FnMut(Sum)) {
    let mut s = Sum { busy: true, ..Default::default() };
    let mut todo: Vec<PathBuf> = vec![root.into()];
    let mut told = Instant::now();
    while let Some(d) = todo.pop() {
        let mut any = false;
        let Ok(list) = std::fs::read_dir(&d) else { continue };
        for e in list.flatten() {
            any = true;
            if old() {
                return;
            }
            // De los enlaces cuenta el enlace, no aquello a lo que apuntan.
            let Ok(m) = e.metadata() else { continue };
            s.hidden += usize::from(core_vfs::hidden(&e));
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
                let k = &mut s.kinds[kind(&e.file_name().to_string_lossy())];
                (k.0, k.1) = (k.0 + 1, k.1 + m.len());
                let rel = || e.path().strip_prefix(root).map_or(String::new(), |p| p.to_string_lossy().into_owned());
                if s.big.len() < TOP || s.big.last().is_some_and(|b| m.len() > b.0) {
                    let i = s.big.partition_point(|b| b.0 >= m.len());
                    s.big.insert(i, (m.len(), rel()));
                    s.big.truncate(TOP);
                }
                if let Ok(t) = m.modified() {
                    if s.newest.as_ref().is_none_or(|n| t > n.0) {
                        s.newest = Some((t, rel()));
                    }
                    if s.oldest.as_ref().is_none_or(|n| t < n.0) {
                        s.oldest = Some((t, rel()));
                    }
                }
            }
            if told.elapsed() > Duration::from_millis(150) {
                told = Instant::now();
                tell(s.clone());
            }
        }
        s.empty += usize::from(!any && d != root);
    }
    s.busy = false;
    tell(s);
}
