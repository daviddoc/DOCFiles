//! Los scripts del usuario: cuando salen en el menu, la ventana para crearlos y su ejecucion.

use std::path::{Path, PathBuf};

use egui::{self, pos2, vec2, Align2, Button, Key, Rect, RichText, Sense, Stroke, StrokeKind, TextEdit};
use serde::{Deserialize, Serialize};

use crate::app::{App, Msg};
use crate::config::{parse_key, plain, shown, written, Shortcut, ACTIONS};
use crate::icons::{Icon, Tool};
use crate::view::{line, sans, BG2, DIM, HOVER, TEXT};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum For {
    #[default]
    Archivos,
    Carpetas,
    Todo,
}
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Many {
    Uno,
    Varios,
    #[default]
    Cualquiera,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Script {
    pub nombre: String,
    pub orden: String,
    pub submenu: String,
    pub icono: String,
    pub atajo: String,
    pub para: For,
    pub cuantos: Many,
    /// Extensiones, o una clase entera de las de `KINDS`.
    pub tipos: Vec<String>,
    pub dentro: Vec<PathBuf>,
    pub uno_a_uno: bool,
    pub terminal: bool,
}

/// Las clases, en el orden de `core_vfs::kind`.
const KINDS: [(&str, &str); 6] = [("imagenes", "Imágenes"), ("video", "Vídeo"), ("audio", "Audio"), ("documentos", "Documentos"), ("codigo", "Código"), ("comprimidos", "Comprimidos")];

fn expand(p: &Path) -> PathBuf {
    let home = || std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    match p.strip_prefix("~") {
        Ok(rest) => home().map_or_else(|| p.into(), |h| h.join(rest)),
        _ => p.into(),
    }
}

impl Script {
    pub fn id(&self) -> String {
        format!("script:{}", self.nombre)
    }
    pub fn key(&self) -> Option<Shortcut> {
        parse_key(&self.atajo)
    }
    /// Si sale con eso elegido.
    pub fn fits(&self, files: &[(PathBuf, bool)]) -> bool {
        let n = match self.cuantos {
            Many::Uno => files.len() == 1,
            Many::Varios => files.len() > 1,
            Many::Cualquiera => !files.is_empty(),
        };
        let types: Vec<String> = self.tipos.iter().map(|t| t.trim_start_matches(['*', '.']).to_lowercase()).collect();
        let inside: Vec<PathBuf> = self.dentro.iter().map(|d| expand(d)).collect();
        n && files.iter().all(|(p, dir)| {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            let kind = KINDS.get(core_vfs::kind(&name)).map(|k| k.0);
            // Los tipos son de los archivos: una carpeta no tiene.
            let typed = types.is_empty() || *dir || types.iter().any(|t| Some(t.as_str()) == kind || name.strip_suffix(t.as_str()).is_some_and(|r| r.ends_with('.')));
            (match self.para {
                For::Archivos => !dir,
                For::Carpetas => *dir,
                For::Todo => true,
            }) && typed
                && !core_remote::is_remote(p)
                && (inside.is_empty() || inside.iter().any(|d| p.starts_with(d)))
        })
    }
    /// Cuando sale, en pocas palabras.
    fn when(&self) -> String {
        let mut v = vec![match (self.para, self.cuantos) {
            (For::Archivos, Many::Uno) => "un archivo",
            (For::Archivos, Many::Varios) => "varios archivos",
            (For::Archivos, _) => "archivos",
            (For::Carpetas, Many::Uno) => "una carpeta",
            (For::Carpetas, Many::Varios) => "varias carpetas",
            (For::Carpetas, _) => "carpetas",
            (For::Todo, Many::Uno) => "un archivo o carpeta",
            (For::Todo, Many::Varios) => "varios archivos o carpetas",
            (For::Todo, _) => "todo",
        }
        .to_string()];
        if !self.tipos.is_empty() {
            v.push(self.tipos.iter().map(|t| KINDS.iter().find(|k| k.0 == t).map_or(t.clone(), |k| k.1.to_lowercase())).collect::<Vec<_>>().join(", "));
        }
        if !self.dentro.is_empty() {
            v.push(format!("en {}", self.dentro.iter().map(|d| crate::tab::name_of(d)).collect::<Vec<_>>().join(", ")));
        }
        v.join(" · ")
    }
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default)]
    script: Vec<Script>,
}

const HEAD: &str = "# Los scripts del menú de DOCFiles. Se crean y se cambian desde los ajustes, y también a mano con el programa cerrado.\n\n";

pub fn load(dir: Option<&Path>) -> Result<Vec<Script>, String> {
    match dir.map(|d| std::fs::read_to_string(d.join("scripts.toml"))) {
        Some(Ok(t)) => toml::from_str::<File>(&t).map(|f| f.script).map_err(|e| format!("scripts.toml tiene un error y no se usa: {}", e.message())),
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("No se puede leer scripts.toml: {e}")),
        _ => Ok(Vec::new()),
    }
}

fn save(dir: Option<&Path>, v: &[Script]) -> Result<(), String> {
    let Some(d) = dir else { return Ok(()) };
    let t = toml::to_string(&File { script: v.to_vec() }).map_err(|e| e.to_string())?;
    let tmp = d.join("scripts.toml.tmp");
    std::fs::write(&tmp, format!("{HEAD}{t}")).and_then(|()| std::fs::rename(&tmp, d.join("scripts.toml"))).map_err(|e| format!("no se puede escribir scripts.toml: {e}"))
}

/// La ventana: la lista y, encima, el que se esta cambiando.
#[derive(Default)]
pub struct Editor {
    sel: usize,
    /// Suprimir otra vez lo borra.
    sure: bool,
    form: Option<Form>,
}

struct Form {
    at: Option<usize>,
    s: Script,
    types: String,
    inside: String,
    /// Esperando la combinacion.
    wait: bool,
    no: String,
    fresh: bool,
}

impl Form {
    fn new(at: Option<usize>, s: Script) -> Self {
        let types = s.tipos.iter().filter(|t| !KINDS.iter().any(|k| k.0 == *t)).cloned().collect::<Vec<_>>().join(" ");
        let inside = s.dentro.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join("; ");
        Self { at, s, types, inside, wait: false, no: String::new(), fresh: true }
    }
}

impl App {
    /// Lo elegido en el panel activo y si es carpeta. Sin nada elegido, la carpeta en la que se esta.
    pub fn chosen(&self) -> Vec<(PathBuf, bool)> {
        let g = self.layout.groups();
        let g = g[self.focus.min(g.len() - 1)];
        let t = &g.tabs[g.active];
        let c = &t.cols[t.active.min(t.cols.len() - 1)];
        let v: Vec<_> = c.sel.iter().filter_map(|i| Some((c.path(*i)?, c.entries[*i].dir))).collect();
        if v.is_empty() { vec![(t.dir().to_path_buf(), true)] } else { v }
    }

    /// El script que tiene esa combinacion, si vale para lo elegido.
    pub fn script_key(&mut self, k: Shortcut) -> bool {
        let Some(i) = self.scripts.iter().position(|s| s.key() == Some(k)) else { return false };
        let v = self.chosen();
        if self.scripts[i].fits(&v) {
            self.run_script(i, v.into_iter().map(|x| x.0).collect());
        } else {
            self.note(format!("«{}» no es para lo que hay elegido: {}", self.scripts[i].nombre, self.scripts[i].when()));
        }
        true
    }

    pub fn run_script(&mut self, i: usize, files: Vec<PathBuf>) {
        let Some(s) = self.scripts.get(i).cloned() else { return };
        // En la carpeta de lo elegido.
        let here = self.tab().dir().to_path_buf();
        let Some(dir) = files.first().and_then(|f| if *f == here { Some(here.as_path()) } else { f.parent() }).map(Path::to_path_buf) else { return };
        if s.terminal && s.uno_a_uno && files.len() > 10 {
            return self.note("Son más de diez, y cada uno abriría su terminal");
        }
        let other = {
            let g = self.layout.groups();
            g.get(1 - self.focus.min(1)).map(|g| g.tabs[g.active].dir().to_path_buf()).filter(|d| !core_remote::is_remote(d)).unwrap_or_else(|| dir.clone())
        };
        self.note(format!("En marcha: «{}»", s.nombre));
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let sets: Vec<&[PathBuf]> = if s.uno_a_uno { files.chunks(1).collect() } else { vec![&files] };
            let mut bad = None;
            for files in sets {
                let (done, end) = std::sync::mpsc::channel();
                let one = platform::apps::menus::Script { line: &s.orden, files, dir: &dir, other: &other, console: s.terminal };
                let r = platform::apps::menus::run(&one, move |r| drop(done.send(r)));
                // Con terminal no se espera: el resultado se ve en ella.
                let r = r.and_then(|()| if s.terminal { Ok(()) } else { end.recv().unwrap_or(Ok(())) });
                if let Err(e) = r {
                    bad = Some(if files.len() == 1 { format!("{}: {e}", crate::tab::name_of(&files[0])) } else { e });
                    break;
                }
            }
            let _ = tx.send(Msg::Scripted(s.nombre, bad, s.terminal));
            ctx.request_repaint();
        });
    }

    pub fn script_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        let Some(mut e) = self.editor.take() else { return };
        if e.form.is_some() {
            self.script_form(ui, main, &mut e);
            self.editor = Some(e);
            return;
        }
        let accent = self.cfg.accent;
        let n = self.scripts.len();
        let r = Rect::from_center_size(main.center(), vec2((main.width() - 60.0).min(660.0), (main.height() - 60.0).min(470.0))).round();
        let (mut edit, mut new, mut del, mut close, mut by) = (false, false, false, false, 0isize);
        ui.input(|i| {
            for (k, m) in i.events.iter().filter_map(|e| if let egui::Event::Key { key, pressed: true, modifiers, .. } = e { Some((*key, *modifiers)) } else { None }) {
                match k {
                    Key::ArrowDown if m.ctrl => by = 1,
                    Key::ArrowUp if m.ctrl => by = -1,
                    Key::ArrowDown => e.sel = (e.sel + 1).min(n.saturating_sub(1)),
                    Key::ArrowUp => e.sel = e.sel.saturating_sub(1),
                    Key::Enter => edit = true,
                    Key::Insert => new = true,
                    Key::Delete => del = true,
                    Key::Escape => close = true,
                    _ => {}
                }
                e.sure &= k == Key::Delete;
            }
        });
        egui::Area::new(egui::Id::unique("scripts")).order(egui::Order::Tooltip).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            let p = ui.painter().clone();
            p.rect(r, 0.0, *BG2, Stroke::new(1.0, accent), StrokeKind::Outside);
            line(&p, pos2(r.left() + 14.0, r.top() + 17.0), "Tus scripts", sans(13.5), *TEXT, 300.0);
            p.text(pos2(r.right() - 14.0, r.top() + 17.0), Align2::RIGHT_CENTER, "Ctrl+↑ y Ctrl+↓: cambiar el orden   Esc: cerrar", sans(12.0), *DIM);
            let list = Rect::from_min_max(pos2(r.left(), r.top() + 36.0), pos2(r.right(), r.bottom() - 34.0));
            if n == 0 {
                p.text(list.center(), Align2::CENTER_CENTER, "Todavía no hay ninguno. Los que añadas saldrán en el menú contextual y en Ctrl+K.", sans(13.0), *DIM);
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
                ui.set_clip_rect(list);
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    for (i, s) in self.scripts.iter().enumerate() {
                        let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
                        let p = ui.painter();
                        if i == e.sel {
                            p.rect_filled(rr, 0.0, accent.gamma_multiply(0.35));
                            if ui.input(|i| i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowUp)) {
                                ui.scroll_to_rect(rr, None);
                            }
                        } else if resp.hovered() {
                            p.rect_filled(rr, 0.0, *HOVER);
                        }
                        let p = ui.painter();
                        self.icons.draw(p, pos2(rr.left() + 22.0, rr.center().y), 16.0, s.icon(), false);
                        let k = s.key().map(shown).unwrap_or_default();
                        let g = p.text(pos2(rr.right() - 16.0, rr.center().y), Align2::RIGHT_CENTER, k, sans(12.0), *DIM);
                        let name = if s.submenu.is_empty() { s.nombre.clone() } else { format!("{} › {}", s.submenu, s.nombre) };
                        line(p, pos2(rr.left() + 42.0, rr.top() + 14.0), &name, sans(13.0), *TEXT, g.left() - rr.left() - 54.0);
                        line(p, pos2(rr.left() + 42.0, rr.top() + 30.0), &format!("{}   {}", s.when(), s.orden), sans(11.5), *DIM, g.left() - rr.left() - 54.0);
                        if resp.clicked() {
                            (e.sel, e.sure) = (i, false);
                        }
                        edit |= resp.double_clicked();
                    }
                });
            });
            let foot = r.with_min_y(r.bottom() - 34.0);
            p.hline(foot.x_range(), foot.top() + 0.5, Stroke::new(1.0, *crate::view::LINE));
            let mut x = foot.left() + 6.0;
            for (what, s) in [(0, "Nuevo (Insert)"), (1, "Cambiar (Intro)"), (2, if e.sure { "¿Seguro? Supr otra vez para quitarlo" } else { "Quitar (Supr)" })] {
                let w = p.layout_no_wrap(s.into(), sans(12.5), *DIM).size().x + 20.0;
                let b = Rect::from_min_size(pos2(x, foot.top() + 5.0), vec2(w, 25.0));
                let resp = ui.interact(b, ui.scope_id().with(what), Sense::click());
                p.text(b.center(), Align2::CENTER_CENTER, s, sans(12.5), if resp.hovered() || what == 2 && e.sure { *TEXT } else { *DIM });
                if resp.clicked() {
                    match what {
                        0 => new = true,
                        1 => edit = true,
                        _ => del = true,
                    }
                }
                x += w;
            }
        });
        let out = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p)));
        if close || out {
            return;
        }
        e.sel = e.sel.min(n.saturating_sub(1));
        if new {
            // Con un archivo elegido, se propone para los que son como el.
            let one = self.chosen().into_iter().next().filter(|x| !x.1).map(|x| core_preview::ext(&x.0)).filter(|x| !x.is_empty());
            e.form = Some(Form::new(None, Script { tipos: one.into_iter().collect(), ..Script::default() }));
        } else if edit && n > 0 {
            e.form = Some(Form::new(Some(e.sel), self.scripts[e.sel].clone()));
        } else if del && n > 0 {
            if std::mem::take(&mut e.sure) {
                let mut v = self.scripts.clone();
                v.remove(e.sel);
                self.set_scripts(v);
            } else {
                e.sure = true;
            }
        } else if by != 0 && n > 0 {
            let to = e.sel.saturating_add_signed(by).min(n - 1);
            let mut v = self.scripts.clone();
            v.swap(e.sel, to);
            e.sel = to;
            self.set_scripts(v);
        }
        self.editor = Some(e);
    }

    fn set_scripts(&mut self, v: Vec<Script>) -> bool {
        match save(self.cfg.dir.as_deref(), &v) {
            Ok(()) => {
                self.scripts = v;
                true
            }
            Err(e) => {
                self.note(format!("No se pudo guardar: {e}"));
                false
            }
        }
    }

    fn script_form(&mut self, ui: &mut egui::Ui, main: Rect, e: &mut Editor) {
        let accent = self.cfg.accent;
        let chosen = self.chosen();
        let Some(f) = &mut e.form else { return };
        let (mut go, mut close) = (false, false);
        if f.wait {
            let got = ui.input(|i| i.events.iter().find_map(|e| if let egui::Event::Key { key, pressed: true, modifiers, .. } = e { Some((plain(*modifiers), *key)) } else { None }));
            if let Some((m, k)) = got.filter(|g| !crate::tune::helper(g.1)) {
                f.wait = false;
                f.no.clear();
                let other = self.scripts.iter().enumerate().find(|(i, s)| Some(*i) != f.at && s.key() == Some((m, k))).map(|x| x.1.nombre.clone());
                let act = self.cfg.action(m, k).and_then(|a| ACTIONS.iter().find(|x| x.0 == a)).map(|a| a.3.to_string());
                if k == Key::Escape && m.is_none() {
                } else if let Some(s) = crate::tune::taken(m, k) {
                    f.no = s.into();
                } else if let Some(o) = other.or(act) {
                    f.no = format!("{} ya es de «{o}»", shown((m, k)));
                } else {
                    f.s.atajo = written((m, k));
                }
            }
        } else {
            let other = ui.memory(|m| m.focused().is_some()) && !ui.ctx().text_edit_focused();
            ui.input(|i| {
                // Con el tabulador en un botón, Intro es de ese botón.
                go |= i.key_pressed(Key::Enter) && !other;
                close |= i.key_pressed(Key::Escape);
            });
        }
        let w = (main.width() - 40.0).min(560.0);
        let fresh = std::mem::take(&mut f.fresh);
        let area = egui::Area::new(egui::Id::unique("script")).order(egui::Order::Foreground).pivot(Align2::CENTER_CENTER).fixed_pos(main.center());
        area.show(ui.ctx(), |ui| {
            egui::Frame::NONE.fill(*BG2).stroke(Stroke::new(1.0, accent)).inner_margin(16).show(ui, |ui| {
                ui.set_width(w - 32.0);
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(RichText::new(if f.at.is_some() { "Cambiar el script" } else { "Script nuevo" }).size(14.0).color(*TEXT));
                let label = |ui: &mut egui::Ui, t: &str| {
                    let (r, _) = ui.allocate_exact_size(vec2(96.0, 22.0), Sense::hover());
                    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, t, sans(12.5), *DIM);
                };
                let field = |ui: &mut egui::Ui, s: &mut String, hint: &str, w: f32| ui.add(TextEdit::singleline(s).hint_text(hint).desired_width(w - 12.0).margin(egui::Margin::symmetric(6, 4)));
                ui.horizontal(|ui| {
                    label(ui, "Nombre");
                    let r = field(ui, &mut f.s.nombre, "Cómo saldrá en el menú", ui.available_width());
                    if fresh {
                        r.request_focus();
                    }
                });
                ui.horizontal(|ui| {
                    label(ui, "Qué ejecuta");
                    let file = chosen.first().filter(|x| !x.1 && !core_remote::is_remote(&x.0));
                    let bw = if file.is_some() { 150.0 } else { 0.0 };
                    field(ui, &mut f.s.orden, "La ruta de un script, o una orden", ui.available_width() - bw);
                    if let Some((p, _)) = file {
                        if ui.button("El archivo elegido").on_hover_text(p.display().to_string()).clicked() {
                            f.s.orden = p.display().to_string();
                        }
                    }
                });
                ui.horizontal(|ui| {
                    label(ui, "");
                    ui.add(egui::Label::new(RichText::new("%F: lo elegido   %f: solo el primero   %d: la carpeta   %o: la del otro panel. Si no pones ninguna, lo elegido va al final.").size(11.5).color(*DIM)).wrap());
                });
                ui.horizontal(|ui| {
                    label(ui, "Sale con");
                    for (v, t) in [(For::Archivos, "archivos"), (For::Carpetas, "carpetas"), (For::Todo, "las dos cosas")] {
                        ui.selectable_value(&mut f.s.para, v, t);
                    }
                    ui.add_space(16.0);
                    for (v, t) in [(Many::Uno, "uno"), (Many::Varios, "varios"), (Many::Cualquiera, "los que sean")] {
                        ui.selectable_value(&mut f.s.cuantos, v, t);
                    }
                });
                if f.s.para != For::Carpetas {
                    ui.horizontal(|ui| {
                        label(ui, "Solo de tipo");
                        for (id, t) in KINDS {
                            let mut on = f.s.tipos.iter().any(|x| x == id);
                            if ui.toggle_value(&mut on, t).changed() {
                                f.s.tipos.retain(|x| x != id);
                                if on {
                                    f.s.tipos.push(id.into());
                                }
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        label(ui, "");
                        field(ui, &mut f.types, "Extensiones: jpg png. Sin marcar ni escribir nada, todas", ui.available_width());
                    });
                }
                ui.horizontal(|ui| {
                    label(ui, "Solo dentro de");
                    field(ui, &mut f.inside, "En blanco, en cualquier carpeta. Varias, separadas por ;", ui.available_width() - 110.0);
                    if ui.button("Esta carpeta").clicked() {
                        let d = chosen.first().map(|(p, dir)| if *dir { p.clone() } else { p.parent().unwrap_or(p).to_path_buf() });
                        if let Some(d) = d.filter(|d| !core_remote::is_remote(d)) {
                            f.inside = if f.inside.trim().is_empty() { d.display().to_string() } else { format!("{}; {}", f.inside.trim(), d.display()) };
                        }
                    }
                });
                ui.horizontal(|ui| {
                    label(ui, "Submenú");
                    let half = if cfg!(target_os = "linux") { 170.0 } else { ui.available_width() };
                    field(ui, &mut f.s.submenu, "En blanco, sin submenú", half);
                    if cfg!(target_os = "linux") {
                        ui.label(RichText::new("Icono").size(12.5).color(*DIM));
                        field(ui, &mut f.s.icono, "Nombre: image-x-generic", ui.available_width());
                    }
                });
                ui.horizontal(|ui| {
                    label(ui, "Atajo");
                    let t = if f.wait { "Pulsa las teclas… (Esc: dejarlo)".into() } else { f.s.key().map_or("Ninguno: pulsar para ponerlo".into(), shown) };
                    if ui.button(t).clicked() {
                        f.wait = true;
                        ui.memory_mut(|m| m.stop_text_input());
                    }
                    if !f.s.atajo.is_empty() && ui.button("Quitar").clicked() {
                        f.s.atajo.clear();
                    }
                });
                ui.horizontal(|ui| {
                    label(ui, "");
                    ui.checkbox(&mut f.s.uno_a_uno, "Una vez por cada archivo");
                    ui.add_space(12.0);
                    ui.checkbox(&mut f.s.terminal, "En una terminal");
                });
                if !f.no.is_empty() {
                    ui.label(RichText::new(&f.no).size(12.5).color(*crate::panels::RED));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    go |= ui.add(Button::new("Guardar (Intro)").fill(accent.gamma_multiply(0.6))).clicked();
                    close |= ui.button("Cancelar (Esc)").clicked();
                });
            });
        });
        if close {
            e.form = None;
            return;
        }
        if !go || f.wait {
            return;
        }
        let mut s = f.s.clone();
        s.nombre = s.nombre.trim().into();
        s.orden = s.orden.trim().into();
        s.submenu = s.submenu.trim().into();
        s.icono = s.icono.trim().into();
        s.tipos.retain(|t| KINDS.iter().any(|k| k.0 == t));
        if s.para == For::Carpetas {
            s.tipos.clear();
        } else {
            s.tipos.extend(f.types.split([' ', ',', ';']).map(|t| t.trim_start_matches(['*', '.']).to_lowercase()).filter(|t| !t.is_empty()));
        }
        s.dentro = f.inside.split(';').map(str::trim).filter(|t| !t.is_empty()).map(PathBuf::from).collect();
        f.no = if s.nombre.is_empty() || s.orden.is_empty() {
            "Hacen falta el nombre y lo que ejecuta".into()
        } else if self.scripts.iter().enumerate().any(|(i, o)| Some(i) != f.at && o.nombre == s.nombre) {
            "Ya hay otro con ese nombre".into()
        } else if let Some(d) = s.dentro.iter().find(|d| !expand(d).is_dir()) {
            format!("No existe la carpeta {}", d.display())
        } else {
            String::new()
        };
        if !f.no.is_empty() {
            return;
        }
        let at = f.at;
        let mut v = self.scripts.clone();
        match at {
            Some(i) => {
                // Con otro nombre, sigue puesto o quitado como estaba.
                let (old, new) = (v[i].id(), s.id());
                self.prefs.menu_cambiado.iter_mut().chain(&mut self.prefs.menu_orden).filter(|c| **c == old).for_each(|c| c.clone_from(&new));
                v[i] = s;
            }
            None => v.push(s),
        }
        let sel = at.unwrap_or(v.len() - 1);
        if self.set_scripts(v) {
            (e.sel, e.form) = (sel, None);
        } else if let Some(f) = &mut e.form {
            f.no = self.status.clone();
        }
    }
}

impl Script {
    pub fn icon(&self) -> Icon {
        if self.icono.is_empty() || cfg!(windows) { Icon::Tool(Tool::Run) } else { Icon::Named(self.icono.clone()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuando_sale() {
        let root = if cfg!(windows) { "C:\\casa" } else { "/casa" };
        let f = |n: &str| (Path::new(root).join(n), n.ends_with('/'));
        let s = Script { tipos: vec!["imagenes".into(), ".TAR.gz".into()], ..Script::default() };
        assert!(s.fits(&[f("a.JPG"), f("b.tar.gz")]) && !s.fits(&[f("a.jpg"), f("b.txt")]) && !s.fits(&[f("d/")]) && !s.fits(&[]));
        assert!(!Script { cuantos: Many::Varios, ..s.clone() }.fits(&[f("a.jpg")]) && !Script { cuantos: Many::Uno, ..s.clone() }.fits(&[f("a.jpg"), f("b.jpg")]));
        assert!(Script { para: For::Carpetas, ..Script::default() }.fits(&[f("d/")]) && Script { para: For::Todo, ..s.clone() }.fits(&[f("d/"), f("a.png")]));
        let inside = Script { dentro: vec![Path::new(root).join("fotos")], ..Script::default() };
        assert!(inside.fits(&[f("fotos/a.txt")]) && !inside.fits(&[f("fotos2/a.txt")]));
        assert!(!Script::default().fits(&[(PathBuf::from(if cfg!(windows) { "ftp://nas/a.txt" } else { "smb://nas/a.txt" }), false)]));
    }

    #[test]
    fn se_guardan() {
        let d = std::env::temp_dir().join(format!("scripts-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(load(Some(&d)), Ok(Vec::new()));
        let v = vec![Script { nombre: "Uno «raro»".into(), orden: "a \"%f\"".into(), para: For::Todo, cuantos: Many::Uno, tipos: vec!["jpg".into()], dentro: vec!["~/x".into()], atajo: "Ctrl+Alt+1".into(), ..Script::default() }, Script { nombre: "Dos".into(), ..Script::default() }];
        save(Some(&d), &v).unwrap();
        assert_eq!(load(Some(&d)), Ok(v.clone()));
        assert!(v[0].key().is_some() && v[1].key().is_none());
        // A mano, con lo minimo; y con un error, que no se pierde.
        std::fs::write(d.join("scripts.toml"), "[[script]]\nnombre = \"A\"\norden = \"b\"\n").unwrap();
        assert_eq!(load(Some(&d)).unwrap()[0].cuantos, Many::Cualquiera);
        std::fs::write(d.join("scripts.toml"), "[[script").unwrap();
        assert!(load(Some(&d)).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
