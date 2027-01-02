//! El cuadro de «Comprimir…».

use std::path::PathBuf;

use core_ops::Task;
use core_remote::arch;
use core_remote::pack::{Format, How, Level};
use egui::{vec2, Align2, Button, ComboBox, DragValue, Key, RichText, TextEdit};
use serde::{Deserialize, Serialize};

use crate::app::{App, Cmd};
use crate::ink::{BG2, DIM, RED, TEXT};

const FORMATS: [(Format, &str, &str, &str); 3] = [
    (Format::Zip, "ZIP", "zip", "Se abre en cualquier equipo sin instalar nada"),
    (Format::Seven, "7Z", "7z", "Suele ocupar menos, pero tarda más. Hace falta un programa que lo abra"),
    (Format::TarGz, "TAR.GZ", "tar", "El habitual en Linux: guarda los permisos y los enlaces"),
];
const LEVELS: [(Level, &str, &str); 4] = [(Level::Store, "Sin comprimir", "ninguno"), (Level::Fast, "Rápido", "rapido"), (Level::Normal, "Normal", "normal"), (Level::Max, "Máximo", "maximo")];
/// En MB. El de 4 GB se queda justo por debajo, que es lo que admite un USB en FAT32.
const SIZES: [(u64, &str); 5] = [(0, "En un solo archivo"), (25, "Volúmenes de 25 MB"), (100, "Volúmenes de 100 MB"), (1024, "Volúmenes de 1 GB"), (4095, "Volúmenes de 4 GB (USB en FAT32)")];

/// Lo ultimo que se eligio. La contraseña no se guarda.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Packing {
    pub formato: String,
    pub nivel: String,
    pub volumen_mb: u64,
    pub comprobar: bool,
}
impl Default for Packing {
    fn default() -> Self {
        Self { formato: "zip".into(), nivel: "normal".into(), volumen_mb: 0, comprobar: true }
    }
}

pub struct PackBox {
    items: Vec<PathBuf>,
    name: String,
    dir: String,
    format: Format,
    level: Level,
    volume: u64,
    /// El tamaño se escribe a mano.
    other: bool,
    pass: String,
    again: String,
    seen: bool,
    check: bool,
    fresh: bool,
    error: String,
    /// Lo que se comprime es lo de la bandeja.
    shelf: bool,
}

impl PackBox {
    fn how(&self) -> How {
        let plain = self.format == Format::TarGz;
        How { format: self.format, level: self.level, password: if plain { String::new() } else { self.pass.clone() }, volume: (!plain && self.volume > 0).then_some(self.volume << 20) }
    }
}

/// Se puede comprimir: de este equipo y no de dentro de otro comprimido.
pub fn can(v: &[PathBuf]) -> bool {
    !v.is_empty() && !v.iter().any(|p| core_remote::is_remote(p) || arch::is_arch(p) || p.file_name().is_none())
}

impl App {
    /// Lo de la bandeja puede ser de varias carpetas: se deja en la que se esta.
    pub fn pack_shelf(&mut self, items: Vec<PathBuf>, here: PathBuf) {
        self.pack_ask(items);
        if let Some(b) = &mut self.pack_box {
            b.shelf = true;
            if !core_remote::is_remote(&here) && !arch::is_arch(&here) {
                b.name = here.file_name().map_or("Comprimido".into(), |n| n.to_string_lossy().into_owned());
                b.dir = here.display().to_string();
            }
        }
    }

    pub fn pack_ask(&mut self, items: Vec<PathBuf>) {
        if items.is_empty() {
            return self.note("No hay nada elegido");
        }
        if !can(&items) {
            return self.note("Solo se puede comprimir lo que está en tu equipo: cópialo antes a una carpeta");
        }
        let dir = core_vfs::up(&items[0]).unwrap_or_default();
        // Con uno, su nombre; con varios, el de la carpeta en la que estan.
        let name = match &items[..] {
            [one] if one.is_dir() => crate::tab::name_of(one),
            [one] => one.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            _ => dir.file_name().map_or("Comprimido".into(), |n| n.to_string_lossy().into_owned()),
        };
        let p = &self.packing;
        self.pack_box = Some(PackBox {
            items,
            name,
            dir: dir.display().to_string(),
            format: FORMATS.iter().find(|f| f.2 == p.formato).map_or(Format::Zip, |f| f.0),
            level: LEVELS.iter().find(|l| l.2 == p.nivel).map_or(Level::Normal, |l| l.0),
            volume: p.volumen_mb,
            other: !SIZES.iter().any(|s| s.0 == p.volumen_mb),
            pass: String::new(),
            again: String::new(),
            seen: false,
            check: p.comprobar,
            fresh: true,
            shelf: false,
            error: String::new(),
        });
    }

    pub fn packing_box(&mut self, ui: &mut egui::Ui) {
        let accent = self.cfg.accent;
        let Some(b) = &mut self.pack_box else { return };
        let (mut yes, mut no) = (ui.input(|i| i.key_pressed(Key::Enter)), ui.input(|i| i.key_pressed(Key::Escape)));
        egui::Window::new("comprimir").title_bar(false).resizable(false).collapsible(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).frame(egui::Frame::window(ui.style()).fill(*BG2).inner_margin(16.0)).show(ui.ctx(), |ui| {
            ui.set_width(460.0_f32.min(ui.ctx().content_rect().width() - 48.0));
            let label = |ui: &mut egui::Ui, t: &str| {
                ui.add_space(8.0);
                ui.label(RichText::new(t).size(12.5).color(*DIM));
            };
            let what = match &b.items[..] {
                [one] => format!("Comprimir «{}»", crate::tab::name_of(one)),
                v => format!("Comprimir {} elementos", v.len()),
            };
            ui.label(RichText::new(what).size(14.0).color(*TEXT));
            label(ui, "Nombre");
            ui.horizontal(|ui| {
                let ext = b.how().ext();
                let r = ui.add(TextEdit::singleline(&mut b.name).desired_width(ui.available_width() - 60.0).margin(egui::Margin::symmetric(6, 5)));
                ui.label(RichText::new(ext).color(*DIM));
                if std::mem::take(&mut b.fresh) {
                    r.request_focus();
                }
            });
            label(ui, "Carpeta");
            ui.add(TextEdit::singleline(&mut b.dir).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(6, 5)));
            label(ui, "Formato");
            ui.horizontal(|ui| {
                for (f, t, _, hint) in FORMATS {
                    ui.selectable_value(&mut b.format, f, t).on_hover_text(hint);
                }
            });
            label(ui, "Nivel");
            ui.horizontal(|ui| {
                for (l, t, _) in LEVELS {
                    ui.selectable_value(&mut b.level, l, t);
                }
            });
            if b.format == Format::TarGz {
                ui.add_space(8.0);
                ui.label(RichText::new("El TAR.GZ no admite contraseña ni volúmenes.").size(12.5).color(*DIM));
            } else {
                label(ui, "Partir");
                ui.horizontal(|ui| {
                    let now = if b.other { "Otro tamaño" } else { SIZES.iter().find(|s| s.0 == b.volume).map_or("", |s| s.1) };
                    ComboBox::from_id_salt("volumen").selected_text(now).width(240.0).show_ui(ui, |ui| {
                        for (n, t) in SIZES {
                            if ui.selectable_label(!b.other && b.volume == n, t).clicked() {
                                (b.volume, b.other) = (n, false);
                            }
                        }
                        if ui.selectable_label(b.other, "Otro tamaño").clicked() {
                            (b.volume, b.other) = (b.volume.max(1), true);
                        }
                    });
                    if b.other {
                        ui.add(DragValue::new(&mut b.volume).range(1..=1_000_000).suffix(" MB"));
                    }
                });
                label(ui, "Contraseña");
                ui.horizontal(|ui| {
                    let w = if b.seen { 380.0 } else { 186.0 };
                    ui.add(TextEdit::singleline(&mut b.pass).password(!b.seen).hint_text("Sin contraseña").desired_width(w).margin(egui::Margin::symmetric(6, 5)));
                    if !b.seen {
                        ui.add_enabled(!b.pass.is_empty(), TextEdit::singleline(&mut b.again).password(true).hint_text("Repítela").desired_width(w).margin(egui::Margin::symmetric(6, 5)));
                    }
                    ui.checkbox(&mut b.seen, "Ver");
                });
                if !b.pass.is_empty() {
                    ui.label(RichText::new(if b.format == Format::Zip { "En un ZIP, los nombres de los archivos se siguen viendo. El 7Z también los oculta. El Explorador de Windows no abre estos ZIP: hace falta 7-Zip o DOCFiles." } else { "También oculta los nombres de los archivos." }).size(12.5).color(*DIM));
                }
            }
            ui.add_space(10.0);
            ui.checkbox(&mut b.check, "Comprobar al terminar que se puede extraer");
            if !b.error.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(&b.error).size(12.5).color(*RED));
            }
            ui.add_space(10.0);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                yes |= ui.add(Button::new("Comprimir (Intro)").fill(accent.gamma_multiply(0.6))).clicked();
                no |= ui.button("Cancelar (Esc)").clicked();
            });
        });
        if no {
            self.pack_box = None;
        } else if yes {
            self.cmds.push(Cmd::PackGo);
        }
    }

    pub fn pack_go(&mut self) {
        let Some(b) = &mut self.pack_box else { return };
        let how = b.how();
        let mut name = b.name.trim().to_string();
        // Si se ha escrito la extension, no se repite.
        if name.len() > how.ext().len() && name.to_ascii_lowercase().ends_with(how.ext()) {
            name.truncate(name.len() - how.ext().len());
        }
        let text = b.dir.trim();
        let mut dir = match text.strip_prefix('~') {
            Some(rest) => crate::app::home().join(rest.trim_start_matches(['/', '\\'])),
            None => PathBuf::from(text),
        };
        if dir.is_relative() && !core_remote::is_remote(&dir) && !arch::is_arch(&dir) {
            dir = core_vfs::up(&b.items[0]).unwrap_or_default().join(dir);
        }
        b.error = if name.is_empty() {
            "Falta el nombre"
        } else if name.contains(['/', '\\']) {
            "El nombre no puede llevar barras"
        } else if core_remote::is_remote(&dir) || arch::is_arch(&dir) {
            "La carpeta tiene que ser de este equipo"
        } else if !how.password.is_empty() && !b.seen && b.pass != b.again {
            "Las dos contraseñas no coinciden"
        } else {
            ""
        }
        .into();
        if !b.error.is_empty() {
            return;
        }
        let b = self.pack_box.take().unwrap();
        self.packing = Packing {
            formato: FORMATS.iter().find(|f| f.0 == b.format).unwrap().2.into(),
            nivel: LEVELS.iter().find(|l| l.0 == b.level).unwrap().2.into(),
            volumen_mb: b.volume,
            comprobar: b.check,
        };
        let task = Task::Pack { items: b.items.clone(), dir, name, how, check: b.check };
        self.queue_pack(task, b.items, b.shelf);
    }
}
