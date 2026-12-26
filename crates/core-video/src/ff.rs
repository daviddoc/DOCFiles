//! Con FFmpeg como programa aparte: un proceso da la imagen y otro el sonido, y se leen a medida que hacen falta. Si nadie lee, esperan.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

use crate::{Frame, Info, Pictures, Size, Sounds, RATE};

struct Run {
    child: Child,
    out: BufReader<ChildStdout>,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    c
}

fn start(exe: &Path, before: &[&str], path: &Path, at: f64, after: &[&str]) -> Result<Run, String> {
    let mut c = command(exe);
    c.args(["-hide_banner", "-loglevel", "error", "-nostdin"]).args(before).args(["-protocol_whitelist", allowed(path), "-ss", &format!("{at:.3}"), "-i"]);
    let mut child = c.arg(name(path)).args(after).arg("-").stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("No se puede usar FFmpeg: {e}"))?;
    let out = child.stdout.take().ok_or("No se puede usar FFmpeg")?;
    Ok(Run { child, out: BufReader::with_capacity(1 << 18, out) })
}

/// Lo de un servidor, que nos llega por una direccion de este mismo equipo.
fn web(p: &Path) -> bool {
    p.to_str().is_some_and(|s| s.starts_with("http://127.0.0.1:"))
}

/// Un archivo puede llevar dentro direcciones de otros: solo se deja leer lo que haga falta.
pub fn allowed(p: &Path) -> &'static str {
    if web(p) { "http,tcp" } else { "file" }
}

/// Con `file:` delante, un nombre raro no se toma por una opcion ni por una direccion.
pub fn name(p: &Path) -> OsString {
    if web(p) {
        return p.into();
    }
    let mut s = OsString::from("file:");
    s.push(p);
    s
}

pub fn info(exe: &Path, path: &Path) -> Result<Info, String> {
    let out = command(exe).args(["-hide_banner", "-nostdin", "-protocol_whitelist", allowed(path), "-i"]).arg(name(path)).stdout(Stdio::null()).stderr(Stdio::piped()).output().map_err(|e| format!("No se puede usar FFmpeg: {e}"))?;
    parse(&String::from_utf8_lossy(&out.stderr)).ok_or_else(|| "No se puede reproducir: está dañado o no se conoce el formato".into())
}

/// Para leerlo: medidas, ritmo y formatos.
pub fn facts(exe: &Path, path: &Path) -> Option<Vec<(&'static str, String)>> {
    let out = command(exe).args(["-hide_banner", "-nostdin", "-protocol_whitelist", allowed(path), "-i"]).arg(name(path)).stdout(Stdio::null()).stderr(Stdio::piped()).output().ok()?;
    Some(tell(&String::from_utf8_lossy(&out.stderr)))
}

pub fn tell(said: &str) -> Vec<(&'static str, String)> {
    let mut v = Vec::new();
    let codec = |s: &str| s.split([' ', ',']).next().unwrap_or("").to_uppercase();
    for l in said.lines().map(str::trim) {
        if let Some(b) = l.strip_prefix("Duration: ").and_then(|d| d.split_once("bitrate: ")).filter(|b| b.1 != "N/A") {
            v.push(("Caudal", b.1.to_string()));
        } else if let Some((_, s)) = l.split_once(" Video: ").filter(|_| l.starts_with("Stream #") && !l.contains("(attached pic)")) {
            let size = s.split([' ', ',']).find(|w| w.split_once('x').is_some_and(|(a, b)| a.len() > 1 && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit())));
            v.extend(size.map(|w| ("Medidas", w.replace('x', " × "))));
            v.push(("Vídeo", codec(s)));
            v.extend(s.split(", ").find_map(|p| p.strip_suffix(" fps")).map(|n| ("Imágenes por segundo", n.replace('.', ","))));
        } else if let Some((_, s)) = l.split_once(" Audio: ").filter(|_| l.starts_with("Stream #")) {
            let more: Vec<String> = s.split(", ").skip(1).take(2).map(|t| t.replace("stereo", "estéreo")).collect();
            v.push(("Sonido", format!("{}   {}", codec(s), more.join("   "))));
        }
    }
    v
}

fn parse(said: &str) -> Option<Info> {
    let mut i = Info::default();
    let mut any = false;
    for l in said.lines().map(str::trim) {
        if let Some(d) = l.strip_prefix("Duration: ") {
            any = true;
            let mut s = 0.0;
            i.secs = d.split(',').next()?.split(':').try_for_each(|n| n.trim().parse::<f64>().map(|n| s = s * 60.0 + n)).is_ok().then_some(s);
        } else if l.starts_with("Stream #") {
            // La caratula de una cancion no es un video.
            i.video |= l.contains(" Video: ") && !l.contains("(attached pic)");
            i.audio |= l.contains(" Audio: ");
        }
    }
    any.then_some(i)
}

pub struct Movie {
    exe: PathBuf,
    path: PathBuf,
    run: Option<Run>,
    from: f64,
    n: u64,
    /// Con ayuda de la tarjeta grafica. Si asi no sale nada, sin ella.
    help: bool,
    /// Sin limite de hilos. Cada uno guarda sus imagenes: con uno por nucleo, un 4K llega a 600 MB.
    free: bool,
    max: Size,
}

const FPS: f64 = 30.0;
const THREADS: &str = "4";

impl Movie {
    pub fn new(exe: &Path, path: &Path, max: Size) -> Self {
        Self { exe: exe.into(), path: path.into(), run: None, from: 0.0, n: 0, help: true, free: false, max }
    }
    fn go(&mut self) -> Result<(), String> {
        // A ritmo fijo, el numero de fotograma dice su hora. Las medidas las dice cada uno, ya girado si el movil lo grabo de lado.
        let (w, h) = self.max;
        let vf = format!("fps={FPS},scale=w='min({w},iw)':h='min({h},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2:flags=bilinear");
        let mut help: Vec<&str> = if self.help { vec!["-hwaccel", "auto"] } else { Vec::new() };
        if !self.free {
            help.extend(["-threads", THREADS]);
        }
        self.n = 0;
        self.run = Some(start(&self.exe, &help, &self.path, self.from, &["-map", "0:V:0", "-an", "-sn", "-vf", &vf, "-pix_fmt", "rgba", "-c:v", "pam", "-f", "image2pipe"])?);
        Ok(())
    }
}

/// Lee un fotograma en formato PAM.
fn pam(r: &mut impl BufRead) -> Option<([usize; 2], Vec<u8>)> {
    let (mut w, mut h) = (0usize, 0usize);
    let mut l = String::new();
    loop {
        l.clear();
        if r.by_ref().take(100).read_line(&mut l).ok()? == 0 {
            return None;
        }
        match l.trim_end().split_once(' ') {
            Some(("WIDTH", n)) => w = n.parse().ok()?,
            Some(("HEIGHT", n)) => h = n.parse().ok()?,
            None if l.starts_with("ENDHDR") => break,
            _ => {}
        }
    }
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    let mut b = vec![0; w * h * 4];
    r.read_exact(&mut b).ok()?;
    Some(([w, h], b))
}

impl Pictures for Movie {
    fn hurry(&mut self) -> bool {
        !std::mem::replace(&mut self.free, true)
    }
    fn rest(&mut self) -> bool {
        self.run.take().is_some()
    }
    fn seek(&mut self, at: f64, max: Size) -> Result<(), String> {
        (self.from, self.max) = (at, max);
        self.run = None;
        self.go()
    }
    fn next(&mut self) -> Result<Option<Frame>, String> {
        if self.run.is_none() {
            self.go()?;
        }
        loop {
            let got = pam(&mut self.run.as_mut().unwrap().out);
            if got.is_none() && self.n == 0 && std::mem::take(&mut self.help) {
                self.go()?;
                continue;
            }
            if got.is_none() {
                self.run = None;
            }
            let at = self.from + self.n as f64 / FPS;
            self.n += 1;
            return Ok(got.map(|(size, rgba)| Frame { at, size, rgba }));
        }
    }
}

pub struct Track {
    exe: PathBuf,
    path: PathBuf,
    run: Option<Run>,
    from: f64,
}

impl Track {
    pub fn new(exe: &Path, path: &Path) -> Self {
        Self { exe: exe.into(), path: path.into(), run: None, from: 0.0 }
    }
}

impl Sounds for Track {
    fn rest(&mut self) -> bool {
        self.run.take().is_some()
    }
    fn seek(&mut self, at: f64) -> Result<(), String> {
        self.from = at;
        self.run = None;
        Ok(())
    }
    fn next(&mut self, out: &mut Vec<i16>) -> Result<(), String> {
        if self.run.is_none() {
            // Si el sonido empieza mas tarde que la imagen, el hueco se rellena con silencio.
            self.run = Some(start(&self.exe, &[], &self.path, self.from, &["-map", "0:a:0", "-vn", "-sn", "-af", "aresample=async=1:first_pts=0", "-ac", "2", "-ar", &RATE.to_string(), "-f", "s16le"])?);
        }
        let mut b = Vec::with_capacity(RATE as usize / 25 * 4);
        self.run.as_mut().unwrap().out.by_ref().take(RATE as u64 / 25 * 4).read_to_end(&mut b).map_err(|e| e.to_string())?;
        if b.is_empty() {
            self.run = None;
        }
        out.clear();
        out.extend(b.chunks_exact(4).flat_map(|f| [i16::from_le_bytes([f[0], f[1]]), i16::from_le_bytes([f[2], f[3]])]));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_que_dice_ffmpeg() {
        let s = "Input #0, mov, from 'x':\n  Duration: 01:02:03.50, start: 0.000000, bitrate: 1 kb/s\n  Stream #0:0[0x1](und): Video: h264 (High), yuv420p, 1920x1080\n  Stream #0:1(und): Audio: aac (LC), 48000 Hz, stereo\nAt least one output file must be specified\n";
        assert_eq!(parse(s), Some(Info { secs: Some(3723.5), video: true, audio: true }));
        let s = "  Duration: N/A, start: 0\n  Stream #0:0: Audio: mp3\n  Stream #0:1: Video: png, rgb24, 500x500 (attached pic)\n";
        assert_eq!(parse(s), Some(Info { secs: None, video: false, audio: true }));
        assert_eq!(parse("x: Invalid data found when processing input\n"), None);
    }
    #[test]
    fn un_fotograma() {
        let mut d = b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n".to_vec();
        d.extend([1, 2, 3, 255, 4, 5, 6, 255]);
        let mut r = &d[..];
        assert_eq!(pam(&mut r).unwrap(), ([2, 1], vec![1, 2, 3, 255, 4, 5, 6, 255]));
        assert!(pam(&mut r).is_none());
        assert!(pam(&mut &d[..d.len() - 1]).is_none());
    }
}
