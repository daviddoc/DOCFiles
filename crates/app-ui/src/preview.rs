//! La vista previa: que se quiere ver, a que tamaño y por donde va, y el dibujo de lo que no es un documento.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_preview::pdftext::{self, Word, Words};
use core_preview::{Eye, How, Names, Player, Preview, Previewer, Raster, Rasters, Sheet, Source, Stage, Sum, Tint, Video, What, KINDS};
use core_vfs::{Changed, View};
use eframe::egui::scroll_area::ScrollSource;
use eframe::egui::text::{LayoutJob, LayoutSection, TextFormat};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, ScrollArea, Sense, Stroke, TextureHandle, UiBuilder, Vec2};

use crate::app::plural;
use crate::mark::{Pen, Sel};
use crate::tab::name_of;
use crate::view::{date, icon, line, sans, size, BG, BG2, DIM, HOVER, LINE, TEXT};

/// Lo que se puede hacer con lo que se esta viendo.
#[derive(Clone, Copy, PartialEq)]
pub enum Act {
    In,
    Out,
    Fit,
    /// A la pagina siguiente o a la anterior; si no hay paginas, una pantalla.
    Page(i32),
    Top,
    End,
}

/// Por donde va cada sitio en el que se ve: la columna y el visor pueden enseñar lo mismo a la vez.
#[derive(Default)]
struct State {
    /// 0: sin tocar.
    zoom: f32,
    off: Vec2,
    /// Lo que mide cada trozo. Hasta que se dibuja es una estimacion.
    heights: Vec<f32>,
    key: (u32, u32),
    /// El trozo o la pagina que se esta viendo, y cuantos hay.
    at: usize,
    count: usize,
    /// A donde ir en el proximo fotograma.
    go: Option<usize>,
    by: f32,
    sheet: usize,
    /// De una pieza: cuanto se ha girado, y desde cuando se mueve.
    turn: Vec2,
    moved: Option<Instant>,
    sel: Sel,
}

impl State {
    fn zoom(&self) -> f32 {
        if self.zoom == 0.0 { 1.0 } else { self.zoom }
    }
    /// Aplica el salto pendiente, sin pasarse de `total`.
    fn jump(&mut self, total: f32, view: f32) {
        self.off.y = (self.off.y + std::mem::take(&mut self.by) * view).clamp(0.0, (total - view).max(0.0));
    }
    /// `at`: el punto de la vista que no se tiene que mover.
    fn set_zoom(&mut self, z: f32, at: Vec2) {
        let old = self.zoom();
        let z = z.clamp(0.2, 12.0);
        self.zoom = if (z - 1.0).abs() < 0.02 { 0.0 } else { z };
        self.off = (self.off + at) * (self.zoom() / old) - at;
    }
}

/// Lo preparado para dibujar una vista previa concreta.
#[derive(Default)]
pub struct Kit {
    of: Option<Arc<Preview>>,
    base: Option<TextureHandle>,
    big: Option<Rasters>,
    /// Paginas, fotos o la imagen ampliada: el ancho pedido y la textura.
    shown: HashMap<usize, (u32, TextureHandle)>,
    /// Lo que se ha dibujado en este fotograma.
    asked: Vec<(usize, u32)>,
    /// Que numero de foto es cada una de un documento.
    pics: HashMap<usize, usize>,
    /// Lineas de cada trozo de texto.
    lines: Vec<u32>,
    stage: Option<Stage>,
    /// La pieza dibujada, y desde donde.
    solid: Option<(Eye, TextureHandle)>,
    /// El texto de las paginas de un PDF: `None`, pedido.
    words: HashMap<usize, Option<Vec<Word>>>,
    reader: Option<Words>,
}

impl Kit {
    fn ask(&mut self, i: usize, points: f32, ctx: &egui::Context) {
        // De cien en cien, para no volver a dibujar por cada pixel.
        let px = ((points * ctx.pixels_per_point() / 100.0).ceil() as u32 * 100).clamp(100, 6000);
        match self.asked.iter_mut().find(|a| a.0 == i) {
            Some(a) => a.1 = a.1.max(px),
            None => self.asked.push((i, px)),
        }
    }
    pub fn get(&self, i: usize) -> Option<egui::TextureId> {
        self.shown.get(&i).map(|t| t.1.id())
    }
    /// La foto de un documento, y se pide si no esta.
    pub fn picture(&mut self, img: &core_preview::Image, points: f32, ctx: &egui::Context) -> Option<egui::TextureId> {
        let i = *self.pics.get(&(std::ptr::from_ref(img) as usize))?;
        self.ask(i, points, ctx);
        self.get(i)
    }
}

pub struct Look {
    ctx: egui::Context,
    dirs: Vec<PathBuf>,
    prev: Previewer,
    want: Option<(PathBuf, bool)>,
    since: Instant,
    kit: Kit,
    states: HashMap<&'static str, State>,
    /// Ver el codigo de un dibujo, o el texto de un CSV.
    code: bool,
    media: Option<Media>,
    /// El fotograma que se esta viendo, y su hora.
    film: Option<(TextureHandle, f64)>,
    /// Se ha pedido reproducir lo elegido antes de tenerlo.
    eager: bool,
    /// Lo mismo, para lo que se va a elegir en el fotograma que viene.
    cued: bool,
    /// Los puntos que hay para el video.
    room: (u32, u32),
    volume: f32,
    /// Se ha pedido en el menu del raton.
    wants_copy: bool,
    /// El texto de un PDF que se esta copiando.
    copying: Option<std::sync::mpsc::Receiver<String>>,
    /// Donde se ha dibujado en este fotograma.
    pub spot: Option<Rect>,
}

/// Lo que se queria copiar de un PDF no tenia texto.
pub fn bare() -> egui::Id {
    egui::Id::unique("pdf sin texto")
}

/// Lo que esta sonando o viendose.
enum Media {
    Audio(Player),
    Video(Video),
    /// No ha podido empezar.
    Bad(String),
}

impl Media {
    fn playing(&self) -> bool {
        match self {
            Self::Audio(p) => p.playing(),
            Self::Video(v) => v.playing(),
            Self::Bad(_) => false,
        }
    }
    fn toggle(&self) {
        match self {
            Self::Audio(p) => p.toggle(),
            Self::Video(v) => v.toggle(),
            Self::Bad(_) => {}
        }
    }
    fn pos(&self) -> f64 {
        match self {
            Self::Audio(p) => p.pos(),
            Self::Video(v) => v.pos(),
            Self::Bad(_) => 0.0,
        }
    }
    fn secs(&self) -> Option<f64> {
        match self {
            Self::Audio(p) => p.secs,
            Self::Video(v) => v.secs(),
            Self::Bad(_) => None,
        }
    }
    fn seek(&self, at: f64) {
        match self {
            Self::Audio(p) => p.seek(at),
            Self::Video(v) => v.seek(at),
            Self::Bad(_) => {}
        }
    }
    fn volume(&self, v: f32) {
        match self {
            Self::Audio(p) => p.volume(v),
            Self::Video(p) => p.volume(v),
            Self::Bad(_) => {}
        }
    }
    fn error(&self) -> Option<String> {
        match self {
            Self::Audio(p) => p.error(),
            Self::Video(v) => v.error(),
            Self::Bad(e) => Some(e.clone()),
        }
    }
}

/// Lo que se espera antes de quitar la anterior: un hueco parpadearia al bajar por la lista.
const HOLD: Duration = Duration::from_millis(120);
const FOOT: f32 = 44.0;
const UV: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

fn texture(ctx: &egui::Context, size: [usize; 2], rgba: &[u8]) -> TextureHandle {
    ctx.load_texture("vista previa", egui::ColorImage::from_rgba_unmultiplied(size, rgba), egui::TextureOptions::LINEAR)
}

impl Look {
    /// Donde puede estar la carpeta `tools`: junto al programa o con la configuracion.
    pub fn dirs(config: Option<&PathBuf>) -> Vec<PathBuf> {
        let exe = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
        exe.into_iter().chain(config.cloned()).collect()
    }
    pub fn new(ctx: &egui::Context, config: Option<&PathBuf>) -> Self {
        let dirs = Self::dirs(config);
        let c = ctx.clone();
        let prev = Previewer::new(dirs.clone(), move || c.request_repaint());
        Self { ctx: ctx.clone(), dirs, prev, want: None, since: Instant::now(), kit: Kit::default(), states: HashMap::new(), code: false, media: None, film: None, eager: false, cued: false, room: (1280, 720), volume: 0.8, wants_copy: false, copying: None, spot: None }
    }

    /// Una vez por fotograma, antes de dibujar.
    pub fn want(&mut self, w: Option<(PathBuf, bool)>, view: View) {
        let same = self.want.as_ref().map(|w| &w.0) == w.as_ref().map(|w| &w.0);
        if !same {
            self.states.clear();
            self.code = false;
            (self.media, self.film, self.eager) = (None, None, false);
        }
        self.eager |= std::mem::take(&mut self.cued);
        match &w {
            Some((p, deep)) => {
                if self.prev.ask(p, view, How { deep: *deep, code: self.code }) && !same {
                    self.since = Instant::now();
                }
            }
            None if self.want.is_some() => {
                self.prev.clear();
                self.kit = Kit::default();
            }
            None => {}
        }
        self.want = w;
        // Lo dibujado en el fotograma anterior es lo que hay que tener.
        let k = &mut self.kit;
        if let Some(b) = &k.big {
            for Raster { index, width, rgba, size } in b.take() {
                k.shown.insert(index, (width, texture(&self.ctx, size, &rgba)));
            }
            b.want(&k.asked);
            k.shown.retain(|i, _| k.asked.iter().any(|a| a.0 == *i));
        }
        k.asked.clear();
        if let Some(r) = &k.reader {
            k.words.extend(r.take().map(|(i, w)| (i, Some(w))));
        }
        if let Some(t) = self.copying.as_ref().and_then(|r| r.try_recv().ok()) {
            self.copying = None;
            if t.is_empty() {
                self.ctx.data_mut(|d| d.insert_temp(bare(), ()));
            } else {
                self.ctx.copy_text(t);
            }
        }
    }
    /// Hay texto elegido.
    pub fn picked(&self) -> bool {
        self.states.values().any(|s| s.sel.on())
    }
    /// Lo copia, si lo hay.
    pub fn copy(&mut self) -> bool {
        let (Some(v), Some(s)) = (self.kit.of.clone(), self.states.values().find(|s| s.sel.on())) else { return false };
        if let What::Pages { sizes } = &v.what {
            let (a, b) = s.sel.range();
            let b = if b.0 >= sizes.len() { (sizes.len() - 1, usize::MAX, usize::MAX) } else { b };
            let (tx, rx) = std::sync::mpsc::channel();
            let (file, dirs, ctx) = (v.file.clone(), self.dirs.clone(), self.ctx.clone());
            // Puede haber paginas que no se han visto. Un PDF muy roto falla en su hilo.
            let _ = std::thread::Builder::new().name(core_preview::THREAD.into()).stack_size(16 << 20).spawn(move || {
                let _ = tx.send(pdftext::between(&file, &dirs, a, b));
                ctx.request_repaint();
            });
            self.copying = Some(rx);
            return true;
        }
        let Some(t) = s.sel.copy(&v, s.sheet) else { return false };
        self.ctx.copy_text(t);
        true
    }
    /// Elige todo el texto. `false`: lo que se ve no tiene.
    pub fn pick_all(&mut self) -> bool {
        if !self.kit.of.as_ref().is_some_and(|v| matches!(v.what, What::Text { .. } | What::Doc(_) | What::Sheets(_) | What::Pages { .. })) {
            return false;
        }
        self.states.values_mut().for_each(|s| s.sel.all());
        self.ctx.request_repaint();
        true
    }
    pub fn unpick(&mut self) -> bool {
        self.states.values_mut().fold(false, |a, s| s.sel.clear() | a)
    }
    pub fn path(&self) -> Option<&Path> {
        self.want.as_ref().map(|w| w.0.as_path())
    }
    pub fn again(&mut self) {
        self.prev.again();
    }
    /// Ha cambiado algo en esa carpeta. De una que se esta sumando no se hace caso: volveria a empezar una y otra vez.
    pub fn changed(&mut self, dir: &Path, names: &Changed) {
        let one = |p: &Path| names.as_ref().is_none_or(|n| p.file_name().is_some_and(|f| n.contains(f)));
        if self.want.as_ref().is_some_and(|(p, deep)| p.parent() == Some(dir) && one(p) || p == dir && !deep) {
            self.prev.again();
        }
    }
    pub fn code(&mut self) {
        if self.kit.of.as_ref().is_some_and(|v| v.code) {
            self.code ^= true;
            self.states.clear();
        }
    }
    pub fn act(&mut self, place: &'static str, a: Act) {
        let sheets = self.kit.of.as_ref().map_or(0, |v| if let What::Sheets(s) = &v.what { s.len() } else { 0 });
        let pages = self.kit.of.as_ref().is_some_and(|v| matches!(v.what, What::Pages { .. }));
        let solid = self.kit.of.as_ref().is_some_and(|v| matches!(v.what, What::Solid(_)));
        let s = self.states.entry(place).or_default();
        if solid {
            s.moved = Some(Instant::now());
            // En lugar de paginas, un octavo de vuelta; y de principio y final, desde arriba y de frente.
            match a {
                Act::In => s.set_zoom(s.zoom() * 1.2, Vec2::ZERO),
                Act::Out => s.set_zoom(s.zoom() / 1.2, Vec2::ZERO),
                Act::Fit => *s = State::default(),
                Act::Page(n) => s.turn.x += n as f32 * std::f32::consts::FRAC_PI_4,
                Act::Top => s.turn = vec2(-Eye::TURN, std::f32::consts::FRAC_PI_2 - Eye::TILT),
                Act::End => s.turn = vec2(-Eye::TURN, -Eye::TILT),
            }
            self.ctx.request_repaint();
            return;
        }
        match a {

            Act::In => s.set_zoom(s.zoom() * 1.2, Vec2::ZERO),
            Act::Out => s.set_zoom(s.zoom() / 1.2, Vec2::ZERO),
            Act::Fit => s.set_zoom(1.0, Vec2::ZERO),
            Act::Page(n) if sheets > 1 => (s.sheet, s.off) = ((s.sheet as i32 + n).clamp(0, sheets as i32 - 1) as usize, Vec2::ZERO),
            Act::Page(n) if pages => s.go = Some((s.at as i32 + n).clamp(0, s.count.max(1) as i32 - 1) as usize),
            Act::Page(n) => s.by = n as f32 * 0.9,
            Act::Top => s.off.y = 0.0,
            Act::End => s.off.y = f32::MAX / 4.0,
        }
        self.ctx.request_repaint();
    }
    /// Reproduce o para. `false`: no es un audio ni un video.
    pub fn play(&mut self) -> bool {
        // Todavia se ve lo anterior: se reproduce lo nuevo en cuanto llegue.
        if self.want.is_some() && self.kit.of.as_ref().map(|v| v.path.as_path()) != self.path() {
            self.eager = true;
            return true;
        }
        let Some(v) = self.kit.of.clone().filter(|v| v.video || matches!(v.what, What::Audio { .. })) else { return false };
        match &self.media {
            Some(m) if m.error().is_none() => m.toggle(),
            _ => {
                let c = self.ctx.clone();
                // Al oido, la mitad del mando es bastante menos de la mitad.
                let vol = self.volume * self.volume;
                let own = if v.video { Err(String::new()) } else { Player::new(&v.file, vol, move || c.request_repaint()) };
                let c = self.ctx.clone();
                self.film = None;
                self.media = Some(match own {
                    Ok(p) => Media::Audio(p),
                    // Con un margen de nada, egui dibuja una vez por aviso y no dos.
                    // Un OGG puede llevar dentro Opus, que nuestro reproductor de audio no conoce.
                    Err(e) => match core_preview::ffmpeg(&self.dirs) {
                        None if !v.video && !cfg!(windows) => Media::Bad(e),
                        x => Media::Video(Video::new(&v.file, x, vol, self.room, move || c.request_repaint_after(Duration::from_millis(1)))),
                    },
                });
            }
        }
        true
    }
    /// Reproducir lo que se elija ahora, cuando llegue.
    pub fn cue(&mut self) {
        self.cued = true;
        self.ctx.request_repaint();
    }
    /// Lo elegido se puede reproducir.
    pub fn playable(&self) -> bool {
        self.kit.of.as_ref().is_some_and(|v| v.video || matches!(v.what, What::Audio { .. }))
    }
    /// Hay algo sonando o viendose, aunque este en pausa.
    pub fn on(&self) -> bool {
        self.media.is_some()
    }
    /// Adelanta o atrasa.
    pub fn skip(&mut self, secs: f64) {
        if let Some(m) = &self.media {
            m.seek((m.pos() + secs).max(0.0));
            self.ctx.request_repaint();
        }
    }
    /// Solo si es una imagen y ya ha llegado.
    pub fn image(&mut self) -> Option<(egui::TextureId, Vec2)> {
        let v = self.prev.get().filter(|v| Some(v.path.as_path()) == self.path())?;
        let What::Image { real, .. } = &v.what else { return None };
        let real = vec2(real.0 as f32, real.1 as f32);
        self.prepare(&v);
        self.kit.base.as_ref().map(|t| (t.id(), real))
    }

    fn prepare(&mut self, v: &Arc<Preview>) {
        if self.kit.of.as_ref().is_some_and(|o| Arc::ptr_eq(o, v)) {
            return;
        }
        let mut k = Kit { of: Some(v.clone()), ..Kit::default() };
        let wake = {
            let c = self.ctx.clone();
            move || c.request_repaint()
        };
        match &v.what {
            What::Image { rgba, size, real, vector } => {
                k.base = Some(texture(&self.ctx, *size, rgba));
                if *vector {
                    k.big = Some(Rasters::new(Source::Svg(v.file.clone()), wake));
                } else if size[0] < real.0 as usize {
                    k.big = Some(Rasters::new(Source::Image(v.file.clone()), wake));
                }
            }
            What::Audio { cover: Some((rgba, size)), .. } => k.base = Some(texture(&self.ctx, *size, rgba)),
            What::Pages { .. } => {
                k.big = Some(Rasters::new(Source::Pdf { path: v.file.clone(), dirs: self.dirs.clone() }, wake.clone()));
                k.reader = Some(Words::new(v.file.clone(), self.dirs.clone(), wake));
            }
            What::Solid(m) => k.stage = Some(Stage::new(m.clone(), wake)),
            What::Doc(d) => {
                crate::paper::bold(&self.ctx);
                k.pics = core_preview::images(d).into_iter().enumerate().map(|(i, p)| (std::ptr::from_ref(p) as usize, i)).collect();
                if !k.pics.is_empty() {
                    k.big = Some(Rasters::new(Source::Doc(d.clone()), wake));
                }
            }
            What::Text { text, parts, .. } => k.lines = parts.iter().map(|p| text[p.clone()].bytes().filter(|b| *b == b'\n').count().max(1) as u32).collect(),
            _ => {}
        }
        self.kit = k;
    }

    /// `place` distingue dos dibujos a la vez del mismo archivo.
    pub fn draw(&mut self, ui: &mut egui::Ui, r: Rect, place: &'static str, accent: Color32) {
        self.spot = Some(r.intersect(ui.clip_rect()));
        let Some((want, _)) = self.want.clone() else { return };
        let got = self.prev.get();
        let old = got.as_ref().is_some_and(|v| v.path != want);
        let waited = self.since.elapsed();
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        p.rect_filled(r, 0.0, BG);
        let Some(v) = got.filter(|_| !old || waited < HOLD) else {
            if waited > HOLD * 3 {
                p.text(r.center(), Align2::CENTER_CENTER, "Leyendo…", sans(13.0), DIM);
            } else {
                ui.ctx().request_repaint_after(HOLD * 3 - waited + Duration::from_millis(5));
            }
            line(&p, pos2(r.left() + 12.0, r.bottom() - 34.0), &name_of(&want), sans(13.0), TEXT, r.width() - 24.0);
            return;
        };
        if old {
            ui.ctx().request_repaint_after(HOLD - waited);
        }
        self.prepare(&v);
        if !old && std::mem::take(&mut self.eager) {
            self.play();
        }
        let mut s = self.states.remove(place).unwrap_or_default();
        let body = Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - FOOT));
        // Ctrl y la rueda, o dos dedos.
        if ui.rect_contains_pointer(body) {
            let z = ui.input(|i| i.zoom_delta());
            if z != 1.0 {
                let at = ui.input(|i| i.pointer.hover_pos()).map_or(Vec2::ZERO, |p| p - body.min);
                s.set_zoom(s.zoom() * z, at);
            }
        }
        ui.scope_builder(UiBuilder::new().max_rect(body).id_salt((place, "cuerpo")), |ui| {
            ui.set_clip_rect(body.intersect(ui.clip_rect()));
            self.body(ui, body, &mut s, place, &v, accent);
        });
        let acts = self.foot(ui, r.with_min_y(body.bottom()), place, &s, &v);
        self.states.insert(place, s);
        if std::mem::take(&mut self.wants_copy) {
            self.copy();
        }
        for a in acts {
            self.act(place, a);
        }
    }

    fn body(&mut self, ui: &mut egui::Ui, r: Rect, s: &mut State, place: &'static str, v: &Preview, accent: Color32) {
        let id = (place, &v.path);
        let ctx = ui.ctx().clone();
        let z = s.zoom();
        // Una pagina escaneada no tiene texto: ahi arrastrar sigue moviendola.
        let flat = matches!(v.what, What::Pages { .. }) && self.kit.words.get(&s.at).is_none_or(|w| w.as_ref().is_some_and(Vec::is_empty));
        let pick = matches!(v.what, What::Text { .. } | What::Doc(_) | What::Sheets(_)) || matches!(v.what, What::Pages { .. }) && (!flat || s.sel.on());
        let mut sel = std::mem::take(&mut s.sel);
        let resp = pick.then(|| sel.begin(ui, r, id, accent));
        // Con el dedo se desplaza; con el raton se elige.
        let pull = if pick && !ctx.input(|i| i.any_touches()) { ScrollSource::MOUSE_WHEEL | ScrollSource::SCROLL_BAR } else { ScrollSource::ALL };
        let sheet = s.sheet;
        match &v.what {
            What::Image { real, .. } if v.video => self.video(ui, r, vec2(real.0 as f32, real.1 as f32), accent),
            What::Image { size, real, vector, .. } => {
                let real = vec2(real.0 as f32, real.1 as f32) / ctx.pixels_per_point();
                let room = r.size() - Vec2::splat(24.0);
                let fit = (room.x / real.x).min(room.y / real.y);
                // Se reduce para que quepa; una foto pequena no se agranda, un dibujo si.
                let fit = real * if *vector { fit } else { fit.min(1.0) };
                let want = fit * z;
                // Con la reducida no basta: se pide la buena.
                if want.x * ctx.pixels_per_point() > size[0] as f32 * 1.1 && self.kit.big.is_some() {
                    self.kit.ask(0, want.x.min(if *vector { f32::MAX } else { real.x }), &ctx);
                }
                let tex = self.kit.get(0).or(self.kit.base.as_ref().map(|t| t.id()));
                pan(ui, r, id, s, want + Vec2::splat(24.0), |ui, c| {
                    if let Some(t) = tex {
                        ui.painter().image(t, Rect::from_center_size(c.center(), want), UV, Color32::WHITE);
                    }
                });
            }
            What::Pages { sizes } => {
                let w = (r.width() - 24.0).min(820.0) * z;
                let kit = &mut self.kit;
                flow(ui, r, id, s, pull, sizes.len(), w, 10.0, &|i| w * sizes[i].1 / sizes[i].0.max(1.0), &mut |ui, i, w| {
                    let (rr, _) = ui.allocate_exact_size(vec2(w, w * sizes[i].1 / sizes[i].0.max(1.0)), Sense::hover());
                    kit.ask(i, w, ui.ctx());
                    ui.painter().rect_filled(rr, 0.0, Color32::WHITE);
                    if let Some(t) = kit.get(i) {
                        ui.painter().image(t, rr, UV, Color32::WHITE);
                    }
                    match kit.words.get(&i) {
                        Some(Some(w)) => sel.page(ui.painter(), rr, i, w),
                        Some(None) => {}
                        None => {
                            kit.words.insert(i, None);
                            if let Some(r) = &kit.reader {
                                r.ask(i);
                            }
                        }
                    }
                });
            }
            What::Doc(d) => {
                let w = (r.width() - 40.0).min(820.0 * z.max(1.0));
                let kit = &mut self.kit;
                flow(ui, r, id, s, pull, d.blocks.len(), w, 0.0, &|i| crate::paper::guess(&d.blocks[i], w, z), &mut |ui, i, w| crate::paper::block(ui, &d.blocks[i], w, z, kit, &mut Pen { sel: &mut sel, piece: i, next: 0 }));
            }
            What::Text { text, parts, tint, cut } => {
                let lines = &self.kit.lines;
                let w = r.width() - 24.0;
                let font = FontId::monospace(12.0 * z);
                let row = ctx.fonts_mut(|f| f.row_height(&font));
                let n = parts.len() + usize::from(*cut);
                flow(ui, r, id, s, pull, n, w, 0.0, &|i| lines.get(i).map_or(30.0, |l| *l as f32 * row), &mut |ui, i, _| {
                    let Some(p) = parts.get(i) else {
                        ui.label(egui::RichText::new("La vista previa llega hasta aquí. Pulsa Intro para abrir el archivo entero.").size(12.0).color(DIM));
                        return;
                    };
                    // El ultimo salto de linea lo pone ya el trozo siguiente.
                    let end = p.end - usize::from(text[p.clone()].ends_with('\n'));
                    let from = tint.partition_point(|t| t.0.end <= p.start);
                    let mut j = job(&text[p.start..end], tint[from..].iter().take_while(|t| t.0.start < end).map(|(r, t)| (r.start.max(p.start) - p.start..r.end.min(end) - p.start, *t)), &font);
                    j.wrap.max_width = w;
                    Pen { sel: &mut sel, piece: i, next: 0 }.put(ui, j);
                });
            }
            What::Sheets(v) => {
                s.sheet = s.sheet.min(v.len() - 1);
                grid(ui, r, id, s, pull, &mut sel, &v[s.sheet]);
            }
            What::Solid(_) => self.solid(ui, r, s, id),
            What::Audio { secs, title, artist, album, .. } => self.audio(ui, r, *secs, title, artist, album, accent),
            What::Folder { names, sum, archive } => folder(ui, r, id, names, sum.as_ref(), *archive, accent),
            What::Nothing(why) => {
                let g = ui.painter().layout(why.clone(), sans(13.0), DIM, r.width() - 24.0);
                ui.painter().galley(r.center() - g.size() / 2.0, g, DIM);
            }
        }
        if s.sheet != sheet {
            sel.clear();
        }
        if let Some(resp) = resp {
            s.off += sel.end(ui, r, &resp);
            let on = sel.on();
            let (mut copy, mut all) = (false, false);
            resp.context_menu(|ui| {
                copy = ui.add_enabled(on, egui::Button::new("Copiar el texto elegido (Ctrl+C)")).clicked();
                all = ui.button("Elegir todo el texto").clicked();
            });
            if all {
                sel.all();
            }
            self.wants_copy |= copy;
        }
        s.sel = sel;
    }

    /// Nombre, datos y botones. Devuelve lo que se ha pulsado.
    fn foot(&mut self, ui: &mut egui::Ui, r: Rect, place: &str, s: &State, v: &Preview) -> Vec<Act> {
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        let mut facts = Vec::new();
        let (mut zoom, mut pages) = (false, None);
        match &v.what {
            What::Image { .. } if v.video => {}
            What::Image { real, .. } => {
                zoom = true;
                if v.extra.is_empty() {
                    facts.push(format!("{} × {}", real.0, real.1));
                }
            }
            What::Pages { sizes } => {
                zoom = true;
                pages = Some((s.at.min(sizes.len() - 1), sizes.len()));
                facts.push(plural(sizes.len(), "página", "páginas"));
            }
            What::Sheets(v) => {
                zoom = true;
                let h = &v[s.sheet.min(v.len() - 1)];
                if v.len() > 1 {
                    pages = Some((s.sheet, v.len()));
                    facts.push(h.name.clone());
                }
                facts.push(format!("{}{}", if h.cut { "más de " } else { "" }, plural(h.rows.len(), "fila", "filas")));
            }
            What::Doc(_) => zoom = true,
            What::Solid(m) => {
                zoom = true;
                facts.push(m.size.map(|x| short(x)).join(" × "));
                facts.push(plural(m.tris.len(), "triángulo", "triángulos"));
            }
            What::Text { parts, .. } => {
                zoom = true;
                let n: u32 = self.kit.lines.iter().take(parts.len()).sum();
                facts.push(plural(n as usize, "línea", "líneas"));
            }
            What::Folder { names, archive, .. } => {
                facts.push(plural(names.total, "elemento", "elementos"));
                if *archive {
                    facts.push(format!("{} fuera", size(names.bytes)));
                    if names.locked {
                        facts.push("con contraseña".into());
                    }
                }
            }
            _ => {}
        }
        facts.extend((!v.extra.is_empty()).then(|| v.extra.clone()));
        facts.extend((!v.dir && v.modified.is_some()).then(|| size(v.size)));
        facts.extend(v.modified.is_some().then(|| date(v.modified)));

        let mut x = r.right() - 8.0;
        let y = r.top() + 11.0;
        let mut out = Vec::new();
        let mut button = |ui: &mut egui::Ui, text: &str, w: f32, tip: &str| {
            let b = Rect::from_center_size(pos2(x - w / 2.0, y), vec2(w, 20.0));
            x -= w;
            let resp = ui.interact(b, ui.scope_id().with((place, tip)), Sense::click());
            if resp.hovered() {
                p.rect_filled(b, 0.0, HOVER);
            }
            p.text(b.center(), Align2::CENTER_CENTER, text, sans(13.0), if resp.hovered() { TEXT } else { DIM });
            let hit = resp.clicked();
            resp.on_hover_text(tip);
            hit
        };
        if zoom {
            if button(ui, "+", 22.0, "Acercar (Ctrl y +)") {
                out.push(Act::In);
            }
            if button(ui, &format!("{:.0} %", s.zoom() * 100.0), 46.0, "Ajustar (Ctrl y 0)") {
                out.push(Act::Fit);
            }
            if button(ui, "−", 22.0, "Alejar (Ctrl y -)") {
                out.push(Act::Out);
            }
        }
        if let Some((i, n)) = pages {
            if button(ui, "›", 22.0, "Siguiente (Ctrl+AvPág)") {
                out.push(Act::Page(1));
            }
            let t = format!("{} / {n}", i + 1);
            button(ui, &t, 14.0 + t.len() as f32 * 6.5, "Página u hoja");
            if button(ui, "‹", 22.0, "Anterior (Ctrl+RePág)") {
                out.push(Act::Page(-1));
            }
        }
        if v.code {
            let t = match (self.code, &v.what) {
                (false, _) if v.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) => "Código",
                (false, _) => "Texto",
                (true, _) => "Volver",
            };
            if button(ui, t, 56.0, "Cambiar de vista (Ctrl+U)") {
                self.code();
            }
        }
        line(&p, pos2(r.left() + 12.0, y), &name_of(&v.path), sans(13.0), TEXT, x - r.left() - 18.0);
        line(&p, pos2(r.left() + 12.0, r.top() + 30.0), &facts.join("   "), FontId::monospace(11.5), DIM, r.width() - 24.0);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn audio(&mut self, ui: &mut egui::Ui, r: Rect, secs: Option<f64>, title: &str, artist: &str, album: &str, accent: Color32) {
        let p = ui.painter().clone();
        let w = (r.width() - 32.0).min(420.0);
        let cover = self.kit.base.as_ref().map(|t| (t.id(), t.resolution_vec2()));
        let side = if cover.is_some() { (r.height() - 170.0).min(w).clamp(0.0, 280.0) } else { 0.0 };
        let mut y = (r.center().y - (side + 130.0) / 2.0).max(r.top() + 10.0);
        if let Some((t, s)) = cover.filter(|_| side > 40.0) {
            let s = s * (side / s.x.max(s.y));
            p.image(t, Rect::from_center_size(pos2(r.center().x, y + side / 2.0), s), UV, Color32::WHITE);
            y += side + 14.0;
        }
        let mid = |y: f32, t: &str, f: FontId, c: Color32| {
            let g = p.layout_no_wrap(t.into(), f.clone(), c).size().x.min(w);
            line(&p, pos2(r.center().x - g / 2.0, y), t, f, c, w + 1.0);
        };
        if !title.is_empty() {
            mid(y + 8.0, title, sans(16.0), TEXT);
        }
        let by = [artist, album].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        mid(y + 30.0, &by, sans(12.5), DIM);
        self.controls(ui, r.center().x, y + 62.0, w, secs, accent);
    }

    /// Una pieza: el raton la gira, con el boton derecho o Mayus se mueve, y la rueda la acerca.
    fn solid(&mut self, ui: &mut egui::Ui, r: Rect, s: &mut State, id: impl std::hash::Hash + std::fmt::Debug) {
        let resp = ui.interact(r, ui.scope_id().with(id), Sense::click_and_drag());
        let d = resp.drag_delta();
        if d != Vec2::ZERO {
            if resp.dragged_by(egui::PointerButton::Primary) && !ui.input(|i| i.modifiers.shift) {
                s.turn.x += d.x * 0.01;
                s.turn.y = (s.turn.y + d.y * 0.01).clamp(-std::f32::consts::FRAC_PI_2 - Eye::TILT, std::f32::consts::FRAC_PI_2 - Eye::TILT);
            } else {
                s.off += d;
            }
            s.moved = Some(Instant::now());
        }
        if resp.contains_pointer() {
            let y = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta).y);
            if y != 0.0 {
                // Hacia donde esta el raton.
                let at = ui.input(|i| i.pointer.hover_pos()).map_or(Vec2::ZERO, |p| p - r.center());
                let was = s.zoom();
                let z = (was * (y * 0.004).exp()).clamp(0.2, 40.0);
                (s.zoom, s.off) = (z, at - (at - s.off) * (z / was));
                s.moved = Some(Instant::now());
            }
        }
        if resp.double_clicked() {
            (s.zoom, s.off, s.turn, s.moved) = (0.0, Vec2::ZERO, Vec2::ZERO, Some(Instant::now()));
        }
        const REST: Duration = Duration::from_millis(180);
        let fast = s.moved.is_some_and(|m| m.elapsed() < REST) || resp.is_pointer_button_down_on() && s.moved.is_some();
        if fast {
            ui.ctx().request_repaint_after(REST);
        }
        let ppp = ui.ctx().pixels_per_point();
        let size = [(r.width() * ppp) as usize, (r.height() * ppp) as usize];
        let eye = Eye { turn: Eye::TURN + s.turn.x, tilt: Eye::TILT + s.turn.y, zoom: s.zoom(), shift: [s.off.x * ppp, s.off.y * ppp], size, fast };
        let k = &mut self.kit;
        if let Some(st) = &mut k.stage {
            st.want(eye);
            if let Some((e, b)) = st.take() {
                let img = egui::ColorImage::from_rgba_unmultiplied(e.size, &b);
                match &mut k.solid {
                    Some((old, t)) if old.size == e.size => {
                        t.set(img, egui::TextureOptions::LINEAR);
                        *old = e;
                    }
                    x => *x = Some((e, ui.ctx().load_texture("pieza", img, egui::TextureOptions::LINEAR))),
                }
            }
        }
        if let Some((e, t)) = &k.solid {
            let s = vec2(e.size[0] as f32, e.size[1] as f32) / ppp;
            ui.painter().image(t.id(), Rect::from_min_size(r.min, s), UV, Color32::WHITE);
        }
        if s.moved.is_none() {
            let t = if r.width() > 560.0 { "Arrastra para girar   Rueda: acercar   Botón derecho: mover   Doble clic: como al principio" } else { "Arrastra para girar   Rueda: acercar" };
            ui.painter().text(r.center_bottom() - vec2(0.0, 10.0), Align2::CENTER_BOTTOM, t, sans(11.5), DIM);
        }
    }

    /// La imagen, lo mas grande que quepa, y los mandos debajo.
    fn video(&mut self, ui: &mut egui::Ui, r: Rect, real: Vec2, accent: Color32) {
        if let Some(Media::Video(v)) = &self.media {
            if let Some(f) = v.frame().filter(|f| self.film.as_ref().is_none_or(|o| o.1 != f.at)) {
                let img = egui::ColorImage::new(f.size, bytemuck::cast_slice(&f.rgba).to_vec());
                match &mut self.film {
                    Some((t, at)) => {
                        t.set(img, egui::TextureOptions::LINEAR);
                        *at = f.at;
                    }
                    None => self.film = Some((ui.ctx().load_texture("video", img, egui::TextureOptions::LINEAR), f.at)),
                }
            }
        }
        let stage = r.with_max_y(r.bottom() - 58.0).shrink(8.0);
        let px = stage.size() * ui.ctx().pixels_per_point();
        self.room = (px.x.max(0.0) as u32, px.y.max(0.0) as u32);
        if let Some(Media::Video(v)) = &self.media {
            v.view(self.room);
        }
        let (tex, size) = match (&self.film, &self.kit.base) {
            (Some((t, _)), _) => (Some(t.id()), t.resolution_vec2()),
            (None, t) => (t.as_ref().map(|t| t.id()), real),
        };
        let pic = Rect::from_center_size(stage.center(), size * (stage.width() / size.x).min(stage.height() / size.y).max(0.0));
        let resp = ui.interact(pic, ui.scope_id().with("imagen"), Sense::click());
        let p = ui.painter().clone();
        if let Some(t) = tex {
            p.image(t, pic, UV, Color32::WHITE);
        }
        if self.media.is_none() {
            let c = pic.center();
            p.circle_filled(c, 28.0, if resp.hovered() { accent } else { Color32::from_black_alpha(170) });
            p.add(egui::Shape::convex_polygon(vec![c + vec2(-8.0, -12.0), c + vec2(-8.0, 12.0), c + vec2(13.0, 0.0)], TEXT, Stroke::NONE));
        } else if self.film.is_none() && self.media.as_ref().is_some_and(|m| m.error().is_none()) {
            p.text(pic.center(), Align2::CENTER_CENTER, "Abriendo…", sans(13.0), TEXT);
        }
        if resp.clicked() {
            self.play();
        }
        self.controls(ui, r.center().x, r.bottom() - 38.0, (r.width() - 32.0).min(720.0), None, accent);
    }

    /// El boton, el tiempo y el volumen, centrados en `x` y con el boton a la altura `y`.
    fn controls(&mut self, ui: &mut egui::Ui, x: f32, y: f32, w: f32, secs: Option<f64>, accent: Color32) {
        let p = ui.painter().clone();
        let (on, pos, secs) = match &self.media {
            Some(m) => (m.playing(), m.pos(), m.secs().or(secs)),
            _ => (false, 0.0, secs),
        };
        if on {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let left = x - w / 2.0;
        let c = pos2(left + 18.0, y);
        let b = ui.interact(Rect::from_center_size(c, Vec2::splat(36.0)), ui.scope_id().with("reproducir"), Sense::click());
        p.circle_filled(c, 17.0, if b.hovered() { accent } else { accent.gamma_multiply(0.8) });
        if on {
            for dx in [-4.0, 4.0] {
                p.rect_filled(Rect::from_center_size(c + vec2(dx, 0.0), vec2(3.5, 13.0)), 0.0, TEXT);
            }
        } else {
            p.add(egui::Shape::convex_polygon(vec![c + vec2(-4.5, -7.0), c + vec2(-4.5, 7.0), c + vec2(7.5, 0.0)], TEXT, Stroke::NONE));
        }
        if b.on_hover_text("Reproducir o parar (Ctrl+Espacio)").clicked() {
            self.play();
        }
        let bar = |ui: &mut egui::Ui, r: Rect, f: f32, id: &str| {
            let resp = ui.interact(r.expand2(vec2(0.0, 8.0)), ui.scope_id().with(id), Sense::click_and_drag());
            ui.painter().rect_filled(r, 0.0, LINE);
            ui.painter().rect_filled(r.with_max_x(r.left() + r.width() * f.clamp(0.0, 1.0)), 0.0, accent);
            ui.painter().circle_filled(pos2(r.left() + r.width() * f.clamp(0.0, 1.0), r.center().y), if resp.hovered() || resp.dragged() { 6.0 } else { 4.0 }, TEXT);
            let hit = resp.clicked() || resp.dragged();
            resp.interact_pointer_pos().filter(|_| hit).map(|p| ((p.x - r.left()) / r.width()).clamp(0.0, 1.0))
        };
        let track = Rect::from_min_max(pos2(left + 50.0, y - 2.0), pos2(left + w, y + 2.0));
        let total = secs.unwrap_or(0.0);
        if let Some(f) = bar(ui, track, if total > 0.0 { (pos / total) as f32 } else { 0.0 }, "tiempo") {
            if self.media.is_none() {
                self.play();
            }
            // Arrastrando, no se salta por cada pixel.
            if let Some(m) = self.media.as_ref().filter(|m| (m.pos() - f64::from(f) * total).abs() > 0.3) {
                m.seek(f64::from(f) * total);
            }
        }
        let clock = |s: f64| if s >= 3600.0 { format!("{}:{:02}:{:02}", s as u64 / 3600, s as u64 / 60 % 60, s as u64 % 60) } else { format!("{}:{:02}", s as u64 / 60, s as u64 % 60) };
        let t = secs.map_or_else(|| clock(pos), |s| format!("{} / {}", clock(pos), clock(s)));
        p.text(pos2(track.left(), y + 18.0), Align2::LEFT_CENTER, t, FontId::monospace(11.5), DIM);
        let vol = Rect::from_min_max(pos2(left + w - 80.0, y + 16.0), pos2(left + w, y + 20.0));
        p.text(pos2(vol.left() - 8.0, y + 18.0), Align2::RIGHT_CENTER, "Volumen", sans(11.5), DIM);
        if let Some(f) = bar(ui, vol, self.volume, "volumen") {
            self.volume = f;
            if let Some(m) = &self.media {
                m.volume(f * f);
            }
        }
        if let Some(e) = self.media.as_ref().and_then(Media::error) {
            line(&p, pos2(track.left(), y - 14.0), &e, sans(12.5), crate::panels::RED, track.width());
        }
    }
}

/// Algo de una sola pieza que puede ser mas grande que la vista.
fn pan(ui: &mut egui::Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug, s: &mut State, size: Vec2, f: impl FnOnce(&mut egui::Ui, Rect)) {
    s.jump(size.y, r.height());
    let out = ScrollArea::both().id_salt(id).auto_shrink(false).scroll_source(ScrollSource::ALL).scroll_offset(s.off.max(Vec2::ZERO)).show_viewport(ui, |ui, _| {
        let c = Rect::from_min_size(ui.max_rect().min, size.max(r.size()));
        ui.set_min_size(c.size());
        f(ui, c);
    });
    s.off = out.state.clamped_offset();
}

/// Muchas piezas una debajo de otra: solo se dibujan las que se ven, aunque haya miles.
#[allow(clippy::too_many_arguments)]
fn flow(ui: &mut egui::Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug, s: &mut State, pull: ScrollSource, n: usize, w: f32, gap: f32, guess: &dyn Fn(usize) -> f32, draw: &mut dyn FnMut(&mut egui::Ui, usize, f32)) {
    const TOP: f32 = 12.0;
    let key = (w.to_bits(), s.zoom().to_bits());
    if s.key != key || s.heights.len() != n {
        // Al cambiar de tamaño se sigue en el mismo sitio.
        if !s.heights.is_empty() && s.at > 0 && s.heights.len() == n {
            s.go = Some(s.at);
        }
        s.heights = (0..n).map(guess).collect();
        (s.key, s.count) = (key, n);
    }
    if let Some(i) = s.go.take() {
        s.off.y = s.heights.iter().take(i).map(|h| h + gap).sum();
    }
    let total: f32 = s.heights.iter().map(|h| h + gap).sum();
    s.jump(total + TOP * 2.0, r.height());
    let mut shift = 0.0;
    let out = ScrollArea::both().id_salt(id).auto_shrink(false).scroll_source(pull).scroll_offset(s.off.max(Vec2::ZERO)).show_viewport(ui, |ui, vp| {
        let o = ui.max_rect().min;
        let x = o.x + ((r.width() - w) / 2.0).max(12.0);
        ui.set_min_size(vec2((w + 24.0).max(r.width()), (total + TOP * 2.0).max(r.height())));
        let (mut y, mut at) = (TOP, None);
        for i in 0..n {
            let h = s.heights[i];
            if y + h >= vp.top() - 40.0 && y <= vp.bottom() + 40.0 {
                let max = Rect::from_min_size(pos2(x, o.y + y), vec2(w, f32::INFINITY));
                let real = ui.scope_builder(UiBuilder::new().max_rect(max).id_salt(i), |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    draw(ui, i, w);
                    ui.min_rect().height()
                });
                let real = real.inner;
                if (real - h).abs() > 0.5 {
                    s.heights[i] = real;
                    if y + h < vp.top() {
                        shift += real - h;
                    }
                    ui.ctx().request_repaint();
                }
            }
            if at.is_none() && y + h > vp.top() + vp.height() * 0.3 {
                at = Some(i);
            }
            y += h + gap;
        }
        s.at = at.unwrap_or(n.saturating_sub(1));
    });
    s.off = out.state.clamped_offset() + vec2(0.0, shift);
}

fn job(text: &str, tint: impl Iterator<Item = (std::ops::Range<usize>, Tint)>, font: &FontId) -> LayoutJob {
    let mut j = LayoutJob { text: text.into(), break_on_newline: true, ..Default::default() };
    let mut put = |r: std::ops::Range<usize>, c: Color32| {
        if !r.is_empty() {
            let range = egui::text::ByteIndex(r.start)..egui::text::ByteIndex(r.end);
            j.sections.push(LayoutSection { leading_space: 0.0, wrap_indent: 0.0, byte_range: range, format: TextFormat::simple(font.clone(), c) });
        }
    };
    let mut at = 0;
    for (r, t) in tint {
        put(at..r.start, TEXT);
        put(r.clone(), match t {
            Tint::Comment => Color32::from_rgb(0x8B, 0x8B, 0x95),
            Tint::Text => Color32::from_rgb(0x9C, 0xCF, 0x9C),
            Tint::Number => Color32::from_rgb(0xE5, 0xB5, 0x67),
            Tint::Word | Tint::Head => Color32::from_rgb(0x8A, 0xB4, 0xF8),
        });
        at = r.end.max(at);
    }
    put(at..text.len(), TEXT);
    j
}

/// Una medida con los decimales que hagan falta, y con coma.
fn short(x: f32) -> String {
    let s = if x >= 100.0 { format!("{x:.0}") } else if x >= 1.0 { format!("{x:.1}") } else { format!("{x:.3}") };
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    s.replace('.', ",")
}

fn letters(mut n: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (n % 26) as u8) as char);
        if n < 26 {
            return s;
        }
        n = n / 26 - 1;
    }
}

/// Una hoja de calculo. Las letras de arriba y los numeros de la izquierda no se mueven.
fn grid(ui: &mut egui::Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug, s: &mut State, pull: ScrollSource, sel: &mut Sel, h: &Sheet) {
    let z = s.zoom();
    let (row, side) = (21.0 * z, (h.rows.len().to_string().len() as f32 * 7.5 + 14.0) * z);
    let xs: Vec<f32> = std::iter::once(0.0).chain(h.widths.iter().scan(0.0, |x, w| { *x += (f32::from(*w) * 7.0 + 16.0) * z; Some(*x) })).collect();
    let font = sans(12.5 * z);
    let area = Rect::from_min_max(r.min + vec2(side, row), r.max);
    s.jump(h.rows.len() as f32 * row, area.height());
    let mut seen = Rect::NOTHING;
    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        let out = ScrollArea::both().id_salt(id).auto_shrink(false).scroll_source(pull).scroll_offset(s.off.max(Vec2::ZERO)).show_viewport(ui, |ui, vp| {
            let o = ui.max_rect().min;
            ui.set_min_size(vec2(*xs.last().unwrap(), h.rows.len() as f32 * row).max(area.size()));
            seen = vp;
            let p = ui.painter();
            let first = xs.partition_point(|x| *x <= vp.left()).saturating_sub(1);
            for i in (vp.top() / row) as usize..((vp.bottom() / row) as usize + 1).min(h.rows.len()) {
                let y = o.y + i as f32 * row;
                for c in first..h.widths.len() {
                    if xs[c] >= vp.right() {
                        break;
                    }
                    let b = Rect::from_min_max(pos2(o.x + xs[c], y), pos2(o.x + xs[c + 1], y + row));
                    if sel.cells().is_some_and(|[r0, c0, r1, c1]| (r0..=r1).contains(&i) && (c0..=c1).contains(&c)) {
                        p.rect_filled(b, 0.0, sel.color.gamma_multiply(0.35));
                    }
                    sel.cell(b, i, c);
                }
                p.hline(ui.clip_rect().x_range(), y + row, Stroke::new(1.0, LINE));
                for (c, t) in h.rows[i].iter().enumerate().skip(first).take_while(|(c, _)| xs[*c] < vp.right()).filter(|x| !x.1.is_empty()) {
                    let (a, b) = (o.x + xs[c] + 8.0 * z, o.x + xs[c + 1] - 8.0 * z);
                    let color = if i == 0 { TEXT } else { TEXT.gamma_multiply(0.9) };
                    if h.right[c] && i > 0 {
                        p.text(pos2(b, y + row / 2.0), Align2::RIGHT_CENTER, t, font.clone(), color);
                    } else {
                        line(p, pos2(a, y + row / 2.0), t, font.clone(), color, b - a + 1.0);
                    }
                }
            }
            for x in xs.iter().skip(1).filter(|x| **x >= vp.left() && **x <= vp.right()) {
                p.vline(o.x + x, ui.clip_rect().y_range(), Stroke::new(1.0, LINE));
            }
        });
        s.off = out.state.clamped_offset();
    });
    let p = ui.painter();
    let (top, left) = (r.with_max_y(area.top()), r.with_max_x(area.left()));
    p.rect_filled(top, 0.0, BG2);
    p.rect_filled(left, 0.0, BG2);
    let small = sans(11.0 * z);
    let q = p.with_clip_rect(top.with_min_x(area.left()));
    for c in 0..h.widths.len() {
        let x = area.left() + (xs[c] + xs[c + 1]) / 2.0 - seen.left();
        if x > r.left() - 50.0 && x < r.right() + 50.0 {
            q.text(pos2(x, top.center().y), Align2::CENTER_CENTER, letters(c), small.clone(), DIM);
        }
    }
    let q = p.with_clip_rect(left.with_min_y(area.top()));
    for i in (seen.top().max(0.0) / row) as usize..((seen.bottom().max(0.0) / row) as usize + 1).min(h.rows.len()) {
        q.text(pos2(left.right() - 6.0 * z, area.top() + (i as f32 + 0.5) * row - seen.top()), Align2::RIGHT_CENTER, (i + 1).to_string(), small.clone(), DIM);
    }
    p.hline(r.x_range(), area.top(), Stroke::new(1.0, LINE));
    p.vline(area.left(), r.y_range(), Stroke::new(1.0, LINE));
}

fn folder(ui: &mut egui::Ui, r: Rect, id: impl std::hash::Hash + std::fmt::Debug, names: &Names, sum: Option<&Sum>, archive: bool, accent: Color32) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
        let left = r.left() + 12.0;
        let w = r.width() - 24.0;
        let row = |ui: &mut egui::Ui, h: f32| ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover()).0;
        let head = |ui: &mut egui::Ui, t: &str| {
            let r = row(ui, 30.0);
            line(ui.painter(), pos2(left, r.bottom() - 10.0), t, sans(11.5), DIM, w);
        };
        if let Some(s) = sum {
            let rr = row(ui, 34.0);
            line(ui.painter(), pos2(left, rr.center().y + 2.0), &format!("{}{}", size(s.bytes), if s.busy { "…" } else { "" }), sans(20.0), TEXT, w);
            let mut t = vec![format!("En total: {} y {}", plural(s.files, "archivo", "archivos"), plural(s.dirs, "subcarpeta", "subcarpetas"))];
            t.push(format!("Aquí mismo: {} y {}", plural(names.total - names.dirs, "archivo", "archivos"), plural(names.dirs, "carpeta", "carpetas")));
            let mut more = Vec::new();
            if s.hidden > 0 {
                more.push(plural(s.hidden, "oculto", "ocultos"));
            }
            if s.empty > 0 {
                more.push(plural(s.empty, "carpeta vacía", "carpetas vacías"));
            }
            if s.files > 0 {
                more.push(format!("{} de media por archivo", size(s.bytes / s.files as u64)));
            }
            t.push(more.join(", "));
            for t in t.iter().filter(|t| !t.is_empty()) {
                let r = row(ui, 19.0);
                line(ui.painter(), pos2(left, r.center().y), t, sans(12.5), DIM, w);
            }
            let mut k: Vec<(usize, (usize, u64))> = s.kinds.iter().copied().enumerate().filter(|k| k.1 .0 > 0).collect();
            k.sort_by_key(|k| std::cmp::Reverse(k.1 .1));
            if !k.is_empty() {
                head(ui, "Por tipo");
            }
            for (i, (n, b)) in k {
                let r = row(ui, 24.0);
                let p = ui.painter();
                let y = r.top() + 9.0;
                line(p, pos2(left, y), KINDS[i], sans(12.5), TEXT, 100.0);
                let g = p.text(pos2(left + w, y), Align2::RIGHT_CENTER, size(b), FontId::monospace(11.5), DIM);
                p.text(pos2(g.right() - 78.0, y), Align2::RIGHT_CENTER, plural(n, "archivo", "archivos"), sans(12.0), DIM);
                let bar = Rect::from_min_size(pos2(left, r.top() + 19.0), vec2(w, 2.0));
                p.rect_filled(bar, 0.0, LINE);
                p.rect_filled(bar.with_max_x(bar.left() + w * (b as f64 / s.bytes.max(1) as f64) as f32), 0.0, accent);
            }
            if s.big.len() > 1 {
                head(ui, "Los más grandes");
                for (b, n) in &s.big {
                    let r = row(ui, 20.0);
                    ui.painter().text(pos2(left + w, r.center().y), Align2::RIGHT_CENTER, size(*b), FontId::monospace(11.5), DIM);
                    line(ui.painter(), pos2(left, r.center().y), n, sans(12.5), TEXT, w - 84.0);
                }
            }
            if let (Some(a), Some(b), true) = (&s.newest, &s.oldest, s.files > 1) {
                for (t, x) in [("Lo último que ha cambiado", a), ("Lo más antiguo", b)] {
                    head(ui, t);
                    let r = row(ui, 20.0);
                    ui.painter().text(pos2(left + w, r.center().y), Align2::RIGHT_CENTER, date(Some(x.0)), FontId::monospace(11.5), DIM);
                    line(ui.painter(), pos2(left, r.center().y), &x.1, sans(12.5), TEXT, w - 130.0);
                }
            }
            if names.total > 0 {
                head(ui, "Contenido");
            }
        } else {
            row(ui, 8.0);
        }
        if names.total == 0 {
            let r = row(ui, 24.0);
            line(ui.painter(), pos2(left, r.center().y), if archive { "No lleva nada dentro" } else { "Carpeta vacía" }, sans(12.5), DIM, w);
        }
        const H: f32 = 20.0;
        let all = row(ui, names.list.len() as f32 * H);
        let see = ui.clip_rect();
        let from = ((see.top() - all.top()) / H).max(0.0) as usize;
        for (i, (n, dir)) in names.list.iter().enumerate().skip(from).take((see.height() / H) as usize + 2) {
            let y = all.top() + (i as f32 + 0.5) * H;
            icon(ui.painter(), pos2(left + 8.0, y), *dir, accent);
            line(ui.painter(), pos2(left + 24.0, y), n, sans(12.5), TEXT, w - 26.0);
        }
        if names.total > names.list.len() {
            let r = row(ui, 26.0);
            line(ui.painter(), pos2(left, r.center().y), &format!("Y {} más", names.total - names.list.len()), sans(12.0), DIM, w);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn columnas_de_una_hoja() {
        assert_eq!([letters(0), letters(25), letters(26), letters(701), letters(702)], ["A", "Z", "AA", "ZZ", "AAA"]);
    }
    #[test]
    fn el_punto_bajo_el_raton_no_se_mueve() {
        let mut s = State { off: vec2(100.0, 50.0), ..State::default() };
        let at = vec2(30.0, 10.0);
        let before = (s.off + at) / s.zoom();
        s.set_zoom(2.0, at);
        assert_eq!((s.off + at) / s.zoom(), before);
        s.set_zoom(100.0, at);
        assert_eq!(s.zoom(), 12.0);
    }
}
