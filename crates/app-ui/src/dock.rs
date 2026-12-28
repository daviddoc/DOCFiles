//! Que enseñar en el icono de la barra de tareas. Va en su hilo: minimizada, la ventana deja de dibujarse, y es cuando mas falta hace.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use core_ops::{Fate, Info, Progress, Watch};
use platform::dock::Show;

/// Lo que dura menos no se enseña: el icono parpadearia.
const SOON: Duration = Duration::from_secs(1);
/// Lo que dura menos no avisa al acabar.
const LONG: Duration = Duration::from_secs(10);
/// En Linux, lo que dura el aviso de que ha ido bien.
const CALL: Duration = Duration::from_secs(5);
/// Sin dibujarse este rato mientras se trabaja, la ventana no esta a la vista.
const BLIND: Duration = Duration::from_millis(1500);
const EVERY: Duration = Duration::from_millis(400);

/// Lo que no pasa por la cola: comparar carpetas y buscar duplicados.
#[derive(Clone)]
pub enum Other {
    Compare(Arc<Progress>),
    Hunt(Arc<Watch>),
}

/// Uno en marcha, tal como esta ahora.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct One {
    /// De 0 a 1, si se sabe.
    part: Option<f32>,
    waiting: bool,
    paused: bool,
}
/// Como acabo.
#[derive(Clone, Copy, PartialEq, Debug)]
enum End {
    Well,
    Bad,
    /// Hay nombres repetidos por decidir.
    Asks,
    /// Lo paro quien lo pidio: ya lo sabe.
    Stopped,
}

/// Lo que se hace de una sentada: desde que empieza algo hasta que no queda nada.
struct Mind {
    since: Option<Instant>,
    /// Los que ya han acabado de esta sentada.
    done: usize,
    bad: bool,
    asks: bool,
    stopped: bool,
    /// Se ha acabado sin nadie delante: desde cuando se avisa, y como fue.
    hold: Option<(Instant, End)>,
    /// Lo que tiene que durar para avisar.
    long: Duration,
}

impl Mind {
    fn new(long: Duration) -> Self {
        Self { since: None, done: 0, bad: false, asks: false, stopped: false, hold: None, long }
    }
    /// `away`: no se tiene la ventana delante. `brief`: el aviso de que ha ido bien se quita solo.
    fn step(&mut self, now: Instant, live: &[One], ends: &[End], away: bool, brief: bool) -> Show {
        if !live.is_empty() || !ends.is_empty() {
            self.since.get_or_insert(now);
            self.done += ends.len();
            self.bad |= ends.contains(&End::Bad);
            self.asks |= ends.contains(&End::Asks);
            self.stopped |= ends.contains(&End::Stopped);
        }
        if !live.is_empty() {
            self.hold = None;
            let going = live.iter().filter(|o| !o.waiting);
            let known = going.clone().any(|o| o.part.is_some()) || self.done > 0;
            let sum: f32 = live.iter().filter_map(|o| o.part).sum::<f32>() + self.done as f32;
            return Show {
                on: self.since.is_some_and(|s| now.duration_since(s) >= SOON),
                part: known.then(|| (sum / (live.len() + self.done) as f32).clamp(0.0, 1.0)),
                paused: going.clone().next().is_some() && going.clone().all(|o| o.paused),
                bad: self.bad,
                call: false,
            };
        }
        if let Some(s) = self.since.take() {
            let long = now.duration_since(s) >= self.long && !self.stopped;
            let how = if self.bad {
                End::Bad
            } else if self.asks {
                End::Asks
            } else {
                End::Well
            };
            self.hold = (away && (how != End::Well || long)).then_some((now, how));
            (self.done, self.bad, self.asks, self.stopped) = (0, false, false, false);
        }
        if !away || self.hold.is_some_and(|h| h.1 == End::Well && brief && now.duration_since(h.0) >= CALL) {
            self.hold = None;
        }
        let is = |e: End| self.hold.is_some_and(|h| h.1 == e);
        let on = is(End::Bad) || is(End::Asks);
        Show { on, part: on.then_some(1.0), paused: is(End::Asks), bad: is(End::Bad), call: self.hold.is_some() }
    }
}

struct Shared {
    t0: Instant,
    on: AtomicBool,
    focus: AtomicBool,
    /// Cuando se dibujo la ventana por ultima vez, en milisegundos desde `t0`.
    drawn: AtomicU64,
    /// Hay algo puesto en el icono.
    held: AtomicBool,
    others: Mutex<(u64, HashMap<u64, Other>, Vec<End>)>,
}

/// Para decirle al icono lo que pasa.
#[derive(Clone)]
pub struct Dock {
    s: Arc<Shared>,
    tx: Sender<()>,
    busy: bool,
}

fn part(p: &Progress) -> Option<f32> {
    let (d, t) = (p.done.load(Relaxed), p.total.load(Relaxed));
    (t > 0).then(|| (d as f32 / t as f32).min(1.0))
}

fn end(p: &Progress) -> End {
    if p.cancel.load(Relaxed) {
        End::Stopped
    } else if p.track.look().n[Fate::Failed as usize] > 0 {
        End::Bad
    } else if p.asks.load(Relaxed) {
        End::Asks
    } else {
        End::Well
    }
}

impl Dock {
    pub fn new(mut icon: platform::dock::Dock, jobs: impl Fn() -> Vec<Info> + Send + 'static) -> Self {
        let (tx, rx) = channel::<()>();
        let s = Arc::new(Shared { t0: Instant::now(), on: AtomicBool::new(true), focus: AtomicBool::new(true), drawn: AtomicU64::new(0), held: AtomicBool::new(false), others: Mutex::default() });
        let t = s.clone();
        std::thread::spawn(move || {
            // En las pruebas, en segundos: con un disco rapido no hay copia que dure tanto.
            let long = std::env::var("DOCFILES_AVISO").ok().and_then(|v| v.parse().ok()).map_or(LONG, Duration::from_secs);
            let mut mind = Mind::new(long);
            let mut known: HashMap<u64, Arc<Progress>> = HashMap::new();
            let mut last = Show::default();
            loop {
                let now = Instant::now();
                let list = jobs();
                let mut ends = Vec::new();
                known.retain(|id, p| {
                    let here = list.iter().any(|j| j.id == *id);
                    if !here {
                        ends.push(end(p));
                    }
                    here
                });
                let mut live: Vec<One> = Vec::new();
                for j in &list {
                    known.entry(j.id).or_insert_with(|| j.progress.clone());
                    live.push(One { part: part(&j.progress), waiting: j.waiting, paused: j.progress.pause.load(Relaxed) });
                }
                {
                    let mut o = t.others.lock().unwrap();
                    ends.append(&mut o.2);
                    live.extend(o.1.values().map(|o| One {
                        part: match o {
                            Other::Compare(_) => None,
                            // Antes de leer los archivos enteros no se sabe cuanto hay.
                            Other::Hunt(w) => part(&w.p).filter(|_| w.stage.load(Relaxed) == 2),
                        },
                        ..One::default()
                    }));
                }
                // Minimizada en Wayland, la ventana no llega a decir que ya no se tiene delante: se nota en que no se dibuja.
                let drawn = t.t0 + Duration::from_millis(t.drawn.load(Relaxed));
                let blind = match mind.hold {
                    Some((h, _)) => drawn < h,
                    None => now.saturating_duration_since(drawn) > BLIND,
                };
                let away = icon.front().map_or(!t.focus.load(Relaxed) || blind, |f| !f);
                let mut show = mind.step(now, &live, &ends, away, cfg!(not(windows)));
                if !t.on.load(Relaxed) {
                    show = Show::default();
                }
                if show != last {
                    icon.show(show);
                    last = show;
                }
                t.held.store(mind.hold.is_some(), Relaxed);
                let more = if live.is_empty() && mind.hold.is_none() { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { rx.recv_timeout(EVERY) };
                if more == Err(RecvTimeoutError::Disconnected) {
                    return icon.show(Show::default());
                }
                while rx.try_recv().is_ok() {}
            }
        });
        Self { s, tx, busy: false }
    }

    /// En cada fotograma. `busy`: hay trabajos en la cola.
    pub fn frame(&mut self, on: bool, focus: bool, busy: bool) {
        self.s.drawn.store(self.s.t0.elapsed().as_millis() as u64, Relaxed);
        let was = self.s.focus.swap(focus, Relaxed);
        let set = self.s.on.swap(on, Relaxed);
        let start = busy && !std::mem::replace(&mut self.busy, busy);
        self.busy = busy;
        if start || set != on || focus && (!was || self.s.held.load(Relaxed)) {
            let _ = self.tx.send(());
        }
    }

    /// Empieza algo que no va por la cola. Al soltar lo que devuelve, ha acabado.
    pub fn begin(&self, o: Other) -> Going {
        let mut g = self.s.others.lock().unwrap();
        g.0 += 1;
        let id = g.0;
        g.1.insert(id, o);
        drop(g);
        let _ = self.tx.send(());
        Going { dock: self.clone(), id, bad: true }
    }
}

pub struct Going {
    dock: Dock,
    id: u64,
    /// Si no se dice otra cosa, es que se ha roto a medias.
    pub bad: bool,
}

impl Drop for Going {
    fn drop(&mut self) {
        let mut g = self.dock.s.others.lock().unwrap_or_else(|e| e.into_inner());
        let stopped = match g.1.remove(&self.id) {
            Some(Other::Compare(p)) => p.cancel.load(Relaxed),
            Some(Other::Hunt(w)) => w.p.cancel.load(Relaxed),
            None => return,
        };
        g.2.push(if stopped { End::Stopped } else if self.bad { End::Bad } else { End::Well });
        drop(g);
        let _ = self.dock.tx.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t: Instant, s: f32) -> Instant {
        t + Duration::from_secs_f32(s)
    }
    fn one(p: f32) -> One {
        One { part: Some(p), ..One::default() }
    }
    const NONE: Show = Show { on: false, part: None, paused: false, bad: false, call: false };

    #[test]
    fn mientras_se_trabaja() {
        let (t, mut m) = (Instant::now(), Mind::new(LONG));
        assert!(!m.step(t, &[one(0.1)], &[], true, true).on);
        assert_eq!(m.step(at(t, 2.0), &[one(0.5)], &[], true, true), Show { on: true, part: Some(0.5), ..NONE });
        // Otro que espera cuenta como sin hacer; y el que acaba, como hecho.
        let wait = One { waiting: true, ..One::default() };
        assert_eq!(m.step(at(t, 3.0), &[one(0.5), wait], &[], true, true).part, Some(0.25));
        assert_eq!(m.step(at(t, 4.0), &[one(0.0)], &[End::Well], true, true).part, Some(0.5));
        // Pausado y con algo que ha fallado.
        let s = m.step(at(t, 5.0), &[One { paused: true, ..one(0.5) }], &[End::Bad], true, true);
        assert!(s.paused && s.bad && s.on);
        // Sin saber cuanto falta.
        assert_eq!(Mind { since: Some(t), ..Mind::new(LONG) }.step(at(t, 2.0), &[One::default()], &[], true, true), Show { on: true, ..NONE });
    }
    #[test]
    fn al_acabar() {
        let t = Instant::now();
        let run = |secs: f32, e: End, away: bool| {
            let mut m = Mind::new(LONG);
            m.step(t, &[one(0.1)], &[], away, true);
            let s = m.step(at(t, secs), &[], &[e], away, true);
            (m, s)
        };
        // Con la ventana delante, o si ha sido corto o lo han parado, nada.
        assert_eq!([run(60.0, End::Well, false).1, run(3.0, End::Well, true).1, run(60.0, End::Stopped, true).1, run(60.0, End::Bad, false).1], [NONE; 4]);
        // Bien: avisa y se quita solo.
        let (mut m, s) = run(60.0, End::Well, true);
        assert_eq!(s, Show { call: true, ..NONE });
        assert_eq!(m.step(at(t, 62.0), &[], &[], true, true), s);
        assert_eq!(m.step(at(t, 66.0), &[], &[], true, true), NONE);
        // Mal, aunque sea corto: se queda hasta volver.
        let (mut m, s) = run(3.0, End::Bad, true);
        assert_eq!(s, Show { on: true, part: Some(1.0), paused: false, bad: true, call: true });
        assert_eq!(m.step(at(t, 600.0), &[], &[], true, true), s);
        assert_eq!(m.step(at(t, 601.0), &[], &[], false, true), NONE);
        // Con algo por decidir, tambien, pero no es un fallo.
        assert_eq!(run(3.0, End::Asks, true).1, Show { on: true, part: Some(1.0), paused: true, bad: false, call: true });
        // Uno que empieza y acaba entre dos miradas tambien cuenta.
        assert!(Mind::new(LONG).step(t, &[], &[End::Bad], true, true).bad);
    }
}
