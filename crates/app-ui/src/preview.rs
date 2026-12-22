//! La vista previa: que se quiere ver, cuando se da por perdida la anterior y como se dibuja.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_preview::{Preview, Previewer, Tint, What};
use core_vfs::View;
use eframe::egui::text::{LayoutJob, LayoutSection, TextFormat};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, ScrollArea, TextureHandle, UiBuilder};

use crate::app::plural;
use crate::tab::name_of;
use crate::view::{date, icon, line, sans, size, BG, DIM, TEXT};

/// Lo que cuesta preparar, para no repetirlo en cada fotograma.
enum Ready {
    Image(TextureHandle),
    Text(LayoutJob),
}

pub struct Look {
    prev: Previewer,
    want: Option<(PathBuf, bool)>,
    since: Instant,
    ready: Option<(Arc<Preview>, Ready)>,
}

/// Lo que se espera antes de quitar la anterior: un hueco parpadearia al bajar por la lista.
const HOLD: Duration = Duration::from_millis(120);

impl Look {
    pub fn new(ctx: &egui::Context, config: Option<&PathBuf>) -> Self {
        let ctx = ctx.clone();
        let exe = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
        Self { prev: Previewer::new(exe.into_iter().chain(config.cloned()).collect(), move || ctx.request_repaint()), want: None, since: Instant::now(), ready: None }
    }
    pub fn want(&mut self, w: Option<(PathBuf, bool)>, view: View) {
        match &w {
            Some((p, deep)) => {
                if self.prev.ask(p, view, *deep) && self.want.as_ref().map(|w| &w.0) != Some(p) {
                    self.since = Instant::now();
                }
            }
            None if self.want.is_some() => {
                self.prev.clear();
                self.ready = None;
            }
            None => {}
        }
        self.want = w;
    }
    pub fn path(&self) -> Option<&Path> {
        self.want.as_ref().map(|w| w.0.as_path())
    }
    pub fn again(&mut self) {
        self.prev.again();
    }
    /// Ha cambiado algo en esa carpeta. De una que se esta sumando no se hace caso: volveria a empezar una y otra vez.
    pub fn changed(&mut self, dir: &Path) {
        if self.want.as_ref().is_some_and(|(p, deep)| p.parent() == Some(dir) || p == dir && !deep) {
            self.prev.again();
        }
    }
    /// Solo si es una imagen y ya ha llegado.
    pub fn image(&mut self, ctx: &egui::Context) -> Option<(egui::TextureId, egui::Vec2)> {
        let v = self.prev.get().filter(|v| Some(v.path.as_path()) == self.path())?;
        let What::Image { real, .. } = &v.what else { return None };
        self.prepare(ctx, &v);
        if let Some((_, Ready::Image(t))) = &self.ready { Some((t.id(), vec2(real.0 as f32, real.1 as f32))) } else { None }
    }
    fn prepare(&mut self, ctx: &egui::Context, v: &Arc<Preview>) {
        if self.ready.as_ref().is_some_and(|r| Arc::ptr_eq(&r.0, v)) {
            return;
        }
        self.ready = match &v.what {
            What::Image { rgba, size, .. } => {
                let img = egui::ColorImage::from_rgba_unmultiplied(*size, rgba);
                Some((v.clone(), Ready::Image(ctx.load_texture("vista previa", img, egui::TextureOptions::LINEAR))))
            }
            What::Text { text, tint, prose, .. } => Some((v.clone(), Ready::Text(job(text, tint, *prose)))),
            _ => None,
        };
    }
    /// `salt` distingue dos dibujos a la vez del mismo archivo.
    pub fn draw(&mut self, ui: &mut egui::Ui, r: Rect, salt: &str, accent: Color32) {
        let Some((want, _)) = self.want.clone() else { return };
        let got = self.prev.get();
        let old = got.as_ref().is_some_and(|v| v.path != want);
        let waited = self.since.elapsed();
        if let Some(v) = got.filter(|_| !old || waited < HOLD) {
            if old {
                ui.ctx().request_repaint_after(HOLD - waited);
            }
            self.prepare(ui.ctx(), &v);
            pane(ui, r, salt, &v, self.ready.as_ref().map(|r| &r.1), accent);
            return;
        }
        let p = ui.painter().with_clip_rect(r);
        p.rect_filled(r, 0.0, BG);
        if waited > HOLD * 3 {
            p.text(r.center(), Align2::CENTER_CENTER, "Leyendo…", sans(13.0), DIM);
        } else {
            ui.ctx().request_repaint_after(HOLD * 3 - waited + Duration::from_millis(5));
        }
        line(&p, pos2(r.left() + 12.0, r.bottom() - 39.0), &name_of(&want), sans(13.0), TEXT, r.width() - 24.0);
    }
}

fn job(text: &str, tint: &[(std::ops::Range<usize>, Tint)], prose: bool) -> LayoutJob {
    let font = if prose { sans(13.5) } else { FontId::monospace(12.0) };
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
            Tint::Word => Color32::from_rgb(0x8A, 0xB4, 0xF8),
            Tint::Head => Color32::from_rgb(0x8A, 0xB4, 0xF8),
        });
        at = r.end;
    }
    put(at..text.len(), TEXT);
    j
}

fn pane(ui: &mut egui::Ui, r: Rect, salt: &str, v: &Preview, ready: Option<&Ready>, accent: Color32) {
    let p = ui.painter().with_clip_rect(r);
    p.rect_filled(r, 0.0, BG);
    let r = r.shrink(12.0);
    let foot = r.with_min_y(r.bottom() - 36.0);
    let body = r.with_max_y(foot.top() - 8.0);
    let mut facts = Vec::new();
    match &v.what {
        What::Image { real, .. } => {
            let s = vec2(real.0 as f32, real.1 as f32) / ui.ctx().pixels_per_point();
            // Se reduce para que quepa; una pequena no se agranda.
            let s = s * (body.width() / s.x).min(body.height() / s.y).min(1.0);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            if let Some(Ready::Image(t)) = ready {
                p.image(t.id(), Rect::from_center_size(body.center(), s), uv, Color32::WHITE);
            }
            if v.extra.is_empty() {
                facts.push(format!("{} × {}", real.0, real.1));
            }
        }
        What::Text { cut, .. } => {
            scroll(ui, body, salt, v, |ui| {
                if let Some(Ready::Text(j)) = ready {
                    ui.add(egui::Label::new(j.clone()).wrap().selectable(false));
                }
                if *cut {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("Sigue…").size(12.0).color(DIM));
                }
            });
        }
        What::Folder { names, total, sum } => {
            let mut body = body;
            if let Some(s) = sum {
                let t = format!("{}{}", size(s.bytes), if s.busy { "…" } else { "" });
                line(&p, pos2(body.left(), body.top() + 12.0), &t, sans(20.0), TEXT, body.width());
                let t = format!("{}, {}", plural(s.files, "archivo", "archivos"), plural(s.dirs, "carpeta", "carpetas"));
                line(&p, pos2(body.left(), body.top() + 36.0), &t, sans(12.5), DIM, body.width());
                body.min.y += 56.0;
            }
            scroll(ui, body, salt, v, |ui| {
                for (n, dir) in names {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), egui::Sense::hover());
                    icon(ui.painter(), pos2(r.left() + 8.0, r.center().y), *dir, accent);
                    line(ui.painter(), pos2(r.left() + 24.0, r.center().y), n, sans(12.5), TEXT, r.width() - 26.0);
                }
                if *total > names.len() {
                    ui.label(egui::RichText::new(format!("Y {} más", total - names.len())).size(12.0).color(DIM));
                }
            });
            facts.push(plural(*total, "elemento", "elementos"));
        }
        What::Nothing(why) => {
            let g = p.layout(why.clone(), sans(13.0), DIM, body.width());
            p.galley(body.center() - g.size() / 2.0, g, DIM);
        }
    }
    if !v.extra.is_empty() {
        facts.push(v.extra.clone());
    }
    if !v.dir && v.modified.is_some() {
        facts.push(size(v.size));
    }
    if v.modified.is_some() {
        facts.push(date(v.modified));
    }
    line(&p, pos2(foot.left(), foot.top() + 9.0), &name_of(&v.path), sans(13.0), TEXT, foot.width());
    line(&p, pos2(foot.left(), foot.top() + 28.0), &facts.join("   "), FontId::monospace(11.5), DIM, foot.width());
}

fn scroll(ui: &mut egui::Ui, r: Rect, salt: &str, v: &Preview, f: impl FnOnce(&mut egui::Ui)) {
    ui.scope_builder(UiBuilder::new().max_rect(r).id_salt((salt, "texto")), |ui| {
        ui.set_clip_rect(r);
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt((salt, &v.path)).auto_shrink(false).show(ui, f);
    });
}
