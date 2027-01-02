//! `config.toml` lo escribe el usuario; el programa solo cambia en el la linea de un atajo cuando se cambia desde los ajustes. Lo que cambia con el uso va a `sesion.toml`, a su lado.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use egui::{Color32, Key, Modifiers};
use serde::{Deserialize, Serialize};

use crate::paper::Face;
use crate::side::Mark;
use core_vfs::SortBy;

use crate::tab::{Mode, Order, Own};

const TEMPLATE: &str = r##"# Configuración de DOCFiles. Los cambios se aplican al volver a abrir el programa.

# Color de la selección y del foco.
acento = "#3B82F6"

# Al soltar archivos en una carpeta: "preguntar", "copiar" o "mover". Con Ctrl siempre copia y con Mayús siempre mueve.
al_soltar = "preguntar"

# Con true, las teclas H J K L mueven como las flechas y para filtrar hay que empezar por /.
modo_vim = false

# Atajos: también se cambian desde los ajustes. A mano, quita la almohadilla de una línea y cámbiala. Varios para lo mismo, separados por « | »;
# con unas comillas vacías se queda sin atajo.
[atajos]
"##;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Action {
    Pack,
    PackInto,
    Unpack,
    UnpackDrop,
    UnpackTo,
    Test,
    NewTab,
    NewWindow,
    CloseTab,
    NextTab,
    PrevTab,
    Back,
    Forward,
    Up,
    PinTab,
    Split,
    OtherPane,
    EditPath,
    Hidden,
    Reload,
    SelectAll,
    Days,
    DaysFiles,
    DaysPhoto,
    Invert,
    Reopen,
    Theme,
    Home,
    Side,
    LastCol,
    Diagnostics,
    Cut,
    Copy,
    Paste,
    Undo,
    Rename,
    RenameMany,
    New,
    Trash,
    Delete,
    CopyPath,
    Shelf,
    /// Copiar la direccion de la carpeta en la que se esta.
    CopyDir,
    Filter,
    Jump,
    Search,
    Commands,
    Settings,
    Connect,
    Look,
    /// La bandeja, en lista o en una linea.
    ShelfList,
    /// Marcar: a la bandeja.
    Tick,
    Play,
    Source,
    ViewIcons,
    ViewList,
    ViewDetail,
    ViewColumns,
    Compare,
    Terminal,
    Menu,
    SearchIn,
    Dupes,
    Activity,
    CloneTab,
    InTab,
    InPane,
    Mark,
    ByName,
    BySize,
    ByDate,
    ByType,
    ShelfCopy,
    ShelfMove,
    ShelfBin,
    ShelfPack,
    ShelfClear,
    Keys,
    MenuItems,
    Scripts,
    Licences,
    Update,
    Help,
    Props,
    Bar,
    Forget,
    /// Mover y copiar lo elegido a una carpeta que se busca.
    MoveTo,
    CopyTo,
    LinkHere,
    LinkDesk,
    DiskProps,
    #[cfg(target_os = "linux")]
    Dolphin,
    Dialog,
}

/// La accion, como se llama en `config.toml`, sus atajos de fabrica (puede no tener) y lo que hace.
pub const ACTIONS: &[(Action, &str, &str, &str)] = &[
    (Action::NewTab, "nueva_pestana", "Ctrl+T", "Nueva pestaña"),
    (Action::CloseTab, "cerrar_pestana", "Ctrl+W", "Cerrar pestaña"),
    (Action::Reopen, "reabrir_pestana", "Ctrl+Shift+W", "Volver a abrir la última pestaña cerrada"),
    (Action::NextTab, "pestana_siguiente", "Ctrl+Tab", "Pestaña siguiente"),
    (Action::PrevTab, "pestana_anterior", "Ctrl+Shift+Tab", "Pestaña anterior"),
    (Action::Back, "atras", "Alt+Left", "Atrás"),
    (Action::Forward, "adelante", "Alt+Right", "Adelante"),
    (Action::Up, "subir", "Alt+Up", "Subir una carpeta"),
    (Action::PinTab, "fijar_pestana", "Ctrl+Shift+P", "Fijar o soltar la pestaña"),
    (Action::Split, "dos_paneles", "F3 | Ctrl+\\", "Uno o dos paneles"),
    (Action::OtherPane, "otro_panel", "Tab", "Pasar al otro panel"),
    (Action::EditPath, "editar_ruta", "Ctrl+L", "Escribir la ruta"),
    (Action::Hidden, "ocultos", "Ctrl+H", "Mostrar u ocultar archivos ocultos"),
    (Action::Reload, "actualizar", "F5", "Volver a leer las carpetas"),
    (Action::SelectAll, "seleccionar_todo", "Ctrl+A", "Seleccionar todo"),
    (Action::Invert, "invertir_seleccion", "Ctrl+Shift+A", "Invertir la selección"),
    (Action::Home, "carpeta_personal", "Alt+Home", "Inicio"),
    (Action::Side, "barra_lateral", "F9", "Mostrar u ocultar la barra lateral"),
    (Action::LastCol, "ultima_columna", "F11", "Vista previa al lado de la lista"),
    (Action::Theme, "tema_claro", "Ctrl+Shift+D", "Cambiar entre el tema claro y el oscuro"),
    (Action::Days, "agrupar_fecha", "", "Agrupar esta carpeta por fecha"),
    (Action::DaysFiles, "agrupar_archivos", "", "Agrupar por fecha solo los archivos"),
    (Action::DaysPhoto, "agrupar_foto", "", "Agrupar por la fecha de la foto, o volver a la del archivo"),
    (Action::Diagnostics, "diagnostico", "F12", "Medidas de rendimiento"),
    (Action::Cut, "cortar", "Ctrl+X", "Cortar"),
    (Action::Copy, "copiar", "Ctrl+C", "Copiar"),
    (Action::Paste, "pegar", "Ctrl+V", "Pegar"),
    (Action::Undo, "deshacer", "Ctrl+Z", "Deshacer"),
    (Action::Rename, "renombrar", "F2", "Renombrar"),
    (Action::RenameMany, "renombrar_en_bloque", "Shift+F2", "Renombrar en bloque"),
    (Action::New, "crear", "Ctrl+N", "Crear archivo o carpeta"),
    (Action::Trash, "papelera", "Delete", "Llevar a la papelera"),
    (Action::Delete, "borrar", "Shift+Delete", "Borrar para siempre"),
    (Action::MoveTo, "mover_a", "", "Mover lo elegido a otra carpeta…"),
    (Action::CopyTo, "copiar_a", "", "Copiar lo elegido a otra carpeta…"),
    (Action::LinkHere, "acceso_aqui", "", "Crear un acceso directo aquí"),
    (Action::LinkDesk, "acceso_escritorio", "", "Crear un acceso directo en el Escritorio"),
    (Action::CopyDir, "copiar_direccion", "", "Copiar la dirección de la carpeta"),
    (Action::CopyPath, "copiar_ruta", "Ctrl+Shift+C", "Copiar la ruta"),
    (Action::Shelf, "bandeja", "Ctrl+B", "Mostrar u ocultar la bandeja"),
    (Action::Filter, "filtrar", "/", "Filtrar esta carpeta"),
    (Action::Jump, "saltar", "Ctrl+P", "Ir a una carpeta o archivo frecuente"),
    (Action::Search, "buscar", "Ctrl+F", "Buscar en las subcarpetas"),
    (Action::Commands, "ordenes", "Ctrl+K", "Buscar una orden o un ajuste por su nombre"),
    (Action::Settings, "ajustes", "Ctrl+,", "Ajustes"),
    (Action::Connect, "conectar", "Ctrl+Shift+L", "Conectar con un servidor"),
    (Action::Tick, "marcar", "Espacio", "Marcar o desmarcar (va a la bandeja)"),
    (Action::Look, "vista_previa", "Shift+Espacio", "Vista previa"),
    (Action::Play, "reproducir", "Ctrl+Espacio", "Reproducir o parar el audio de la vista previa"),
    (Action::Source, "ver_codigo", "Ctrl+U", "Ver el código de un SVG o el texto de un CSV"),
    (Action::ViewIcons, "vista_iconos", "Ctrl+1", "Vista de iconos"),
    (Action::ViewList, "vista_lista", "Ctrl+2", "Vista de lista"),
    (Action::ViewDetail, "vista_detallada", "Ctrl+3", "Vista detallada"),
    (Action::ViewColumns, "vista_columnas", "Ctrl+4", "Vista de columnas"),
    (Action::Compare, "comparar", "Ctrl+D", "Comparar los dos paneles y sincronizarlos"),
    (Action::Terminal, "terminal", "Ctrl+Shift+T", "Abrir una terminal en esta carpeta"),
    (Action::Menu, "menu", "Shift+F10", "Menú de lo elegido (también, la tecla Menú)"),
    (Action::SearchIn, "buscar_en", "Ctrl+Shift+F", "Elegir un lugar, un remoto o un disco y buscar dentro"),
    (Action::Dupes, "duplicados", "", "Buscar archivos duplicados"),
    (Action::Activity, "actividad", "", "Ver la actividad: lo copiado, movido y sincronizado"),
    (Action::CloneTab, "duplicar_pestana", "", "Duplicar la pestaña"),
    (Action::InTab, "abrir_en_pestana", "", "Abrir la carpeta elegida en otra pestaña"),
    (Action::InPane, "abrir_en_otro_panel", "", "Abrir la carpeta elegida en el otro panel"),
    (Action::NewWindow, "ventana_nueva", "", "Ventana nueva"),
    (Action::Mark, "a_lugares", "", "Añadir la carpeta a Lugares"),
    (Action::ByName, "ordenar_nombre", "", "Ordenar por nombre"),
    (Action::BySize, "ordenar_tamano", "", "Ordenar por tamaño"),
    (Action::ByDate, "ordenar_fecha", "", "Ordenar por fecha"),
    (Action::ByType, "ordenar_tipo", "", "Ordenar por tipo"),
    (Action::ShelfList, "bandeja_lista", "", "Desplegar o plegar la bandeja"),
    (Action::ShelfCopy, "bandeja_copiar", "", "Copiar aquí lo de la bandeja"),
    (Action::ShelfMove, "bandeja_mover", "", "Mover aquí lo de la bandeja"),
    (Action::ShelfBin, "bandeja_papelera", "", "Llevar a la papelera lo de la bandeja"),
    (Action::ShelfPack, "bandeja_comprimir", "", "Comprimir lo de la bandeja"),
    (Action::ShelfClear, "bandeja_vaciar", "", "Vaciar la bandeja"),
    (Action::Keys, "atajos", "", "Atajos de teclado"),
    (Action::MenuItems, "elementos_menu", "", "Elementos del menú contextual"),
    (Action::Scripts, "scripts", "", "Tus scripts del menú contextual"),
    (Action::Props, "propiedades", "Alt+Enter", "Propiedades"),
    (Action::DiskProps, "propiedades_disco", "", "Propiedades del disco de esta carpeta"),
    (Action::Pack, "comprimir", "", "Comprimir…"),
    (Action::PackInto, "anadir_comprimido", "", "Añadir a un comprimido…"),
    (Action::Unpack, "extraer_aqui", "", "Extraer el comprimido aquí"),
    (Action::UnpackDrop, "extraer_borrar", "", "Extraer aquí y borrar el comprimido"),
    (Action::UnpackTo, "extraer_en", "", "Extraer el comprimido en…"),
    (Action::Test, "comprobar_comprimido", "", "Comprobar el comprimido"),
    (Action::Help, "ayuda", "F1", "Ayuda"),
    (Action::Licences, "licencias", "", "Licencias de lo que lleva dentro el programa"),
    (Action::Update, "actualizaciones", "", "Buscar actualizaciones"),
    (Action::Bar, "botones", "", "Cambiar los botones de la barra"),
    (Action::Forget, "olvidar_frecuentes", "", "Olvidar las carpetas y los archivos frecuentes"),
    #[cfg(target_os = "linux")]
    (Action::Dolphin, "lugares_dolphin", "", "Importar los lugares de Dolphin"),
    #[cfg(windows)]
    (Action::Dialog, "ir_desde_cuadro", "Ctrl+G", "En el cuadro de abrir o guardar de otro programa, ir a una carpeta"),
    #[cfg(not(windows))]
    (Action::Dialog, "ir_desde_cuadro", "Ctrl+G", "En la ventana de abrir y guardar, ir a la carpeta que tienes en DOCFiles"),
];

pub type Shortcut = (Modifiers, Key);

#[derive(Deserialize, Default)]
#[serde(default)]
struct Raw {
    acento: Option<String>,
    al_soltar: Option<String>,
    modo_vim: bool,
    atajos: BTreeMap<String, String>,
}

pub struct Config {
    pub accent: Color32,
    /// `None`: preguntar. `Some(true)`: mover.
    pub on_drop: Option<bool>,
    pub vim: bool,
    keys: Vec<(Shortcut, Action)>,
    /// Los que ha puesto el usuario.
    own: BTreeMap<String, String>,
    /// Donde se guarda todo. `None`: no se puede escribir y no se guarda nada.
    pub dir: Option<PathBuf>,
    pub portable: bool,
    pub notices: Vec<String>,
}

impl Config {
    pub fn load() -> Self {
        let (dir, portable) = place();
        Self::from_dir(dir, portable)
    }

    pub fn from_dir(dir: Option<PathBuf>, portable: bool) -> Self {
        let mut c = Self { accent: Color32::from_rgb(0x3B, 0x82, 0xF6), on_drop: None, vim: false, keys: Vec::new(), own: BTreeMap::new(), dir: None, portable, notices: Vec::new() };
        let mut raw = Raw::default();
        if let Some(d) = dir {
            let _ = std::fs::create_dir_all(&d);
            let f = d.join("config.toml");
            match std::fs::read_to_string(&f) {
                Ok(s) => match toml::from_str(&s) {
                    Ok(r) => raw = r,
                    Err(e) => c.notices.push(format!("config.toml tiene un error y se usan los valores normales: {}", e.message())),
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    let mut t = TEMPLATE.to_string();
                    for (_, id, key, what) in ACTIONS {
                        t += &format!("# {id} = {:?}  # {what}\n", key);
                    }
                    let _ = std::fs::write(&f, t);
                }
                Err(e) => c.notices.push(format!("No se puede leer config.toml: {e}")),
            }
            let probe = d.join(format!(".docfiles-{}", std::process::id()));
            if std::fs::write(&probe, "").is_ok() {
                let _ = std::fs::remove_file(probe);
                c.dir = Some(d);
            } else {
                c.notices.push(format!("No se puede escribir en {}: no se guardarán las pestañas ni los favoritos", d.display()));
            }
        }
        if let Some(a) = raw.acento {
            match Color32::from_hex(&a) {
                Ok(v) => c.accent = v,
                Err(_) => c.notices.push(format!("config.toml: «{a}» no es un color")),
            }
        }
        c.vim = raw.modo_vim;
        match raw.al_soltar.as_deref() {
            None | Some("preguntar") => {}
            Some("copiar") => c.on_drop = Some(false),
            Some("mover") => c.on_drop = Some(true),
            Some(x) => c.notices.push(format!("config.toml: al_soltar no puede ser «{x}»")),
        }
        // Ya no existe: lo hace «marcar».
        raw.atajos.remove("a_la_bandeja");
        for id in raw.atajos.keys().filter(|k| !ACTIONS.iter().any(|a| a.1 == k.as_str())) {
            c.notices.push(format!("config.toml: no existe el atajo «{id}»"));
        }
        c.own = raw.atajos;
        let bad = c.bind();
        c.notices.extend(bad);
        c
    }

    /// Pone los atajos y devuelve lo que no cuadre.
    fn bind(&mut self) -> Vec<String> {
        let mut bad = Vec::new();
        self.keys.clear();
        // Los que ha puesto el usuario mandan sobre los normales de otras acciones.
        let mut all: Vec<_> = ACTIONS.iter().map(|a| (a, self.own.get(a.1).cloned())).collect();
        all.sort_by_key(|a| a.1.is_none());
        for ((act, id, default, _), own) in all {
            let mine = own.is_some();
            // Vacio: sin atajo.
            let text = own.unwrap_or_else(|| default.to_string());
            for one in text.split(" | ").map(str::trim).filter(|t| !t.is_empty()) {
                let Some(key) = parse_key(one) else {
                    bad.push(format!("config.toml: no entiendo el atajo «{one}» de {id}"));
                    // Sin entenderlo, el de siempre, si sigue libre.
                    let free: Vec<_> = default.split(" | ").filter_map(parse_key).filter(|k| !self.keys.iter().any(|x| x.0 == *k)).collect();
                    self.keys.extend(free.into_iter().map(|k| (k, *act)));
                    break;
                };
                match self.keys.iter().find(|(k, _)| *k == key) {
                    Some((_, other)) if other == act => {}
                    Some((_, other)) if mine => {
                        let other = ACTIONS.iter().find(|a| a.0 == *other).unwrap().1;
                        bad.push(format!("El atajo {one} está repetido en {other} y {id}: vale para {other}"));
                    }
                    // Otra accion se ha quedado con el normal de esta.
                    Some(_) => {}
                    None => self.keys.push((key, *act)),
                }
            }
        }
        bad
    }

    /// Los atajos de una accion.
    pub fn keys_of(&self, a: Action) -> Vec<Shortcut> {
        self.keys.iter().filter(|x| x.1 == a).map(|x| x.0).collect()
    }
    /// Si lo ha cambiado el usuario.
    pub fn changed(&self, a: Action) -> bool {
        ACTIONS.iter().any(|x| x.0 == a && self.own.contains_key(x.1))
    }

    /// Cambia los atajos de una accion y lo apunta en `config.toml`, sin tocar nada mas de lo que haya en el. `None`: los de siempre.
    pub fn set_keys(&mut self, a: Action, keys: Option<&[Shortcut]>) -> Result<(), String> {
        let id = ACTIONS.iter().find(|x| x.0 == a).unwrap().1;
        let text = keys.map(|k| k.iter().map(|k| written(*k)).collect::<Vec<_>>().join(" | "));
        if let Some(d) = &self.dir {
            let f = d.join("config.toml");
            let old = match std::fs::read_to_string(&f) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => TEMPLATE.to_string(),
                r => r.map_err(|e| format!("no se puede leer config.toml: {e}"))?,
            };
            let new = put(&old, id, text.as_deref()).ok_or("config.toml tiene un error: arréglalo antes o bórralo")?;
            let tmp = d.join("config.toml.tmp");
            std::fs::write(&tmp, new).and_then(|()| std::fs::rename(&tmp, &f)).map_err(|e| format!("no se puede escribir config.toml: {e}"))?;
        }
        match text {
            Some(t) => self.own.insert(id.into(), t),
            None => self.own.remove(id),
        };
        self.bind();
        Ok(())
    }

    pub fn action(&self, m: Modifiers, k: Key) -> Option<Action> {
        let m = plain(m);
        // La tecla Menu solo tiene un uso, salvo que se le ponga otro.
        self.keys.iter().find(|((km, kk), _)| *kk == k && *km == m).map(|(_, a)| *a).or((k == Key::Menu && m.is_none()).then_some(Action::Menu))
    }

    /// El atajo de una accion, como se escribe en un menu.
    pub fn key_text(&self, a: Action) -> String {
        self.keys_of(a).first().map(|k| shown(*k)).unwrap_or_default()
    }

    pub fn session(&self) -> Session {
        let Some(s) = self.dir.as_ref().and_then(|d| std::fs::read_to_string(d.join("sesion.toml")).ok()) else { return Session::default() };
        toml::from_str(&s).unwrap_or_default()
    }

    /// Se escribe aparte y se renombra: un corte de luz no deja la sesion a medias.
    /// Puede haber otra ventana guardando lo suyo: solo se cambia lo que ha cambiado en esta desde `was`. `tabs`: tambien las pestañas.
    pub fn save_session(&self, was: &Session, s: &Session, tabs: bool) -> Result<(), String> {
        let Some(d) = &self.dir else { return Ok(()) };
        let table = |s: &Session| toml::Table::try_from(s).map_err(|e| e.to_string());
        let (was, mut now) = (table(was)?, table(s)?);
        if let Some(old) = std::fs::read_to_string(d.join("sesion.toml")).ok().and_then(|t| t.parse::<toml::Table>().ok()) {
            now = merge(old, &was, now, if tabs { &[] } else { &["paneles", "foco", "proporcion"] });
        }
        let text = toml::to_string(&now).map_err(|e| e.to_string())?;
        let tmp = d.join("sesion.toml.tmp");
        std::fs::File::create(&tmp).and_then(|mut f| f.write_all(text.as_bytes())).and_then(|()| std::fs::rename(&tmp, d.join("sesion.toml"))).map_err(|e| e.to_string())
    }
}

/// Lo que hay en el archivo, con los cambios de esta ventana encima. `leave`: lo que no es cosa suya.
fn merge(mut old: toml::Table, was: &toml::Table, now: toml::Table, leave: &[&str]) -> toml::Table {
    for k in was.keys().filter(|k| !now.contains_key(*k) && !leave.contains(&k.as_str())) {
        old.remove(k);
    }
    for (k, v) in now {
        if leave.contains(&k.as_str()) || was.get(&k) == Some(&v) {
            continue;
        }
        let v = match (old.remove(&k), was.get(&k), v) {
            (Some(toml::Value::Table(o)), Some(toml::Value::Table(w)), toml::Value::Table(n)) => toml::Value::Table(merge(o, w, n, &[])),
            (_, _, v) => v,
        };
        old.insert(k, v);
    }
    old
}

/// La carpeta de la configuracion y si es la del propio programa.
pub fn place() -> (Option<PathBuf>, bool) {
    // Al que se arranca para otro programa se le dice donde esta.
    if let Some(d) = std::env::var_os("DOCFILES_CONFIG").map(PathBuf::from).filter(|d| cfg!(target_os = "linux") && d.is_dir()) {
        return (Some(d), true);
    }
    let exe = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    let portable = exe.filter(|d| d.join("config.toml").exists() || d.join("portable.flag").exists());
    let is = portable.is_some();
    (portable.or_else(user_dir), is)
}

fn user_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("DOCFiles"));
    }
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    base.or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))).map(|d| d.join("docfiles"))
}

/// Solo Ctrl, Mayus y Alt, sin los duplicados que egui anade para macOS.
pub fn plain(m: Modifiers) -> Modifiers {
    Modifiers { alt: m.alt, ctrl: m.ctrl || m.command, shift: m.shift, mac_cmd: false, command: false }
}

pub fn parse_key(s: &str) -> Option<Shortcut> {
    let mut m = Modifiers::NONE;
    let mut parts: Vec<&str> = s.split('+').map(str::trim).collect();
    let k = parts.pop()?;
    for p in parts {
        match p.to_lowercase().as_str() {
            "ctrl" | "control" => m.ctrl = true,
            "shift" | "mayús" | "mayus" => m.shift = true,
            "alt" => m.alt = true,
            _ => return None,
        }
    }
    let k = match k.to_lowercase().as_str() {
        "supr" => "Delete",
        "intro" => "Enter",
        "espacio" => "Space",
        "left" | "izquierda" => "ArrowLeft",
        "right" | "derecha" => "ArrowRight",
        "up" | "arriba" => "ArrowUp",
        "down" | "abajo" => "ArrowDown",
        _ => k,
    };
    let up = k.to_uppercase();
    Some((m, Key::from_name(k).or_else(|| Key::from_name(&up)).or_else(|| Key::ALL.iter().copied().find(|x| x.name().eq_ignore_ascii_case(k)))?))
}

/// Un atajo, como se escribe en un menu.
pub fn shown((m, k): Shortcut) -> String {
    let k = match k {
        Key::Delete => "Supr",
        Key::Enter => "Intro",
        Key::Home => "Inicio",
        Key::End => "Fin",
        Key::Space => "Espacio",
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        Key::ArrowUp => "↑",
        Key::ArrowDown => "↓",
        Key::Slash => "/",
        Key::Comma => ",",
        Key::Backslash => "\\",
        k => k.name(),
    };
    format!("{}{}{}{k}", if m.ctrl { "Ctrl+" } else { "" }, if m.alt { "Alt+" } else { "" }, if m.shift { "Mayús+" } else { "" })
}

/// Un atajo, como se escribe en `config.toml`.
pub fn written((m, k): Shortcut) -> String {
    format!("{}{}{}{}", if m.ctrl { "Ctrl+" } else { "" }, if m.alt { "Alt+" } else { "" }, if m.shift { "Shift+" } else { "" }, k.name())
}

/// Pone el atajo de `id` en el texto de `config.toml`, o lo deja como de fabrica. `None`: el texto no se entiende y no se toca.
fn put(text: &str, id: &str, keys: Option<&str>) -> Option<String> {
    toml::from_str::<Raw>(text).ok()?;
    let normal = ACTIONS.iter().find(|a| a.1 == id)?;
    let line = match keys {
        Some(k) => format!("{id} = {k:?}"),
        None => format!("# {id} = {:?}  # {}", normal.2, normal.3),
    };
    let mut v: Vec<&str> = text.lines().collect();
    let head = v.iter().position(|l| l.trim() == "[atajos]");
    let Some(head) = head else {
        return Some(if keys.is_none() { text.into() } else { format!("{}\n\n[atajos]\n{line}\n", text.trim_end()) });
    };
    let end = v[head + 1..].iter().position(|l| l.trim_start().starts_with('[')).map_or(v.len(), |i| head + 1 + i);
    let is = |l: &str| l.split_once('=').is_some_and(|(k, _)| k.trim() == id);
    let at = (head + 1..end).find(|i| is(v[*i])).or_else(|| (head + 1..end).find(|i| v[*i].trim_start().strip_prefix('#').is_some_and(is)));
    match at {
        Some(i) => v[i] = &line,
        None if keys.is_none() => return Some(text.into()),
        None => v.insert(head + 1, &line),
    }
    let out = v.join("\n") + "\n";
    // Si algo raro lo ha estropeado, mejor no escribirlo.
    toml::from_str::<Raw>(&out).ok().map(|_| out)
}

/// Lo del cuadro de ajustes.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Prefs {
    /// Empezar en la carpeta de inicio, y no como se dejo.
    pub abrir_inicio: bool,
    pub abrir_dos: bool,
    /// `None`: la personal.
    pub inicio: Option<PathBuf>,
    pub tamano_interfaz: u32,
    pub tamano_paneles: u32,
    pub barra_botones: bool,
    /// Los botones, si no son los de siempre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub barra: Option<Vec<String>>,
    pub barra_lateral: bool,
    pub ancho_lateral: f32,
    pub iconos_lateral: u32,
    pub plegadas: Vec<String>,
    pub ocultas: Vec<String>,
    pub letra_interfaz: Option<Face>,
    pub letra_paneles: Option<Face>,
    /// La de las carpetas en las que no se ha elegido otra.
    pub vista: Mode,
    pub iconos_detallada: u32,
    pub iconos_lista: u32,
    pub iconos_iconos: u32,
    pub miniaturas: bool,
    pub miniaturas_red: bool,
    /// Guardar solos los ultimos informes.
    pub informes: bool,
    /// Lo que llevan las copias, en el icono de la barra de tareas.
    pub progreso_icono: bool,
    /// Mirar en GitHub, al abrir, si hay una version nueva.
    pub actualizaciones: bool,
    /// Fuera de la vista de columnas, que tiene lo suyo.
    pub vista_previa_lado: bool,
    /// Con dos paneles, una sola, la del panel activo.
    pub vista_previa_una: bool,
    /// De cada panel: tamaño, fecha y tipo en la vista detallada, y el de la vista de columnas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchos: Option<[[f32; 4]; 2]>,
    /// Hasta la 0.21 eran los mismos para los dos paneles.
    #[serde(skip_serializing)]
    pub ancho_tamano: f32,
    #[serde(skip_serializing)]
    pub ancho_fecha: f32,
    #[serde(skip_serializing)]
    pub ancho_tipo: f32,
    /// Con dos paneles, el que no se usa se ve con menos fuerza.
    pub apagar_panel: bool,
    /// Las carpetas, de la A a la Z aunque los archivos vayan por otro orden.
    pub carpetas_az: bool,
    /// La carpeta del tema de iconos. `None`: el del escritorio.
    pub iconos_tema: Option<String>,
    /// Los elementos del menu que no estan como vienen: quitados o puestos.
    /// La bandeja, desplegada en lista; y lo alto del hueco de abajo desplegado. Cero: lo que haga falta.
    pub bandeja_lista: bool,
    pub alto_abajo: f32,
    pub menu_cambiado: Vec<String>,
    /// En que orden salen, con «-» donde va una raya. Vacio: el de siempre.
    pub menu_orden: Vec<String>,
    /// Las opciones de otros programas que se han visto en Windows, para poder quitarlas.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub menu_visto: Vec<String>,
    /// En la vista detallada, una fila mas clara y otra mas oscura.
    pub filas_alternas: bool,
    pub tema_claro: bool,
}

impl Prefs {
    /// Los anchos de cada panel, o los que habia antes de que cada uno tuviera los suyos.
    pub fn anchos(&self, column: f32) -> [[f32; 4]; 2] {
        let mut v = self.anchos.unwrap_or([[self.ancho_tamano, self.ancho_fecha, self.ancho_tipo, column]; 2]);
        for p in &mut v {
            for (i, w) in p.iter_mut().enumerate() {
                let (least, most) = if i == 3 { (120.0, 900.0) } else { (50.0, 400.0) };
                *w = if w.is_finite() { w.clamp(least, most) } else { 140.0 };
            }
        }
        v
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Self { abrir_inicio: false, abrir_dos: false, inicio: None, tamano_interfaz: 13, tamano_paneles: 13, barra_botones: true, barra: None, barra_lateral: true, ancho_lateral: 210.0, iconos_lateral: 22, plegadas: Vec::new(), ocultas: Vec::new(), letra_interfaz: None, letra_paneles: None, vista: Mode::Detail, iconos_detallada: 22, iconos_lista: 22, iconos_iconos: 96, miniaturas: true, miniaturas_red: false, informes: true, progreso_icono: true, actualizaciones: true, vista_previa_lado: false, vista_previa_una: true, anchos: None, ancho_tamano: 84.0, ancho_fecha: 136.0, ancho_tipo: 140.0, apagar_panel: true, carpetas_az: false, iconos_tema: None, bandeja_lista: false, alto_abajo: 0.0, menu_cambiado: Vec::new(), menu_orden: Vec::new(), menu_visto: Vec::new(), filas_alternas: true, tema_claro: false }
    }
}

impl Prefs {
    /// Todo esta medido para una letra de 13.
    pub fn zoom(&self) -> f32 {
        self.tamano_interfaz.clamp(9, 24) as f32 / 13.0
    }
    /// En esa medida, la de los paneles.
    pub fn list(&self) -> f32 {
        self.tamano_paneles.clamp(9, 28) as f32 / self.zoom()
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Session {
    pub ocultos: bool,
    pub orden: String,
    pub descendente: bool,
    pub carpetas_primero: bool,
    pub buscador_carpetas_primero: bool,
    pub comprobar_copias: bool,
    pub vista_previa: bool,
    /// Hasta la 0.21; ahora, en `anchos`.
    #[serde(skip_serializing)]
    pub ancho_columna: f32,
    pub proporcion: f32,
    pub foco: usize,
    /// De antes de la 0.7: pasan a ser lugares.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub favoritos: Vec<PathBuf>,
    /// Los de la barra lateral. `None`: aun no se han puesto los del sistema.
    pub lugares: Option<Vec<Mark>>,
    pub servidores: Vec<PathBuf>,
    pub bandeja: Vec<PathBuf>,
    pub bandeja_abierta: bool,
    /// Se abrio al añadir algo, y se cierra cuando no quede nada.
    pub bandeja_sola: bool,
    pub ajustes: Prefs,
    /// Lo ultimo elegido al comprimir.
    pub comprimir: crate::packing::Packing,
    /// Con que se ha abierto cada tipo de archivo desde «Abrir con».
    pub programas: Vec<Use>,
    /// La vista elegida en cada carpeta.
    pub vistas: Vec<FolderView>,
    /// Uno o dos.
    pub paneles: Vec<PaneSession>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Use {
    pub programa: String,
    pub tipo: String,
    pub veces: u32,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct FolderView {
    pub carpeta: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vista: Option<Mode>,
    /// `fecha`, o `fecha-desc` del reves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orden: Option<String>,
    /// Agrupada por fecha, y el orden dentro de cada grupo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub por_fecha: Option<String>,
    /// Las carpetas, aparte.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub solo_archivos: bool,
    /// Las fotos, por el dia en que se hicieron.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub por_foto: bool,
}

const ORDERS: [(SortBy, &str); 4] = [(SortBy::Name, "nombre"), (SortBy::Size, "tamano"), (SortBy::Date, "fecha"), (SortBy::Type, "tipo")];

pub fn order_name(by: SortBy) -> &'static str {
    ORDERS.iter().find(|o| o.0 == by).unwrap().1
}
fn order_text(o: Order) -> String {
    format!("{}{}", order_name(o.0), if o.1 { "-desc" } else { "" })
}
pub fn order_of(s: &str) -> Option<Order> {
    let (n, desc) = s.strip_suffix("-desc").map_or((s, false), |n| (n, true));
    ORDERS.iter().find(|o| o.1 == n).map(|o| (o.0, desc))
}

impl From<&Own> for FolderView {
    fn from(o: &Own) -> Self {
        Self { carpeta: o.dir.clone(), vista: o.mode, orden: o.order.map(order_text), por_fecha: o.days.map(order_text), solo_archivos: o.files, por_foto: o.photo }
    }
}
impl From<&FolderView> for Own {
    fn from(v: &FolderView) -> Self {
        Self { dir: v.carpeta.clone(), mode: v.vista, order: v.orden.as_deref().and_then(order_of), days: v.por_fecha.as_deref().and_then(order_of), files: v.solo_archivos, photo: v.por_foto }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct PaneSession {
    pub activa: usize,
    pub pestanas: Vec<TabSession>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct TabSession {
    pub raiz: PathBuf,
    pub carpeta: PathBuf,
    pub fijada: bool,
    /// La que tenia, que puede no ser la de la carpeta.
    pub vista: Option<Mode>,
}

impl Default for Session {
    fn default() -> Self {
        Self { ocultos: false, orden: "nombre".into(), descendente: false, carpetas_primero: true, buscador_carpetas_primero: false, comprobar_copias: false, vista_previa: true, ancho_columna: 280.0, proporcion: 0.5, foco: 0, favoritos: Vec::new(), lugares: None, servidores: Vec::new(), bandeja: Vec::new(), bandeja_abierta: false, bandeja_sola: false, ajustes: Prefs::default(), comprimir: Default::default(), programas: Vec::new(), vistas: Vec::new(), paneles: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cfg-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn los_atajos_normales_se_entienden_y_no_chocan() {
        let d = dir("a");
        let c = Config::from_dir(Some(d.clone()), true);
        assert_eq!(c.notices, Vec::<String>::new());
        assert_eq!(c.keys.len(), ACTIONS.iter().filter(|a| !a.2.is_empty()).count() + 1);
        assert_eq!(c.action(Modifiers::CTRL | Modifiers::COMMAND, Key::T), Some(Action::NewTab));
        assert_eq!(c.action(Modifiers::NONE, Key::T), None);
        // La plantilla que se acaba de crear es valida.
        assert_eq!(Config::from_dir(Some(d.clone()), true).notices, Vec::<String>::new());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn avisa_de_repetidos_y_errores_sin_tocar_el_archivo() {
        let d = dir("b");
        let text = "acento = \"#EAB308\"\n[atajos]\ncerrar_pestana = \"ctrl+t\"\npestana_siguiente = \"Ctrl+T\"\nocultos = \"Ctrl+Pepe\"\nnada = \"F1\"\n";
        std::fs::write(d.join("config.toml"), text).unwrap();
        let c = Config::from_dir(Some(d.clone()), true);
        assert_eq!(c.accent, Color32::from_rgb(0xEA, 0xB3, 0x08));
        assert_eq!(c.notices.len(), 3, "{:?}", c.notices);
        // Lo puesto a mano manda sobre lo de siempre de otra accion, sin avisar.
        assert_eq!(c.action(Modifiers::CTRL, Key::T), Some(Action::CloseTab));
        assert_eq!(c.action(Modifiers::CTRL, Key::H), Some(Action::Hidden));
        std::fs::write(d.join("config.toml"), "roto = [").unwrap();
        assert_eq!(Config::from_dir(Some(d.clone()), true).notices.len(), 1);
        assert_eq!(std::fs::read_to_string(d.join("config.toml")).unwrap(), "roto = [");
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn cambiar_un_atajo() {
        let d = dir("k");
        let f = d.join("config.toml");
        let mut c = Config::from_dir(Some(d.clone()), true);
        let before = std::fs::read_to_string(&f).unwrap();
        assert_eq!((c.action(Modifiers::NONE, Key::F3), c.action(Modifiers::CTRL, Key::Backslash)), (Some(Action::Split), Some(Action::Split)));
        // Se queda con el de otra, que pierde solo ese.
        c.set_keys(Action::New, Some(&[(Modifiers::NONE, Key::F3), (Modifiers::CTRL | Modifiers::SHIFT, Key::Comma)])).unwrap();
        assert_eq!((c.action(Modifiers::NONE, Key::F3), c.action(Modifiers::CTRL, Key::Backslash), c.action(Modifiers::CTRL, Key::N)), (Some(Action::New), Some(Action::Split), None));
        c.set_keys(Action::Copy, Some(&[])).unwrap();
        // Lo mismo al volver a abrirlo.
        let mut c = Config::from_dir(Some(d.clone()), true);
        assert_eq!(c.notices, Vec::<String>::new());
        assert_eq!((c.key_text(Action::New), c.keys_of(Action::New).len(), c.key_text(Action::Copy)), ("F3".into(), 2, String::new()));
        assert!(c.changed(Action::New) && !c.changed(Action::Split));
        c.set_keys(Action::New, None).unwrap();
        c.set_keys(Action::Copy, None).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), before);
        // Todas las teclas se escriben de forma que luego se entiendan.
        for k in Key::ALL {
            let k = (Modifiers::CTRL | Modifiers::ALT, *k);
            assert_eq!(parse_key(&written(k)), Some(k));
        }
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn lo_escrito_a_mano_se_respeta() {
        assert_eq!(put("a = 1\n[atajos]\ncopiar = \"F5\" # mio\n[otra]\nx = 1\n", "copiar", Some("F6")).unwrap(), "a = 1\n[atajos]\ncopiar = \"F6\"\n[otra]\nx = 1\n");
        assert_eq!(put("a = 1\n", "copiar", Some("F6")).unwrap(), "a = 1\n\n[atajos]\ncopiar = \"F6\"\n");
        assert_eq!(put("[atajos]\n[otra]\n", "copiar", Some("F6")).unwrap(), "[atajos]\ncopiar = \"F6\"\n[otra]\n");
        assert_eq!(put("a = 1\n", "copiar", None).unwrap(), "a = 1\n");
        assert_eq!(put("roto = [", "copiar", Some("F6")), None);
    }
    #[test]
    fn la_sesion_va_y_vuelve() {
        let d = dir("c");
        let c = Config::from_dir(Some(d.clone()), true);
        let mut s = c.session();
        assert_eq!(s, Session::default());
        s.lugares = Some(vec![Mark { nombre: "│█│ Año".into(), ..Mark::new("/tmp/Año".into()) }]);
        s.ajustes.letra_paneles = Some(Face { nombre: "X".into(), archivo: "/x.ttf".into(), indice: 1 });
        s.ajustes.inicio = Some("/tmp".into());
        s.vistas = vec![FolderView { carpeta: "/tmp/Año".into(), vista: Some(Mode::List), orden: None, por_fecha: None, solo_archivos: false, por_foto: false }, FolderView::from(&Own { dir: "/tmp/Descargas".into(), mode: None, order: Some((SortBy::Name, false)), days: Some((SortBy::Date, true)), files: true, photo: true })];
        assert_eq!(FolderView::from(&Own::from(&s.vistas[1])), s.vistas[1]);
        // Como lo guardaban las versiones anteriores.
        assert_eq!(toml::from_str::<FolderView>("carpeta = \"/x\"\nvista = \"lista\"").unwrap().vista, Some(Mode::List));
        s.paneles.push(PaneSession { activa: 0, pestanas: vec![TabSession { raiz: "/".into(), carpeta: "/tmp".into(), fijada: true, vista: Some(Mode::Icons) }] });
        c.save_session(&Session::default(), &s, true).unwrap();
        assert_eq!(c.session(), s);
        // Dos ventanas a la vez: cada una guarda lo que cambia, y solo la principal sus pestañas.
        let (mut a, mut b) = (s.clone(), s.clone());
        (a.ocultos, a.ajustes.inicio, a.foco) = (true, None, 1);
        (b.ajustes.tamano_paneles, b.foco, b.ajustes.anchos) = (20, 7, Some([[80.0; 4], [90.0; 4]]));
        b.paneles.clear();
        c.save_session(&s, &a, true).unwrap();
        c.save_session(&s, &b, false).unwrap();
        let r = c.session();
        assert_eq!((r.ocultos, r.ajustes.inicio.clone(), r.foco, r.ajustes.tamano_paneles, r.ajustes.anchos, r.paneles.len()), (true, None, 1, 20, Some([[80.0; 4], [90.0; 4]]), 1));
        // Los de antes valen para los dos paneles.
        let old: Session = toml::from_str("ancho_columna = 300.0\n[ajustes]\nancho_tamano = 100.0\nancho_tipo = 9000.0").unwrap();
        assert_eq!(old.ajustes.anchos(old.ancho_columna), [[100.0, 136.0, 400.0, 300.0]; 2]);
        assert_eq!((r.lugares, r.vistas), (s.lugares.clone(), s.vistas.clone()));
        std::fs::remove_dir_all(d).unwrap();
    }
}
