//! Los iconos de la ventana: los del tema del escritorio en Linux y los del Explorador en Windows. Se leen fuera del hilo que dibuja, y mientras
//! llegan, o si el sistema no tiene alguno, se pone uno de trazo propio.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};

use egui::{self, pos2, vec2, Color32, Painter, Rect, Shape, Stroke, StrokeKind, TextureHandle};

use crate::view::{DIM, TEXT};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Icon {
    /// Un archivo, por su extension en minusculas.
    File(String),
    Folder,
    /// Una carpeta o un disco concretos, que pueden tener el suyo.
    Place(PathBuf),
    Drive(PathBuf),
    Server,
    Phone,
    Trash,
    /// Por el nombre que tenga en el tema.
    Named(String),
    Tool(Tool),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Tool {
    Back,
    Forward,
    Up,
    Home,
    Split,
    Look,
    Search,
    Settings,
    Columns,
    Detail,
    List,
    Icons,
    Compare,
    // Los del menu.
    Open,
    Tab,
    With,
    Run,
    Terminal,
    Cut,
    Copy,
    Paste,
    Rename,
    Bulk,
    Path,
    Shelf,
    Star,
    Tray,
    Clear,
    Bin,
    Delete,
    New,
    Sort,
    Eye,
    Reload,
    Show,
    All,
    Days,
    Undo,
    Invert,
    Theme,
    // Los demas de la barra.
    SearchIn,
    Dupes,
    Pin,
    Text,
    Side,
    Info,
    Filter,
    Clock,
    Commands,
    Net,
    Code,
    Menu,
    Keys,
    Bar,
}

type Key = (Icon, u32, u32);
type Pixels = ([usize; 2], Vec<u8>);

enum Slot {
    Asked,
    None,
    Ready(TextureHandle),
}

pub struct Icons {
    map: RefCell<HashMap<Key, Slot>>,
    ask: Sender<Key>,
    got: Receiver<(Key, Option<Pixels>)>,
}

/// El del comprimido en el que esta esa carpeta.
pub fn arch(dir: &std::path::Path) -> Option<Icon> {
    let (f, _) = core_remote::arch::split(dir)?;
    Some(of(&crate::tab::name_of(&f), false))
}

impl Icons {
    /// `theme`: la carpeta del tema elegido. `None`: el del escritorio.
    pub fn new(ctx: &egui::Context, theme: Option<String>) -> Rc<Self> {
        let (ask, todo) = std::sync::mpsc::channel::<Key>();
        let (tx, got) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name(core_preview::THREAD.into())
            .spawn(move || {
                // Leer que hay en el tema se hace una vez, y solo si hace falta.
                let mut source = None;
                while let Ok(k) = todo.recv() {
                    let s = source.get_or_insert_with(|| Source::load(theme.as_deref()));
                    // Un icono dañado no puede dejar sin los demas.
                    let p = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.draw(&k))).ok().flatten();
                    if tx.send((k, p)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("sin hilos");
        Rc::new(Self { map: RefCell::default(), ask, got })
    }

    /// Una vez por fotograma.
    pub fn collect(&self, ctx: &egui::Context) {
        let mut m = self.map.borrow_mut();
        while let Ok((k, p)) = self.got.try_recv() {
            let s = p.map_or(Slot::None, |(size, rgba)| Slot::Ready(ctx.load_texture("icono", egui::ColorImage::from_rgba_unmultiplied(size, &rgba), egui::TextureOptions::LINEAR)));
            m.insert(k, s);
        }
    }

    /// Todos: ya no estan en la tarjeta grafica.
    #[cfg(windows)]
    pub fn lost(&self) {
        self.map.borrow_mut().clear();
    }

    /// Suelta los grandes: al cambiar de tamaño se piden otros.
    pub fn trim(&self) {
        self.map.borrow_mut().retain(|k, _| k.1 <= 48);
    }

    /// Dibuja `i` centrado en `at`, de `size` puntos. `fade`: apagado, porque ahora no sirve.
    pub fn draw(&self, p: &Painter, at: egui::Pos2, size: f32, i: Icon, fade: bool) {
        let ppp = p.ctx().pixels_per_point();
        let r = Rect::from_center_size(at, vec2(size, size));
        // En pixeles enteros, que si no se ve borroso.
        let snap = |v: f32| (v * ppp).round() / ppp;
        let r = Rect::from_min_size(pos2(snap(r.left()), snap(r.top())), r.size());
        let k = (i, size.round() as u32, (size * ppp).round() as u32);
        let mut m = self.map.borrow_mut();
        match m.get(&k) {
            Some(Slot::Ready(t)) => {
                let [w, h] = t.resolution();
                // Los que no son cuadrados, sin deformar.
                let s = vec2(w as f32, h as f32) * (size / w.max(h) as f32);
                p.image(t.id(), Rect::from_center_size(r.center(), s), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), if fade { Color32::from_white_alpha(70) } else { Color32::WHITE });
            }
            s => {
                own(p, r, &k.0, fade);
                if s.is_none() {
                    m.insert(k.clone(), Slot::Asked);
                    let _ = self.ask.send(k);
                }
            }
        }
    }
}

/// De trazo, para cuando el sistema no tiene uno.
fn own(p: &Painter, r: Rect, i: &Icon, fade: bool) {
    let k = r.width() / 22.0;
    let c = r.center();
    let color = if fade { DIM.gamma_multiply(0.4) } else if matches!(i, Icon::Tool(_)) { *TEXT } else { *DIM };
    let s = Stroke::new((1.4 * k).clamp(1.0, 2.5), color);
    let line = |v: &[(f32, f32)]| p.add(Shape::line(v.iter().map(|(x, y)| c + vec2(*x, *y) * k).collect(), s));
    let folder = || {
        p.rect_stroke(Rect::from_center_size(c + vec2(0.0, 1.0) * k, vec2(16.0, 12.0) * k), 0.0, s, StrokeKind::Inside);
        line(&[(-8.0, -5.0), (-7.0, -7.0), (-2.0, -7.0), (-1.0, -5.0)]);
    };
    match i {
        Icon::Folder | Icon::Place(_) | Icon::Named(_) => folder(),
        Icon::File(_) => {
            line(&[(-6.0, -8.0), (3.0, -8.0), (6.0, -5.0), (6.0, 8.0), (-6.0, 8.0), (-6.0, -8.0)]);
        }
        Icon::Drive(_) => {
            p.rect_stroke(Rect::from_center_size(c, vec2(16.0, 9.0) * k), 0.0, s, StrokeKind::Inside);
            p.circle_filled(c + vec2(4.5, 1.0) * k, 1.2 * k, color);
        }
        Icon::Server => {
            for y in [-4.0, 4.0] {
                p.rect_stroke(Rect::from_center_size(c + vec2(0.0, y) * k, vec2(15.0, 6.0) * k), 0.0, s, StrokeKind::Inside);
                p.circle_filled(c + vec2(4.5, y) * k, 1.0 * k, color);
            }
        }
        Icon::Phone => {
            p.rect_stroke(Rect::from_center_size(c, vec2(10.0, 17.0) * k), 1.5 * k, s, StrokeKind::Inside);
            line(&[(-1.5, 6.0), (1.5, 6.0)]);
        }
        Icon::Trash => {
            line(&[(-7.0, -6.0), (7.0, -6.0)]);
            line(&[(-2.5, -6.0), (-2.5, -8.0), (2.5, -8.0), (2.5, -6.0)]);
            line(&[(-5.5, -6.0), (-4.5, 8.0), (4.5, 8.0), (5.5, -6.0)]);
        }
        Icon::Tool(t) => match t {
            Tool::Back => drop(line(&[(3.0, -7.0), (-4.0, 0.0), (3.0, 7.0)])),
            Tool::Forward => drop(line(&[(-3.0, -7.0), (4.0, 0.0), (-3.0, 7.0)])),
            Tool::Up => drop(line(&[(-7.0, 3.0), (0.0, -4.0), (7.0, 3.0)])),
            Tool::Home => {
                line(&[(-8.0, 0.0), (0.0, -7.5), (8.0, 0.0)]);
                line(&[(-5.5, -1.5), (-5.5, 7.0), (5.5, 7.0), (5.5, -1.5)]);
            }
            Tool::Split => {
                p.rect_stroke(Rect::from_center_size(c, vec2(16.0, 13.0) * k), 0.0, s, StrokeKind::Inside);
                line(&[(0.0, -6.5), (0.0, 6.5)]);
            }
            Tool::Look => {
                p.rect_stroke(Rect::from_center_size(c, vec2(16.0, 13.0) * k), 0.0, s, StrokeKind::Inside);
                line(&[(2.5, -6.5), (2.5, 6.5)]);
                line(&[(4.8, -2.5), (6.2, -2.5)]);
                line(&[(4.8, 1.0), (6.2, 1.0)]);
            }
            Tool::Search => {
                p.circle_stroke(c + vec2(-1.5, -1.5) * k, 5.0 * k, s);
                line(&[(2.2, 2.2), (7.0, 7.0)]);
            }
            Tool::Columns => {
                p.rect_stroke(Rect::from_center_size(c, vec2(16.0, 13.0) * k), 0.0, s, StrokeKind::Inside);
                line(&[(-2.6, -6.5), (-2.6, 6.5)]);
                line(&[(2.6, -6.5), (2.6, 6.5)]);
            }
            Tool::Detail => {
                for (y, x) in [(-5.0, -5.0), (-1.5, -2.0), (2.0, -2.0), (5.5, -5.0)] {
                    p.circle_filled(c + vec2(x - 2.5, y) * k, 1.2 * k, color);
                    line(&[(x, y), (8.0, y)]);
                }
            }
            Tool::List => {
                for (x, y) in [(-7.0, -4.5), (-7.0, 0.0), (-7.0, 4.5), (1.5, -4.5), (1.5, 0.0), (1.5, 4.5)] {
                    p.circle_filled(c + vec2(x, y) * k, 1.2 * k, color);
                    line(&[(x + 2.0, y), (x + 5.5, y)]);
                }
            }
            Tool::Compare => {
                line(&[(-7.0, -4.0), (6.5, -4.0)]);
                line(&[(3.0, -7.5), (6.5, -4.0), (3.0, -0.5)]);
                line(&[(7.0, 4.0), (-6.5, 4.0)]);
                line(&[(-3.0, 0.5), (-6.5, 4.0), (-3.0, 7.5)]);
            }
            Tool::Icons => {
                for (x, y) in [(-4.2, -4.2), (4.2, -4.2), (-4.2, 4.2), (4.2, 4.2)] {
                    p.rect_stroke(Rect::from_center_size(c + vec2(x, y) * k, vec2(6.0, 6.0) * k), 0.0, s, StrokeKind::Inside);
                }
            }
            Tool::Open | Tool::Show => {
                line(&[(7.0, -1.5), (7.0, -4.5), (-0.5, -4.5), (-2.0, -6.5), (-7.5, -6.5), (-7.5, 6.5)]);
                line(&[(-7.5, 6.5), (-4.5, -1.5), (9.0, -1.5), (6.0, 6.5), (-7.5, 6.5)]);
            }
            Tool::Tab => {
                line(&[(8.0, 6.5), (8.0, -3.5), (1.5, -3.5), (1.5, -6.5), (-8.0, -6.5), (-8.0, 6.5), (8.0, 6.5)]);
                line(&[(-3.0, 2.0), (3.0, 2.0)]);
                line(&[(0.0, -1.0), (0.0, 5.0)]);
            }
            Tool::With => {
                for (x, y) in [(-4.2, -4.2), (4.2, -4.2), (-4.2, 4.2)] {
                    p.rect_stroke(Rect::from_center_size(c + vec2(x, y) * k, vec2(6.0, 6.0) * k), 0.0, s, StrokeKind::Inside);
                }
                line(&[(1.5, 4.2), (7.0, 4.2)]);
                line(&[(4.2, 1.5), (4.2, 7.0)]);
            }
            Tool::Run => drop(line(&[(-5.0, -7.0), (7.0, 0.0), (-5.0, 7.0), (-5.0, -7.0)])),
            Tool::Terminal => {
                p.rect_stroke(Rect::from_center_size(c, vec2(16.0, 13.0) * k), 0.0, s, StrokeKind::Inside);
                line(&[(-5.0, -3.0), (-2.0, 0.0), (-5.0, 3.0)]);
                line(&[(0.0, 3.0), (5.0, 3.0)]);
            }
            Tool::Cut => {
                line(&[(-5.0, -8.0), (3.0, 3.5)]);
                line(&[(5.0, -8.0), (-3.0, 3.5)]);
                p.circle_stroke(c + vec2(-4.5, 5.5) * k, 2.4 * k, s);
                p.circle_stroke(c + vec2(4.5, 5.5) * k, 2.4 * k, s);
            }
            Tool::Copy => {
                line(&[(-3.0, 4.0), (-7.0, 4.0), (-7.0, -8.0), (3.0, -8.0), (3.0, -4.0)]);
                line(&[(-3.0, -4.0), (7.0, -4.0), (7.0, 8.0), (-3.0, 8.0), (-3.0, -4.0)]);
            }
            Tool::Paste => {
                line(&[(-3.0, -6.0), (-7.0, -6.0), (-7.0, 8.0), (7.0, 8.0), (7.0, -6.0), (3.0, -6.0)]);
                line(&[(-3.0, -4.5), (-3.0, -8.0), (3.0, -8.0), (3.0, -4.5), (-3.0, -4.5)]);
            }
            Tool::Rename | Tool::Bulk => {
                line(&[(-7.0, 7.0), (-6.0, 3.0), (4.0, -7.0), (7.0, -4.0), (-3.0, 6.0), (-7.0, 7.0)]);
                if *t == Tool::Bulk {
                    line(&[(1.0, 7.0), (8.0, 7.0)]);
                }
            }
            Tool::Path => {
                line(&[(-1.0, -4.0), (-4.5, -4.0), (-8.0, 0.0), (-4.5, 4.0), (-1.0, 4.0)]);
                line(&[(1.0, -4.0), (4.5, -4.0), (8.0, 0.0), (4.5, 4.0), (1.0, 4.0)]);
                line(&[(-4.0, 0.0), (4.0, 0.0)]);
            }
            Tool::Shelf => {
                // Una caja con su tapa.
                line(&[(-8.0, -7.0), (8.0, -7.0), (8.0, -3.0), (-8.0, -3.0), (-8.0, -7.0)]);
                line(&[(-7.0, -3.0), (-7.0, 7.0), (7.0, 7.0), (7.0, -3.0)]);
                line(&[(-2.5, 0.5), (2.5, 0.5)]);
            }
            Tool::Tray => {
                line(&[(-8.0, 1.5), (-5.0, -6.5), (5.0, -6.5), (8.0, 1.5), (8.0, 7.0), (-8.0, 7.0), (-8.0, 1.5)]);
                line(&[(-8.0, 1.5), (-3.5, 1.5), (-2.0, 4.0), (2.0, 4.0), (3.5, 1.5), (8.0, 1.5)]);
            }
            Tool::Clear => {
                line(&[(-5.5, -5.5), (5.5, 5.5)]);
                line(&[(5.5, -5.5), (-5.5, 5.5)]);
            }
            Tool::Star => drop(line(&[(-5.0, 8.0), (-5.0, -8.0), (5.0, -8.0), (5.0, 8.0), (0.0, 3.5), (-5.0, 8.0)])),
            Tool::Bin => {
                line(&[(-7.0, -6.0), (7.0, -6.0)]);
                line(&[(-2.5, -6.0), (-2.5, -8.0), (2.5, -8.0), (2.5, -6.0)]);
                line(&[(-5.5, -6.0), (-4.5, 8.0), (4.5, 8.0), (5.5, -6.0)]);
            }
            Tool::Delete => {
                line(&[(-6.0, -6.0), (6.0, 6.0)]);
                line(&[(6.0, -6.0), (-6.0, 6.0)]);
            }
            Tool::New => {
                line(&[(1.0, 8.0), (-6.0, 8.0), (-6.0, -8.0), (3.0, -8.0), (6.0, -5.0), (6.0, 0.0)]);
                line(&[(3.0, 5.0), (9.0, 5.0)]);
                line(&[(6.0, 2.0), (6.0, 8.0)]);
            }
            Tool::Sort => {
                for (y, x) in [(-5.0, 7.0), (0.0, 3.0), (5.0, -1.0)] {
                    line(&[(-7.0, y), (x, y)]);
                }
            }
            Tool::Eye => {
                line(&[(-9.0, 0.0), (-4.5, -4.5), (0.0, -5.5), (4.5, -4.5), (9.0, 0.0), (4.5, 4.5), (0.0, 5.5), (-4.5, 4.5), (-9.0, 0.0)]);
                p.circle_stroke(c, 2.4 * k, s);
            }
            Tool::Reload => {
                line(&(0..=10).map(|i| (-0.3 + i as f32 * 0.52_f32).sin_cos()).map(|(y, x)| (x * 7.0, y * 7.0)).collect::<Vec<_>>());
                line(&[(3.0, -7.5), (4.0, -2.8), (8.7, -3.6)]);
            }
            Tool::All => {
                p.rect_stroke(Rect::from_center_size(c, vec2(15.0, 15.0) * k), 0.0, s, StrokeKind::Inside);
                line(&[(-4.0, 0.0), (-1.0, 3.5), (4.5, -3.5)]);
            }
            Tool::Days => {
                p.rect_stroke(Rect::from_center_size(c + vec2(0.0, 1.0) * k, vec2(15.0, 14.0) * k), 0.0, s, StrokeKind::Inside);
                line(&[(-7.0, -2.0), (7.0, -2.0)]);
                line(&[(-3.5, -8.0), (-3.5, -4.5)]);
                line(&[(3.5, -8.0), (3.5, -4.5)]);
            }
            Tool::Invert => {
                p.rect_stroke(Rect::from_center_size(c, vec2(15.0, 15.0) * k), 0.0, s, StrokeKind::Inside);
                p.add(Shape::convex_polygon(vec![c + vec2(-7.5, 7.5) * k, c + vec2(7.5, -7.5) * k, c + vec2(7.5, 7.5) * k], color, Stroke::NONE));
            }
            Tool::Theme => {
                p.circle_stroke(c, 7.0 * k, s);
                p.add(Shape::convex_polygon((0..=16).map(|i| (i as f32 / 16.0 * std::f32::consts::PI).sin_cos()).map(|(x, y)| c + vec2(x, -y) * 7.0 * k).collect(), color, Stroke::NONE));
            }
            Tool::Undo => {
                line(&[(-3.0, -7.5), (-7.5, -3.0), (-3.0, 1.5)]);
                line(&[(-7.5, -3.0), (3.0, -3.0), (6.5, -1.0), (7.5, 2.0), (6.5, 5.0), (3.0, 7.0), (-2.0, 7.0)]);
            }
            Tool::SearchIn => {
                line(&[(-1.0, 6.5), (-8.0, 6.5), (-8.0, -6.5), (-3.0, -6.5), (-1.5, -4.5), (7.0, -4.5), (7.0, -2.0)]);
                p.circle_stroke(c + vec2(3.0, 2.5) * k, 3.2 * k, s);
                line(&[(5.4, 4.9), (8.5, 8.0)]);
            }
            // Dos hojas, y en la de delante el signo de igual.
            Tool::Dupes => {
                line(&[(-4.0, 4.5), (-7.5, 4.5), (-7.5, -8.0), (3.0, -8.0), (3.0, -5.0)]);
                p.rect_stroke(Rect::from_min_max(c + vec2(-3.5, -4.5) * k, c + vec2(7.5, 8.5) * k), 0.0, s, StrokeKind::Inside);
                line(&[(-0.5, 0.5), (4.5, 0.5)]);
                line(&[(-0.5, 3.8), (4.5, 3.8)]);
            }
            Tool::Pin => {
                line(&[(-4.0, -7.5), (4.0, -7.5)]);
                line(&[(-2.5, -7.5), (-2.5, -1.0), (-5.5, 2.0), (5.5, 2.0), (2.5, -1.0), (2.5, -7.5)]);
                line(&[(0.0, 2.0), (0.0, 8.0)]);
            }
            Tool::Text => {
                line(&[(-3.0, -7.0), (3.0, -7.0)]);
                line(&[(0.0, -7.0), (0.0, 7.0)]);
                line(&[(-3.0, 7.0), (3.0, 7.0)]);
            }
            Tool::Side => {
                p.rect_stroke(Rect::from_center_size(c, vec2(16.0, 13.0) * k), 0.0, s, StrokeKind::Inside);
                line(&[(-3.0, -6.5), (-3.0, 6.5)]);
                line(&[(-6.2, -2.5), (-4.8, -2.5)]);
                line(&[(-6.2, 1.0), (-4.8, 1.0)]);
            }
            Tool::Info => {
                p.circle_stroke(c, 7.5 * k, s);
                line(&[(0.0, -1.0), (0.0, 4.0)]);
                p.circle_filled(c + vec2(0.0, -3.8) * k, 1.0 * k, color);
            }
            Tool::Filter => drop(line(&[(-7.5, -6.5), (7.5, -6.5), (1.8, 0.5), (1.8, 7.0), (-1.8, 5.0), (-1.8, 0.5), (-7.5, -6.5)])),
            Tool::Clock => {
                p.circle_stroke(c, 7.5 * k, s);
                line(&[(0.0, -4.5), (0.0, 0.5), (3.5, 2.5)]);
            }
            Tool::Commands => {
                line(&[(-6.0, -5.0), (-1.0, 0.0), (-6.0, 5.0)]);
                line(&[(1.0, 5.0), (7.0, 5.0)]);
            }
            Tool::Net => {
                p.circle_stroke(c, 7.5 * k, s);
                line(&[(-7.5, 0.0), (7.5, 0.0)]);
                line(&[(0.0, -7.5), (-3.2, -3.0), (-3.2, 3.0), (0.0, 7.5), (3.2, 3.0), (3.2, -3.0), (0.0, -7.5)]);
            }
            Tool::Code => {
                line(&[(-3.5, -5.0), (-8.0, 0.0), (-3.5, 5.0)]);
                line(&[(3.5, -5.0), (8.0, 0.0), (3.5, 5.0)]);
                line(&[(1.5, -6.5), (-1.5, 6.5)]);
            }
            Tool::Menu => {
                for y in [-5.0, 0.0, 5.0] {
                    line(&[(-7.0, y), (7.0, y)]);
                }
            }
            Tool::Keys => {
                p.rect_stroke(Rect::from_center_size(c, vec2(17.0, 11.0) * k), 0.0, s, StrokeKind::Inside);
                for x in [-5.0, -1.7, 1.7, 5.0] {
                    p.circle_filled(c + vec2(x, -2.0) * k, 0.9 * k, color);
                }
                line(&[(-3.5, 2.2), (3.5, 2.2)]);
            }
            Tool::Bar => {
                p.rect_stroke(Rect::from_center_size(c, vec2(17.0, 9.0) * k), 0.0, s, StrokeKind::Inside);
                for x in [-5.0, 0.0, 5.0] {
                    p.circle_filled(c + vec2(x, 0.0) * k, 1.3 * k, color);
                }
            }
            Tool::Settings => {
                for (y, x) in [(-5.0, 3.0), (0.0, -3.0), (5.0, 2.0)] {
                    line(&[(-8.0, y), (8.0, y)]);
                    p.circle_filled(c + vec2(x, y) * k, 2.2 * k, color);
                }
            }
        },
    }
}

/// De donde salen.
struct Source {
    #[cfg(target_os = "linux")]
    theme: platform::theme::Theme,
    /// El de lo elegido en el escritorio.
    #[cfg(target_os = "linux")]
    color: Color32,
}

impl Source {
    fn load(_theme: Option<&str>) -> Self {
        Self {
            #[cfg(target_os = "linux")]
            theme: platform::theme::Theme::load(_theme),
            // Sin KDE, el azul que traen los iconos de Breeze.
            #[cfg(target_os = "linux")]
            color: platform::theme::color().map_or(Color32::from_rgb(0x3d, 0xae, 0xe9), |[r, g, b]| Color32::from_rgb(r, g, b)),
        }
    }

    #[cfg(windows)]
    fn draw(&self, (i, _, px): &Key) -> Option<Pixels> {
        use platform::shell::{icon, Of};
        match i {
            Icon::File(e) => icon(Of::Ext(e), *px),
            Icon::Folder => icon(Of::Folder, *px),
            Icon::Place(p) | Icon::Drive(p) => icon(Of::Path(p), *px).or_else(|| icon(Of::Folder, *px)),
            Icon::Trash => icon(Of::Trash, *px),
            Icon::Server | Icon::Phone | Icon::Named(_) | Icon::Tool(_) => None,
        }
    }

    #[cfg(target_os = "linux")]
    fn draw(&self, (i, size, px): &Key) -> Option<Pixels> {
        let v = |n: &[&str]| n.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let names = match i {
            Icon::File(e) => self.theme.names(e),
            Icon::Folder => v(&["folder", "inode-directory"]),
            Icon::Place(p) => {
                let mut n: Vec<String> = platform::theme::special(p).map(String::from).into_iter().collect();
                n.extend(v(&["folder", "inode-directory"]));
                n
            }
            Icon::Drive(p) => v(if p.starts_with("/run/media") || p.starts_with("/media") { &["drive-removable-media", "drive-harddisk"] } else { &["drive-harddisk", "drive-harddisk-root"] }),
            Icon::Server => v(&["folder-remote", "folder-network", "network-server"]),
            Icon::Phone => v(&["smartphone", "phone", "multimedia-player"]),
            Icon::Trash => v(&["user-trash", "trash-empty"]),
            // Un tema sin ese icono: el de una carpeta, que es lo que es.
            Icon::Named(n) => v(&[n, "folder", "inode-directory"]),
            Icon::Tool(t) => v(match t {
                Tool::Back => &["go-previous"],
                Tool::Forward => &["go-next"],
                Tool::Up => &["go-up"],
                Tool::Home => &["go-home"],
                Tool::Split => &["view-split-left-right"],
                Tool::Look => &["view-preview", "documentinfo"],
                Tool::Search => &["edit-find", "search"],
                Tool::Columns => &["view-file-columns", "view-column"],
                Tool::Detail => &["view-list-tree", "view-list-details"],
                Tool::List => &["view-list-details", "view-list-text"],
                Tool::Compare => &["folder-sync", "vcs-diff", "document-compare"],
                Tool::Icons => &["view-list-icons", "view-grid"],
                Tool::Open => &["document-open"],
                Tool::Tab => &["tab-new"],
                Tool::With => &["document-open-with", "applications-all", "system-run"],
                Tool::Run => &["system-run", "media-playback-start"],
                Tool::Terminal => &["utilities-terminal", "terminal", "dialog-scripts"],
                Tool::Cut => &["edit-cut"],
                Tool::Copy => &["edit-copy"],
                Tool::Paste => &["edit-paste"],
                Tool::Rename => &["edit-rename", "document-edit"],
                Tool::Bulk => &["document-edit", "edit-rename"],
                Tool::Path => &["edit-copy-path", "link", "insert-link"],
                Tool::Shelf => &["archive-insert", "list-add"],
                // Los de los temas son de correo o de borrar: los propios.
                Tool::Tray | Tool::Clear => &[],
                Tool::Star => &["bookmark-new", "bookmarks"],
                Tool::Bin => &["user-trash", "edit-delete"],
                Tool::Delete => &["edit-delete", "edit-delete-shred"],
                Tool::New => &["document-new", "list-add"],
                Tool::Sort => &["view-sort", "view-sort-ascending"],
                Tool::Eye => &["view-visible", "view-hidden"],
                Tool::Reload => &["view-refresh"],
                Tool::Show => &["document-open-folder", "folder-open"],
                Tool::All => &["edit-select-all"],
                Tool::Days => &["view-calendar-day", "view-calendar", "office-calendar"],
                Tool::Undo => &["edit-undo"],
                Tool::Invert => &["edit-select-invert"],
                Tool::Theme => &[],
                // En los temas no hay uno para buscar en otro sitio: el propio, que se distingue del de buscar.
                Tool::SearchIn | Tool::Dupes => &[],
                Tool::Pin => &["window-pin", "pin"],
                Tool::Text => &["edit-rename", "document-edit"],
                Tool::Side => &["view-sidetree", "sidebar-show"],
                Tool::Info => &["documentinfo", "help-about"],
                Tool::Filter => &["view-filter"],
                // El de Breeze, en pequeño, parece una lupa.
                Tool::Clock => &[],
                Tool::Commands => &[],
                Tool::Net => &["folder-remote", "network-connect"],
                Tool::Code => &["code-context", "format-text-code", "dialog-scripts"],
                Tool::Menu => &["application-menu", "open-menu-symbolic"],
                Tool::Keys => &["input-keyboard", "configure-shortcuts"],
                Tool::Bar => &["configure-toolbars"],
                Tool::Settings => &["configure", "preferences-system", "settings-configure"],
            }),
        };
        // Breeze dibuja las carpetas pequeñas solo con un trazo: en los paneles se usa siempre la de color, que se distingue mejor.
        let size = if *i == Icon::Folder { (*size).max(32) } else { *size };
        let f = self.theme.find(&names, size, (*px as f32 / size as f32).round().max(1.0) as u32)?;
        let b = std::fs::read(&f).ok()?;
        if f.extension().is_some_and(|e| e == "png") {
            return core_preview::png(&b);
        }
        core_preview::svg_icon(tint(&String::from_utf8_lossy(&b), self.color).as_bytes(), *px)
    }
}

/// Los iconos de un solo color de KDE dicen de que color es cada parte, para ponerlos del tono de la ventana.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn tint(svg: &str, high: Color32) -> String {
    let Some(at) = svg.find("current-color-scheme") else { return svg.into() };
    let Some((a, z)) = svg[at..].find('>').map(|i| at + i + 1).and_then(|a| Some((a, a + svg[a..].find("</style>")?))) else { return svg.into() };
    let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    let style: String = [("Text", hex(*TEXT)), ("ButtonText", hex(*TEXT)), ("ViewText", hex(*TEXT)), ("Background", hex(*crate::ink::BG2)), ("ViewBackground", hex(*crate::ink::BG)), ("Highlight", hex(high)), ("ButtonFocus", hex(high)), ("Accent", hex(high)), ("NegativeText", hex(*crate::ink::RED)), ("NeutralText", hex(*crate::ink::AMBER)), ("PositiveText", hex(*crate::ink::GREEN))]
        .iter()
        .map(|(n, c)| format!(".ColorScheme-{n}{{color:{c};}}"))
        .collect();
    format!("{}{style}{}", &svg[..a], &svg[z..])
}

/// El icono de un archivo por su nombre.
pub fn of(name: &str, dir: bool) -> Icon {
    if dir {
        return Icon::Folder;
    }
    let low = name.to_lowercase();
    let mut ext = low.rsplit_once('.').filter(|(a, _)| !a.is_empty()).map_or("", |(_, e)| e);
    if let Some(i) = low.rfind(".tar.").filter(|i| *i > 0) {
        ext = &low[i + 1..];
    }
    // Un trozo de un comprimido partido lleva el icono de lo que es.
    if core_vfs::is_volume(&low, ext) {
        ext = match ext.as_bytes()[0] {
            b'r' => "rar",
            b'z' => "zip",
            _ => low[..low.len() - 4].rsplit_once('.').map_or("", |(_, e)| e),
        };
    }
    // Lo que va tras el ultimo punto puede no ser una extension, y cada una distinta se guarda.
    Icon::File(if ext.len() <= 12 { ext.into() } else { String::new() })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn por_el_nombre() {
        assert_eq!(of("Foto.JPG", false), Icon::File("jpg".into()));
        assert_eq!(of("a.tar.gz", false), Icon::File("tar.gz".into()));
        assert_eq!(of(".oculto", false), Icon::File(String::new()));
        assert_eq!(of("x.y", true), Icon::Folder);
        for (n, e) in [("a.zip.001", "zip"), ("A.7Z.012", "7z"), ("a.r00", "rar"), ("a.z01", "zip"), ("a.part2.rar", "rar"), ("a.001", "001")] {
            assert_eq!(of(n, false), Icon::File(e.into()), "{n}");
        }
    }
    #[test]
    fn colores_de_kde() {
        let s = tint("<svg><style id=\"current-color-scheme\">.ColorScheme-Text{color:#232629}</style><path class=\"ColorScheme-Text\" style=\"fill:currentColor\" d=\"M0 0h9v9H0z\"/></svg>", Color32::BLUE);
        assert!(s.contains(".ColorScheme-Highlight{color:#0000ff;}") && s.contains(".ColorScheme-Accent{color:#0000ff;}"));
        assert!(s.contains(".ColorScheme-Text{color:#e4e4e7;}") && !s.contains("#232629") && s.contains("<path"), "{s}");
        assert_eq!(tint("<svg/>", Color32::BLUE), "<svg/>");
    }
}
