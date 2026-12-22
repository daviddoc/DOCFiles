//! El dibujo de una vista previa.

use core_preview::{Preview, What};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, ScrollArea, TextureHandle, UiBuilder};

use crate::app::plural;
use crate::tab::name_of;
use crate::view::{date, icon, line, sans, size, BG, DIM, TEXT};

/// La imagen ya subida a la tarjeta grafica, y de que archivo es.
pub type Shot = Option<(std::path::PathBuf, TextureHandle)>;

pub fn pane(ui: &mut egui::Ui, r: Rect, v: &Preview, shot: &mut Shot, accent: Color32) {
    let p = ui.painter().with_clip_rect(r);
    p.rect_filled(r, 0.0, BG);
    let r = r.shrink(12.0);
    let foot = r.with_min_y(r.bottom() - 36.0);
    let body = r.with_max_y(foot.top() - 8.0);
    let mut facts = Vec::new();
    match &v.what {
        What::Image { rgba, size, real } => {
            if shot.as_ref().is_none_or(|s| s.0 != v.path) {
                let img = egui::ColorImage::from_rgba_unmultiplied(*size, rgba);
                *shot = Some((v.path.clone(), ui.ctx().load_texture("vista previa", img, egui::TextureOptions::LINEAR)));
            }
            let t = &shot.as_ref().unwrap().1;
            let s = vec2(real.0 as f32, real.1 as f32) / ui.ctx().pixels_per_point();
            // Se reduce para que quepa; una pequena no se agranda.
            let s = s * (body.width() / s.x).min(body.height() / s.y).min(1.0);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(t.id(), Rect::from_center_size(body.center(), s), uv, Color32::WHITE);
            facts.push(format!("{} × {}", real.0, real.1));
        }
        What::Text { text, cut } => {
            scroll(ui, body, v, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(text).font(FontId::monospace(12.0)).color(TEXT)).wrap().selectable(false));
                if *cut {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("Sigue…").size(12.0).color(DIM));
                }
            });
        }
        What::Folder { names, total } => {
            scroll(ui, body, v, |ui| {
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
            p.text(body.center(), Align2::CENTER_CENTER, why, sans(13.0), DIM);
        }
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

fn scroll(ui: &mut egui::Ui, r: Rect, v: &Preview, f: impl FnOnce(&mut egui::Ui)) {
    ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
        ui.set_clip_rect(r);
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt(&v.path).auto_shrink(false).show(ui, f);
    });
}
