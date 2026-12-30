//! El cuadro de ajustes: lo que se cambia sin tener que escribir en `config.toml`. Con el teclado basta: flechas para moverse y para cambiar.

use std::sync::atomic::Ordering::Relaxed;

use core_vfs::SortBy;
use egui::{self, pos2, vec2, Align2, Key, Rect, ScrollArea, Sense, Stroke, StrokeKind};

use crate::app::{App, Cmd, Msg};
use crate::config::Action;
use crate::paper::{Face, OWN};
use crate::side::SECTIONS;
use crate::tab::Mode;
use crate::tune::Tune;
use crate::view::{line, sans, BG, BG2, DIM, HOVER, LINE, TEXT};

const ROW: f32 = 27.0;
const HEAD: f32 = 38.0;
const MODES: [(Mode, &str); 4] = [(Mode::Detail, "detallada"), (Mode::List, "lista"), (Mode::Icons, "iconos"), (Mode::Columns, "columnas")];
pub const ICONS: [u32; 4] = [16, 22, 32, 48];

#[derive(Clone, Copy, PartialEq)]
pub enum Set {
    Help,
    FirstSteps,
    AllKeys,
    Start,
    Panes,
    Home,
    Light,
    UiFont,
    UiSize,
    ListFont,
    ListSize,
    Tools,
    Buttons,
    Dim,
    DirsFirst,
    DirsAz,
    Stripes,
    #[cfg(target_os = "linux")]
    Theme,
    MenuItems,
    Scripts,
    Licences,
    Build,
    Check,
    News,
    Versions,
    AutoCheck,
    Keys,
    FoundDirs,
    Hidden,
    LastCol,
    Mode,
    Order,
    SideLook,
    Minis,
    FarMinis,
    Reports,
    Taskbar,
    Side,
    SideIcons,
    Section(usize),
    #[cfg(target_os = "linux")]
    Dolphin,
    Verify,
    File,
    #[cfg(target_os = "linux")]
    Portal,
    #[cfg(target_os = "linux")]
    Manager,
}

enum Val {
    Yes(bool),
    /// Se cambia con las flechas de los lados.
    Pick(String),
    /// Abre algo.
    Open(String),
}

/// Otras formas de llamar a cada ajuste, por si se busca por ellas.
fn also(s: Set) -> &'static str {
    match s {
        Set::FirstSteps => "tutorial manual",
        Set::AllKeys | Set::Keys => "teclas combinaciones",
        Set::Start | Set::Panes => "arrancar inicio sesion pestañas",
        Set::Home => "directorio arrancar",
        Set::Light => "oscuro noche modo colores",
        Set::UiFont | Set::ListFont => "fuente tipografia",
        Set::UiSize => "fuente zoom escala grande pequeño",
        Set::ListSize => "fuente grande pequeño",
        Set::Tools | Set::Buttons => "herramientas toolbar",
        Set::Dim => "activo oscurecer",
        Set::Stripes => "alternas pares impares cebra",
        Set::Taskbar => "avisos notificaciones",
        Set::Mode => "predeterminada",
        Set::Order => "ordenar predeterminado",
        Set::LastCol | Set::SideLook => "previsualizar",
        Set::Minis | Set::FarMinis => "fotos imagenes remotos",
        Set::Section(_) => "paneles",
        Set::Scripts => "comandos guiones",
        Set::Verify => "verificar hash blake3 seguridad",
        Set::File => "acento avanzado configuracion vim",
        Set::AutoCheck | Set::Check => "actualizar automatico",
        #[cfg(target_os = "linux")]
        Set::Theme => "tema breeze",
        #[cfg(target_os = "linux")]
        Set::Portal => "selector cuadro dialogo guardar como",
        #[cfg(target_os = "linux")]
        Set::Manager => "por defecto dolphin",
        _ => "",
    }
}

/// Si estan todas las palabras de `q`, que ya viene sin tildes, en cualquier orden.
fn matches(q: &str, s: Set, group: &str, text: &str) -> bool {
    let all = core_vfs::plain(&format!("{group} {text} {}", also(s)));
    q.split_whitespace().all(|w| all.contains(w))
}

/// Eligiendo una letra.
pub struct Fonts {
    list: bool,
    text: String,
    sel: usize,
    fresh: bool,
    reveal: bool,
}

const SORTS: [((SortBy, bool), &str); 8] = [
    ((SortBy::Name, false), "nombre, de la A a la Z"),
    ((SortBy::Name, true), "nombre, de la Z a la A"),
    ((SortBy::Date, true), "lo más reciente primero"),
    ((SortBy::Date, false), "lo más antiguo primero"),
    ((SortBy::Size, true), "lo más grande primero"),
    ((SortBy::Size, false), "lo más pequeño primero"),
    ((SortBy::Type, false), "tipo, de la A a la Z"),
    ((SortBy::Type, true), "tipo, de la Z a la A"),
];

impl App {
    /// Los que se ven: todos, o los que tienen lo escrito.
    fn rows(&self) -> Vec<(Set, &'static str, String, Val)> {
        let q = core_vfs::plain(&self.settings_q);
        let mut r = self.all_rows();
        r.retain(|(s, g, t, _)| matches(&q, *s, g, t));
        r
    }

    /// Los de `q` para Ctrl+K: cual es, su nombre con el apartado delante, como esta y lo que se parece. Los que ya son una orden no se repiten.
    pub fn set_orders(&self, q: &str) -> Vec<(Set, String, String, i32)> {
        let mut r = self.all_rows();
        r.retain(|(s, g, t, _)| !matches!(s, Set::Help | Set::Check | Set::Buttons | Set::MenuItems | Set::Scripts | Set::Licences | Set::Keys) && matches(q, *s, g, t));
        #[cfg(target_os = "linux")]
        r.retain(|x| x.0 != Set::Dolphin);
        r.into_iter()
            .map(|(s, g, t, v)| {
                let text = format!("{g} › {t}");
                // Encontrado por otro nombre: detras de lo que se llama asi, y delante de lo que solo se parece.
                let n = core_search::fuzzy(q, &core_vfs::plain(&text)).unwrap_or(0).max(q.chars().count() as i32 * 7);
                (s, text, shown(v), n)
            })
            .collect()
    }

    /// Cambia un ajuste desde Ctrl+K, si es de si o no, y devuelve como queda. Con los demas, `None`: se eligen en su cuadro.
    pub fn set_flip(&mut self, s: Set) -> Option<String> {
        #[cfg(target_os = "linux")]
        if matches!(s, Set::Portal | Set::Manager) {
            // Tardan, y tienen algo que explicar.
            return None;
        }
        let now = |a: &Self| a.all_rows().into_iter().find(|r| r.0 == s).map(|r| r.3);
        if !matches!(now(self), Some(Val::Yes(_))) {
            return None;
        }
        self.change(s, 0);
        now(self).map(shown)
    }

    /// Abre los ajustes con ese señalado.
    pub fn open_setting(&mut self, s: Set) {
        self.settings = None;
        self.open_settings();
        self.settings = Some(self.rows().iter().position(|r| r.0 == s).unwrap_or(0));
        self.settings_moved = true;
    }

    /// Lo que se escribe con los ajustes abiertos: deja los que lo tienen.
    pub fn settings_text(&mut self, t: &str) {
        let t = if self.settings_q.is_empty() { t.trim_start() } else { t };
        if t.is_empty() || t.chars().any(char::is_control) {
            return;
        }
        self.settings_q.push_str(t);
        self.settings_typing = true;
        (self.settings, self.settings_moved) = (Some(0), true);
    }

    fn all_rows(&self) -> Vec<(Set, &'static str, String, Val)> {
        let (v, p) = (self.loader.view, &self.prefs);
        let font = |f: &Option<Face>, own: &str| f.as_ref().map_or(own.to_string(), |f| f.nombre.clone());
        let yes = |s: Set, g, t: &str, on| (s, g, t.to_string(), Val::Yes(on));
        let mut r = Vec::new();
        if !self.picking() {
            // Lo primero que se ve: quien no la conoce no sabe que esta en F1.
            let key = self.cfg.keys_of(Action::Help).first().map_or(String::new(), |k| crate::config::shown(*k));
            r.extend([(Set::Help, "Ayuda", "Abrir la ayuda".into(), Val::Open(key)), (Set::FirstSteps, "Ayuda", "Primeros pasos".into(), Val::Open(String::new())), (Set::AllKeys, "Ayuda", "Todos los atajos".into(), Val::Open(String::new()))]);
        }
        r.push((Set::Start, "Al abrir", "Empezar con".into(), Val::Pick(if p.abrir_inicio { "la carpeta de inicio" } else { "lo que había la última vez" }.into())));
        if p.abrir_inicio {
            r.push((Set::Panes, "Al abrir", "Paneles".into(), Val::Pick(if p.abrir_dos { "dos" } else { "uno" }.into())));
        }
        r.extend([
            (Set::Home, "Al abrir", "Carpeta de inicio".into(), Val::Open(p.inicio.as_ref().map_or("la personal".into(), |p| p.display().to_string()))),
            yes(Set::Light, "Aspecto", "Tema claro", p.tema_claro),
            (Set::UiFont, "Aspecto", "Letra de la interfaz".into(), Val::Open(font(&p.letra_interfaz, OWN[0]))),
            (Set::UiSize, "Aspecto", "Tamaño de la interfaz".into(), Val::Pick(p.tamano_interfaz.to_string())),
            (Set::ListFont, "Aspecto", "Letra de los paneles".into(), Val::Open(font(&p.letra_paneles, OWN[1]))),
            (Set::ListSize, "Aspecto", "Tamaño de la letra de los paneles".into(), Val::Pick(p.tamano_paneles.to_string())),
            yes(Set::Tools, "Aspecto", "Barra de botones", p.barra_botones),
            (Set::Buttons, "Aspecto", "Qué botones tiene la barra".into(), Val::Open(if p.barra.is_some() { "los tuyos" } else { "los de siempre" }.into())),
            yes(Set::Taskbar, "Aspecto", "Progreso de los trabajos en el icono de la barra de tareas", p.progreso_icono),
            yes(Set::Dim, "Aspecto", "Con dos paneles, apagar un poco el que no se usa", p.apagar_panel),
            (Set::Mode, "Listas", "Vista de las carpetas en las que no has elegido otra".into(), Val::Pick(MODES[MODES.iter().position(|m| m.0 == p.vista).unwrap_or(0)].1.into())),
            (Set::Order, "Listas", "Orden de las carpetas en las que no has elegido otro".into(), Val::Pick(SORTS[SORTS.iter().position(|s| s.0 == (v.by, v.desc)).unwrap_or(0)].1.into())),
            yes(Set::DirsFirst, "Listas", "Carpetas primero en las listas", v.dirs_first),
            yes(Set::DirsAz, "Listas", "Carpetas siempre por orden alfabético, delante de los archivos", v.dirs_az),
            yes(Set::Stripes, "Listas", "Filas de dos tonos en la vista detallada", p.filas_alternas),
            yes(Set::FoundDirs, "Listas", "Carpetas primero en el buscador (Ctrl+F y Ctrl+P)", self.found_dirs_first),
            yes(Set::Hidden, "Listas", "Mostrar archivos ocultos", v.hidden),
            yes(Set::LastCol, "Listas", "Vista previa en la última columna", self.last_col),
            yes(Set::SideLook, "Listas", "Vista previa al lado de la lista en las demás vistas", p.vista_previa_lado),
            yes(Set::Minis, "Listas", "Miniaturas en la vista de iconos", p.miniaturas),
            yes(Set::FarMinis, "Listas", "También miniaturas de las fotos de los servidores (las trae enteras)", p.miniaturas_red),
            yes(Set::Side, "Barra lateral", "Mostrar la barra lateral", p.barra_lateral),
            (Set::SideIcons, "Barra lateral", "Tamaño de los iconos".into(), Val::Pick(p.iconos_lateral.to_string())),
        ]);
        r.extend(SECTIONS.iter().enumerate().map(|(i, s)| (Set::Section(i), "Barra lateral", format!("Sección «{}»", s.1), Val::Yes(!p.ocultas.iter().any(|o| o == s.0)))));
        #[cfg(target_os = "linux")]
        if let Some(i) = r.iter().position(|x| x.0 == Set::Tools) {
            r.insert(i, (Set::Theme, "Aspecto", "Iconos".into(), Val::Open(p.iconos_tema.clone().unwrap_or("los del escritorio".into()))));
        }
        #[cfg(target_os = "linux")]
        r.push((Set::Dolphin, "Barra lateral", "Importar los lugares de Dolphin".into(), Val::Open(String::new())));
        r.extend([(Set::MenuItems, "Menú y teclado", "Elementos del menú contextual".into(), Val::Open(String::new())), (Set::Scripts, "Menú y teclado", "Tus scripts: añadir órdenes propias al menú".into(), Val::Open(match self.scripts.len() { 0 => String::new(), n => n.to_string() })), (Set::Keys, "Menú y teclado", "Atajos de teclado".into(), Val::Open(String::new()))]);
        #[cfg(target_os = "linux")]
        if !self.picking() {
            r.push(yes(Set::Manager, "Otros programas", "Gestor de archivos predeterminado", self.manager));
            r.push(yes(Set::Portal, "Otros programas", "Abrir y guardar con la ventana de DOCFiles", self.portal));
        }
        if !self.picking() {
            let u = &self.update;
            let (what, state) = match (&u.ready, &u.new) {
                (Some(_), _) => ("Reiniciar con la versión nueva", String::new()),
                (_, Some(n)) => ("Actualizar y reiniciar", format!("versión {}", n.version)),
                _ => ("Buscar actualizaciones", u.said.clone()),
            };
            r.extend([(Set::Build, "Actualizaciones", "Versión instalada".into(), Val::Open(platform::update::text())), (Set::Check, "Actualizaciones", what.into(), Val::Open(state))]);
            if let Some(n) = &u.new {
                let when = crate::app::update::day(&n.date).map_or(String::new(), |d| format!("{d}, "));
                r.push((Set::News, "Actualizaciones", "Novedades de la versión nueva".into(), Val::Open(format!("{when}{}", crate::view::size(n.size)))));
            }
            r.extend([(Set::Versions, "Actualizaciones", "Ver las versiones en GitHub".into(), Val::Open(String::new())), yes(Set::AutoCheck, "Actualizaciones", "Mirar al abrir DOCFiles si hay una versión nueva", self.prefs.actualizaciones)]);
        }
        r.extend([yes(Set::Verify, "Copias", "Comprobar cada copia leyéndola de nuevo (tarda más)", self.queue.verify.load(Relaxed)), yes(Set::Reports, "Copias", "Guardar solos los 30 últimos informes de sincronizar y de quitar duplicados", p.informes), (Set::File, "Lo demás", "Color de realce y otras cosas: abrir config.toml".into(), Val::Open(String::new())), (Set::Licences, "Lo demás", "Licencias de lo que lleva dentro el programa".into(), Val::Open(String::new()))]);
        r
    }

    /// `by`: hacia donde se cambia; cero, lo que haga la barra espaciadora.
    fn change(&mut self, s: Set, by: i32) {
        let step = |v: u32, lo: u32, hi: u32| v.saturating_add_signed(if by == 0 { 1 } else { by }).clamp(lo, hi);
        let p = &mut self.prefs;
        match s {
            Set::Start => p.abrir_inicio ^= true,
            Set::Panes => p.abrir_dos ^= true,
            Set::UiSize => {
                p.tamano_interfaz = step(p.tamano_interfaz, 9, 24);
                self.ctx.set_zoom_factor(self.prefs.zoom());
            }
            Set::ListSize => p.tamano_paneles = step(p.tamano_paneles, 9, 28),
            Set::Tools => p.barra_botones ^= true,
            Set::Dim => p.apagar_panel ^= true,
            Set::Side => p.barra_lateral ^= true,
            Set::SideIcons => {
                let i = ICONS.iter().position(|n| *n == p.iconos_lateral).unwrap_or(1) as i32;
                p.iconos_lateral = ICONS[(i + if by == 0 { 1 } else { by }).clamp(0, ICONS.len() as i32 - 1) as usize];
            }
            Set::Section(i) => self.toggle_section(SECTIONS[i].0),
            Set::DirsFirst => {
                self.loader.view.dirs_first ^= true;
                self.reload_all();
            }
            Set::DirsAz => {
                p.carpetas_az ^= true;
                self.loader.view.dirs_az = p.carpetas_az;
                self.reload_all();
            }
            Set::Stripes => p.filas_alternas ^= true,
            Set::FoundDirs => self.found_dirs_first ^= true,
            Set::Hidden => {
                self.loader.view.hidden ^= true;
                self.reload_all();
            }
            Set::LastCol => self.last_col ^= true,
            Set::SideLook => p.vista_previa_lado ^= true,
            Set::Minis => p.miniaturas ^= true,
            Set::AutoCheck => p.actualizaciones ^= true,
            Set::FarMinis => p.miniaturas_red ^= true,
            Set::Reports => p.informes ^= true,
            Set::Taskbar => p.progreso_icono ^= true,
            Set::Mode => {
                let i = MODES.iter().position(|m| m.0 == p.vista).unwrap_or(0) as i32;
                p.vista = MODES[(i + if by == 0 { 1 } else { by }).rem_euclid(4) as usize].0;
                self.loader.views.normal = p.vista;
            }
            Set::Order => {
                let v = &mut self.loader.view;
                let i = SORTS.iter().position(|s| s.0 == (v.by, v.desc)).unwrap_or(0) as i32;
                (v.by, v.desc) = SORTS[(i + if by == 0 { 1 } else { by }).rem_euclid(SORTS.len() as i32) as usize].0;
                self.reload_all();
            }
            Set::Verify => drop(self.queue.verify.fetch_xor(true, Relaxed)),
            // Lo que abre algo no se abre con las flechas.
            _ if by != 0 => {}
            // Al cerrarla se vuelve aqui.
            Set::Help => self.help_on(self.help_at.clone()),
            Set::FirstSteps => self.help_on(Some("Primeros pasos".into())),
            Set::AllKeys => self.help_on(Some("Todos los atajos".into())),
            Set::Home => {
                let here = self.tab().dir().to_path_buf();
                // Otra vez sobre la misma: vuelve a ser la personal.
                self.prefs.inicio = (self.prefs.inicio.as_ref() != Some(&here)).then_some(here);
            }
            Set::Light => self.switch_theme(),
            Set::UiFont | Set::ListFont => {
                self.fonts = Some(Fonts { list: s == Set::ListFont, text: String::new(), sel: 0, fresh: true, reveal: true });
                if self.families.is_empty() {
                    let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(Msg::Families(core_preview::font_families()));
                        ctx.request_repaint();
                    });
                }
            }
            #[cfg(target_os = "linux")]
            Set::Theme => self.tune = Some(Tune::themes(&self.prefs)),
            Set::Build => {
                self.ctx.copy_text(platform::update::text());
                self.note("Versión copiada");
            }
            Set::News => self.show_news(),
            Set::Versions => self.versions_page(),
            Set::Check if self.update.new.is_some() || self.update.ready.is_some() => self.update_now(),
            Set::Check => self.look_updates(true),
            Set::Buttons => self.open_bar(),
            Set::MenuItems => self.tune = Some(Tune::items(self)),
            Set::Scripts => self.editor = Some(Default::default()),
            Set::Licences => self.about = Some(crate::about::About::new()),
            Set::Keys => self.tune = Some(Tune::keys()),
            #[cfg(target_os = "linux")]
            Set::Dolphin => self.import_places(),
            #[cfg(target_os = "linux")]
            Set::Manager => {
                let on = !self.manager;
                self.note(if on { "Poniéndolo…" } else { "Quitándolo…" });
                let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Manager(on, platform::manager::switch(on)));
                    ctx.request_repaint();
                });
            }
            #[cfg(target_os = "linux")]
            Set::Portal => {
                let (on, dir) = (!self.portal, self.cfg.dir.clone());
                self.note(if on { "Poniéndolo…" } else { "Quitándolo…" });
                let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Portal(on, platform::portal::switch(on, dir.as_deref())));
                    ctx.request_repaint();
                });
            }
            Set::File => {
                self.settings = None;
                match self.cfg.dir.as_ref().map(|d| d.join("config.toml")) {
                    Some(f) => self.cmds.push(Cmd::Open(f)),
                    None => self.note("No hay archivo de configuración"),
                }
            }
        }
    }

    /// `true` si la tecla ya ha hecho lo suyo, y no escribe nada.
    pub fn settings_key(&mut self, m: egui::Modifiers, k: Key) -> bool {
        let Some(s) = self.settings else { return false };
        match k {
            // Escribiendo, el espacio separa palabras. Tras moverse por la lista, cambia.
            Key::Space if self.settings_typing => return false,
            Key::Escape if !self.settings_q.is_empty() => {
                // Sigue señalado el mismo, ahora entre todos.
                let was = self.rows().get(s).map(|r| r.0);
                self.settings_q.clear();
                self.settings_typing = false;
                self.settings = Some(was.and_then(|w| self.rows().iter().position(|r| r.0 == w)).unwrap_or(0));
                self.settings_moved = true;
                return true;
            }
            Key::Backspace => {
                if m.ctrl || m.command {
                    self.settings_q.clear();
                } else {
                    self.settings_q.pop();
                }
                self.settings_typing = !self.settings_q.is_empty();
                (self.settings, self.settings_moved) = (Some(0), true);
                return true;
            }
            Key::Escape => {
                self.settings = None;
                return true;
            }
            Key::ArrowDown | Key::ArrowUp | Key::Home | Key::End | Key::Enter | Key::Space | Key::ArrowLeft | Key::ArrowRight => {}
            _ => return false,
        }
        let rows = self.rows();
        if rows.is_empty() {
            return true;
        }
        self.settings_typing = false;
        let s = s.min(rows.len() - 1);
        match k {
            Key::ArrowDown => self.settings = Some((s + 1).min(rows.len() - 1)),
            Key::ArrowUp => self.settings = Some(s.saturating_sub(1)),
            Key::Home => self.settings = Some(0),
            Key::End => self.settings = Some(rows.len() - 1),
            Key::Enter | Key::Space => self.change(rows[s].0, 0),
            Key::ArrowLeft if !matches!(rows[s].3, Val::Yes(_)) => self.change(rows[s].0, -1),
            Key::ArrowRight if !matches!(rows[s].3, Val::Yes(_)) => self.change(rows[s].0, 1),
            _ => {}
        }
        self.settings_moved = true;
        true
    }

    pub fn settings_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        let Some(sel) = self.settings else { return };
        let rows = self.rows();
        let sel = sel.min(rows.len().saturating_sub(1));
        let w = (main.width() - 40.0).min(560.0);
        const TOP: f32 = 70.0;
        let heads = 1 + rows.windows(2).filter(|w| w[0].1 != w[1].1).count();
        let want = TOP + rows.len().max(1) as f32 * ROW + heads as f32 * HEAD;
        let r = Rect::from_min_size(pos2((main.center().x - w / 2.0).round(), main.top() + 20.0), vec2(w, want.min(main.height() - 40.0)));
        let accent = self.cfg.accent;
        let moved = std::mem::take(&mut self.settings_moved);
        let mut hit = None;
        let shown = egui::Area::new(egui::Id::unique("ajustes")).order(egui::Order::Foreground).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            let p = ui.painter().clone();
            p.rect_filled(r, 0.0, *BG2);
            p.rect_stroke(r, 0.0, Stroke::new(1.0, accent), StrokeKind::Outside);
            line(&p, pos2(r.left() + 14.0, r.top() + 17.0), "Ajustes", sans(13.5), *TEXT, w);
            p.text(pos2(r.right() - 14.0, r.top() + 17.0), Align2::RIGHT_CENTER, if self.settings_typing { "Intro y ← →: cambiar   Esc: verlos todos" } else if !self.settings_q.is_empty() { "Espacio y ← →: cambiar   Esc: verlos todos" } else { "Espacio y ← →: cambiar   Esc: cerrar" }, sans(12.0), *DIM);
            // No es un cuadro de texto: se escribe directamente, sin tener que ir a el.
            let b = Rect::from_min_size(r.min + vec2(10.0, 34.0), vec2(w - 20.0, 26.0));
            p.rect(b, 0.0, *BG, Stroke::new(1.0, if self.settings_q.is_empty() { *LINE } else { accent }), StrokeKind::Inside);
            if self.settings_q.is_empty() {
                line(&p, pos2(b.left() + 8.0, b.center().y), "Escribe para buscar un ajuste", sans(13.0), *DIM, b.width() - 16.0);
            } else {
                let g = p.layout_no_wrap(self.settings_q.clone(), sans(13.5), *TEXT);
                let q = p.with_clip_rect(b.shrink(2.0));
                // Si no cabe, se ve el final.
                let x = (b.left() + 8.0).min(b.right() - 12.0 - g.size().x);
                let end = x + g.size().x + 1.0;
                q.galley(pos2(x, (b.center().y - g.size().y / 2.0).round()), g, *TEXT);
                if self.settings_typing {
                    q.vline(end, b.y_range().shrink(5.0), Stroke::new(1.0, *TEXT));
                }
            }
            if rows.is_empty() {
                line(&p, pos2(r.left() + 14.0, r.top() + TOP + 16.0), "Ningún ajuste coincide", sans(13.0), *DIM, w - 28.0);
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(r.with_min_y(r.top() + TOP)), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    let mut group = "";
                    for (i, (_, g, t, v)) in rows.iter().enumerate() {
                        let first = *g != group;
                        if first {
                            group = g;
                            let (h, _) = ui.allocate_exact_size(vec2(ui.available_width(), if i > 0 { HEAD } else { 28.0 }), Sense::hover());
                            if i > 0 {
                                ui.painter().hline(h.x_range(), h.top() + 7.0, Stroke::new(1.0, *LINE));
                            }
                            // En negrita: dos veces, con medio punto de mas. Asi no hace falta otra letra.
                            for d in [0.0, 0.5] {
                                line(ui.painter(), pos2(h.left() + 14.0 + d, h.bottom() - 13.0), g, sans(15.0), crate::ink::bright(accent), w - 28.0);
                            }
                        }
                        let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                        let p = ui.painter().clone();
                        if i == sel {
                            p.rect_filled(rr, 0.0, accent.gamma_multiply(0.35));
                            if moved {
                                // El primero, con su encabezado.
                                ui.scroll_to_rect(if first { rr.with_min_y(rr.top() - HEAD) } else { rr }, None);
                            }
                        } else if resp.hovered() {
                            p.rect_filled(rr, 0.0, *HOVER);
                        }
                        let y = rr.center().y;
                        let (x, mut room) = (rr.left() + 14.0, rr.width() - 40.0);
                        let mut by = 0;
                        match v {
                            Val::Yes(on) => {
                                let b = Rect::from_center_size(pos2(rr.right() - 22.0, y), vec2(14.0, 14.0));
                                p.rect_filled(b, 0.0, if *on { accent } else { *BG });
                                p.rect_stroke(b, 0.0, Stroke::new(1.0, if *on { accent } else { *DIM }), StrokeKind::Inside);
                                if *on {
                                    let c = b.center();
                                    p.add(egui::Shape::line(vec![c + vec2(-3.5, 0.0), c + vec2(-1.0, 3.0), c + vec2(4.0, -3.0)], Stroke::new(1.6, *TEXT)));
                                }
                            }
                            Val::Pick(s) => {
                                // Dos flechas, y el valor entre ellas.
                                let mut end = rr.right() - 14.0;
                                for d in [1, -1] {
                                    let b = Rect::from_min_max(pos2(end - 18.0, rr.top()), pos2(end, rr.bottom()));
                                    let a = ui.interact(b, resp.id.with(d), Sense::click());
                                    let (c, k) = (b.center(), d as f32);
                                    p.add(egui::Shape::line(vec![c + vec2(-2.0 * k, -4.0), c + vec2(2.0 * k, 0.0), c + vec2(-2.0 * k, 4.0)], Stroke::new(1.4, if a.hovered() { *TEXT } else { *DIM })));
                                    if a.clicked() {
                                        by = d;
                                        hit = Some((i, d));
                                    }
                                    if d == 1 {
                                        end = p.text(pos2(end - 22.0, y), Align2::RIGHT_CENTER, s, sans(13.0), *TEXT).left() - 4.0;
                                        room = end - x - 30.0;
                                    }
                                }
                            }
                            Val::Open(s) => {
                                let g = p.layout_no_wrap(s.clone(), sans(13.0), *DIM).size().x.min(rr.width() * 0.55);
                                line(&p, pos2(rr.right() - 14.0 - g, y), s, sans(13.0), *DIM, g + 1.0);
                                room = rr.width() - g - 40.0;
                            }
                        }
                        line(&p, pos2(x, y), t, sans(13.0), *TEXT, room);
                        if resp.clicked() && by == 0 {
                            hit = Some((i, 0));
                        }
                        #[cfg(target_os = "linux")]
                        if rows[i].0 == Set::Portal {
                            resp.on_hover_text("El cuadro para abrir y guardar de los programas que usan el del escritorio (navegadores, Flatpak…). Los de KDE llevan el suyo. Deja una copia de DOCFiles y tres archivos de configuración en tu carpeta personal; al quitarlo se borran");
                            continue;
                        }
                        #[cfg(target_os = "linux")]
                        if rows[i].0 == Set::Manager {
                            resp.on_hover_text("Las carpetas que abran los demás programas, y su «Mostrar en la carpeta», irán a DOCFiles. Solo escribe en tu carpeta personal; al quitarlo, vuelve el que hubiera");
                            continue;
                        }
                        if rows[i].0 == Set::Home {
                            resp.on_hover_text("Espacio: poner la carpeta en la que estás. Otra vez: volver a la personal");
                        }
                    }
                });
            });
        });
        self.font_box(ui, main);
        if let Some((i, by)) = hit {
            self.settings = Some(i);
            self.settings_typing = false;
            self.change(rows[i].0, by);
        } else if self.fonts.is_none() && self.tune.is_none() && self.editor.is_none() && self.bar_edit.is_none() && self.about.is_none() && ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !shown.response.rect.contains(p))) {
            self.settings = None;
        }
    }

    /// Las letras del sistema, para elegir una.
    fn font_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        let Some(f) = &mut self.fonts else { return };
        let accent = self.cfg.accent;
        let r = Rect::from_center_size(main.center(), vec2(380.0, (main.height() - 80.0).min(460.0))).round();
        let q = core_vfs::plain(f.text.trim());
        let mut all: Vec<(String, bool, bool)> = OWN.iter().map(|n| (n.to_string(), *n == OWN[1], true)).collect();
        all.extend(self.families.iter().filter(|x| !OWN.contains(&x.0.as_str())).map(|(n, m)| (n.clone(), *m, false)));
        // Para los paneles, delante las de ancho fijo: las columnas cuadran.
        if f.list {
            all[2..].sort_by_key(|x| !x.1);
        }
        all.retain(|x| core_vfs::plain(&x.0).contains(&q));
        let (mut pick, mut close) = (None, false);
        ui.input(|i| {
            for e in &i.events {
                let egui::Event::Key { key, pressed: true, .. } = e else { continue };
                match key {
                    Key::ArrowDown => (f.sel, f.reveal) = ((f.sel + 1).min(all.len().saturating_sub(1)), true),
                    Key::ArrowUp => (f.sel, f.reveal) = (f.sel.saturating_sub(1), true),
                    Key::Enter if !f.fresh => pick = Some(f.sel),
                    Key::Escape => close = true,
                    _ => {}
                }
            }
        });
        egui::Area::new(egui::Id::unique("letras")).order(egui::Order::Tooltip).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            ui.painter().rect(r, 0.0, *BG2, Stroke::new(1.0, accent), StrokeKind::Outside);
            let t = ui.put(Rect::from_min_size(r.min + vec2(10.0, 10.0), vec2(r.width() - 20.0, 26.0)), egui::TextEdit::singleline(&mut f.text).hint_text(if f.list { "Letra de los paneles" } else { "Letra de la interfaz" }).margin(egui::Margin::symmetric(6, 5)));
            if std::mem::take(&mut f.fresh) || !t.has_focus() {
                t.request_focus();
            }
            if t.changed() {
                (f.sel, f.reveal) = (0, true);
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(r.with_min_y(r.top() + 44.0)), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    for (i, (n, mono, own)) in all.iter().enumerate() {
                        let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                        if i == f.sel {
                            ui.painter().rect_filled(rr, 0.0, accent.gamma_multiply(0.35));
                            if f.reveal {
                                ui.scroll_to_rect(rr, None);
                            }
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rr, 0.0, *HOVER);
                        }
                        let what = if *own { "incluida" } else if *mono { "ancho fijo" } else { "" };
                        let g = ui.painter().text(pos2(rr.right() - 14.0, rr.center().y), Align2::RIGHT_CENTER, what, sans(11.5), *DIM);
                        line(ui.painter(), pos2(rr.left() + 14.0, rr.center().y), n, sans(13.0), *TEXT, g.left() - rr.left() - 22.0);
                        if resp.clicked() {
                            pick = Some(i);
                        }
                    }
                    if self.families.is_empty() {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("   Buscando las del sistema…").size(12.0).color(*DIM));
                    }
                });
            });
            f.reveal = false;
        });
        let list = f.list;
        if let Some((n, _, own)) = pick.and_then(|i| all.get(i).cloned()) {
            self.fonts = None;
            if own {
                return self.set_font(list, Some(Face { nombre: n, archivo: Default::default(), indice: 0 }));
            }
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                let f = core_preview::font_file(&n).map(|(archivo, indice)| Face { nombre: n, archivo, indice });
                let _ = tx.send(Msg::Face(list, f));
                ctx.request_repaint();
            });
        } else if close {
            self.fonts = None;
        }
    }

    pub fn set_font(&mut self, list: bool, f: Option<Face>) {
        let Some(f) = f else { return self.note("Esa letra no se puede usar") };
        *if list { &mut self.prefs.letra_paneles } else { &mut self.prefs.letra_interfaz } = Some(f);
        self.put_fonts();
    }

    pub fn put_fonts(&mut self) {
        let (defs, bad) = crate::paper::fonts(self.prefs.letra_interfaz.as_ref(), self.prefs.letra_paneles.as_ref());
        self.ctx.set_fonts(defs);
        crate::paper::changed(&self.ctx);
        for n in bad {
            self.note(format!("No se puede usar la letra «{n}»: se pone la del programa"));
        }
    }

    /// Lo que puede haber cambiado otro programa.
    pub fn look_system(&mut self) {
        #[cfg(target_os = "linux")]
        {
            self.portal = platform::portal::Setup::new().is_some_and(|s| s.on());
            self.manager = platform::manager::Setup::new().is_some_and(|s| s.on());
        }
    }

    pub fn open_settings(&mut self) {
        self.look_system();
        self.settings_q.clear();
        self.settings_typing = false;
        self.settings = if self.settings.is_some() { None } else { Some(0) };
        self.fonts = None;
        self.tune = None;
    }
}

fn shown(v: Val) -> String {
    match v {
        Val::Yes(on) => if on { "sí" } else { "no" }.into(),
        Val::Pick(s) | Val::Open(s) => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_encuentran_por_palabras_y_por_otros_nombres() {
        let is = |q: &str, s, g, t| matches(&core_vfs::plain(q), s, g, t);
        assert!(is("", Set::Light, "Aspecto", "Tema claro"));
        assert!(is("claro TÉMA", Set::Light, "Aspecto", "Tema claro") && is("oscuro", Set::Light, "Aspecto", "Tema claro") && is("aspecto", Set::Light, "Aspecto", "Tema claro"));
        assert!(!is("tema lista", Set::Light, "Aspecto", "Tema claro"));
        assert!(is("tipografía", Set::UiFont, "Aspecto", "Letra de la interfaz"));
        for s in [Set::FirstSteps, Set::Start, Set::UiFont, Set::UiSize, Set::Minis, Set::File, Set::AutoCheck, Set::Mode, Set::Verify] {
            for w in also(s).split_whitespace() {
                assert!(is(w, s, "", ""), "{w}");
            }
        }
    }
}
