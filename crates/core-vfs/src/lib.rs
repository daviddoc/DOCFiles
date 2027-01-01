//! Lectura, orden y vigilancia de carpetas. Todo se llama desde hilos de trabajo, nunca desde el de la interfaz.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::SystemTime;

pub use core_remote::{base, up};
use notify::Watcher as _;

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: OsString,
    pub dir: bool,
    pub link: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// Cuando se hizo la foto, si la carpeta se ordena por eso.
    pub taken: Option<SystemTime>,
}

impl Entry {
    /// La fecha por la que se agrupa, se ordena y se enseña.
    pub fn date(&self) -> Option<SystemTime> {
        self.taken.or(self.modified)
    }

    /// El nombre sin mas. En una carpeta desplegada dentro de otra, `name` es la ruta desde la de fuera.
    pub fn label(&self) -> std::borrow::Cow<'_, str> {
        use std::borrow::Cow;
        match self.name.to_string_lossy() {
            Cow::Borrowed(s) => Cow::Borrowed(&s[leaf(s)..]),
            Cow::Owned(s) => Cow::Owned(s[leaf(&s)..].to_string()),
        }
    }
    /// Lo que pone en la columna «Tipo».
    pub fn kind(&self) -> String {
        described(&self.label(), self.dir)
    }
}

/// «Imagen JPG», «Carpeta»…
pub fn described(n: &str, dir: bool) -> String {
    if dir {
        return "Carpeta".into();
    }
    let ext = n.rsplit_once('.').filter(|(a, e)| !a.is_empty() && !e.is_empty() && e.len() <= 12).map(|e| e.1.to_uppercase());
    let k = ["Imagen", "Vídeo", "Audio", "Documento", "Código", "Comprimido", "Programa", "Archivo"][kind(n)];
    let k = if matches!(ext.as_deref(), Some("STL" | "3MF" | "OBJ")) { "Pieza 3D" } else { k };
    ext.map_or(k.to_string(), |e| format!("{k} {e}"))
}

/// Donde empieza el ultimo tramo.
fn leaf(s: &str) -> usize {
    s.rfind(if cfg!(windows) { &['/', '\\'][..] } else { &['/'][..] }).map_or(0, |i| i + 1)
}

/// Un trozo de un comprimido partido: «.r00», «.z01», «.7z.001»…
pub fn is_volume(name: &str, ext: &str) -> bool {
    let digits = |d: &str| d.len() >= 2 && d.bytes().all(|b| b.is_ascii_digit());
    if ext.strip_prefix(['r', 'z']).is_some_and(digits) {
        return true;
    }
    let low = name.to_ascii_lowercase();
    ext.len() == 3 && digits(ext) && [".7z.", ".zip.", ".rar."].iter().any(|m| low.len() >= m.len() + 3 && low[..low.len() - 3].ends_with(m))
}

/// De que clase es por su extension: imagen, video, audio, documento, codigo, comprimido, programa u otra cosa.
pub fn kind(name: &str) -> usize {
    let e = name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase());
    if is_volume(name, &e) {
        return 5;
    }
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortBy {
    Name,
    Size,
    Date,
    Type,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct View {
    pub by: SortBy,
    pub desc: bool,
    pub hidden: bool,
    pub dirs_first: bool,
    /// Las carpetas, delante y siempre de la A a la Z, vayan como vayan los archivos.
    pub dirs_az: bool,
    /// Por dias: hoy, ayer, esta semana… `by` ordena dentro de cada grupo.
    pub days: Days,
}

/// Que se agrupa por fecha.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Days {
    #[default]
    No,
    /// Todo, con las carpetas mezcladas.
    All,
    /// Los archivos. Las carpetas van en su grupo: delante, si van delante en las listas, y si no, al final.
    Files,
}
impl Days {
    pub fn on(self) -> bool {
        self != Self::No
    }
}

/// El grupo de una fecha: su orden, de lo mas nuevo a lo mas viejo, y como se llama.
pub fn day_group(t: Option<SystemTime>, today: chrono::NaiveDate) -> (i32, String) {
    use chrono::Datelike;
    let Some(t) = t else { return (i32::MAX, "Sin fecha".into()) };
    let d = chrono::DateTime::<chrono::Local>::from(t).date_naive();
    // La semana empieza el lunes.
    let monday = today - chrono::Days::new(today.weekday().num_days_from_monday().into());
    let months = (today.year() - d.year()) * 12 + today.month() as i32 - d.month() as i32;
    let named = |n, s: &str| (n, s.to_string());
    match (today - d).num_days() {
        // Un reloj adelantado: sigue siendo lo ultimo.
        ..=0 => named(0, "Hoy"),
        1 => named(1, "Ayer"),
        _ if d >= monday => named(2, "Esta semana"),
        _ if d >= monday - chrono::Days::new(7) => named(3, "La semana pasada"),
        _ if months == 0 => named(4, "Este mes"),
        _ if months == 1 => named(5, "El mes pasado"),
        _ => {
            let m = ["Enero", "Febrero", "Marzo", "Abril", "Mayo", "Junio", "Julio", "Agosto", "Septiembre", "Octubre", "Noviembre", "Diciembre"][d.month0() as usize];
            (months + 5, format!("{m} de {}", d.year()))
        }
    }
}

pub fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

/// Lo que ha cambiado en una carpeta: estos nombres. `None`: no se sabe, o todo.
pub type Changed = Option<HashSet<OsString>>;

/// Como `list_dir`, sabiendo lo que habia y que nombres han cambiado: de los demas no se vuelve a preguntar nada. En algunos discos,
/// como los de Windows vistos desde Linux, preguntar por cada archivo es casi todo lo que se tarda.
pub fn list_again(dir: &Path, view: View, cancel: &AtomicBool, old: Vec<Entry>, changed: &HashSet<OsString>) -> io::Result<Vec<Entry>> {
    if cfg!(windows) || core_remote::is_remote(dir) {
        // Aqui los datos vienen con la lista.
        return list_dir(dir, view, cancel);
    }
    let mut had: HashMap<OsString, Entry> = old.into_iter().filter(|e| !changed.contains(&e.name)).map(|e| (e.name.clone(), e)).collect();
    read(dir, view, cancel, |n| had.remove(n))
}

/// Lee una carpeta ya filtrada y ordenada. `Interrupted` si se cancela a medias.
pub fn list_dir(dir: &Path, view: View, cancel: &AtomicBool) -> io::Result<Vec<Entry>> {
    if let Some(v) = net(dir, cancel) {
        let mut out = v?.into_iter().filter(|i| view.hidden || !i.hidden).map(Entry::from).collect();
        sort(&mut out, view);
        return Ok(out);
    }
    read(dir, view, cancel, |_| None)
}

fn read(dir: &Path, view: View, cancel: &AtomicBool, mut had: impl FnMut(&std::ffi::OsStr) -> Option<Entry>) -> io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| hint(dir, e))? {
        if cancel.load(Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        // Un elemento que desaparece mientras se lee no estropea el resto.
        let Ok(e) = e else { continue };
        let name = e.file_name();
        if let Some(e) = had(&name) {
            out.push(e);
            continue;
        }
        let Ok(own) = e.metadata() else { continue };
        if !view.hidden && is_hidden(&name, &own) {
            continue;
        }
        let link = own.file_type().is_symlink();
        // De un enlace interesa a que apunta; si esta roto, se muestra como archivo.
        let m = if link { std::fs::metadata(e.path()).unwrap_or(own) } else { own };
        out.push(Entry { name, dir: m.is_dir(), link, size: if m.is_dir() { 0 } else { m.len() }, modified: m.modified().ok(), taken: None });
    }
    sort(&mut out, view);
    Ok(out)
}

impl From<core_remote::Item> for Entry {
    fn from(i: core_remote::Item) -> Self {
        Self { name: i.name.into(), dir: i.dir, link: i.link, size: i.size, modified: i.modified, taken: None }
    }
}

/// Las carpetas que no lee el sistema sino nosotros.
fn net(dir: &Path, cancel: &AtomicBool) -> Option<io::Result<Vec<core_remote::Item>>> {
    if core_remote::is_remote(dir) {
        return Some(core_remote::list_until(dir, &|| cancel.load(Relaxed)));
    }
    #[cfg(windows)]
    if let Some(h) = core_remote::is_unc(dir).then(|| core_remote::unc::bare(dir)).flatten() {
        return Some(core_remote::unc::shares(h));
    }
    None
}

/// En una carpeta de otro equipo, distingue lo que se arregla dando una cuenta.
fn hint(_p: &Path, e: io::Error) -> io::Error {
    #[cfg(windows)]
    if core_remote::is_unc(_p) {
        return core_remote::unc::hint(e, up(_p).is_some_and(|u| core_remote::unc::bare(&u).is_some()));
    }
    e
}

/// Lo que se sabe de una ruta, siguiendo los enlaces.
pub fn stat(p: &Path) -> io::Result<Entry> {
    if core_remote::is_remote(p) {
        return core_remote::stat(p).map(Entry::from);
    }
    let name = base(p).unwrap_or_default();
    #[cfg(windows)]
    if let Some(h) = core_remote::is_unc(p).then(|| core_remote::unc::bare(p)).flatten() {
        return core_remote::unc::shares(h).map(|_| Entry { name, dir: true, link: false, size: 0, modified: None, taken: None });
    }
    let own = std::fs::symlink_metadata(p).map_err(|e| hint(p, e))?;
    let link = own.file_type().is_symlink();
    let m = if link { std::fs::metadata(p).unwrap_or(own) } else { own };
    Ok(Entry { name, dir: m.is_dir(), link, size: if m.is_dir() { 0 } else { m.len() }, modified: m.modified().ok(), taken: None })
}

#[cfg(windows)]
fn is_hidden(_: &std::ffi::OsStr, m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & 0x2 != 0
}
#[cfg(not(windows))]
fn is_hidden(name: &std::ffi::OsStr, _: &std::fs::Metadata) -> bool {
    name.as_encoded_bytes().first() == Some(&b'.')
}

/// Carpetas primero, si se quiere; a igualdad, por nombre.
pub fn sort(v: &mut Vec<Entry>, view: View) {
    let of = |e: &Entry| if view.by == SortBy::Type { fold(&e.kind()) } else { String::new() };
    let now = view.days.on().then(today);
    let ahead = view.dirs_first || view.dirs_az;
    let day = |e: &Entry| match now {
        None => 0,
        Some(_) if view.days == Days::Files && e.dir => if ahead { -1 } else { i64::MAX },
        Some(n) => day_group(e.date(), n).0.into(),
    };
    let mut keyed: Vec<((String, String, i64), Entry)> = v.drain(..).map(|e| ((fold(&e.label()), of(&e), day(&e)), e)).collect();
    keyed.sort_by(|((ka, ta, da), a), ((kb, tb, db), b)| {
        let name = || natural(ka, kb).then_with(|| a.name.cmp(&b.name));
        if view.dirs_az && view.days != Days::All && a.dir && b.dir {
            return name();
        }
        let mut o = match view.by {
            SortBy::Name => Ordering::Equal,
            SortBy::Size => a.size.cmp(&b.size),
            SortBy::Date => a.date().cmp(&b.date()),
            SortBy::Type => ta.cmp(tb),
        };
        if view.by == SortBy::Name {
            o = name();
        }
        if view.desc {
            o = o.reverse();
        }
        let dirs = if ahead && view.days != Days::All { b.dir.cmp(&a.dir) } else { Ordering::Equal };
        da.cmp(db).then(dirs).then(o).then_with(name)
    });
    v.extend(keyed.into_iter().map(|(_, e)| e));
}

/// Si este elemento de una carpeta esta oculto.
pub fn hidden(e: &std::fs::DirEntry) -> bool {
    #[cfg(windows)]
    return e.metadata().is_ok_and(|m| is_hidden(&e.file_name(), &m));
    #[cfg(not(windows))]
    return e.file_name().as_encoded_bytes().first() == Some(&b'.');
}

/// Para buscar: minusculas, sin tildes y con la ene como n, asi «camion» encuentra «Camión».
pub fn plain(s: &str) -> String {
    if s.is_ascii() { s.to_ascii_lowercase() } else { fold_with(s, "n", "") }
}

/// Minusculas y sin tildes, con la ene despues de la n.
fn fold(s: &str) -> String {
    fold_with(s, "n~", "~")
}

fn fold_with(s: &str, ene: &str, tilde: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => out.push('a'),
            'é' | 'è' | 'ë' | 'ê' => out.push('e'),
            'í' | 'ì' | 'ï' | 'î' => out.push('i'),
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => out.push('o'),
            'ú' | 'ù' | 'ü' | 'û' => out.push('u'),
            'ñ' => out.push_str(ene),
            'ç' => out.push('c'),
            // Las tildes sueltas de los nombres descompuestos (macOS).
            '\u{300}'..='\u{302}' | '\u{308}' => {}
            '\u{303}' => out.push_str(tilde),
            c => out.push(c),
        }
    }
    out
}

/// «foto 9» antes que «foto 10».
pub fn natural(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let run = |s: &[u8], from: usize| {
                let end = s[from..].iter().position(|c| !c.is_ascii_digit()).map_or(s.len(), |n| from + n);
                let start = from + s[from..end].iter().take_while(|c| **c == b'0').count();
                (start, end)
            };
            let ((s1, e1), (s2, e2)) = (run(a, i), run(b, j));
            let o = (e1 - s1).cmp(&(e2 - s2)).then_with(|| a[s1..e1].cmp(&b[s2..e2]));
            if o != Ordering::Equal {
                return o;
            }
            (i, j) = (e1, e2);
        } else {
            if a[i] != b[j] {
                return a[i].cmp(&b[j]);
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

/// Avisa de las carpetas vigiladas que han cambiado.
pub struct Watcher {
    inner: Option<notify::RecommendedWatcher>,
    dirs: HashSet<PathBuf>,
}

impl Watcher {
    pub fn new(changed: impl Fn(PathBuf, Changed) + Send + 'static) -> Self {
        let inner = notify::recommended_watcher(move |ev: notify::Result<notify::Event>| {
            let Ok(ev) = ev else { return };
            // Leer una carpeta tambien genera avisos de acceso: responder a ellos seria un bucle.
            if matches!(ev.kind, notify::EventKind::Access(_)) {
                return;
            }
            if ev.need_rescan() {
                // Se han perdido avisos.
                return changed(PathBuf::new(), None);
            }
            for p in ev.paths {
                if let (Some(d), Some(n)) = (p.parent(), p.file_name()) {
                    changed(d.to_path_buf(), Some(HashSet::from([n.to_os_string()])));
                }
                changed(p, None);
            }
        })
        .ok();
        Self { inner, dirs: HashSet::new() }
    }

    /// Vigila exactamente estas carpetas, sin entrar en sus subcarpetas.
    pub fn set(&mut self, want: HashSet<PathBuf>) {
        let Some(w) = &mut self.inner else { return };
        for d in self.dirs.difference(&want) {
            let _ = w.unwatch(d);
        }
        // Un servidor no avisa: no se intenta en cada fotograma.
        let new: Vec<_> = want.difference(&self.dirs).filter(|d| !core_remote::is_remote(d)).cloned().collect();
        self.dirs.retain(|d| want.contains(d));
        for d in new {
            // Si falla (sin permiso, red) no se apunta, y se reintenta la proxima vez.
            if w.watch(&d, notify::RecursiveMode::NonRecursive).is_ok() {
                self.dirs.insert(d);
            }
        }
    }

    /// Una carpeta borrada y vuelta a crear necesita vigilarse de nuevo.
    pub fn forget(&mut self, d: &Path) {
        if self.dirs.remove(d) {
            if let Some(w) = &mut self.inner {
                let _ = w.unwatch(d);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &str, dir: bool, size: u64) -> Entry {
        Entry { name: name.into(), dir, link: false, size, modified: None, taken: None }
    }
    fn names(v: &[Entry]) -> Vec<String> {
        v.iter().map(|e| e.label().into_owned()).collect()
    }
    #[test]
    fn grupos_por_fecha() {
        use chrono::{Days, NaiveDate, TimeZone};
        // Un miercoles.
        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let at = |d: NaiveDate| chrono::Local.from_local_datetime(&d.and_hms_opt(12, 0, 0).unwrap()).unwrap().into();
        let name = |m, d| day_group(Some(at(NaiveDate::from_ymd_opt(2026, m, d).unwrap())), today).1;
        assert_eq!([name(12, 10), name(12, 9), name(12, 8), name(12, 7), name(12, 6), name(11, 30), name(11, 29), name(10, 31)], ["Hoy", "Hoy", "Ayer", "Esta semana", "La semana pasada", "La semana pasada", "El mes pasado", "Octubre de 2026"]);
        assert_eq!(day_group(None, today).1, "Sin fecha");
        // De mas nuevo a mas viejo, el grupo nunca vuelve atras, sea el dia que sea.
        for t in 0..40 {
            let today = today + Days::new(t);
            let v: Vec<i32> = (0..500).map(|n| day_group(Some(at(today - Days::new(n))), today).0).collect();
            assert!(v.is_sorted(), "{today}");
        }
    }

    const V: View = View { by: SortBy::Name, desc: false, hidden: false, dirs_first: true, dirs_az: false, days: Days::No };

    #[test]
    fn orden_natural_en_espanol() {
        let mut v: Vec<_> = ["foto 10", "Ñandú", "foto 9", "árbol", "nube", "oso", "Zeta", "foto 09b"].iter().map(|n| e(n, false, 0)).collect();
        v.push(e("zzz", true, 0));
        sort(&mut v, V);
        assert_eq!(names(&v), ["zzz", "árbol", "foto 9", "foto 09b", "foto 10", "nube", "Ñandú", "oso", "Zeta"]);
    }
    #[test]
    fn por_tamano_descendente_las_carpetas_siguen_primero() {
        let mut v = vec![e("a", false, 1), e("d", true, 0), e("b", false, 9)];
        sort(&mut v, View { by: SortBy::Size, desc: true, ..V });
        assert_eq!(names(&v), ["d", "b", "a"]);
        sort(&mut v, View { by: SortBy::Size, desc: true, dirs_first: false, dirs_az: true, ..V });
        let az: Vec<_> = v.iter().take_while(|e| e.dir).map(|e| e.label().into_owned()).collect();
        assert!(az.is_sorted() && az.len() == v.iter().filter(|e| e.dir).count(), "{az:?}");
        sort(&mut v, View { dirs_first: false, ..V });
        assert_eq!(names(&v), ["a", "b", "d"]);
    }
    #[test]
    fn por_fecha_solo_los_archivos() {
        let now = SystemTime::now();
        let at = |mut e: Entry, d: u64| { e.modified = Some(now - std::time::Duration::from_secs(d * 86400)); e };
        // Un archivo sin fecha, para que las carpetas vayan tambien detras de el.
        let mut v = vec![e("raro", false, 0), at(e("viejo", false, 0), 400), at(e("B", true, 0), 0), at(e("nuevo", false, 0), 0), at(e("A", true, 0), 400)];
        let by = View { by: SortBy::Date, desc: true, days: Days::Files, ..V };
        sort(&mut v, by);
        assert_eq!(names(&v), ["B", "A", "nuevo", "viejo", "raro"]);
        sort(&mut v, View { dirs_az: true, dirs_first: false, ..by });
        assert_eq!(names(&v), ["A", "B", "nuevo", "viejo", "raro"]);
        sort(&mut v, View { dirs_first: false, ..by });
        assert_eq!(names(&v), ["nuevo", "viejo", "raro", "B", "A"]);
        sort(&mut v, View { days: Days::All, ..by });
        assert_eq!(names(&v), ["B", "nuevo", "A", "viejo", "raro"], "mezcladas");
    }
    #[test]
    fn lee_y_cancela() {
        let d = std::env::temp_dir().join(format!("vfs-{}", std::process::id()));
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("x.txt"), "abc").unwrap();
        let v = list_dir(&d, V, &AtomicBool::new(false)).unwrap();
        assert_eq!(names(&v), ["sub", "x.txt"]);
        assert_eq!(v[1].size, 3);
        assert_eq!(list_dir(&d, V, &AtomicBool::new(true)).unwrap_err().kind(), io::ErrorKind::Interrupted);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn solo_se_pregunta_por_lo_que_ha_cambiado() {
        let d = std::env::temp_dir().join(format!("otra-vez-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for n in if cfg!(windows) { &["a", "b", "c"][..] } else { &["a", "b", "c", ".oculto"] } {
            std::fs::write(d.join(n), n).unwrap();
        }
        let no = AtomicBool::new(false);
        let mut old = list_dir(&d, V, &no).unwrap();
        old[0].size = 99;
        std::fs::remove_file(d.join("c")).unwrap();
        std::fs::write(d.join("b"), "cambiado").unwrap();
        std::fs::write(d.join("nuevo"), "12").unwrap();
        let v = list_again(&d, V, &no, old, &HashSet::from(["b".into()])).unwrap();
        // Lo que no se ha dicho que cambie se deja como estaba; lo que aparece o desaparece se ve aunque no se diga.
        let a = if cfg!(windows) { 1 } else { 99 };
        assert_eq!(v.iter().map(|e| (e.label().into_owned(), e.size)).collect::<Vec<_>>(), [("a".into(), a), ("b".into(), 8), ("nuevo".to_string(), 2)]);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn avisa_de_un_archivo_nuevo() {
        let d = std::env::temp_dir().join(format!("watch-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let d = d.canonicalize().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut w = Watcher::new(move |p, names| drop(tx.send((p, names))));
        w.set([d.clone()].into());
        std::thread::sleep(std::time::Duration::from_millis(100));
        std::fs::write(d.join("n"), "1").unwrap();
        let got = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(got, (d.clone(), Some(HashSet::from(["n".into()]))));
        std::fs::remove_dir_all(d).unwrap();
    }
}
