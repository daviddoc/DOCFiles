//! Una sola ventana: el que se abre despues le dice al que ya estaba lo que hay que enseñar, y termina.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Lo que se le pide a la ventana que ya esta abierta. Sin nada, que se ponga delante.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Call {
    pub open: Vec<PathBuf>,
    /// Enseñarlo elegido en su carpeta.
    pub show: Vec<PathBuf>,
    /// El permiso del escritorio para ponerse delante (Wayland).
    pub token: String,
}

const MOST: usize = 4 << 20;

#[cfg(unix)]
fn raw(p: &Path) -> Vec<u8> {
    std::os::unix::ffi::OsStrExt::as_bytes(p.as_os_str()).to_vec()
}
#[cfg(unix)]
fn cooked(b: Vec<u8>) -> PathBuf {
    std::ffi::OsString::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(b)).into()
}
#[cfg(windows)]
fn raw(p: &Path) -> Vec<u8> {
    std::os::windows::ffi::OsStrExt::encode_wide(p.as_os_str()).flat_map(u16::to_le_bytes).collect()
}
#[cfg(windows)]
fn cooked(b: Vec<u8>) -> PathBuf {
    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&w).into()
}

impl Call {
    fn pack(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |b: &[u8]| {
            out.extend((b.len() as u32).to_le_bytes());
            out.extend(b);
        };
        put(self.token.as_bytes());
        for v in [&self.open, &self.show] {
            put(&(v.len() as u32).to_le_bytes());
            v.iter().for_each(|p| put(&raw(p)));
        }
        out
    }
    fn unpack(b: &[u8]) -> Option<Self> {
        let mut at = 0;
        let mut get = || -> Option<Vec<u8>> {
            let n = u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize;
            let v = b.get(at + 4..(at + 4).checked_add(n)?)?.to_vec();
            at += 4 + n;
            Some(v)
        };
        let token = String::from_utf8(get()?).ok()?;
        let mut list = || -> Option<Vec<PathBuf>> { (0..u32::from_le_bytes(get()?.try_into().ok()?)).map(|_| get().map(cooked)).collect() };
        Some(Self { open: list()?, show: list()?, token })
    }
}

/// Manda la peticion y espera a que digan que ha llegado.
fn say(s: &mut (impl Read + Write), c: &Call) -> io::Result<()> {
    let b = c.pack();
    s.write_all(&[&(b.len() as u32).to_le_bytes()[..], &b].concat())?;
    s.flush()?;
    s.read_exact(&mut [0])
}
fn hear(s: &mut (impl Read + Write)) -> io::Result<Call> {
    let mut n = [0; 4];
    s.read_exact(&mut n)?;
    let n = u32::from_le_bytes(n) as usize;
    if n > MOST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut b = vec![0; n];
    s.read_exact(&mut b)?;
    let c = Call::unpack(&b).ok_or(io::ErrorKind::InvalidData)?;
    s.write_all(&[1])?;
    s.flush()?;
    Ok(c)
}

/// Cada configuracion tiene su ventana: una copia portable no se mezcla con otra.
fn name(dir: Option<&Path>) -> String {
    let d = dir.map(|d| d.canonicalize().unwrap_or_else(|_| d.into())).unwrap_or_default();
    let n = raw(&d).iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
    format!("docfiles-{n:016x}")
}

pub enum First {
    /// Ya habia una ventana, y lo ha recibido.
    Sent,
    /// Esta es la primera. Sin oyente, no se puede escuchar a las demas.
    Alone(Option<Ear>),
}

#[cfg(unix)]
mod sys {
    use super::*;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::time::Duration;

    pub struct Ear(UnixListener, #[allow(dead_code)] std::fs::File);

    /// Solo en la carpeta de la sesion, que no puede abrir nadie mas.
    fn place(dir: Option<&Path>) -> Option<PathBuf> {
        let d = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute() && p.is_dir())?;
        Some(d.join(name(dir)))
    }

    pub fn send(dir: Option<&Path>, c: &Call) -> io::Result<()> {
        let mut s = UnixStream::connect(place(dir).ok_or(io::ErrorKind::NotFound)?)?;
        s.set_read_timeout(Some(Duration::from_secs(3)))?;
        s.set_write_timeout(Some(Duration::from_secs(3)))?;
        say(&mut s, c)
    }
    /// Si hay una ventana escuchando. No se le pide nada.
    pub fn alive(dir: Option<&Path>) -> bool {
        place(dir).is_some_and(|p| UnixStream::connect(p).is_ok())
    }
    pub fn listen(dir: Option<&Path>) -> Option<Ear> {
        use std::os::fd::AsRawFd;
        let p = place(dir)?;
        // El candado es de quien escucha mientras viva, aunque acabe mal: asi se sabe si lo que queda en el disco es de alguien.
        let lock = std::fs::File::create(p.with_extension("lock")).ok()?;
        // SAFETY: un descriptor abierto.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return None;
        }
        let _ = std::fs::remove_file(&p);
        Some(Ear(UnixListener::bind(&p).ok()?, lock))
    }
    impl Ear {
        pub fn run(self, mut f: impl FnMut(Call) + Send + 'static) {
            std::thread::spawn(move || {
                for s in self.0.incoming() {
                    let Ok(mut s) = s else { continue };
                    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
                    if let Ok(c) = hear(&mut s) {
                        f(c);
                    }
                }
            });
        }
    }
}

#[cfg(windows)]
mod sys {
    use super::*;
    use std::os::windows::io::FromRawHandle;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{FlushFileBuffers, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE};
    use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

    pub struct Ear(HANDLE);
    // SAFETY: un HANDLE vale en cualquier hilo.
    unsafe impl Send for Ear {}

    fn place(dir: Option<&Path>) -> String {
        format!(r"\\.\pipe\{}", name(dir))
    }
    pub fn send(dir: Option<&Path>, c: &Call) -> io::Result<()> {
        const BUSY: i32 = 231;
        let mut tries = 0;
        let mut s = loop {
            match std::fs::OpenOptions::new().read(true).write(true).open(place(dir)) {
                Err(e) if e.raw_os_error() == Some(BUSY) && tries < 60 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                r => break r?,
            }
        };
        // El que se acaba de abrir es el que tiene derecho a ponerse delante: se lo cede.
        // SAFETY: solo lleva un numero.
        unsafe {
            let _ = AllowSetForegroundWindow(u32::MAX);
        }
        say(&mut s, c)
    }
    pub fn listen(dir: Option<&Path>) -> Option<Ear> {
        // SAFETY: el nombre vive durante la llamada.
        let h = unsafe { CreateNamedPipeW(&HSTRING::from(place(dir)), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS, 1, 65536, 65536, 0, None) };
        (h != INVALID_HANDLE_VALUE).then_some(Ear(h))
    }
    impl Ear {
        pub fn run(self, mut f: impl FnMut(Call) + Send + 'static) {
            std::thread::spawn(move || {
                let ear = self;
                // No se cierra nunca: vive lo que el programa.
                // SAFETY: es nuestro y esta abierto.
                let mut s = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_handle(ear.0 .0) });
                loop {
                    // SAFETY: el mismo HANDLE.
                    let on = unsafe { ConnectNamedPipe(ear.0, None) };
                    if on.is_err_and(|e| e.code() != ERROR_PIPE_CONNECTED.to_hresult()) {
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        continue;
                    }
                    if let Ok(c) = hear(&mut *s) {
                        f(c);
                    }
                    unsafe {
                        let _ = FlushFileBuffers(ear.0);
                        let _ = DisconnectNamedPipe(ear.0);
                    }
                }
            });
        }
    }
}
pub use sys::{send, Ear};
#[cfg(unix)]
pub use sys::alive;

pub fn first(dir: Option<&Path>, c: &Call) -> First {
    for _ in 0..3 {
        if send(dir, c).is_ok() {
            return First::Sent;
        }
        if let Some(e) = sys::listen(dir) {
            return First::Alone(Some(e));
        }
        // Otro esta empezando a escuchar justo ahora.
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    First::Alone(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn de_una_ventana_a_otra() {
        let d = std::env::temp_dir().join(format!("uno-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        #[cfg(unix)]
        std::env::set_var("XDG_RUNTIME_DIR", &d);
        let c = Call { open: vec!["/a b/ñ".into(), "smb://nas/x".into()], show: vec!["/c".into()], token: "t".into() };
        let b = c.pack();
        assert_eq!(Call::unpack(&b), Some(c.clone()));
        assert!((0..b.len()).all(|n| Call::unpack(&b[..n]).is_none()));
        let First::Alone(Some(e)) = first(Some(&d), &c) else { panic!("no es la primera") };
        let (tx, rx) = std::sync::mpsc::channel();
        e.run(move |c| tx.send(c).unwrap());
        for _ in 0..3 {
            assert!(matches!(first(Some(&d), &c), First::Sent));
            assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), c);
        }
        let _ = std::fs::remove_dir_all(d);
    }
}
