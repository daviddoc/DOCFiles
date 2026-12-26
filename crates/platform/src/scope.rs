//! Cada programa que se abre, en su propio grupo de systemd, como hacen los escritorios. Si no, el monitor del sistema le suma a DOCFiles
//! la memoria de todo lo que se ha abierto desde el.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use core_remote::bus::{Bus, Message, Value};

/// Lo que espera como mucho el programa a tener su grupo. Lo normal son unos milisegundos; si no hay systemd, se sigue sin el.
const WAIT: i32 = 600;

fn pipe() -> std::io::Result<(OwnedFd, OwnedFd)> {
    let mut p = [0; 2];
    // SAFETY: hay sitio para los dos, y si va bien son nuestros.
    unsafe {
        if libc::pipe2(p.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((OwnedFd::from_raw_fd(p[0]), OwnedFd::from_raw_fd(p[1])))
    }
}

/// Como `spawn`, en un grupo aparte con el nombre de `who`: el de su acceso directo, sin `.desktop`, o el del programa.
///
/// Entra en el grupo antes de empezar a ejecutarse: si se moviera despues, los procesos que ya hubiera abierto se quedarian aqui.
pub fn spawn(c: &mut Command, who: &str) -> std::io::Result<Child> {
    let (Ok((his, tell)), Ok((wait, go))) = (pipe(), pipe()) else { return c.spawn() };
    let who = who.to_string();
    std::thread::spawn(move || {
        let mut pid = [0; 4];
        // Si no llega a nacer, se acaba aqui.
        if File::from(his).read_exact(&mut pid).is_ok() {
            let _ = apart(u32::from_ne_bytes(pid), &who);
        }
        let _ = File::from(go).write_all(&[1]);
    });
    // SAFETY: entre `fork` y `exec` solo se llama a funciones del sistema que lo permiten, sin pedir memoria.
    unsafe {
        c.pre_exec(move || {
            let pid = libc::getpid().to_ne_bytes();
            if libc::write(tell.as_raw_fd(), pid.as_ptr().cast(), 4) == 4 {
                let mut p = libc::pollfd { fd: wait.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                libc::poll(&mut p, 1, WAIT);
            }
            Ok(())
        });
    }
    c.spawn()
}

/// Los signos que no pueden ir en el nombre, como los escribe systemd. El guion separa las partes. Entero no puede pasar de 255 letras, y cada
/// signo ocupa cuatro.
fn escape(s: &str) -> String {
    s.bytes().take(48).map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':') { (b as char).to_string() } else { format!("\\x{b:02x}") }).collect()
}

fn unit(who: &str, pid: u32) -> String {
    format!("app-docfiles-{}-{pid}.scope", escape(if who.is_empty() { "programa" } else { who }))
}

fn apart(pid: u32, who: &str) -> std::io::Result<()> {
    let name = unit(who, pid);
    let prop = |k: &str, v: Value| Value::Struct(vec![Value::Str(k.into()), Value::Any(Box::new(v))]);
    let props = vec![prop("PIDs", Value::Array("u".into(), vec![Value::U32(pid)])), prop("Slice", Value::Str("app.slice".into())), prop("CollectMode", Value::Str("inactive-or-failed".into()))];
    let body = vec![Value::Str(name.clone()), Value::Str("fail".into()), Value::Array("(sv)".into(), props), Value::Array("(sa(sv))".into(), Vec::new())];
    let mut m = Message::call("org.freedesktop.systemd1", "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager", "StartTransientUnit", body);
    // Que no lo arranque si no esta.
    m.flags = 2;
    Bus::session()?.ask(&m)?;
    // Contesta antes de hacerlo.
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(WAIT as u64) && !std::fs::read_to_string(format!("/proc/{pid}/cgroup"))?.contains(&name) {
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres() {
        assert_eq!(unit("org.kde.okular", 7), "app-docfiles-org.kde.okular-7.scope");
        assert_eq!(unit("mi-editor ñ", 7), "app-docfiles-mi\\x2deditor\\x20\\xc3\\xb1-7.scope");
        assert!(unit(&"ñ".repeat(300), u32::MAX).len() < 256 && unit("", 1).contains("programa"));
    }

    /// Con systemd o sin el, el programa se abre, y pronto; y si no existe, se dice igual.
    #[test]
    fn se_abre_siempre() {
        let t = Instant::now();
        let mut c = Command::new("sh");
        c.args(["-c", "exit 7"]);
        assert_eq!(spawn(&mut c, "sh").unwrap().wait().unwrap().code(), Some(7));
        assert!(t.elapsed() < Duration::from_secs(3));
        assert_eq!(spawn(&mut Command::new("/no/existe"), "x").unwrap_err().kind(), std::io::ErrorKind::NotFound);
    }

    /// Donde hay systemd: el programa y lo que el abra estan en el grupo nuevo desde el principio.
    #[test]
    fn en_su_grupo() {
        if std::env::var_os("DOCFILES_SYSTEMD").is_none() {
            return;
        }
        let mut c = Command::new("sh");
        c.args(["-c", "cat /proc/self/cgroup"]).stdout(std::process::Stdio::piped());
        let c = spawn(&mut c, "prueba-1").unwrap();
        let name = unit("prueba-1", c.id());
        let said = String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap();
        assert!(said.trim_end().ends_with(&format!("/app.slice/{name}")), "{said} no es {name}");
    }
}
