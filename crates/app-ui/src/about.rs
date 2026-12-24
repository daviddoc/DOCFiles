//! Las licencias de lo que lleva dentro el programa.

use std::io::Read;

use eframe::egui::{self, pos2, vec2, Align2, Key, Rect, Sense, Stroke, StrokeKind};

use crate::app::App;
use crate::view::{line, sans, BG2, DIM, TEXT};

/// Lo hace `herramientas/licencias.py`, comprimido.
const TEXT_Z: &[u8] = include_bytes!("../licencias.z");

pub struct About {
    lines: Vec<String>,
    off: f32,
}

fn text() -> String {
    let mut s = String::new();
    let _ = flate2::read::ZlibDecoder::new(TEXT_Z).read_to_string(&mut s);
    s
}

impl About {
    pub fn new() -> Self {
        Self { lines: text().lines().map(String::from).collect(), off: 0.0 }
    }
}

impl App {
    pub fn about_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        let Some(mut a) = self.about.take() else { return };
        let accent = self.cfg.accent;
        const ROW: f32 = 17.0;
        let r = Rect::from_center_size(main.center(), vec2((main.width() - 40.0).min(780.0), main.height() - 40.0)).round();
        let list = Rect::from_min_max(r.min + vec2(14.0, 38.0), r.max - vec2(4.0, 6.0));
        let page = list.height() - 2.0 * ROW;
        let mut close = false;
        ui.input(|i| {
            let k = |k| i.num_presses(k) as f32;
            a.off += (k(Key::ArrowDown) - k(Key::ArrowUp)) * 3.0 * ROW + (k(Key::PageDown) + k(Key::Space) - k(Key::PageUp)) * page - i.smooth_scroll_delta().y;
            if i.key_pressed(Key::Home) {
                a.off = 0.0;
            } else if i.key_pressed(Key::End) {
                a.off = f32::MAX;
            }
            close = i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter) || i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p));
        });
        let all = a.lines.len() as f32 * ROW;
        a.off = a.off.clamp(0.0, (all - list.height()).max(0.0));
        egui::Area::new(egui::Id::unique("licencias")).order(egui::Order::Tooltip).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            let p = ui.painter().clone();
            p.rect(r, 0.0, BG2, Stroke::new(1.0, accent), StrokeKind::Outside);
            line(&p, pos2(r.left() + 14.0, r.top() + 18.0), &format!("DOCFiles {}: licencias", env!("CARGO_PKG_VERSION")), sans(13.5), TEXT, 400.0);
            p.text(pos2(r.right() - 14.0, r.top() + 18.0), Align2::RIGHT_CENTER, "Esc: cerrar", sans(12.0), DIM);
            let p = p.with_clip_rect(list);
            let first = (a.off / ROW) as usize;
            for (i, l) in a.lines.iter().enumerate().skip(first).take((list.height() / ROW) as usize + 2) {
                p.text(pos2(list.left(), list.top() + i as f32 * ROW - a.off), Align2::LEFT_TOP, l, egui::FontId::monospace(11.5), TEXT);
            }
            let bar = Rect::from_min_size(pos2(r.right() - 6.0, list.top() + a.off / all * list.height()), vec2(4.0, (list.height() / all * list.height()).max(20.0)));
            p.rect_filled(bar, 0.0, DIM);
        });
        if !close {
            self.about = Some(a);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn las_licencias_se_leen() {
        let t = super::text();
        assert!(t.contains("egui") && t.contains("DejaVu") && t.contains("rustyfiles") && t.lines().all(|l| l.chars().count() <= 110));
    }
}
