//! Actualizaciones, como en DOClipboard. Cada version tiene su release en GitHub, con sus notas, el ejecutable de cada sistema y un `.json`
//! que dice cual es. Aqui se mira si la ultima es mas nueva que esta y, solo si se pide, se descarga, se comprueba y se pone en lugar del
//! ejecutable. No se toca nada mas.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

const API: &str = "https://api.github.com/repos/daviddoc/DOCFiles/releases/latest";
/// Donde estan todas las versiones, para verlas en el navegador.
pub const PAGE: &str = "https://github.com/daviddoc/DOCFiles/releases";
const SYSTEM: (&str, &str, &str) = if cfg!(windows) { ("windows", "x64", ".exe") } else { ("linux", "x86_64", "") };
/// Donde se escribe mientras llega, junto al ejecutable: asi ponerlo en su sitio es solo cambiarle el nombre.
const TMP: &str = ".DOCFiles.nuevo";
/// El nuevo espera a que acabe este proceso.
pub const WAIT: &str = "--esperar";
const MOST: u64 = 200 << 20;
/// Lo que se lee como mucho de la respuesta de GitHub, y de las notas.
const TEXT: u64 = 512 << 10;
const NOTES: usize = 8000;

/// Lo que contesta GitHub de una release.
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    published_at: Option<String>,
    html_url: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
}

/// El `.json` de este sistema. Lo escribe `scripts/publicar.py`.
#[derive(Deserialize)]
struct Manifest {
    version: String,
    plataforma: String,
    arquitectura: String,
    archivo: String,
    tamano: u64,
    sha256: String,
    tag: String,
}

/// Una version mas nueva que esta, ya comprobada.
#[derive(Clone, Debug, PartialEq)]
pub struct New {
    pub version: String,
    /// `2026-12-26T19:33:37Z`, o vacia.
    pub date: String,
    pub notes: String,
    pub size: u64,
    /// Su pagina en GitHub.
    pub page: String,
    sha256: String,
    url: String,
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

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Que version es esta, para enseñarla. El commit es el de lo que se compila: GITHUB_SHA, al publicar, es el de antes de subir la version.
pub fn text() -> String {
    let v = VERSION;
    match (build(), option_env!("DOC_COMMIT")) {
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

/// Donde se pregunta, y como empiezan las direcciones de los archivos de una version. Solo el ejecutable de las pruebas admite otro sitio.
fn place(tag: &str) -> (String, String, bool) {
    #[cfg(feature = "pega")]
    if let Ok(b) = std::env::var("DOCFILES_PUBLICADO") {
        return (format!("{b}latest.json"), format!("{b}{tag}/"), false);
    }
    (API.into(), format!("{PAGE}/download/{tag}/"), true)
}

// Lo que falta en `ring` es resistir a los ordenadores cuanticos del futuro. Aqui no viaja ningun secreto, y la otra opcion es una segunda
// libreria de cifrado entera.
#[allow(deprecated)]
fn ask(url: &str) -> Result<ureq::Body, String> {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).unversioned_rustls_crypto_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider())).build();
    let conf = ureq::Agent::config_builder().https_only(place("").2).tls_config(tls).timeout_connect(Some(Duration::from_secs(10))).timeout_recv_response(Some(Duration::from_secs(20))).timeout_recv_body(Some(Duration::from_secs(1800))).user_agent(concat!("DOCFiles/", env!("CARGO_PKG_VERSION"))).build();
    // Un cache por el camino daria la de antes.
    match ureq::Agent::new_with_config(conf).get(url).header("Cache-Control", "no-cache").call() {
        Ok(r) => Ok(r.into_body()),
        Err(ureq::Error::StatusCode(404)) => Err("en GitHub no hay ninguna versión publicada".into()),
        // Sin identificarse, GitHub contesta unas sesenta veces por hora a cada conexion.
        Err(ureq::Error::StatusCode(403 | 429)) => Err("GitHub ha contestado demasiadas veces a esta conexión. Prueba dentro de una hora".into()),
        Err(ureq::Error::StatusCode(n)) => Err(format!("GitHub ha contestado con un error {n}")),
        Err(_) => Err("no se ha podido conectar con GitHub".into()),
    }
}

fn read<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, String> {
    let mut b = Vec::new();
    ask(url)?.into_reader().take(TEXT).read_to_end(&mut b).map_err(|_| "se ha cortado la conexión con GitHub")?;
    serde_json::from_slice(&b).map_err(|_| "lo que ha llegado de GitHub no se entiende".into())
}

/// La ultima publicada, si es mas nueva que esta.
pub fn check() -> Result<Option<New>, String> {
    if build().is_none() {
        return Ok(None);
    }
    let rel: Release = read(&place("").0)?;
    let base = place(&rel.tag_name).1;
    let Some(v) = newer(&rel, VERSION) else { return Ok(None) };
    let list = manifest(&rel, &base)?;
    accept(&rel, &v, read(list)?, &base).map(Some)
}

/// Su version, si es de las que se ofrecen y va detras de la nuestra.
fn newer(rel: &Release, mine: &str) -> Option<Version> {
    let v = Version::parse(rel.tag_name.strip_prefix('v')?).ok()?;
    (!rel.draft && !rel.prerelease && v.pre.is_empty() && v > Version::parse(mine).ok()?).then_some(v)
}

fn asset<'a>(rel: &'a Release, name: &str, base: &str) -> Result<&'a Asset, String> {
    let a = rel.assets.iter().find(|a| a.name == name).ok_or(format!("la versión {} no trae {name}", rel.tag_name))?;
    if a.browser_download_url != format!("{base}{name}") { Err(format!("la dirección de {name} no es la que debería")) } else { Ok(a) }
}

fn manifest<'a>(rel: &'a Release, base: &str) -> Result<&'a str, String> {
    let (system, arch, _) = SYSTEM;
    asset(rel, &format!("DOCFiles-{system}-{arch}.json"), base).map(|a| a.browser_download_url.as_str())
}

/// Solo vale si todo cuadra: la version, el sistema, el archivo y lo que mide.
fn accept(rel: &Release, v: &Version, m: Manifest, base: &str) -> Result<New, String> {
    let (system, arch, ext) = SYSTEM;
    if m.tag != rel.tag_name || m.version != v.to_string() {
        return Err(format!("los datos no son los de la versión {v}"));
    }
    if m.plataforma != system || m.arquitectura != arch {
        return Err("los datos son de otro sistema".into());
    }
    if m.archivo != format!("DOCFiles-{v}-{system}-{arch}{ext}") {
        return Err("el archivo no se llama como debería".into());
    }
    let a = asset(rel, &m.archivo, base)?;
    if a.size != m.tamano || m.tamano == 0 || m.tamano > MOST {
        return Err("el tamaño del archivo no es el que dice la versión".into());
    }
    if m.sha256.len() != 64 || !m.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("falta la suma para comprobar la descarga".into());
    }
    Ok(New {
        version: m.version,
        date: rel.published_at.clone().unwrap_or_default(),
        notes: rel.body.as_deref().unwrap_or_default().chars().take(NOTES).collect(),
        size: m.tamano,
        page: if rel.html_url.starts_with(PAGE) { rel.html_url.clone() } else { PAGE.into() },
        sha256: m.sha256,
        url: a.browser_download_url.clone(),
    })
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
        if done > n.size {
            return Err("la descarga no es la publicada: ocupa más de lo que dice GitHub".into());
        }
        h.update(&b[..k]);
        to.write_all(&b[..k]).map_err(|e| format!("no se puede escribir la descarga: {e}"))?;
        w.done.store(done, Relaxed);
    }
    if done != n.size {
        return Err(format!("la descarga ha llegado incompleta ({done} de {} bytes)", n.size));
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
    install_at(n, w, &exe, &mut || ask(&n.url).map(|b| Box::new(b.into_reader()) as Box<dyn Read>))?;
    Ok(exe)
}
fn install_at(n: &New, w: &Way, exe: &Path, open: &mut dyn FnMut() -> Result<Box<dyn Read>, String>) -> Result<(), String> {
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
        New { version: "9.0.0".into(), date: String::new(), notes: String::new(), size: b.len() as u64, page: PAGE.into(), sha256: Sha256::digest(b).iter().map(|b| format!("{b:02X}")).collect(), url: String::new() }
    }

    fn sample(tag: &str) -> (Release, serde_json::Value) {
        let (s, a, e) = SYSTEM;
        let v = &tag[1..];
        let (file, list, base) = (format!("DOCFiles-{v}-{s}-{a}{e}"), format!("DOCFiles-{s}-{a}.json"), format!("{PAGE}/download/{tag}/"));
        let one = |n: &str, size: u64| serde_json::json!({ "name": n, "size": size, "browser_download_url": format!("{base}{n}"), "id": 1 });
        let rel = serde_json::json!({ "tag_name": tag, "draft": false, "prerelease": false, "body": "### Mejoras\n\n- Una", "published_at": "2026-12-26T19:33:37Z", "html_url": format!("{PAGE}/tag/{tag}"), "assets": [one(&file, 10), one(&list, 400), one("otro.zip", 1)] });
        let m = serde_json::json!({ "version": v, "compilacion": 3, "commit": "d37286a", "fecha": "", "plataforma": s, "arquitectura": a, "canal": "estable", "archivo": file, "tamano": 10, "sha256": "a".repeat(64), "tag": tag });
        (serde_json::from_value(rel).unwrap(), m)
    }
    fn go(rel: &Release, m: serde_json::Value) -> Result<New, String> {
        let base = format!("{PAGE}/download/{}/", rel.tag_name);
        manifest(rel, &base)?;
        accept(rel, &Version::parse(&rel.tag_name[1..]).unwrap(), serde_json::from_value(m).unwrap(), &base)
    }

    #[test]
    fn cual_es_mas_nueva() {
        let is = |tag: &str, mine: &str| newer(&Release { tag_name: tag.into(), ..sample("v1.0.0").0 }, mine).is_some();
        assert!(is("v0.16.1", "0.16.0") && is("v0.17.0", "0.16.9") && is("v1.0.0", "0.99.0") && is("v0.16.10", "0.16.9") && is("v0.16.0", "0.16.0-beta.1"));
        // Igual, anterior, de prueba, o algo que no es una version: la «ultima» de antes.
        assert!(!is("v0.16.0", "0.16.0") && !is("v0.15.9", "0.16.0") && !is("v0.17.0-beta.1", "0.16.0") && !is("ultima", "0.16.0") && !is("0.17.0", "0.16.0") && !is("v0.17", "0.16.0"));
        assert!(newer(&Release { draft: true, ..sample("v9.0.0").0 }, "0.16.0").is_none() && newer(&Release { prerelease: true, ..sample("v9.0.0").0 }, "0.16.0").is_none());
    }

    #[test]
    fn solo_si_todo_cuadra() {
        let (rel, m) = sample("v9.0.0");
        let n = go(&rel, m.clone()).unwrap();
        assert!(n.version == "9.0.0" && n.size == 10 && n.notes.contains("Una") && n.url.starts_with(PAGE) && n.page.ends_with("v9.0.0"));
        for (k, v) in [("tag", "v9.0.1"), ("version", "9.0.1"), ("plataforma", "android"), ("arquitectura", "arm64"), ("archivo", "otro.zip"), ("archivo", "../DOCFiles"), ("sha256", "abc"), ("sha256", &"z".repeat(64))] {
            let mut m = m.clone();
            m[k] = v.into();
            assert!(go(&rel, m).is_err(), "{k} {v}");
        }
        for size in [0, 11] {
            let mut m = m.clone();
            m["tamano"] = size.into();
            assert!(go(&rel, m).is_err());
        }
        // Un archivo en otro sitio, o que no esta.
        for i in [0, 1] {
            let (mut rel, m) = sample("v9.0.0");
            rel.assets[i].browser_download_url = format!("https://github.com/otro/DOCFiles/releases/download/v9.0.0/{}", rel.assets[i].name);
            assert!(go(&rel, m.clone()).is_err());
            rel.assets.remove(i);
            assert!(go(&rel, m).is_err());
        }
        let (mut rel, m) = sample("v9.0.0");
        (rel.body, rel.html_url) = (Some("ñ".repeat(NOTES + 5)), "https://otro.sitio/".into());
        let n = go(&rel, m).unwrap();
        assert!(n.notes.chars().count() == NOTES && n.page == PAGE);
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
        let r: Release = read(API).unwrap();
        println!("{} {:?}", r.tag_name, newer(&r, "0.0.1").map(|v| accept(&r, &v, read(manifest(&r, &place(&r.tag_name).1).unwrap()).unwrap(), &place(&r.tag_name).1)));
    }
}
