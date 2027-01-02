//! Llevar lo elegido a otra carpeta sin ir a ella, los accesos directos y las propiedades de un disco.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use core_ops::{Kind, Task};
use egui::{vec2, Align2, Key, RichText, Sense};
use platform::Drive;

use crate::app::{App, Cmd};
use crate::find::{Item, Mode};
use crate::icons::Icon;
use crate::ink::{BG2, DIM, LINE, TEXT};
use crate::tab::name_of;
use crate::view::size;

/// Las carpetas de una que se esta escribiendo. Se leen en otro hilo: puede estar en un disco de red apagado.
pub type Inside = Option<(PathBuf, Arc<Mutex<Option<Vec<PathBuf>>>>)>;

/// Un sitio de los del submenu.
type Dest = (String, Icon, PathBuf);

/// Lo escrito, si es una ruta: la carpeta y el principio de lo que se busca en ella.
pub fn route(text: &str) -> Option<(PathBuf, String)> {
    let t = text.trim_start();
    let full = match t.strip_prefix('~') {
        Some(r) if r.is_empty() || r.starts_with(['/', '\\']) => crate::app::home().join(r.trim_start_matches(['/', '\\'])).display().to_string() + if r.len() < 2 || r.ends_with(['/', '\\']) { std::path::MAIN_SEPARATOR_STR } else { "" },
        _ => t.to_string(),
    };
    let b = full.as_bytes();
    let drive = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\');
    if !(if cfg!(windows) { drive || full.starts_with(r"\\") } else { full.starts_with('/') }) {
        return None;
    }
    let cut = full.rfind(|c| c == '/' || cfg!(windows) && c == '\\')? + 1;
    Some((PathBuf::from(&full[..cut]), full[cut..].to_string()))
}

/// Esa carpeta, lista para seguir escribiendo.
pub fn typed(p: &Path) -> String {
    let s = p.display().to_string();
    if s.ends_with(['/', '\\']) { s } else { s + std::path::MAIN_SEPARATOR_STR }
}

/// Ella misma, si existe, y las que tiene dentro.
pub fn inside(d: &Path) -> Vec<PathBuf> {
    let Ok(all) = std::fs::read_dir(d) else { return Vec::new() };
    let mut v: Vec<PathBuf> = all.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink() && e.path().is_dir())).map(|e| e.path()).collect();
    v.sort_by_key(|p| core_vfs::plain(&name_of(p)));
    // Sin la barra del final, como las demas.
    v.insert(0, d.components().collect());
    v
}

impl App {
    /// A donde se suele llevar algo: los lugares y las pestañas abiertas. Sin la carpeta en la que ya esta.
    pub fn dests(&self, files: &[PathBuf]) -> (Vec<Dest>, Vec<Dest>) {
        let here: Vec<PathBuf> = files.iter().filter_map(|f| core_vfs::up(f)).collect();
        let bad = |p: &PathBuf| here.iter().all(|h| h == p) || files.contains(p) || crate::side::is_trash(p);
        let marks: Vec<Dest> = ["lugares", "remotos"].iter().flat_map(|s| self.entries(s)).filter(|e| !bad(&e.path)).take(15).map(|e| (e.name, e.icon, e.path)).collect();
        let mut dirs: Vec<PathBuf> = Vec::new();
        for g in self.layout.groups() {
            for t in &g.tabs {
                let d = t.dir().to_path_buf();
                if !bad(&d) && !dirs.contains(&d) && !marks.iter().any(|m| m.2 == d) {
                    dirs.push(d);
                }
            }
        }
        // Dos que se llaman igual se distinguen por donde estan.
        let label = |p: &PathBuf| {
            let n = name_of(p);
            let twice = dirs.iter().filter(|d| name_of(d) == n).count() > 1 || marks.iter().any(|m| m.0 == n);
            core_vfs::up(p).filter(|_| twice).map_or(n.clone(), |u| format!("{n}  (en {})", name_of(&u)))
        };
        let tabs = dirs.iter().take(12).map(|d| (label(d), if crate::side::far(d) { Icon::Server } else { crate::icons::arch(d).unwrap_or_else(|| Icon::Place(d.clone())) }, d.clone())).collect();
        (marks, tabs)
    }

    /// Pregunta a que carpeta.
    pub fn send_ask(&mut self, kind: Kind, files: Vec<PathBuf>) {
        if files.is_empty() {
            return self.note("No hay nada elegido");
        }
        if kind == Kind::Move && files.iter().any(|f| core_remote::arch::is_arch(f)) {
            return self.note("De un comprimido solo se puede copiar");
        }
        self.finder = None;
        self.find(Mode::Dest);
        if let Some(f) = &mut self.finder {
            f.send = Some((kind, files));
        }
    }

    /// Los sitios que casan con lo escrito o, si es una ruta, las carpetas que hay en ella.
    pub fn fill_dest(&mut self) {
        let Some(f) = &mut self.finder else { return };
        let same = f.made.as_ref() == Some(&f.text);
        let text = f.text.clone();
        let items = if let Some((dir, start)) = route(&text) {
            if f.inside.as_ref().is_none_or(|x| x.0 != dir) {
                let slot: Arc<Mutex<Option<Vec<PathBuf>>>> = Arc::default();
                f.inside = Some((dir.clone(), slot.clone()));
                let (d, ctx) = (dir.clone(), self.ctx.clone());
                std::thread::spawn(move || {
                    let v = inside(&d);
                    *slot.lock().unwrap() = Some(v);
                    ctx.request_repaint();
                });
            }
            if same {
                return;
            }
            // Hasta que se sepa, se deja lo que habia.
            let Some(all) = f.inside.as_ref().and_then(|x| x.1.lock().unwrap().clone()) else { return };
            let q = core_vfs::plain(&start);
            // La propia carpeta solo sale con su ruta entera escrita.
            let v = all.into_iter().skip(usize::from(!start.is_empty())).enumerate().filter(|(i, p)| { let n = name_of(p); core_vfs::plain(&n).starts_with(&q) && (!q.is_empty() || *i == 0 || !n.starts_with('.')) });
            v.take(500).map(|(_, path)| Item::Path { path, dir: true, fact: String::new() }).collect()
        } else {
            if same {
                return;
            }
            let from: Vec<PathBuf> = f.send.iter().flat_map(|s| &s.1).filter_map(|p| core_vfs::up(p)).collect();
            let mut v: Vec<Item> = self.places(&text).into_iter().filter(|i| matches!(i, Item::Place { path, .. } | Item::Path { path, .. } if !path.as_os_str().is_empty() && !from.iter().all(|u| u == path))).collect();
            if text.trim().is_empty() {
                // Un Intro sin mirar no deberia dejar nada en la raiz de un disco.
                v.sort_by_key(|i| matches!(i, Item::Place { section: "Dispositivos", .. }));
            }
            v
        };
        let Some(f) = &mut self.finder else { return };
        f.filled(items, text);
    }

    pub fn make_links(&mut self, files: Vec<PathBuf>, dir: Option<PathBuf>) {
        if files.is_empty() {
            return self.note("No hay nada elegido");
        }
        let Some(dir) = dir.or_else(platform::desktop) else { return self.note("No encuentro la carpeta del Escritorio") };
        if files.iter().chain([&dir]).any(|f| core_remote::is_remote(f)) {
            return self.note("Los accesos directos son solo para lo que hay en este equipo");
        }
        self.queue.add(Task::Link { items: files, dir });
    }

    /// El disco en el que esta esa carpeta.
    pub fn disk_of(&self, p: &Path) -> Option<Drive> {
        // El interior de un comprimido esta donde el comprimido.
        let real = crate::units::real(p);
        if core_remote::is_remote(&real) || core_remote::is_unc(&real) {
            return None;
        }
        self.drives.iter().filter(|d| !d.path.as_os_str().is_empty() && real.starts_with(&d.path)).max_by_key(|d| d.path.as_os_str().len()).cloned()
    }

    pub fn open_disk(&mut self, d: Drive) {
        let facts: Facts = Arc::default();
        let (to, of, ctx) = (facts.clone(), d.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let v = platform::facts(&of);
            *to.lock().unwrap() = Some(v);
            ctx.request_repaint();
        });
        self.disk_box = Some(DiskBox { drive: d, facts });
    }

    pub fn disk_props_box(&mut self, ui: &mut egui::Ui) {
        let Some(b) = self.disk_box.take() else { return };
        let accent = self.cfg.accent;
        let mut close = ui.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter));
        let mut go = None;
        let d = &b.drive;
        egui::Window::new("propiedades_disco").title_bar(false).resizable(false).collapsible(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).frame(egui::Frame::window(ui.style()).fill(*BG2).inner_margin(18.0)).show(ui.ctx(), |ui| {
            let w = 460.0_f32.min(ui.ctx().content_rect().width() - 48.0);
            ui.set_width(w);
            ui.label(RichText::new(&d.name).size(16.0).color(*TEXT));
            ui.add_space(8.0);
            if d.total > 0 {
                let used = d.total.saturating_sub(d.free);
                let part = used as f32 / d.total as f32;
                let (r, _) = ui.allocate_exact_size(vec2(w, 10.0), Sense::hover());
                ui.painter().rect_filled(r, 0.0, *LINE);
                ui.painter().rect_filled(r.with_max_x(r.left() + w * part), 0.0, if part > 0.9 { *crate::panels::RED } else { accent });
                ui.add_space(4.0);
                ui.label(RichText::new(format!("{} usados ({:.0} %), {} libres de {}", size(used), part * 100.0, size(d.free), size(d.total))).size(13.0).color(*TEXT));
                ui.add_space(8.0);
            }
            match &*b.facts.lock().unwrap() {
                None => drop(ui.label(RichText::new("Leyendo…").size(13.0).color(*DIM))),
                Some(v) => drop(egui::Grid::new("datos del disco").num_columns(2).spacing(vec2(18.0, 7.0)).show(ui, |ui| {
                    for (k, t) in v {
                        ui.label(RichText::new(*k).size(13.0).color(*DIM));
                        ui.add(egui::Label::new(RichText::new(t).size(13.0).color(*TEXT)).wrap().selectable(true));
                        ui.end_row();
                    }
                })),
            }
            ui.add_space(12.0);
            ui.allocate_ui_with_layout(vec2(w, 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close |= ui.button("Cerrar (Esc)").clicked();
                if !d.path.as_os_str().is_empty() && ui.button("Abrir").clicked() {
                    go = Some(d.path.clone());
                }
            });
        });
        if let Some(p) = go {
            self.cmds.push(Cmd::Go(self.focus, p));
        } else if !close {
            self.disk_box = Some(b);
        }
    }
}

type Facts = Arc<Mutex<Option<Vec<(&'static str, String)>>>>;

pub struct DiskBox {
    drive: Drive,
    facts: Facts,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_escrito_como_ruta() {
        assert!(route("informes").is_none() && route("").is_none() && route("a/b").is_none() && route("~x").is_none());
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(route("~").unwrap(), (PathBuf::from(typed(&crate::app::home())), String::new()));
        assert_eq!(route(&format!("~{sep}Doc")).unwrap(), (PathBuf::from(typed(&crate::app::home())), "Doc".into()));
        #[cfg(unix)]
        assert_eq!((route("/").unwrap(), route("/us").unwrap(), route("/usr/").unwrap().1), (("/".into(), String::new()), ("/".into(), "us".into()), String::new()));
        #[cfg(windows)]
        assert_eq!((route(r"C:\").unwrap(), route(r"c:\Us").unwrap()), ((r"C:\".into(), String::new()), (r"c:\".into(), "Us".into())));
    }
}
