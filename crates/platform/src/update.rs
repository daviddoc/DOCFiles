//! Actualizaciones, como en DOClipboard. Cada compilacion de `main` sustituye a la anterior en una sola release de GitHub, «ultima», con el
//! ejecutable de cada sistema y un `.json` que dice cual es. Aqui se mira si es mas nueva que esta y, solo si se pide, se descarga, se
//! comprueba y se pone en lugar del ejecutable. No se toca nada mas.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};

const BASE: &str = "https://github.com/daviddoc/DOCFiles/releases/download/ultima/";
const LIST: &str = if cfg!(windows) { "DOCFiles-windows.json" } else { "DOCFiles-linux.json" };
/// Donde se escribe mientras llega, junto al ejecutable: asi ponerlo en su sitio es solo cambiarle el nombre.
const TMP: &str = ".DOCFiles.nuevo";
/// El nuevo espera a que acabe este proceso.
pub const WAIT: &str = "--esperar";
const MOST: u64 = 200 << 20;

/// Lo que publica `herramientas/publicar.sh`.
#[derive(Clone, Deserialize, Debug, PartialEq)]
pub struct New {
    pub version: String,
    pub compilacion: u64,
    pub commit: String,
    pub archivo: String,
    pub tamano: u64,
    pub sha256: String,
}

/// Como va la descarga.
#[derive(Default)]
pub struct Way {
    pub done: AtomicU64,
    pub stop: AtomicBool,
}

/// El numero de esta compilacion. `None`: hecha en un equipo, y no hay con que compararla.
pub fn build() -> Option<u64> {
    #[cfg(feature = "pega")]
    if let Some(n) = std::env::var("DOCFILES_COMPILACION").ok().and_then(|n| n.parse().ok()) {
        return Some(n);
    }
    option_env!("GITHUB_RUN_NUMBER")?.parse().ok()
}

/// Que version es esta, para enseñarla.
pub fn text() -> String {
    let v = env!("CARGO_PKG_VERSION");
    match (build(), option_env!("GITHUB_SHA")) {
        (Some(n), Some(c)) => format!("{v} · compilación {n} · {}", c.get(..7).unwrap_or(c)),
        (Some(n), None) => format!("{v} · compilación {n}"),
        _ => format!("{v} · compilación local"),
    }
}

/// El ejecutable. En Linux, si lo han sustituido con el programa abierto, el sistema le pone una coletilla.
pub fn exe() -> std::io::Result<PathBuf> {
    let e = std::env::current_exe()?;
    #[cfg(target_os = "linux")]
    if !e.exists() {
        if let Some(t) = e.to_str().and_then(|t| t.strip_suffix(" (deleted)")) {
            return Ok(t.into());
        }
    }
    Ok(e)
}

/// De donde se baja. Solo el ejecutable de las pruebas admite otro sitio.
fn base() -> (String, bool) {
    #[cfg(feature = "pega")]
    if let Ok(b) = std::env::var("DOCFILES_PUBLICADO") {
        return (b, false);
    }
    (BASE.into(), true)
}

// Lo que falta en `ring` es resistir a los ordenadores cuanticos del futuro. Aqui no viaja ningun secreto, y la otra opcion es una segunda
// libreria de cifrado entera.
#[allow(deprecated)]
fn ask(file: &str) -> Result<ureq::Body, String> {
    let (base, safe) = base();
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).unversioned_rustls_crypto_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider())).build();
    let conf = ureq::Agent::config_builder().https_only(safe).tls_config(tls).timeout_connect(Some(Duration::from_secs(10))).timeout_recv_response(Some(Duration::from_secs(20))).timeout_recv_body(Some(Duration::from_secs(1800))).user_agent("DOCFiles").build();
    // Un cache por el camino daria la de antes.
    match ureq::Agent::new_with_config(conf).get(format!("{base}{file}")).header("Cache-Control", "no-cache").call() {
        Ok(r) => Ok(r.into_body()),
        // Justo mientras se sustituye en GitHub, no esta.
        Err(ureq::Error::StatusCode(404)) => Err("ahora mismo no está publicada. Prueba dentro de un rato".into()),
        Err(ureq::Error::StatusCode(n)) => Err(format!("GitHub ha contestado con un error {n}")),
        Err(_) => Err("no se ha podido conectar con GitHub".into()),
    }
}

/// La publicada, si es mas nueva que esta.
pub fn check() -> Result<Option<New>, String> {
    let Some(mine) = build() else { return Ok(None) };
    let mut b = Vec::new();
    ask(LIST)?.into_reader().take(64 << 10).read_to_end(&mut b).map_err(|_| "se ha cortado la conexión con GitHub")?;
    let n: New = serde_json::from_slice(&b).map_err(|_| "lo que ha llegado de GitHub no se entiende")?;
    Ok((n.compilacion > mine).then_some(n))
}

/// Lee lo que llega, lo escribe y comprueba que es justo lo publicado.
fn fetch(n: &New, from: &mut dyn Read, to: &mut dyn Write, w: &Way) -> Result<(), String> {
    let (mut h, mut b, mut done) = (Sha256::new(), vec![0; 1 << 16], 0u64);
    loop {
        if w.stop.load(Relaxed) {
            return Err("cancelado".into());
        }
        let k = from.read(&mut b).map_err(|_| "se ha cortado la descarga")?;
        if k == 0 {
            break;
        }
        done += k as u64;
        if done > n.tamano {
            return Err("la descarga no es la publicada: ocupa más de lo que dice GitHub".into());
        }
        h.update(&b[..k]);
        to.write_all(&b[..k]).map_err(|e| format!("no se puede escribir la descarga: {e}"))?;
        w.done.store(done, Relaxed);
    }
    if done != n.tamano {
        return Err(format!("la descarga ha llegado incompleta ({done} de {} bytes)", n.tamano));
    }
    let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if !got.eq_ignore_ascii_case(n.sha256.trim()) {
        return Err("la descarga no coincide con la publicada (SHA-256 distinto)".into());
    }
    Ok(())
}

/// Descarga la nueva y la pone en lugar de esta, que sigue en marcha. Devuelve el ejecutable, para volver a abrirlo.
pub fn install(n: &New, w: &Way) -> Result<PathBuf, String> {
    let exe = exe().map_err(|e| format!("no se encuentra el ejecutable: {e}"))?;
    install_at(n, w, &exe, &mut || ask(&n.archivo).map(|b| Box::new(b.into_reader()) as Box<dyn Read>))?;
    Ok(exe)
}
fn install_at(n: &New, w: &Way, exe: &Path, open: &mut dyn FnMut() -> Result<Box<dyn Read>, String>) -> Result<(), String> {
    if n.tamano == 0 || n.tamano > MOST || n.archivo.is_empty() || !n.archivo.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        return Err("lo que ha llegado de GitHub no se entiende".into());
    }
    let dir = exe.parent().ok_or("el ejecutable no está en ninguna carpeta")?;
    let tmp = dir.join(TMP);
    // Antes de descargar nada: si aqui no se puede escribir, no hay mas que hacer.
    let mut f = std::fs::File::create(&tmp).map_err(|e| format!("no se puede escribir en {}: {}", dir.display(), if e.kind() == std::io::ErrorKind::PermissionDenied { "no hay permiso. Muévelo a una carpeta tuya".into() } else { e.to_string() }))?;
    let r = open().and_then(|mut b| fetch(n, &mut b, &mut f, w)).and_then(|()| f.sync_all().map_err(|e| format!("no se puede escribir la descarga: {e}")));
    drop(f);
    r.and_then(|()| swap(&tmp, exe)).inspect_err(|_| drop(std::fs::remove_file(&tmp)))
}

#[cfg(unix)]
fn swap(new: &Path, exe: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    // El que esta en marcha sigue con el archivo de antes hasta que acaba.
    std::fs::set_permissions(new, std::fs::Permissions::from_mode(0o755)).and_then(|()| std::fs::rename(new, exe)).map_err(|e| format!("no se ha podido sustituir {}: {e}", exe.display()))
}
#[cfg(windows)]
fn swap(new: &Path, exe: &Path) -> Result<(), String> {
    // Uno en marcha no se puede borrar, pero si cambiar de nombre. Si queda abierta otra ventana de una version aun mas antigua, su `.old`
    // sigue ocupado: se usa otro.
    let old = (0..20).map(|i| old(exe, i)).find(|o| std::fs::remove_file(o).is_ok() || !o.exists()).ok_or("hay demasiadas versiones anteriores abiertas. Cierra todas las ventanas de DOCFiles")?;
    std::fs::rename(exe, &old).map_err(|e| format!("no se ha podido apartar {}: {e}", exe.display()))?;
    std::fs::rename(new, exe).map_err(|e| match std::fs::rename(&old, exe) {
        Ok(()) => format!("no se ha podido poner la nueva: {e}"),
        Err(_) => format!("no se ha podido poner la nueva, y la de antes se ha quedado como {}: {e}", old.display()),
    })
}
#[cfg(windows)]
fn old(exe: &Path, i: u32) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(if i == 0 { ".old".into() } else { format!(".old{i}") });
    s.into()
}

/// Borra lo que haya dejado una actualizacion. Solo lo hace la ventana principal: otra podria llevarse una descarga a medias.
pub fn clean() {
    let Ok(exe) = exe() else { return };
    #[cfg(windows)]
    (0..20).for_each(|i| drop(std::fs::remove_file(old(&exe, i))));
    if let Some(d) = exe.parent() {
        let _ = std::fs::remove_file(d.join(TMP));
    }
}

/// Abre el nuevo, que espera a que este acabe: si no, veria que ya hay una ventana y se cerraria.
pub fn restart(exe: &Path) -> std::io::Result<()> {
    Command::new(exe).arg(WAIT).arg(std::process::id().to_string()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(drop)
}

/// Si se ha abierto asi, espera a que acabe el de antes, como mucho 15 segundos. Lo primero de todo.
pub fn wait() {
    let mut a = std::env::args_os().skip(1);
    if a.next().is_some_and(|x| x == WAIT) {
        if let Some(pid) = a.next().and_then(|p| p.to_str()?.parse().ok()) {
            wait_for(pid, Duration::from_secs(15));
        }
    }
}
#[cfg(unix)]
fn wait_for(pid: u32, most: Duration) {
    let t = std::time::Instant::now();
    // El estado va detras del nombre, entre parentesis. Uno muerto que nadie ha recogido ya no estorba.
    let alive = || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.rsplit(") ").next().is_some_and(|r| r.starts_with(['Z', 'X'])));
    while alive() && t.elapsed() < most {
        std::thread::sleep(Duration::from_millis(50));
    }
}
#[cfg(windows)]
fn wait_for(pid: u32, most: Duration) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    // SAFETY: llamadas normales; el manejador se cierra aqui. Si no se deja abrir, es que ya no esta.
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, most.as_millis() as u32);
            let _ = CloseHandle(h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(b: &[u8]) -> New {
        New { version: "0.15.0".into(), compilacion: 9, commit: "abc1234".into(), archivo: "DOCFiles-linux".into(), tamano: b.len() as u64, sha256: Sha256::digest(b).iter().map(|b| format!("{b:02X}")).collect() }
    }

    #[test]
    fn lo_publicado() {
        // El que escribe `herramientas/publicar.sh`.
        let t = r#"{"plataforma":"linux","version":"0.15.0","compilacion":18,"commit":"6c7e5a4","fecha":"2026-12-26T10:43:51Z","archivo":"DOCFiles-linux","tamano":10,"sha256":"ABC"}"#;
        let n: New = serde_json::from_str(t).unwrap();
        assert_eq!((n.compilacion, n.archivo.as_str(), n.tamano), (18, "DOCFiles-linux", 10));
    }

    #[test]
    fn sustituir_solo_lo_bueno() {
        let d = std::env::temp_dir().join(format!("docfiles-act-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let exe = d.join("docfiles.exe");
        std::fs::write(&exe, b"viejo").unwrap();
        let good = b"nuevo de verdad";
        let put = |n: &New, b: &'static [u8], w: &Way| install_at(n, w, &exe, &mut || Ok(Box::new(b)));
        let same = || std::fs::read(&exe).unwrap() == b"viejo" && !d.join(TMP).exists();
        let w = Way::default();
        assert!(put(&new(good), b"nuevo de verdaz", &w).unwrap_err().contains("SHA-256") && same());
        assert!(put(&new(good), b"nuevo", &w).unwrap_err().contains("incompleta") && same());
        assert!(put(&new(good), b"nuevo de verdad y algo mas", &w).unwrap_err().contains("más") && same());
        assert!(put(&New { archivo: "../otro".into(), ..new(good) }, good, &w).is_err() && same());
        assert!(install_at(&new(good), &w, &exe, &mut || Err("sin red".into())).unwrap_err() == "sin red" && same());
        w.stop.store(true, Relaxed);
        assert!(put(&new(good), good, &w).is_err() && same());
        w.stop.store(false, Relaxed);
        put(&new(good), good, &w).unwrap();
        assert!(std::fs::read(&exe).unwrap() == good && !d.join(TMP).exists() && w.done.load(Relaxed) == good.len() as u64);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&exe).unwrap().permissions()) & 0o777, 0o755);
        #[cfg(windows)]
        assert_eq!(std::fs::read(old(&exe, 0)).unwrap(), b"viejo");
        let _ = std::fs::remove_dir_all(&d);
        assert!(install_at(&new(good), &w, &exe, &mut || panic!()).unwrap_err().contains("no se puede escribir en"));
    }

    #[test]
    fn esperar_a_otro() {
        let mut c = if cfg!(windows) { Command::new("ping") } else { Command::new("sleep") };
        let mut c = c.args(if cfg!(windows) { &["-n", "2", "127.0.0.1"][..] } else { &["1"] }).stdout(Stdio::null()).spawn().unwrap();
        let t = std::time::Instant::now();
        wait_for(c.id(), Duration::from_secs(15));
        assert!((700..6000).contains(&t.elapsed().as_millis()), "{:?}", t.elapsed());
        c.wait().unwrap();
        wait_for(c.id(), Duration::from_millis(300));
    }

    /// Contra GitHub de verdad: `cargo test -p platform github -- --ignored`.
    #[test]
    #[ignore]
    fn github() {
        let mut t = String::new();
        ask(LIST).unwrap().into_reader().read_to_string(&mut t).unwrap();
        println!("{t}");
        serde_json::from_str::<New>(&t).unwrap();
    }
}
