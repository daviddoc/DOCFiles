//! La barra de botones de arriba y la barra lateral, con sus secciones.

use std::path::{Path, PathBuf};

use egui::{self, pos2, vec2, Color32, CursorIcon, Rect, ScrollArea, Sense, Stroke, UiBuilder};
use serde::{Deserialize, Serialize};

use crate::app::{App, Cmd};
use crate::app::Disk;
use crate::config::Action;
use crate::icons::Icon;
use crate::tab::name_of;
use crate::view::{line, sans, size, BG2, DIM, HOVER, LINE, TEXT};

pub const BAR: f32 = 36.0;
/// Las secciones de la barra lateral: como se guardan y como se leen.
pub const SECTIONS: [(&str, &str); 4] = [("lugares", "Lugares"), ("remotos", "Remotos"), ("recientes", "Recientes"), ("dispositivos", "Dispositivos")];

/// En el cuadro de abrir y guardar, delante de las demas: lo que hay abierto en la ventana normal.
pub const TABS: &str = "pestanas";
/// Las que se enseñan sin pedirlas todas.
const SOME: usize = 6;

/// Un sitio de la barra lateral. Sin nombre, el de la carpeta; sin icono, el que le toque.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Mark {
    pub nombre: String,
    pub ruta: PathBuf,
    pub icono: String,
}

impl Mark {
    pub fn new(ruta: PathBuf) -> Self {
        Self { ruta, ..Self::default() }
    }
    pub fn title(&self) -> String {
        if !self.nombre.is_empty() {
            self.nombre.clone()
        } else if far(&self.ruta) && core_vfs::up(&self.ruta).is_none() {
            crate::net::title(&self.ruta)
        } else {
            name_of(&self.ruta)
        }
    }
}

/// La papelera del sistema se enseña con su propio programa.
pub fn is_trash(p: &Path) -> bool {
    p.to_str() == Some(TRASH)
}
pub const TRASH: &str = "trash:/";

pub fn far(p: &Path) -> bool {
    core_remote::is_remote(p) && !core_remote::arch::is_arch(p) || core_remote::is_unc(p)
}

pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub icon: Icon,
    /// Su puesto entre los lugares guardados.
    mark: Option<usize>,
    used: Option<(u64, u64)>,
    /// La que se tiene delante en la ventana normal.
    front: bool,
    /// La particion, y si se puede sacar.
    pub disk: (String, bool),
}

impl App {
    pub fn entries(&self, section: &str) -> Vec<Entry> {
        let mark = |(i, m): (usize, &Mark)| Entry {
            name: m.title(),
            icon: if is_trash(&m.ruta) {
                Icon::Trash
            } else if !m.icono.is_empty() {
                Icon::Named(m.icono.clone())
            } else if core_remote::phone::is(&m.ruta) {
                Icon::Phone
            } else if far(&m.ruta) {
                Icon::Server
            } else {
                crate::icons::arch(&m.ruta).unwrap_or_else(|| Icon::Place(m.ruta.clone()))
            },
            path: m.ruta.clone(),
            mark: Some(i),
            used: None,
            front: false, disk: Default::default(),
        };
        match section {
            TABS => self.pick_tabs().1.iter().filter(|t| crate::units::there(&t.1, &self.drives)).map(|t| Entry { name: t.0.clone(), path: t.1.clone(), icon: if far(&t.1) { Icon::Server } else { crate::icons::arch(&t.1).unwrap_or_else(|| Icon::Place(t.1.clone())) }, mark: None, used: None, front: t.2, disk: Default::default() }).collect(),
            "lugares" => self.marks.iter().enumerate().filter(|m| !far(&m.1.ruta)).map(mark).collect(),
            "remotos" => {
                let mut v: Vec<Entry> = self.marks.iter().enumerate().filter(|m| far(&m.1.ruta)).map(mark).collect();
                v.extend(self.servers.iter().filter(|s| !self.marks.iter().any(|m| m.ruta == **s)).map(|s| Entry { name: crate::net::title(s), path: s.clone(), icon: Icon::Server, mark: None, used: None, front: false, disk: Default::default() }));
                v
            }
            // Uno comprimido, con su icono: no es una carpeta cualquiera.
            "recientes" => self.frequent.recent(true, 30).into_iter().filter(|p| !(self.pick_local() && far(p)) && crate::units::there(p, &self.drives)).take(6).map(|p| Entry { name: name_of(p), path: p.into(), icon: if core_remote::phone::is(p) { Icon::Phone } else if far(p) { Icon::Server } else { crate::icons::arch(p).unwrap_or_else(|| Icon::Place(p.into())) }, mark: None, used: None, front: false, disk: Default::default() }).collect(),
            _ => self.phones.iter().filter(|_| !self.pick_local()).map(|p| Entry { name: core_remote::phone::label(&p.host), path: p.root(), icon: Icon::Phone, mark: None, used: Some((p.free, p.total)), front: false, disk: Default::default() }).chain(self.drives.iter().map(|d| Entry { name: d.name.clone(), path: d.path.clone(), icon: if d.eject && cfg!(target_os = "linux") { Icon::Named("drive-removable-media".into()) } else { Icon::Drive(if d.device.is_empty() || cfg!(windows) { d.path.clone() } else { "/".into() }) }, mark: None, used: Some((d.free, d.total)), front: false, disk: (d.device.clone(), d.eject) })).collect(),
        }
    }

    pub fn sidebar(&mut self, ui: &mut egui::Ui, r: Rect) {
        ui.painter().rect_filled(r, 0.0, *BG2);
        ui.painter().vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, *LINE));
        let accent = self.cfg.accent;
        let (focus, here) = (self.focus, self.tab().dir().to_path_buf());
        let area = r.with_max_x(r.right() - 1.0);
        let icons = self.icons.clone();
        let is = self.prefs.iconos_lateral as f32;
        let tabs = (TABS, self.pick_tabs().0);
        let sections: Vec<(&str, &str, bool, Vec<Entry>)> = Some(&tabs)
            .filter(|_| !self.pick_tabs().1.is_empty())
            .into_iter()
            .chain(&SECTIONS)
            .filter(|s| !self.prefs.ocultas.iter().any(|o| o == s.0) && !(s.0 == "remotos" && self.pick_local()))
            .map(|(id, name)| {
                let shut = self.prefs.plegadas.iter().any(|o| o == id);
                (*id, *name, shut, if shut { Vec::new() } else { self.entries(id) })
            })
            .collect();
        let mut drop_at = None;
        ui.scope_builder(UiBuilder::new().max_rect(area).id_salt("lateral"), |ui| {
            ui.set_clip_rect(area);
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for (id, name, shut, entries) in &sections {
                    let (h, head) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                    let p = ui.painter().clone();
                    let c = pos2(h.left() + 12.0, h.center().y + 3.0);
                    let d = if *shut { [vec2(-1.5, -3.5), vec2(2.0, 0.0), vec2(-1.5, 3.5)] } else { [vec2(-3.5, -1.5), vec2(0.0, 2.0), vec2(3.5, -1.5)] };
                    let color = if head.hovered() { *TEXT } else { *DIM };
                    p.add(egui::Shape::line(d.map(|d| c + d).to_vec(), Stroke::new(1.2, color)));
                    line(&p, pos2(h.left() + 22.0, c.y), name, sans(11.5), color, h.width() - 26.0);
                    if head.clicked() {
                        self.cmds.push(Cmd::Fold(id.to_string()));
                    }
                    head.context_menu(|ui| self.side_menu(ui, Some((id, name))));
                    // Soltar en el titulo pone la carpeta la primera.
                    if *id == "lugares" {
                        self.slots.push((h.intersect(area), 0));
                    }
                    let all = *id != TABS || self.tabs_all || entries.len() <= SOME + 1;
                    for e in entries.iter().take(if all { usize::MAX } else { SOME }) {
                        self.side_row(ui, e, area, is, &here, focus, &icons, accent, &mut drop_at);
                    }
                    if *shut {
                        continue;
                    }
                    if *id == "lugares" {
                        // Y debajo del ultimo, la ultima.
                        let end = entries.last().and_then(|e| e.mark).map_or(0, |i| i + 1);
                        let (g, _) = ui.allocate_exact_size(vec2(ui.available_width(), if entries.is_empty() { 26.0 } else { 6.0 }), Sense::hover());
                        self.slots.push((g.expand2(vec2(0.0, 2.0)).intersect(area), end));
                        if entries.is_empty() {
                            line(ui.painter(), pos2(g.left() + 22.0, g.center().y), "Arrastra aquí una carpeta", sans(12.5), *DIM, g.width() - 26.0);
                        }
                    }
                    if !all {
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(r, 0.0, *HOVER);
                        }
                        line(ui.painter(), pos2(r.left() + is + 18.0, r.center().y), &format!("Ver las {}…", entries.len()), sans(12.5), if resp.hovered() { *TEXT } else { *DIM }, r.width() - is - 24.0);
                        self.tabs_all = resp.clicked();
                    }
                    let more = match *id {
                        "remotos" => Some(("Conectar…", Action::Connect)),
                        "recientes" => Some(("Todo lo reciente…", Action::Jump)),
                        _ => None,
                    };
                    if let Some((t, a)) = more {
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(r, 0.0, *HOVER);
                        }
                        line(ui.painter(), pos2(r.left() + is + 18.0, r.center().y), t, sans(12.5), if resp.hovered() { *TEXT } else { *DIM }, r.width() - is - 24.0);
                        if resp.clicked() {
                            self.cmds.push(Cmd::Do(a));
                        }
                    }
                }
                // El hueco de abajo tambien da el menu.
                let rest = ui.allocate_response(vec2(ui.available_width(), ui.available_height().max(30.0)), Sense::click());
                rest.context_menu(|ui| self.side_menu(ui, None));
            });
        });
        if let Some(from) = self.mark_drag {
            if !ui.input(|i| i.pointer.any_down()) {
                self.mark_drag = None;
                if let Some(to) = drop_at.filter(|_| from < self.marks.len()) {
                    let m = self.marks.remove(from);
                    self.marks.insert(if to > from { to - 1 } else { to }.min(self.marks.len()), m);
                }
            }
            ui.ctx().request_repaint();
        }
        // El borde cambia el ancho.
        let edge = Rect::from_min_max(pos2(r.right() - 3.0, r.top()), pos2(r.right() + 3.0, r.bottom()));
        let d = ui.interact(edge, ui.scope_id().with("ancho lateral"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
        if d.hovered() || d.dragged() {
            ui.painter().vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, accent));
        }
        if let (true, Some(p)) = (d.dragged(), d.interact_pointer_pos()) {
            self.prefs.ancho_lateral = (p.x - r.left()).round().clamp(130.0, 500.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn side_row(&mut self, ui: &mut egui::Ui, e: &Entry, area: Rect, is: f32, here: &Path, focus: usize, icons: &crate::icons::Icons, accent: Color32, drop_at: &mut Option<usize>) {
        let used = e.used.filter(|u| u.1 > 0);
        let h = (is + 6.0).max(24.0);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h + if used.is_some() { 7.0 } else { 0.0 }), Sense::click_and_drag());
        let p = ui.painter().clone();
        if here == e.path {
            p.rect_filled(r, 0.0, accent.gamma_multiply(0.45));
        } else if resp.hovered() {
            p.rect_filled(r, 0.0, *HOVER);
        }
        if e.front {
            p.rect_filled(r.with_max_x(r.left() + 3.0), 0.0, accent);
        }
        let y = r.top() + h / 2.0;
        // Una particion sin montar.
        let off = !e.disk.0.is_empty() && e.path.as_os_str().is_empty();
        icons.draw(&p, pos2(r.left() + 10.0 + is / 2.0, y), is, e.icon.clone(), off);
        let x = r.left() + is + 18.0;
        if let Some((_, s, fresh)) = self.mark_edit.as_mut().filter(|m| Some(m.0) == e.mark) {
            let t = ui.put(Rect::from_min_max(pos2(x - 4.0, y - 11.0), pos2(r.right() - 6.0, y + 11.0)), egui::TextEdit::singleline(s).font(sans(13.0)).margin(egui::Margin::symmetric(4, 2)));
            if std::mem::take(fresh) {
                t.request_focus();
            } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.mark_edit = None;
            } else if t.lost_focus() {
                let (i, s, _) = self.mark_edit.take().unwrap();
                self.marks[i].nombre = s.trim().into();
            }
            return;
        }
        let (_, cut) = line(&p, pos2(x, y), &e.name, sans(13.0), if off { *DIM } else { *TEXT }, r.right() - x - 6.0);
        if let Some((free, total)) = used {
            let b = Rect::from_min_max(pos2(x, r.top() + h), pos2(r.right() - 12.0, r.top() + h + 3.0));
            p.rect_filled(b, 0.0, *LINE);
            let f = 1.0 - free as f32 / total as f32;
            p.rect_filled(b.with_max_x(b.left() + b.width() * f), 0.0, if f > 0.9 { *crate::panels::RED } else { accent });
        }
        #[cfg(target_os = "linux")]
        if off {
            if resp.clicked() {
                self.cmds.push(Cmd::Disk(Disk::Mount, e.disk.0.clone()));
            }
            resp.context_menu(|ui| {
                if ui.button("Montar y abrir").clicked() {
                    self.cmds.push(Cmd::Disk(Disk::Mount, e.disk.0.clone()));
                }
                if e.disk.1 && ui.button("Expulsar").clicked() {
                    self.cmds.push(Cmd::Disk(Disk::Eject, e.disk.0.clone()));
                }
                self.disk_item(ui, e);
                ui.separator();
                self.side_menu(ui, None);
            });
            resp.on_hover_text(format!("Sin montar ({}). Al pulsar se monta y se abre", e.disk.0));
            return;
        }
        let trash = is_trash(&e.path);
        if resp.clicked() {
            self.cmds.push(if trash { Cmd::OpenTrash } else { Cmd::Go(focus, e.path.clone()) });
        }
        if resp.middle_clicked() && !trash {
            self.cmds.push(Cmd::NewTab(focus, e.path.clone()));
        }
        if let (true, Some(i)) = (resp.drag_started(), e.mark) {
            self.mark_drag = Some(i);
        }
        if let (Some(from), Some(i), Some(at)) = (self.mark_drag, e.mark, ui.input(|i| i.pointer.latest_pos())) {
            // Cada uno se mueve dentro de su seccion.
            if r.y_range().contains(at.y) && far(&self.marks[from].ruta) == far(&e.path) {
                let after = at.y > r.center().y;
                *drop_at = Some(i + usize::from(after));
                p.hline(r.x_range(), if after { r.bottom() } else { r.top() }, Stroke::new(2.0, accent));
            }
        }
        resp.context_menu(|ui| {
            if !trash && ui.button("Abrir en otra pestaña").clicked() {
                self.cmds.push(Cmd::NewTab(focus, e.path.clone()));
            }
            if !trash && !self.picking() && ui.button("Abrir en el otro panel").clicked() {
                self.cmds.push(Cmd::GoOther(focus, e.path.clone()));
            }
            if !trash && !far(&e.path) && ui.button("Abrir terminal aquí").clicked() {
                self.cmds.push(Cmd::Terminal(e.path.clone()));
            }
            if !e.disk.0.is_empty() && e.path != Path::new("/") {
                #[cfg(target_os = "linux")]
                if ui.button("Desmontar").clicked() {
                    self.cmds.push(Cmd::Disk(Disk::Unmount, e.disk.0.clone()));
                }
                if e.disk.1 && ui.button("Expulsar").clicked() {
                    self.cmds.push(Cmd::Disk(Disk::Eject, e.disk.0.clone()));
                }
            }
            if let Some(i) = e.mark {
                if ui.button("Cambiar el nombre…").clicked() {
                    self.mark_edit = Some((i, e.name.clone(), true));
                }
                if ui.button("Quitar de la barra").clicked() {
                    self.cmds.push(Cmd::Unfavorite(e.path.clone()));
                }
            } else if ui.button("Añadir a Lugares").clicked() {
                self.cmds.push(Cmd::Favorite(e.path.clone()));
            }
            self.disk_item(ui, e);
            if self.servers.contains(&e.path) {
                if ui.button("Cambiar de usuario…").clicked() {
                    self.cmds.push(Cmd::Login(e.path.clone()));
                }
                if ui.button("Quitar y olvidar la contraseña").clicked() {
                    self.cmds.push(Cmd::ForgetServer(e.path.clone()));
                }
            }
            ui.separator();
            self.side_menu(ui, None);
        });
        if !trash {
            self.targets.push((r.intersect(area), e.path.clone()));
        }
        // En los bordes, un hueco para poner otra; en medio, se copia dentro.
        if let Some(i) = e.mark.filter(|_| !far(&e.path)) {
            self.mark_rects.push((r.intersect(area), i + 1));
            for (y, i) in [(r.top(), i), (r.bottom(), i + 1)] {
                self.slots.push((Rect::from_center_size(pos2(r.center().x, y), vec2(r.width(), 13.0)).intersect(area), i));
            }
        }
        if self.mark_drag.is_none() && self.drop_menu.is_none() && self.menu.is_none() {
            let mut tip = if trash { "La papelera del sistema".into() } else { e.path.display().to_string() };
            if cut {
                tip = format!("{}\n{tip}", e.name);
            }
            if let Some((free, total)) = used {
                tip += &format!("\n{} libres de {}", size(free), size(total));
            }
            if e.front {
                tip += "\nLa que tienes delante en DOCFiles";
            }
            resp.on_hover_text(tip);
        }
    }

    /// «Propiedades», si es un disco.
    fn disk_item(&mut self, ui: &mut egui::Ui, e: &Entry) {
        let d = self.drives.iter().find(|d| e.mark.is_none() && d.path == e.path && d.device == e.disk.0 && d.name == e.name).cloned();
        if let Some(d) = d.filter(|_| !self.picking()) {
            if ui.button("Propiedades").clicked() {
                self.cmds.push(Cmd::DiskProps(d));
            }
        }
    }

    /// Lo que se puede cambiar de la barra lateral desde ella misma.
    fn side_menu(&mut self, ui: &mut egui::Ui, on: Option<(&str, &str)>) {
        if let Some((id, name)) = on {
            if ui.button(format!("Ocultar «{name}»")).clicked() {
                self.prefs.ocultas.push(id.into());
            }
            ui.separator();
        }
        ui.menu_button("Secciones", |ui| {
            for (id, name) in Some((TABS, "Pestañas")).filter(|_| self.picking()).into_iter().chain(SECTIONS) {
                let mut show = !self.prefs.ocultas.iter().any(|o| o == id);
                if ui.checkbox(&mut show, name).changed() {
                    self.toggle_section(id);
                }
            }
        });
        ui.menu_button("Tamaño de los iconos", |ui| {
            for n in crate::settings::ICONS {
                if ui.selectable_label(self.prefs.iconos_lateral == n, format!("{n}")).clicked() {
                    self.prefs.iconos_lateral = n;
                    ui.close();
                }
            }
        });
        #[cfg(target_os = "linux")]
        if ui.button("Importar los lugares de Dolphin").clicked() {
            self.import_places();
        }
        if ui.button("Ocultar la barra lateral").clicked() {
            self.cmds.push(Cmd::Do(Action::Side));
        }
    }

    pub fn toggle_section(&mut self, id: &str) {
        match self.prefs.ocultas.iter().position(|o| o == id) {
            Some(i) => drop(self.prefs.ocultas.remove(i)),
            None => self.prefs.ocultas.push(id.into()),
        }
    }

    /// Pone los lugares de Dolphin delante de los que hubiera, con sus nombres y sus iconos. A Dolphin no se le toca nada.
    #[cfg(target_os = "linux")]
    pub fn import_places(&mut self) {
        let Some(text) = platform::theme::dolphin_file().and_then(|f| std::fs::read_to_string(f).ok()) else { return self.note("No se encuentran los lugares de Dolphin") };
        let (mut v, mut odd) = (Vec::new(), 0);
        for s in platform::theme::dolphin(&text) {
            let path = if s.href.starts_with("trash:") { Some(PathBuf::from(TRASH)) } else { platform::dnd::parse_uris(s.href.as_bytes()).0.pop() };
            let Some(ruta) = path else {
                // Vistas propias de KDE: la red, lo reciente, las busquedas.
                odd += usize::from(!["remote:", "recentlyused:", "timeline:", "search:", "baloosearch:", "bluetooth:", "tags:"].iter().any(|p| s.href.starts_with(p)));
                continue;
            };
            // Las suyas van en ingles por dentro, y Dolphin las traduce al enseñarlas.
            let nombre = match s.name.as_str() {
                "Home" => "Carpeta personal",
                "Desktop" => "Escritorio",
                "Documents" => "Documentos",
                "Downloads" => "Descargas",
                "Pictures" => "Imágenes",
                "Music" => "Música",
                "Videos" => "Vídeos",
                "Trash" => "Papelera",
                n => n,
            };
            v.push(Mark { nombre: nombre.into(), ruta, icono: s.icon });
        }
        if v.is_empty() {
            return self.note("No hay lugares de Dolphin que importar");
        }
        let n = v.len();
        self.marks.retain(|m| !v.iter().any(|x| x.ruta == m.ruta));
        v.append(&mut self.marks);
        self.marks = v;
        self.note(format!("Importados {} de Dolphin{}", crate::app::plural(n, "lugar", "lugares"), if odd > 0 { format!(". {odd} no se pueden abrir aquí") } else { String::new() }));
    }
}
