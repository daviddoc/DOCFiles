//! Reproductor de video. Quien descodifica es FFmpeg, si esta, o Media Foundation en Windows; aqui se llevan juntos la imagen y el sonido.
//!
//! El sonido manda: un corte se oye mucho mas de lo que se ve un fotograma de menos. La imagen espera a su hora o se salta lo que llega
//! tarde. Sin sonido manda un reloj corriente.

mod ff;
pub use ff::{allowed, name};
#[cfg(windows)]
mod mf;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// La frecuencia a la que se pide el sonido, siempre en dos canales.
pub(crate) const RATE: u32 = 48_000;
/// Mas grande que esto no se descodifica: la pantalla no lo aprovecha en una vista previa.
pub(crate) const MAX: Size = (1920, 1080);
pub(crate) type Size = (u32, u32);

pub struct Frame {
    /// Segundos desde el principio del video.
    pub at: f64,
    pub size: [usize; 2],
    /// Opaco.
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Info {
    pub secs: Option<f64>,
    pub video: bool,
    pub audio: bool,
}

pub(crate) trait Pictures {
    /// Vuelve a empezar desde `at`, con fotogramas que quepan en `max`.
    fn seek(&mut self, at: f64, max: Size) -> Result<(), String>;
    /// `None`: el final.
    fn next(&mut self) -> Result<Option<Frame>, String>;
    /// No llega a tiempo: que use todo el equipo. `true`: hay algo que cambiar, y se nota desde el proximo `seek`.
    fn hurry(&mut self) -> bool {
        false
    }
    /// Suelta lo que ocupe. `true`: lo ha hecho, y para seguir hace falta un `seek`.
    fn rest(&mut self) -> bool {
        false
    }
}
pub(crate) trait Sounds {
    fn seek(&mut self, at: f64) -> Result<(), String>;
    /// Llena `out`; vacio es el final.
    fn next(&mut self, out: &mut Vec<i16>) -> Result<(), String>;
    /// Como el de la imagen.
    fn rest(&mut self) -> bool {
        false
    }
}

/// En pausa, cuanto se tienen abiertos los programas que lo leen.
const REST: Duration = Duration::from_secs(60);
/// Cuanto puede ir la imagen por detras antes de darle todo el equipo.
const LATE: Duration = Duration::from_secs(2);

/// Abre un archivo con lo que haya.
struct Opener {
    path: PathBuf,
    ffmpeg: Option<PathBuf>,
}
type Made<T> = Result<Box<T>, String>;

impl Opener {
    /// Media Foundation primero en Windows: usa la tarjeta grafica y no arranca otro programa.
    fn info(&self) -> Result<Info, String> {
        #[cfg(windows)]
        if let Ok(i) = mf::info(&self.path) {
            return Ok(i);
        }
        ff::info(self.ffmpeg.as_deref().ok_or(MISSING)?, &self.path)
    }
    fn pictures(&self, max: Size) -> Made<dyn Pictures> {
        #[cfg(windows)]
        if let Ok(p) = mf::Movie::open(&self.path, true, max) {
            return Ok(Box::new(p));
        }
        Ok(Box::new(ff::Movie::new(self.ffmpeg.as_deref().ok_or(MISSING)?, &self.path, max)))
    }
    fn sounds(&self) -> Made<dyn Sounds> {
        #[cfg(windows)]
        if let Ok(p) = mf::Movie::open(&self.path, false, MAX) {
            return Ok(Box::new(p));
        }
        Ok(Box::new(ff::Track::new(self.ffmpeg.as_deref().ok_or(MISSING)?, &self.path)))
    }
}
const MISSING: &str = if cfg!(windows) { "Windows no sabe abrir este formato. Con FFmpeg en la carpeta tools sí se podría" } else { "Para reproducirlo hace falta FFmpeg" };

/// Cuanto dura, y si tiene imagen y sonido.
pub fn info(path: &Path, ffmpeg: Option<&Path>) -> Result<Info, String> {
    Opener { path: path.into(), ffmpeg: ffmpeg.map(Path::to_path_buf) }.info()
}

/// Lo que se sabe de un video, para leerlo.
pub fn facts(path: &Path, ffmpeg: Option<&Path>) -> Vec<(&'static str, String)> {
    #[cfg(windows)]
    if let Ok(v) = mf::facts(path) {
        return v;
    }
    ffmpeg.and_then(|f| ff::facts(f, path)).unwrap_or_default()
}

struct State {
    playing: bool,
    /// Cambia con cada salto: lo que se estuviera haciendo ya no vale.
    turn: u64,
    /// Desde donde empieza este turno.
    from: f64,
    /// La hora: `base` en el instante `since`. Parado, `base`.
    base: f64,
    since: Option<Instant>,
    /// Hasta donde se ha entregado sonido: si la tarjeta tarda en arrancar, el reloj no se adelanta.
    cap: f64,
    /// Lo que mide el hueco donde se ve.
    view: Size,
    /// El turno del que ya hay un fotograma: el sonido lo espera para empezar a la vez.
    ready: u64,
    /// Han acabado la imagen y el sonido.
    over: (bool, bool),
    frame: Option<Arc<Frame>>,
    error: Option<String>,
    secs: Option<f64>,
}

impl State {
    fn now(&self) -> f64 {
        self.since.map_or(self.base, |s| (self.base + s.elapsed().as_secs_f64()).min(self.cap))
    }
}

struct Shared {
    s: Mutex<State>,
    news: Condvar,
    stop: AtomicBool,
    volume: AtomicU32,
    rest: Duration,
    late: Duration,
    wake: Box<dyn Fn() + Send + Sync>,
}

pub struct Video {
    s: Arc<Shared>,
}

impl Drop for Video {
    fn drop(&mut self) {
        self.s.stop.store(true, Relaxed);
        drop(self.s.lock());
        self.s.news.notify_all();
    }
}

impl Video {
    /// Empieza a verse en un hueco de `view` puntos. `wake` avisa de cada fotograma y de cada cambio.
    pub fn new(path: &Path, ffmpeg: Option<PathBuf>, volume: f32, view: Size, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self::with(path, ffmpeg, volume, view, (REST, LATE), wake)
    }
    fn with(path: &Path, ffmpeg: Option<PathBuf>, volume: f32, view: Size, (rest, late): (Duration, Duration), wake: impl Fn() + Send + Sync + 'static) -> Self {
        let s = Arc::new(Shared {
            s: Mutex::new(State { playing: true, turn: 1, from: 0.0, base: 0.0, since: None, cap: f64::MAX, view: bound(view), ready: 0, over: (false, false), frame: None, error: None, secs: None }),
            news: Condvar::new(),
            stop: AtomicBool::new(false),
            volume: AtomicU32::new(volume.to_bits()),
            rest,
            late,
            wake: Box::new(wake),
        });
        let (t, o) = (s.clone(), Opener { path: path.into(), ffmpeg });
        // Abrirlo ya puede tardar.
        std::thread::spawn(move || {
            let i = match o.info() {
                Ok(i) if i.video || i.audio => i,
                Ok(_) => return t.fail("No tiene imagen ni sonido".into()),
                Err(e) => return t.fail(e),
            };
            {
                let mut s = t.lock();
                s.secs = i.secs;
                s.over = (!i.video, !i.audio);
            }
            let (t2, o) = (t.clone(), Arc::new(o));
            let o2 = o.clone();
            if i.audio {
                std::thread::spawn(move || {
                    if let Err(e) = t2.hear(&o2, i.video) {
                        // Sin salida de sonido, el video se ve igual.
                        if i.video { t2.mute(&e) } else { t2.fail(e) }
                    }
                });
            }
            if i.video {
                if let Err(e) = t.see(&o, i.audio) {
                    t.fail(e);
                }
            }
        });
        Self { s }
    }
    pub fn playing(&self) -> bool {
        self.s.lock().playing
    }
    pub fn toggle(&self) {
        let mut s = self.s.lock();
        s.playing ^= true;
        if s.playing && s.over == (true, true) {
            jump(&mut s, 0.0);
        }
        if !s.playing {
            (s.base, s.since) = (s.now(), None);
        }
        self.s.news.notify_all();
    }
    pub fn pos(&self) -> f64 {
        let s = self.s.lock();
        s.now().min(s.secs.unwrap_or(f64::MAX))
    }
    pub fn seek(&self, at: f64) {
        let mut s = self.s.lock();
        // Casi al final no queda nada que enseñar.
        let at = at.clamp(0.0, s.secs.map_or(f64::MAX, |d| (d - 0.2).max(0.0)));
        jump(&mut s, at);
        self.s.news.notify_all();
    }
    /// El hueco ha cambiado. Si es bastante mayor, se descodifica de nuevo mas grande.
    pub fn view(&self, view: Size) {
        let v = bound(view);
        let mut s = self.s.lock();
        if v.0 * 4 > s.view.0 * 5 || v.1 * 4 > s.view.1 * 5 {
            s.view = v;
            if s.over != (true, true) {
                let at = s.now();
                jump(&mut s, at);
                self.s.news.notify_all();
            }
        }
    }
    pub fn volume(&self, v: f32) {
        self.s.volume.store(v.to_bits(), Relaxed);
    }
    pub fn error(&self) -> Option<String> {
        self.s.lock().error.clone()
    }
    pub fn secs(&self) -> Option<f64> {
        self.s.lock().secs
    }
    /// El fotograma que toca ver.
    pub fn frame(&self) -> Option<Arc<Frame>> {
        self.s.lock().frame.clone()
    }
}

fn jump(s: &mut State, at: f64) {
    s.turn += 1;
    (s.from, s.base, s.since, s.cap) = (at, at, None, f64::MAX);
}

fn bound(v: Size) -> Size {
    (v.0.clamp(64, MAX.0), v.1.clamp(64, MAX.0))
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.s.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }
    fn fail(&self, e: String) {
        let mut s = self.lock();
        (s.error, s.playing, s.since) = (Some(e), false, None);
        s.over = (true, true);
        drop(s);
        self.news.notify_all();
        (self.wake)();
    }
    /// El sonido no va a salir: que siga la imagen con el reloj.
    fn mute(&self, _why: &str) {
        let mut s = self.lock();
        s.over.1 = true;
        (s.base, s.cap) = (s.now(), f64::MAX);
        if s.playing && s.ready == s.turn {
            s.since = Some(Instant::now());
        }
        drop(s);
        self.news.notify_all();
    }
    /// Uno de los dos ha llegado al final. Cuando ya no queda ninguno, se para.
    fn ended(&self, picture: bool, turn: u64) {
        let mut s = self.lock();
        if s.turn != turn {
            return;
        }
        if picture { s.over.0 = true } else { s.over.1 = true }
        if s.over == (true, true) {
            (s.base, s.since, s.playing) = (s.secs.unwrap_or(s.now()), None, false);
        } else if !picture && s.playing {
            // Queda imagen y ya no hay quien marque la hora.
            (s.base, s.since, s.cap) = (s.now(), Some(Instant::now()), f64::MAX);
        }
        drop(s);
        self.news.notify_all();
        (self.wake)();
    }
    /// Espera a que haya un turno distinto de `had`. `None`: se acabo.
    fn turn(&self, had: u64) -> Option<(u64, f64)> {
        let mut s = self.lock();
        while s.turn == had && !self.stopped() {
            s = self.news.wait(s).unwrap_or_else(|e| e.into_inner());
        }
        (!self.stopped()).then_some((s.turn, s.from))
    }

    fn see(&self, o: &Opener, audio: bool) -> Result<(), String> {
        let view = self.lock().view;
        let mut p = o.pictures(view)?;
        let mut had = 0;
        while let Some((turn, from)) = self.turn(had) {
            had = turn;
            let view = {
                let mut s = self.lock();
                s.over.0 = false;
                s.view
            };
            if turn > 1 {
                p.seek(from, view)?;
            }
            let mut first = true;
            // Desde cuando se para, y desde cuando no llega a tiempo.
            let (mut idle, mut slow): (Option<Instant>, Option<Instant>) = (None, None);
            'next: loop {
                let f = p.next()?;
                if self.stopped() || self.lock().turn != turn {
                    break;
                }
                let Some(f) = f else {
                    self.ended(true, turn);
                    break;
                };
                let mut s = self.lock();
                if first {
                    // Se enseña en cuanto llega, tambien en pausa: es lo que se acaba de buscar.
                    first = false;
                    s.ready = turn;
                    if s.playing && (!audio || s.over.1) {
                        s.since = Some(Instant::now());
                    }
                    self.news.notify_all();
                } else {
                    loop {
                        if self.stopped() || s.turn != turn {
                            break;
                        }
                        // Una pausa larga: no se tiene abierto lo que lo lee. Lo que se ve se queda.
                        if !s.playing {
                            if idle.get_or_insert_with(Instant::now).elapsed() >= self.rest && p.rest() {
                                while !s.playing && s.turn == turn && !self.stopped() {
                                    s = self.news.wait(s).unwrap_or_else(|e| e.into_inner());
                                }
                                if s.turn != turn || self.stopped() {
                                    break;
                                }
                                let (at, view) = (s.now(), s.view);
                                drop(s);
                                idle = None;
                                p.seek(at, view)?;
                                continue 'next;
                            }
                        } else {
                            idle = None;
                        }
                        // Sin sonido, al seguir tras una pausa echa a andar el reloj.
                        if s.playing && s.since.is_none() && (!audio || s.over.1) {
                            s.since = Some(Instant::now());
                        }
                        let left = f.at - s.now();
                        if s.since.is_some() && left <= 0.002 {
                            break;
                        }
                        let nap = if s.since.is_some() { left.clamp(0.001, 0.25) } else { 0.25 };
                        s = self.news.wait_timeout(s, Duration::from_secs_f64(nap)).unwrap_or_else(|e| e.into_inner()).0;
                    }
                    // Si lleva un rato asi, es que con lo que tiene no le da.
                    if s.now() - f.at <= 0.12 {
                        slow = None;
                    } else if slow.get_or_insert_with(Instant::now).elapsed() > self.late && s.turn == turn {
                        slow = None;
                        if p.hurry() {
                            let (at, view) = (s.now(), s.view);
                            drop(s);
                            p.seek(at, view)?;
                            continue 'next;
                        }
                    }
                    // Llega tarde: el siguiente estara mas cerca. Uno de cada tanto se enseña igual, que no parezca parado.
                    if s.now() - f.at > 0.12 && s.frame.as_ref().is_some_and(|l| f.at > l.at && f.at - l.at < 0.4) {
                        continue;
                    }
                }
                if s.turn != turn {
                    break;
                }
                s.frame = Some(Arc::new(f));
                drop(s);
                (self.wake)();
            }
        }
        Ok(())
    }

    fn hear(&self, o: &Opener, video: bool) -> Result<(), String> {
        let mut dev = core_audio::out::Out::open(RATE)?;
        let mut p = o.sounds()?;
        let mut had = 0;
        let mut buf = Vec::new();
        // Lo entregado hace poco: al parar, lo que no se ha oido se guarda para despues.
        let mut recent: Vec<i16> = Vec::new();
        while let Some((turn, from)) = self.turn(had) {
            had = turn;
            dev.flush();
            recent.clear();
            self.lock().over.1 = false;
            if turn > 1 {
                p.seek(from)?;
            }
            // Lo primero se lee mientras se abre la imagen, que luego no haya que esperarlo.
            buf.clear();
            p.next(&mut buf)?;
            let mut ahead = Some(std::mem::take(&mut buf));
            if video {
                // Que arranquen a la vez.
                let s = self.lock();
                drop(self.news.wait_timeout_while(s, Duration::from_secs(4), |s| s.ready != turn && s.turn == turn && !s.over.0 && !self.stopped()));
            }
            let mut sent = 0u64;
            loop {
                {
                    let mut s = self.lock();
                    if !s.playing && s.turn == turn {
                        drop(s);
                        let left = (dev.waiting() as usize * 2).min(recent.len());
                        dev.flush();
                        sent -= (left / 2) as u64;
                        buf = recent.split_off(recent.len() - left);
                        s = self.lock();
                        let paused = |s: &mut State| !s.playing && s.turn == turn && !self.stopped();
                        let (g, t) = self.news.wait_timeout_while(s, self.rest, paused).unwrap_or_else(|e| e.into_inner());
                        s = g;
                        if t.timed_out() && p.rest() {
                            s = self.news.wait_while(s, paused).unwrap_or_else(|e| e.into_inner());
                            if s.turn == turn && !self.stopped() {
                                // Detras de lo que ya estaba leido y no se ha oido.
                                let read = sent + (buf.len() + ahead.as_ref().map_or(0, Vec::len)) as u64 / 2;
                                p.seek(from + read as f64 / f64::from(RATE))?;
                                // Tarda en abrirse: lo primero se lee ya, que no se quede sin nada que sonar.
                                let mut more = Vec::new();
                                p.next(&mut more)?;
                                ahead.get_or_insert_with(Vec::new).extend(more);
                            }
                        }
                        drop(s);
                    } else {
                        drop(s);
                        buf.clear();
                    }
                }
                if self.stopped() {
                    dev.flush();
                    return Ok(());
                }
                if self.lock().turn != turn {
                    buf.clear();
                    break;
                }
                if buf.is_empty() {
                    match ahead.take() {
                        Some(a) => buf = a,
                        None => p.next(&mut buf)?,
                    }
                }
                if buf.is_empty() {
                    self.finish(&mut dev, turn);
                    break;
                }
                recent.extend_from_slice(&buf);
                let extra = recent.len().saturating_sub(RATE as usize * 2);
                recent.drain(..extra & !1);
                let v = f32::from_bits(self.volume.load(Relaxed));
                let loud: Vec<i16> = buf.iter().map(|s| (f32::from(*s) * v) as i16).collect();
                dev.write(&loud, &self.stop)?;
                sent += buf.len() as u64 / 2;
                let heard = from + sent.saturating_sub(dev.waiting()) as f64 / f64::from(RATE);
                let mut s = self.lock();
                if s.turn == turn && s.playing {
                    (s.base, s.since, s.cap) = (heard, Some(Instant::now()), from + sent as f64 / f64::from(RATE));
                    self.news.notify_all();
                }
                drop(s);
                if !video {
                    (self.wake)();
                }
            }
        }
        dev.flush();
        Ok(())
    }

    /// Deja oir lo que queda en la tarjeta, sin quedarse sordo a una pausa o a un salto.
    fn finish(&self, dev: &mut core_audio::out::Out, turn: u64) {
        let cut = AtomicBool::new(false);
        std::thread::scope(|sc| {
            let (done, cut) = (Arc::new(AtomicBool::new(false)), &cut);
            let d = done.clone();
            sc.spawn(move || {
                while !d.load(Relaxed) {
                    let s = self.lock();
                    cut.store(self.stopped() || s.turn != turn || !s.playing, Relaxed);
                    drop(s);
                    std::thread::sleep(Duration::from_millis(10));
                }
            });
            dev.drain(cut);
            done.store(true, Relaxed);
        });
        self.ended(false, turn);
    }
}

/// Las medidas a las que descodificar: caben en `max` sin deformarse ni agrandarse, y pares.
#[cfg(any(windows, test))]
pub(crate) fn fit(w: u32, h: u32, (mw, mh): Size) -> Size {
    let k = (f64::from(mw) / f64::from(w.max(1))).min(f64::from(mh) / f64::from(h.max(1))).min(1.0);
    let e = |v: u32| ((f64::from(v) * k / 2.0).round() as u32 * 2).max(2);
    (e(w), e(h))
}

#[cfg(test)]
mod tests;
