//! Extraer y comprobar comprimidos: lo que se pide antes de ponerlo en la cola.

use std::path::PathBuf;

use core_ops::Task;
use core_remote::arch;
use egui::{vec2, Align2, Key, RichText};

use crate::app::{App, Cmd, Msg};
use crate::ink::{BG2, DIM, TEXT};
use crate::net::Connect;

/// El cuadro de «Extraer en…».
pub struct UnpackTo {
    pub archives: Vec<PathBuf>,
    pub text: String,
    fresh: bool,
}

/// El 7-Zip que haya instalado, como red de seguridad para lo que aqui no salga. Se mira una vez.
pub fn seven() -> Option<&'static PathBuf> {
    static FOUND: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            let dirs: Vec<PathBuf> = if cfg!(windows) {
                ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(std::env::var_os).map(|d| PathBuf::from(d).join("7-Zip")).collect()
            } else {
                std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default()
            };
            // En Windows, el que enseña su propia ventana de progreso.
            let names: &[&str] = if cfg!(windows) { &["7zG.exe"] } else { &["7zz", "7z", "7za"] };
            names.iter().flat_map(|n| dirs.iter().map(move |d| d.join(n))).find(|p| p.is_file())
        })
        .as_ref()
}

impl App {
    pub fn unpack_seven(&mut self, v: Vec<PathBuf>) {
        let Some(exe) = seven() else { return self.note("No encuentro 7-Zip") };
        for a in v {
            let Some(dir) = core_vfs::up(&a) else { continue };
            let name = arch::stem(&a);
            let into = (1..1000).map(|n| dir.join(if n == 1 { name.clone() } else { format!("{name} ({n})") })).find(|p| !p.exists());
            let Some(into) = into else { continue };
            let mut out = std::ffi::OsString::from("-o");
            out.push(&into);
            let mut c = std::process::Command::new(exe);
            // Sin teclado: si pide contraseña, falla en vez de quedarse esperando.
            c.arg("x").arg(out).arg("--").arg(arch::first(&a)).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            let what = format!("7-Zip, {}", crate::tab::name_of(&a));
            self.note(format!("Extrayendo «{}» con 7-Zip…", crate::tab::name_of(&a)));
            std::thread::spawn(move || {
                let e = match c.status() {
                    Ok(s) if s.success() => None,
                    Ok(_) => Some("no ha podido sacarlo todo. Si tiene contraseña, usa «Abrir con»".to_string()),
                    Err(e) => Some(e.to_string()),
                };
                let _ = tx.send(Msg::Scripted(what, e, false));
                ctx.request_repaint();
            });
        }
    }

    /// Los comprimidos que hay entre lo elegido.
    pub fn archives_of(&self, v: &[PathBuf]) -> Vec<PathBuf> {
        // Varios volumenes del mismo juego son un solo comprimido.
        let mut seen = std::collections::HashSet::new();
        v.iter().filter(|p| arch::enter(p).is_some() && !p.is_dir() && seen.insert(arch::first(p))).cloned().collect()
    }

    pub fn unpack_here(&mut self, v: Vec<PathBuf>) {
        let Some(dir) = v.first().and_then(|p| core_vfs::up(p)) else { return self.note("No hay ningún comprimido elegido") };
        self.unpack(v, dir);
    }

    pub fn unpack_drop(&mut self, v: Vec<PathBuf>) {
        let Some(dest) = v.first().and_then(|p| core_vfs::up(p)) else { return self.note("No hay ningún comprimido elegido") };
        if core_remote::is_remote(&dest) || arch::is_arch(&dest) {
            return self.note("De momento solo se puede extraer a una carpeta de tu equipo");
        }
        self.leave_selection();
        self.queue.add(Task::ExtractDrop { archives: v, dest });
    }

    pub fn unpack(&mut self, archives: Vec<PathBuf>, dest: PathBuf) {
        if core_remote::is_remote(&dest) || arch::is_arch(&dest) {
            return self.note("De momento solo se puede extraer a una carpeta de tu equipo");
        }
        self.leave_selection();
        self.queue.add(Task::Extract { archives, dest });
    }

    pub fn unpack_ask(&mut self, archives: Vec<PathBuf>) {
        if archives.is_empty() {
            return self.note("No hay ningún comprimido elegido");
        }
        // Con dos paneles, lo normal es sacarlo en el otro.
        let other = (self.layout.groups().len() > 1).then(|| self.layout.groups()[1 - self.focus.min(1)].tabs.get(self.layout.groups()[1 - self.focus.min(1)].active).map(|t| t.dir().to_path_buf())).flatten();
        let dir = other.filter(|d| !core_remote::is_remote(d) && !arch::is_arch(d)).or_else(|| archives.first().and_then(|p| core_vfs::up(p))).unwrap_or_default();
        self.unpack_to = Some(UnpackTo { archives, text: dir.display().to_string(), fresh: true });
    }

    /// Pide la contraseña de un comprimido; al acertar, se sigue con lo que quedaba.
    pub fn ask_key(&mut self, archive: PathBuf, then: Task) {
        let Some(root) = arch::enter(&archive) else { return };
        self.locked = Some((root.clone(), then));
        self.connect = Some(Connect::to(root));
    }

    pub fn unpack_box(&mut self, ui: &mut egui::Ui) {
        // Para no tener que escribir: los lugares de la barra lateral.
        let places: Vec<(String, PathBuf)> = self.marks.iter().filter(|m| !crate::side::is_trash(&m.ruta) && !core_remote::is_remote(&m.ruta) && !arch::is_arch(&m.ruta)).take(8).map(|m| (if m.nombre.is_empty() { crate::tab::name_of(&m.ruta) } else { m.nombre.clone() }, m.ruta.clone())).collect();
        let Some(u) = &mut self.unpack_to else { return };
        let (mut yes, mut no) = (ui.input(|i| i.key_pressed(Key::Enter)), ui.input(|i| i.key_pressed(Key::Escape)));
        egui::Window::new("extraer_en").title_bar(false).resizable(false).collapsible(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).frame(egui::Frame::window(ui.style()).fill(*BG2).inner_margin(16.0)).show(ui.ctx(), |ui| {
            ui.set_width(440.0_f32.min(ui.ctx().content_rect().width() - 48.0));
            let what = match &u.archives[..] {
                [one] => format!("Extraer «{}» en", crate::tab::name_of(one)),
                v => format!("Extraer {} comprimidos en", v.len()),
            };
            ui.label(RichText::new(what).size(14.0).color(*TEXT));
            ui.add_space(6.0);
            let field = ui.add(egui::TextEdit::singleline(&mut u.text).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(6, 5)));
            if std::mem::take(&mut u.fresh) {
                field.request_focus();
            }
            ui.add_space(4.0);
            ui.label(RichText::new("Si la carpeta no existe, se crea.").size(12.5).color(*DIM));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for (name, path) in &places {
                    if ui.button(name).on_hover_text(path.display().to_string()).clicked() {
                        u.text = path.display().to_string();
                    }
                }
            });
            ui.add_space(10.0);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                yes |= ui.button("Extraer (Intro)").clicked();
                no |= ui.button("Cancelar (Esc)").clicked();
            });
        });
        if no {
            self.unpack_to = None;
        } else if yes {
            self.cmds.push(Cmd::UnpackTo);
        }
    }

    pub fn unpack_named(&mut self) {
        let Some(u) = self.unpack_to.take() else { return };
        let text = u.text.trim();
        let mut dest = match text.strip_prefix('~') {
            Some(rest) => crate::app::home().join(rest.trim_start_matches(['/', '\\'])),
            None => PathBuf::from(text),
        };
        if !text.is_empty() && dest.is_relative() && !core_remote::is_remote(&dest) && !arch::is_arch(&dest) {
            // Escrito a medias: desde donde esta el comprimido.
            if let Some(dir) = u.archives.first().and_then(|p| core_vfs::up(p)) {
                dest = dir.join(dest);
            }
        }
        if text.is_empty() {
            return self.note("Falta la carpeta");
        }
        self.unpack(u.archives, dest);
    }
}
