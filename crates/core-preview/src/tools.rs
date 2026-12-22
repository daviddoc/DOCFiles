//! Programas de fuera, si estan: Poppler para los PDF y FFmpeg para los videos. Se buscan en una carpeta `tools` junto al programa o
//! junto a la configuracion, y despues en el sistema.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub fn find(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let own = dirs.iter().flat_map(|d| [d.join("tools"), d.join("tools/bin")]);
    own.chain(std::env::split_paths(&path).filter(|p| p.is_absolute())).map(|d| d.join(&file)).find(|f| f.is_file())
}

/// Lo ejecuta sin ventana y devuelve lo que escribe y lo que dice. Se corta si deja de hacer falta o tarda demasiado.
pub fn run(exe: &Path, args: &[&std::ffi::OsStr], old: &dyn Fn() -> bool) -> io::Result<(Vec<u8>, String)> {
    let mut c = Command::new(exe);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let mut p = c.spawn()?;
    let read = |r: Option<Box<dyn Read + Send>>, max: u64| {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            if let Some(r) = r {
                let _ = r.take(max).read_to_end(&mut b);
            }
            b
        })
    };
    let out = read(p.stdout.take().map(|r| Box::new(r) as _), 64 << 20);
    let err = read(p.stderr.take().map(|r| Box::new(r) as _), 1 << 20);
    let t = Instant::now();
    let ok = loop {
        if p.try_wait()?.is_some() {
            break Ok(());
        }
        if old() {
            break Err("cancelado");
        }
        if t.elapsed() > Duration::from_secs(20) {
            break Err("tarda demasiado");
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    if let Err(e) = ok {
        let _ = p.kill();
        let _ = p.wait();
        return Err(io::Error::other(e));
    }
    Ok((out.join().unwrap_or_default(), String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned()))
}
