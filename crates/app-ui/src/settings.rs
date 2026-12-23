//! El cuadro de ajustes: lo que se cambia sin tener que escribir en `config.toml`.

use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::{self, pos2, vec2, Key, Rect, Sense, Stroke, StrokeKind};

use crate::app::{App, Cmd};
use crate::view::{line, sans, BG, BG2, DIM, HOVER, LINE, TEXT};

const ROW: f32 = 30.0;
const N: usize = 6;

impl App {
    fn setting(&mut self, i: usize) {
        match i {
            0 => self.loader.view.dirs_first ^= true,
            1 => self.found_dirs_first ^= true,
            2 => self.loader.view.hidden ^= true,
            3 => self.last_col ^= true,
            4 => drop(self.queue.verify.fetch_xor(true, Relaxed)),
            _ => {
                self.settings = None;
                match self.cfg.dir.as_ref().map(|d| d.join("config.toml")) {
                    Some(f) => self.cmds.push(Cmd::Open(f)),
                    None => self.note("No hay archivo de configuración"),
                }
                return;
            }
        }
        if i == 0 || i == 2 {
            self.reload_all();
        }
    }

    pub fn settings_key(&mut self, k: Key) {
        let Some(s) = self.settings else { return };
        match k {
            Key::ArrowDown => self.settings = Some((s + 1).min(N - 1)),
            Key::ArrowUp => self.settings = Some(s.saturating_sub(1)),
            Key::Enter | Key::Space => self.setting(s),
            Key::Escape => self.settings = None,
            _ => {}
        }
    }

    pub fn settings_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        let Some(sel) = self.settings else { return };
        let v = self.loader.view;
        let rows = [
            ("Carpetas primero en las listas", Some(v.dirs_first)),
            ("Carpetas primero en el buscador (Ctrl+F y Ctrl+P)", Some(self.found_dirs_first)),
            ("Mostrar archivos ocultos", Some(v.hidden)),
            ("Vista previa en la última columna", Some(self.last_col)),
            ("Comprobar cada copia leyéndola de nuevo (tarda más)", Some(self.queue.verify.load(Relaxed))),
            ("Color, atajos y lo demás: abrir config.toml", None),
        ];
        let w = (main.width() - 40.0).min(460.0);
        let r = Rect::from_min_size(pos2((main.center().x - w / 2.0).round(), main.top() + 40.0), vec2(w, 34.0 + N as f32 * ROW + 6.0));
        let accent = self.cfg.accent;
        let mut hit = None;
        egui::Area::new(egui::Id::unique("ajustes")).order(egui::Order::Foreground).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            let p = ui.painter().clone();
            p.rect_filled(r, 0.0, BG2);
            p.rect_stroke(r, 0.0, Stroke::new(1.0, accent), StrokeKind::Outside);
            line(&p, pos2(r.left() + 14.0, r.top() + 17.0), "Ajustes", sans(13.5), TEXT, w);
            line(&p, pos2(r.right() - 178.0, r.top() + 17.0), "Espacio: cambiar   Esc: cerrar", sans(12.0), DIM, 170.0);
            for (i, (t, on)) in rows.iter().enumerate() {
                let rr = Rect::from_min_size(pos2(r.left(), r.top() + 34.0 + i as f32 * ROW), vec2(w, ROW));
                let resp = ui.interact(rr, ui.scope_id().with(i), Sense::click());
                if i == sel {
                    p.rect_filled(rr, 0.0, accent.gamma_multiply(0.35));
                } else if resp.hovered() {
                    p.rect_filled(rr, 0.0, HOVER);
                }
                let mut x = rr.left() + 14.0;
                if let Some(on) = on {
                    let b = Rect::from_center_size(pos2(x + 7.0, rr.center().y), vec2(14.0, 14.0));
                    p.rect_filled(b, 0.0, if *on { accent } else { BG });
                    p.rect_stroke(b, 0.0, Stroke::new(1.0, if *on { accent } else { DIM }), StrokeKind::Inside);
                    if *on {
                        let c = b.center();
                        p.line_segment([c + vec2(-3.5, 0.0), c + vec2(-1.0, 3.0)], Stroke::new(1.6, TEXT));
                        p.line_segment([c + vec2(-1.0, 3.0), c + vec2(4.0, -3.0)], Stroke::new(1.6, TEXT));
                    }
                    x += 26.0;
                } else {
                    p.hline(rr.x_range(), rr.top(), Stroke::new(1.0, LINE));
                }
                line(&p, pos2(x, rr.center().y), t, sans(13.0), TEXT, rr.right() - x - 8.0);
                if resp.clicked() {
                    hit = Some(i);
                }
            }
        });
        if let Some(i) = hit {
            self.settings = Some(i);
            self.setting(i);
        } else if ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p))) {
            self.settings = None;
        }
    }
}
