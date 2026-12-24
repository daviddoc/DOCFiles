//! Reproductor de audio: descodifica con Symphonia y suena por ALSA (que en un escritorio de hoy es PipeWire) o por Windows.

#[cfg(target_os = "linux")]
#[path = "alsa.rs"]
pub mod out;
#[cfg(windows)]
#[path = "waveout.rs"]
pub mod out;

use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey};
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

pub const EXTS: [&str; 9] = ["mp3", "m4a", "aac", "flac", "wav", "ogg", "oga", "aif", "aiff"];

#[derive(Default, Debug)]
pub struct Info {
    pub secs: Option<f64>,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// La caratula, tal como viene en el archivo.
    pub cover: Vec<u8>,
    /// Las etiquetas que van delante del sonido, como en los MP3.
    more: Vec<MetadataRevision>,
}

struct Open {
    reader: Box<dyn FormatReader>,
    dec: Box<dyn Decoder>,
    track: u32,
    rate: u32,
    secs: Option<f64>,
    info: Info,
}

fn open(p: &Path) -> Result<Open, String> {
    let bad = |e: Error| match e {
        Error::IoError(e) => format!("No se puede leer: {e}"),
        _ => "No se conoce este formato de audio".to_string(),
    };
    let f = File::open(p).map_err(|e| e.to_string())?;
    let mut hint = Hint::new();
    if let Some(e) = p.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let fo = FormatOptions { enable_gapless: true, ..Default::default() };
    let mut got = symphonia::default::get_probe().format(&hint, MediaSourceStream::new(Box::new(f), Default::default()), &fo, &MetadataOptions::default()).map_err(bad)?;
    let mut info = Info::default();
    if let Some(m) = got.metadata.get().as_ref().and_then(|m| m.current()) {
        tags(m, &mut info);
        info.more.push(m.clone());
    }
    let mut reader = got.format;
    if let Some(m) = reader.metadata().current() {
        tags(m, &mut info);
    }
    let t = reader.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).ok_or("No tiene audio")?;
    let c = &t.codec_params;
    let rate = c.sample_rate.ok_or("No se conoce este formato de audio")?;
    let secs = c.n_frames.map(|n| c.time_base.map_or(n as f64 / f64::from(rate), |b| { let t = b.calc_time(n); t.seconds as f64 + t.frac }));
    let dec = symphonia::default::get_codecs().make(c, &DecoderOptions::default()).map_err(bad)?;
    let track = t.id;
    info.secs = secs;
    Ok(Open { reader, dec, track, rate, secs, info })
}

fn tags(m: &MetadataRevision, i: &mut Info) {
    for t in m.tags() {
        let to = match t.std_key {
            Some(StandardTagKey::TrackTitle) => &mut i.title,
            Some(StandardTagKey::Artist) => &mut i.artist,
            Some(StandardTagKey::Album) => &mut i.album,
            _ => continue,
        };
        if to.is_empty() {
            *to = t.value.to_string();
        }
    }
    if let (Some(v), true) = (m.visuals().first(), i.cover.is_empty()) {
        i.cover = v.data.to_vec();
    }
}

/// Lo que se sabe de una cancion, para leerlo: sus etiquetas y su calidad.
pub fn facts(p: &Path) -> Result<Vec<(&'static str, String)>, String> {
    let mut o = open(p)?;
    let mut v: Vec<(&'static str, String)> = [("Título", &o.info.title), ("Artista", &o.info.artist), ("Álbum", &o.info.album)].into_iter().filter(|x| !x.1.is_empty()).map(|(n, t)| (n, t.clone())).collect();
    let mut add = |m: &MetadataRevision| {
        for t in m.tags() {
            let name = match t.std_key {
                Some(StandardTagKey::AlbumArtist) => "Artista del álbum",
                Some(StandardTagKey::Date | StandardTagKey::ReleaseDate | StandardTagKey::OriginalDate) => "Año",
                Some(StandardTagKey::TrackNumber) => "Pista",
                Some(StandardTagKey::DiscNumber) => "Disco",
                Some(StandardTagKey::Genre) => "Género",
                Some(StandardTagKey::Composer) => "Compositor",
                Some(StandardTagKey::Comment) => "Comentario",
                _ => continue,
            };
            let s = t.value.to_string();
            if !s.trim().is_empty() && !v.iter().any(|x| x.0 == name) {
                v.push((name, s.trim().chars().take(200).collect()));
            }
        }
    };
    o.info.more.iter().for_each(&mut add);
    if let Some(m) = o.reader.metadata().current() {
        add(m);
    }
    let c = o.dec.codec_params().clone();
    if let Some(d) = symphonia::default::get_codecs().get_codec(c.codec) {
        v.push(("Formato", d.short_name.to_uppercase()));
    }
    let mut q = vec![format!("{} kHz", (f64::from(o.rate) / 1000.0).to_string().replace('.', ","))];
    q.extend(c.channels.map(|c| match c.count() { 1 => "mono".into(), 2 => "estéreo".into(), n => format!("{n} canales") }));
    q.extend(c.bits_per_sample.map(|b| format!("{b} bits")));
    if let (Some(s), Ok(m)) = (o.secs.filter(|s| *s > 0.0), std::fs::metadata(p)) {
        q.push(format!("{:.0} kb/s", (m.len().saturating_sub(o.info.cover.len() as u64)) as f64 * 8.0 / s / 1000.0));
    }
    v.push(("Calidad", q.join("   ")));
    Ok(v)
}

pub fn info(p: &Path) -> Result<Info, String> {
    open(p).map(|o| o.info)
}

struct Shared {
    playing: Mutex<bool>,
    news: Condvar,
    stop: AtomicBool,
    /// Milisegundos.
    pos: AtomicU64,
    /// A donde saltar, en milisegundos. `u64::MAX`: a ningun sitio.
    seek: AtomicU64,
    volume: AtomicU32,
    error: Mutex<Option<String>>,
}

pub struct Player {
    s: Arc<Shared>,
    pub secs: Option<f64>,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.s.stop.store(true, Relaxed);
        *self.s.playing.lock().unwrap() = false;
        self.s.news.notify_all();
    }
}

impl Player {
    /// Empieza a sonar. `wake` avisa de que ha cambiado algo que se ve.
    pub fn new(p: &Path, volume: f32, wake: impl Fn() + Send + 'static) -> Result<Self, String> {
        let o = open(p)?;
        let secs = o.secs;
        let s = Arc::new(Shared {
            playing: Mutex::new(true), news: Condvar::new(), stop: AtomicBool::new(false), pos: AtomicU64::new(0), seek: AtomicU64::new(u64::MAX), volume: AtomicU32::new(volume.to_bits()), error: Mutex::new(None),
        });
        let t = s.clone();
        std::thread::spawn(move || {
            if let Err(e) = t.play(o) {
                *t.error.lock().unwrap() = Some(e);
            }
            *t.playing.lock().unwrap() = false;
            wake();
        });
        Ok(Self { s, secs })
    }
    pub fn playing(&self) -> bool {
        *self.s.playing.lock().unwrap()
    }
    pub fn toggle(&self) {
        *self.s.playing.lock().unwrap() ^= true;
        self.s.news.notify_all();
    }
    pub fn pos(&self) -> f64 {
        let to = self.s.seek.load(Relaxed);
        (if to == u64::MAX { self.s.pos.load(Relaxed) } else { to }) as f64 / 1000.0
    }
    pub fn seek(&self, secs: f64) {
        self.s.seek.store((secs.max(0.0) * 1000.0) as u64, Relaxed);
    }
    pub fn volume(&self, v: f32) {
        self.s.volume.store(v.to_bits(), Relaxed);
    }
    pub fn error(&self) -> Option<String> {
        self.s.error.lock().unwrap().clone()
    }
}

impl Shared {
    fn play(&self, mut o: Open) -> Result<(), String> {
        let mut dev = out::Out::open(o.rate)?;
        // Desde donde se cuenta: el ultimo salto.
        let (mut base, mut sent) = (0.0, 0u64);
        let mut buf: Vec<i16> = Vec::new();
        let mut ended = false;
        loop {
            {
                let mut on = self.playing.lock().unwrap();
                if !*on {
                    dev.flush();
                    // Lo que quedaba en la tarjeta se pierde: se vuelve a leer desde donde se oia.
                    if !ended && self.seek.load(Relaxed) == u64::MAX {
                        self.seek.store(self.pos.load(Relaxed), Relaxed);
                    }
                    while !*on && !self.stop.load(Relaxed) {
                        on = self.news.wait(on).unwrap();
                    }
                }
            }
            if self.stop.load(Relaxed) {
                dev.flush();
                return Ok(());
            }
            let to = self.seek.load(Relaxed);
            if to != u64::MAX || ended {
                let to = if to == u64::MAX { 0 } else { to };
                dev.flush();
                let t = Time::from(to as f64 / 1000.0);
                let r = o.reader.seek(SeekMode::Accurate, SeekTo::Time { time: t, track_id: Some(o.track) });
                o.dec.reset();
                if r.is_ok() {
                    (base, sent) = (to as f64 / 1000.0, 0);
                    self.pos.store(to, Relaxed);
                }
                self.seek.store(u64::MAX, Relaxed);
                ended = false;
            }
            let got = match o.reader.next_packet() {
                Ok(p) if p.track_id() != o.track => continue,
                Ok(p) => o.dec.decode(&p),
                Err(_) => {
                    // El final. Se deja oir lo que queda y se espera por si se quiere otra vez.
                    dev.drain(&self.stop);
                    ended = true;
                    if let Some(s) = o.secs {
                        self.pos.store((s * 1000.0) as u64, Relaxed);
                    }
                    *self.playing.lock().unwrap() = false;
                    continue;
                }
            };
            let a = match got {
                Ok(a) => a,
                // Un trozo estropeado se salta.
                Err(Error::DecodeError(_)) => continue,
                Err(e) => return Err(format!("No se puede reproducir: {e}")),
            };
            let (spec, n) = (*a.spec(), a.capacity() as u64);
            let mut f = SampleBuffer::<f32>::new(n, spec);
            f.copy_interleaved_ref(a);
            stereo(f.samples(), spec.channels.count(), f32::from_bits(self.volume.load(Relaxed)), &mut buf);
            dev.write(&buf, &self.stop)?;
            sent += buf.len() as u64 / 2;
            let heard = sent.saturating_sub(dev.waiting());
            self.pos.store(((base + heard as f64 / f64::from(o.rate)) * 1000.0) as u64, Relaxed);
        }
    }
}

/// Dos canales de 16 bits. Con mas de dos, los demas se reparten.
fn stereo(s: &[f32], n: usize, volume: f32, out: &mut Vec<i16>) {
    out.clear();
    let put = |v: f32| (v * volume * 32767.0).clamp(-32768.0, 32767.0) as i16;
    for f in s.chunks_exact(n.max(1)) {
        let (mut l, mut r) = (f[0], *f.get(1).unwrap_or(&f[0]));
        for (i, v) in f.iter().enumerate().skip(2) {
            // El de graves no.
            if i != 3 {
                l += v * 0.5;
                r += v * 0.5;
            }
        }
        out.extend([put(l), put(r)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dos_canales() {
        let mut o = Vec::new();
        stereo(&[0.5, -1.0], 1, 1.0, &mut o);
        assert_eq!(o, [16383, 16383, -32767, -32767]);
        stereo(&[0.0, 0.0, 1.0, 1.0, 0.0, 0.0], 6, 1.0, &mut o);
        assert_eq!(o, [16383, 16383]);
        stereo(&[3.0, -3.0], 2, 0.5, &mut o);
        assert_eq!(o, [32767, -32768]);
    }
    #[test]
    fn duracion_y_etiquetas() {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pruebas/muestras");
        for n in ["tono.mp3", "tono.m4a", "tono.flac", "tono.wav", "tono.ogg"] {
            let i = info(&d.join(n)).unwrap_or_else(|e| panic!("{n}: {e}"));
            assert!(i.secs.is_some_and(|s| (s - 3.0).abs() < 0.15), "{n}: {:?}", i.secs);
            if n != "tono.wav" {
                assert_eq!((i.title.as_str(), i.artist.as_str()), ("Tono año", "Prueba"), "{n}");
            }
        }
        assert!(info(&d.join("foto.png")).is_err());
    }
}
