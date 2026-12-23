//! Comprobar una copia: leerla de vuelta y comparar su huella BLAKE3 con la del original.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;

use blake3::{Hash, Hasher};

use crate::Progress;

const PART: usize = 1 << 20;
/// Leer sin pasar por la memoria del sistema exige trozos y direcciones redondos.
const ROUND: usize = 4096;

/// La huella de un archivo. `fresh`: tal como ha quedado guardado, no como lo recuerda el sistema.
pub fn digest(f: &Path, fresh: bool, p: &Progress) -> io::Result<Hash> {
    let mut h = Hasher::new();
    let mut add = |b: &[u8]| {
        p.check()?;
        h.update(b);
        p.done.fetch_add(b.len() as u64, Relaxed);
        Ok(())
    };
    if core_remote::is_remote(f) {
        core_remote::get(f, 0, &mut add)?;
        return Ok(h.finalize());
    }
    let mut r = if fresh { uncached(f)? } else { File::open(f)? };
    let mut b = vec![0; PART + ROUND];
    let skip = b.as_ptr().align_offset(ROUND);
    loop {
        let n = r.read(&mut b[skip..skip + PART])?;
        if n == 0 {
            return Ok(h.finalize());
        }
        add(&b[skip..skip + n])?;
    }
}

#[cfg(unix)]
fn uncached(f: &Path) -> io::Result<File> {
    let r = File::open(f)?;
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        r.sync_data()?;
        // SAFETY: descriptor abierto; solo es un consejo.
        unsafe { libc::posix_fadvise(r.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    }
    Ok(r)
}
#[cfg(windows)]
fn uncached(f: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const NO_BUFFERING: u32 = 0x2000_0000;
    if let Ok(w) = File::options().write(true).open(f) {
        let _ = w.sync_data();
    }
    File::options().read(true).custom_flags(NO_BUFFERING).open(f).or_else(|_| File::open(f))
}

/// Compara `copy` con `want`, la huella de lo que se leyo al copiar, o con la del propio `src`.
pub fn same(src: &Path, want: Option<Hash>, copy: &Path, size: u64, p: &Progress) -> io::Result<()> {
    p.total.fetch_add(size * if want.is_some() { 1 } else { 2 }, Relaxed);
    let want = match want {
        Some(h) => h,
        None => digest(src, false, p)?,
    };
    if digest(copy, true, p)? != want {
        return Err(io::Error::other("la copia no es igual que el original, y se ha descartado"));
    }
    p.checked.fetch_add(1, Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detecta_un_solo_bit() {
        let d = std::env::temp_dir().join(format!("check-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("a"), d.join("b"));
        for n in [0, 1, ROUND, PART + 7, 3 * PART] {
            let mut v: Vec<u8> = (0..n).map(|i| (i * 7 >> 3) as u8).collect();
            std::fs::write(&a, &v).unwrap();
            std::fs::write(&b, &v).unwrap();
            let p = Progress::default();
            same(&a, None, &b, n as u64, &p).unwrap();
            same(&a, Some(blake3::hash(&v)), &b, n as u64, &p).unwrap();
            assert_eq!((p.done.load(Relaxed), p.checked.load(Relaxed)), (p.total.load(Relaxed), 2));
            if let Some(x) = v.last_mut() {
                *x ^= 1;
                std::fs::write(&b, &v).unwrap();
                assert!(same(&a, None, &b, n as u64, &p).is_err());
            }
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
