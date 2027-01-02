//! El arranque: con que se dibuja y que hacer si no se puede. Un programa sin consola que falla en silencio no hay quien lo arregle.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use platform::one::{Call, Ear, First};

/// Ya se ha dibujado algo: desde aqui, un fallo no es del arranque.
pub static STARTED: AtomicBool = AtomicBool::new(false);

/// Con esto a `procesador`, dibuja sin la tarjeta grafica.
#[cfg(windows)]
const VAR: &str = "DOCFILES_DIBUJO";
#[cfg(windows)]
const SOFT: &str = "procesador";

/// La libreria de C de Linux se queda con la memoria de los bloques grandes ya soltados, y las fotos lo son. Asi la devuelve al momento.
pub fn memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn mallopt(what: i32, value: i32) -> i32;
        }
        const TRIM: i32 = -1;
        const MMAP: i32 = -3;
        const ARENAS: i32 = -8;
        // SAFETY: se llama antes de crear ningun hilo.
        unsafe {
            mallopt(MMAP, 1 << 20);
            mallopt(TRIM, 4 << 20);
            mallopt(ARENAS, 2);
        }
    }
}

/// Con esto se abre otra ventana aunque ya haya una.
pub const NEW: &str = "--nueva";
/// Detras va un archivo que enseñar elegido en su carpeta, aunque aun no haya aparecido.
pub const SHOW: &str = "--elegido";

/// Lo que se ha pedido al arrancar.
#[derive(Default)]
pub struct Begin {
    pub call: Call,
    /// Por donde llega lo que se abra despues.
    pub ear: Option<Ear>,
    /// Una ventana de mas: empieza con una sola pestaña, y las suyas no se recuerdan.
    pub extra: bool,
    /// Se vuelve a abrir despues de actualizarse.
    pub back: bool,
}

/// `None`: ya lo enseña la ventana que habia.
pub fn begin(own: bool) -> Option<Begin> {
    if !own {
        return Some(Begin::default());
    }
    let mut args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let back = args.first().is_some_and(|a| a == platform::update::WAIT);
    if back {
        // Ya ha esperado, en `main`. Detras va el numero del proceso.
        args.drain(..args.len().min(2));
    }
    let extra = args.first().is_some_and(|a| a == NEW);
    if extra {
        args.remove(0);
    }
    let show: Vec<PathBuf> = if args.first().is_some_and(|a| a == SHOW) { args.drain(..).skip(1).map(PathBuf::from).collect() } else { Vec::new() };
    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    let odd = args.len();
    let open: Vec<PathBuf> = args.iter().filter_map(|a| place(a)).collect();
    // Solo se pedia algo que no es nuestro, y ya lo ha abierto otro.
    if odd > 0 && open.is_empty() {
        return None;
    }
    let call = Call { open, show, token };
    if extra {
        return Some(Begin { call, ear: None, extra, back });
    }
    match platform::one::first(crate::config::place().0.as_deref(), &call) {
        First::Sent => None,
        First::Alone(ear) => {
            platform::update::clean();
            crate::beside::refresh();
            Some(Begin { call, ear, extra, back })
        }
    }
}

/// Una ruta o una direccion, como la escriba una persona o el escritorio.
fn place(a: &std::ffi::OsStr) -> Option<PathBuf> {
    if let Some(s) = a.to_str() {
        #[cfg(target_os = "linux")]
        if s.to_ascii_lowercase().starts_with("mtp:") {
            // La da KDE, con los espacios y las tildes escapados. Si no es de ninguno que se vea, que lo intente el gestor de antes.
            let p = core_remote::clean(&platform::dnd::unescape(s)).map(|c| c.0);
            return p.or_else(|| platform::manager::elsewhere(Path::new(s)).then(PathBuf::new)).filter(|p| !p.as_os_str().is_empty());
        }
        if let Some((c, _)) = core_remote::clean(s) {
            return Some(c);
        }
        if s.starts_with("file://") {
            return platform::dnd::parse_uris(s.as_bytes()).0.pop();
        }
        #[cfg(target_os = "linux")]
        if s.split_once(":/").is_some_and(|(k, _)| k.len() > 1 && k.chars().all(|c| c.is_ascii_alphanumeric())) && !Path::new(s).exists() && platform::manager::elsewhere(Path::new(s)) {
            return None;
        }
    }
    Some(crate::app::tidy(Path::new(a)))
}

#[cfg(windows)]
pub fn soft() -> bool {
    std::env::var(VAR).is_ok_and(|v| v == SOFT)
}

/// Anota el fallo y, si aun no se veia nada, prueba sin la tarjeta grafica o avisa.
pub fn failed(what: &str) {
    let f = crate::config::place().0.unwrap_or_else(std::env::temp_dir).join("error.txt");
    let _ = std::fs::write(&f, format!("DOCFiles {} ({})\n{what}\n", platform::update::text(), std::env::consts::OS));
    eprintln!("{what}");
    #[cfg(windows)]
    if !STARTED.load(std::sync::atomic::Ordering::Relaxed) {
        if let (Ok(e), None) = (platform::update::exe(), std::env::var_os(VAR)) {
            if std::process::Command::new(e).args(std::env::args_os().skip(1)).env(VAR, SOFT).spawn().is_ok() {
                return;
            }
        }
        platform::alert(&format!("DOCFiles no ha podido abrirse.\n\n{what}\n\nEl detalle está en {}", f.display()));
    }
}
