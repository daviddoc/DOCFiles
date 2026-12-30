//! «Añadir a un comprimido…»: elegir a cual, entre los que se tienen a la vista o escribiendo su ruta.

use std::path::PathBuf;

use core_ops::{Kind, Task};
use core_remote::arch;
use egui::{pos2, vec2, Align2, Button, Key, RichText, Sense, TextEdit};

use crate::app::{App, Cmd};
use crate::ink::{BG2, DIM, HOVER, RED, TEXT};
use crate::tab::name_of;

pub struct AddTo {
    items: Vec<PathBuf>,
    /// Los que hay a la vista: el archivo y su carpeta.
    near: Vec<PathBuf>,
    text: String,
    sel: usize,
    fresh: bool,
    error: String,
}

impl AddTo {
    /// Lo escrito es una ruta, y no parte de un nombre.
    fn typed(&self) -> bool {
        self.text.contains(['/', '\\']) || self.text.starts_with('~')
    }
    fn shown(&self) -> Vec<usize> {
        if self.typed() {
            return Vec::new();
        }
        let q = core_vfs::plain(self.text.trim());
        (0..self.near.len()).filter(|i| core_vfs::plain(&name_of(&self.near[*i])).contains(&q)).collect()
    }
}

impl App {
    pub fn add_ask(&mut self, items: Vec<PathBuf>) {
        if items.is_empty() {
            return self.note("No hay nada elegido");
        }
        if !crate::packing::can(&items) {
            return self.note("Solo se puede añadir lo que está en tu equipo: cópialo antes a una carpeta");
        }
        let mut near: Vec<PathBuf> = Vec::new();
        // Primero el panel en el que se esta, luego el otro, y luego los que haya abiertos en pestañas.
        let all = self.layout.groups();
        let n = all.len();
        let groups: Vec<_> = (0..n).map(|i| &all[(self.focus + i) % n]).collect();
        for g in &groups {
            let t = &g.tabs[g.active];
            let c = &t.cols[t.active];
            near.extend(c.entries.iter().filter(|e| !e.dir).map(|e| c.dir.join(&e.name)));
        }
        near.extend(groups.iter().flat_map(|g| &g.tabs).filter_map(|t| arch::split(t.dir())).map(|x| x.0));
        let mut seen = std::collections::HashSet::new();
        near.retain(|p| arch::takes(p) && !items.contains(p) && seen.insert(p.clone()));
        self.add_to = Some(AddTo { items, near, text: String::new(), sel: 0, fresh: true, error: String::new() });
    }

    pub fn adding_box(&mut self, ui: &mut egui::Ui) {
        const ROW: f32 = 26.0;
        let accent = self.cfg.accent;
        let Some(b) = &mut self.add_to else { return };
        let (mut yes, no) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        let mut no = no;
        let step = ui.input_mut(|i| i.count_and_consume_key(Default::default(), Key::ArrowDown) as isize - i.count_and_consume_key(Default::default(), Key::ArrowUp) as isize);
        egui::Window::new("anadir_a").title_bar(false).resizable(false).collapsible(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).frame(egui::Frame::window(ui.style()).fill(*BG2).inner_margin(16.0)).show(ui.ctx(), |ui| {
            ui.set_width(460.0_f32.min(ui.ctx().content_rect().width() - 48.0));
            let what = match &b.items[..] {
                [one] => format!("Añadir «{}» a", name_of(one)),
                v => format!("Añadir {} elementos a", v.len()),
            };
            ui.label(RichText::new(what).size(14.0).color(*TEXT));
            ui.add_space(6.0);
            let hint = if b.near.is_empty() { "Ruta del comprimido" } else { "Parte del nombre, o la ruta de otro" };
            let r = ui.add(TextEdit::singleline(&mut b.text).hint_text(hint).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(6, 5)));
            if std::mem::take(&mut b.fresh) {
                r.request_focus();
            }
            if r.changed() {
                b.sel = 0;
                b.error.clear();
            }
            ui.add_space(6.0);
            let shown = b.shown();
            b.sel = b.sel.saturating_add_signed(step).min(shown.len().saturating_sub(1));
            if !shown.is_empty() {
                egui::ScrollArea::vertical().max_height(ROW * 8.0).auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (n, i) in shown.iter().enumerate() {
                        let p = &b.near[*i];
                        let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                        if n == b.sel {
                            ui.painter().rect_filled(rr, 0.0, accent.gamma_multiply(0.45));
                            if step != 0 {
                                ui.scroll_to_rect(rr, None);
                            }
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rr, 0.0, *HOVER);
                        }
                        let dir = core_vfs::up(p).map(|d| name_of(&d)).unwrap_or_default();
                        let (w, _) = crate::view::line(ui.painter(), pos2(rr.left() + 8.0, rr.center().y), &name_of(p), crate::view::sans(13.0), *TEXT, rr.width() * 0.68);
                        crate::view::line(ui.painter(), pos2(rr.left() + 20.0 + w, rr.center().y), &dir, crate::view::sans(12.0), *DIM, rr.width() - w - 28.0);
                        if resp.on_hover_text(p.display().to_string()).clicked() {
                            b.sel = n;
                            yes = true;
                        }
                    }
                });
            } else if !b.typed() {
                ui.label(RichText::new(if b.near.is_empty() { "No hay ningún ZIP, 7Z, TAR ni TAR.GZ a la vista: escribe la ruta de uno." } else { "Ninguno de los que hay a la vista se llama así." }).size(12.5).color(*DIM));
            }
            if !b.error.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(&b.error).size(12.5).color(*RED));
            }
            ui.add_space(10.0);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                yes |= ui.add(Button::new("Añadir (Intro)").fill(accent.gamma_multiply(0.6))).clicked();
                no |= ui.button("Cancelar (Esc)").clicked();
            });
        });
        if no {
            self.add_to = None;
        } else if yes {
            self.cmds.push(Cmd::AddGo);
        }
    }

    pub fn add_go(&mut self) {
        let Some(b) = &mut self.add_to else { return };
        let to = if b.typed() {
            let text = b.text.trim();
            let p = match text.strip_prefix('~') {
                Some(rest) => crate::app::home().join(rest.trim_start_matches(['/', '\\'])),
                None => PathBuf::from(text),
            };
            Some(if p.is_relative() { core_vfs::up(&b.items[0]).unwrap_or_default().join(p) } else { p })
        } else {
            b.shown().get(b.sel).map(|i| b.near[*i].clone())
        };
        b.error = match &to {
            None => "Falta el comprimido",
            Some(p) if !p.is_file() => "Ese archivo no existe. Para hacer uno nuevo, usa «Comprimir…»",
            Some(p) if !arch::takes(p) => "Solo se puede añadir a un ZIP, 7Z, TAR o TAR.GZ que esté entero en tu equipo",
            _ => "",
        }
        .into();
        if !b.error.is_empty() {
            b.fresh = true;
            return;
        }
        let b = self.add_to.take().unwrap();
        if let Some(dest) = to.and_then(|p| arch::enter(&p)) {
            self.queue.add(Task::Transfer { kind: Kind::Copy, items: b.items, dest });
        }
    }
}
