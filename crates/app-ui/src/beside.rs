//! Los textos que acompañan al ejecutable en su carpeta: la ayuda para el navegador y las licencias. Al actualizar solo se cambia el
//! ejecutable, asi que los pone al dia el nuevo, que los lleva dentro.

use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

use base64::Engine;

/// `docs/ayuda.html`, sin las capturas: ya estan en `help.rs`.
const PAGE_Z: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pagina"));

fn page() -> String {
    let mut s = String::new();
    let _ = flate2::read::DeflateDecoder::new(PAGE_Z).read_to_string(&mut s);
    for (n, b) in crate::help::SHOTS {
        s = s.replace(&format!("%captura:{n}%"), &base64::engine::general_purpose::STANDARD.encode(b));
    }
    s
}

/// Solo la ventana principal, y sin hacerla esperar.
pub fn refresh() {
    std::thread::spawn(|| {
        let Ok(exe) = platform::update::exe() else { return };
        let (Some(d), Ok(when)) = (exe.parent(), exe.metadata().and_then(|m| m.modified())) else { return };
        let _ = put(&d.join("ayuda.html"), when, "<title>Ayuda de DOCFiles</title>", page);
        let _ = put(&d.join("LICENCIAS.txt"), when, "DOCFiles es software libre", crate::about::text);
    });
}

/// Cambia `f` si ya existe, es nuestro (lleva `mark` al principio) y es anterior al ejecutable. Si alguien lo quito, no vuelve.
fn put(f: &Path, exe: SystemTime, mark: &str, text: fn() -> String) -> std::io::Result<()> {
    let m = f.symlink_metadata()?;
    if !m.is_file() || m.modified()? >= exe {
        return Ok(());
    }
    let old = std::fs::read(f)?;
    if !String::from_utf8_lossy(&old[..old.len().min(1000)]).contains(mark) {
        return Ok(());
    }
    let new = text();
    // Con la fecha de hoy no se vuelve a mirar hasta la proxima version.
    if old == new.as_bytes() {
        return std::fs::File::options().write(true).open(f)?.set_modified(SystemTime::now().max(exe));
    }
    let mut tmp = f.as_os_str().to_owned();
    tmp.push(".nuevo");
    std::fs::write(&tmp, new).and_then(|()| std::fs::rename(&tmp, f)).inspect_err(|_| drop(std::fs::remove_file(&tmp)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn la_pagina_sale_entera() {
        let lf = |s: String| s.replace("\r\n", "\n");
        assert_eq!(lf(page()), lf(std::fs::read_to_string("../../docs/ayuda.html").unwrap()));
    }

    #[test]
    fn solo_lo_nuestro_y_viejo() {
        let d = std::env::temp_dir().join(format!("docfiles-junto-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("ayuda.html");
        let (later, before) = (SystemTime::now() + Duration::from_secs(60), SystemTime::now() - Duration::from_secs(60));
        let go = |when| put(&f, when, "MARCA", || "MARCA nueva".into());
        let is = |t: &str| std::fs::read_to_string(&f).unwrap() == t;
        // Si no esta, no se pone.
        assert!(go(later).is_err() && !f.exists());
        std::fs::write(&f, "la de otro").unwrap();
        go(later).unwrap();
        assert!(is("la de otro"));
        std::fs::write(&f, "MARCA vieja").unwrap();
        go(before).unwrap();
        assert!(is("MARCA vieja"));
        go(later).unwrap();
        assert!(is("MARCA nueva") && std::fs::read_dir(&d).unwrap().count() == 1);
        // Si ya es la buena, solo la fecha.
        go(later).unwrap();
        assert!(is("MARCA nueva") && f.metadata().unwrap().modified().unwrap() >= later);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
