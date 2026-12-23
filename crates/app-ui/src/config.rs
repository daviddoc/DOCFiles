//! `config.toml` lo escribe el usuario y el programa solo lo lee. Lo que cambia con el uso va a `sesion.toml`, a su lado.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use eframe::egui::{Color32, Key, Modifiers};
use serde::{Deserialize, Serialize};

const TEMPLATE: &str = r##"# Configuración de DOCFiles. Los cambios se aplican al volver a abrir el programa.

# Color de la selección y del foco.
acento = "#3B82F6"

# Al soltar archivos en una carpeta: "preguntar", "copiar" o "mover". Con Ctrl siempre copia y con Mayús siempre mueve.
al_soltar = "preguntar"

# Con true, las teclas H J K L mueven como las flechas y para filtrar hay que empezar por /.
modo_vim = false

# Atajos: quita la almohadilla de una línea para cambiarla.
[atajos]
"##;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Action {
    NewTab,
    CloseTab,
    NextTab,
    PrevTab,
    PinTab,
    Split,
    OtherPane,
    EditPath,
    Hidden,
    Reload,
    SelectAll,
    Home,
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
    ToShelf,
    Filter,
    Jump,
    Search,
    Commands,
    Settings,
    Connect,
    Look,
    Play,
    Source,
}

pub const ACTIONS: [(Action, &str, &str, &str); 34] = [
    (Action::NewTab, "nueva_pestana", "Ctrl+T", "Nueva pestaña"),
    (Action::CloseTab, "cerrar_pestana", "Ctrl+W", "Cerrar pestaña"),
    (Action::NextTab, "pestana_siguiente", "Ctrl+Tab", "Pestaña siguiente"),
    (Action::PrevTab, "pestana_anterior", "Ctrl+Shift+Tab", "Pestaña anterior"),
    (Action::PinTab, "fijar_pestana", "Ctrl+Shift+P", "Fijar o soltar la pestaña"),
    (Action::Split, "dos_paneles", "Ctrl+\\", "Uno o dos paneles"),
    (Action::OtherPane, "otro_panel", "Tab", "Pasar al otro panel"),
    (Action::EditPath, "editar_ruta", "Ctrl+L", "Escribir la ruta"),
    (Action::Hidden, "ocultos", "Ctrl+H", "Mostrar u ocultar archivos ocultos"),
    (Action::Reload, "actualizar", "F5", "Volver a leer las carpetas"),
    (Action::SelectAll, "seleccionar_todo", "Ctrl+A", "Seleccionar todo"),
    (Action::Home, "carpeta_personal", "Alt+Home", "Ir a la carpeta personal"),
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
    (Action::CopyPath, "copiar_ruta", "Ctrl+Shift+C", "Copiar la ruta"),
    (Action::Shelf, "bandeja", "Ctrl+B", "Mostrar u ocultar la bandeja"),
    (Action::ToShelf, "a_la_bandeja", "Ctrl+Shift+B", "Añadir lo elegido a la bandeja"),
    (Action::Filter, "filtrar", "/", "Filtrar esta carpeta"),
    (Action::Jump, "saltar", "Ctrl+P", "Ir a una carpeta o archivo frecuente"),
    (Action::Search, "buscar", "Ctrl+F", "Buscar en las subcarpetas"),
    (Action::Commands, "ordenes", "Ctrl+K", "Buscar una orden por su nombre"),
    (Action::Settings, "ajustes", "Ctrl+,", "Ajustes"),
    (Action::Connect, "conectar", "Ctrl+Shift+L", "Conectar con un servidor"),
    (Action::Look, "vista_previa", "Espacio", "Vista previa"),
    (Action::Play, "reproducir", "Ctrl+Espacio", "Reproducir o parar el audio de la vista previa"),
    (Action::Source, "ver_codigo", "Ctrl+U", "Ver el código de un SVG o el texto de un CSV"),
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
        let mut c = Self { accent: Color32::from_rgb(0x3B, 0x82, 0xF6), on_drop: None, vim: false, keys: Vec::new(), dir: None, portable, notices: Vec::new() };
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
        for id in raw.atajos.keys().filter(|k| !ACTIONS.iter().any(|a| a.1 == k.as_str())) {
            c.notices.push(format!("config.toml: no existe el atajo «{id}»"));
        }
        for (act, id, default, _) in ACTIONS {
            let text = raw.atajos.get(id).map_or(default, String::as_str);
            // Vacio: sin atajo.
            if text.is_empty() {
                continue;
            }
            let key = parse_key(text).unwrap_or_else(|| {
                c.notices.push(format!("config.toml: no entiendo el atajo «{text}» de {id}"));
                parse_key(default).unwrap()
            });
            if let Some((_, other)) = c.keys.iter().find(|(k, _)| *k == key) {
                let other = ACTIONS.iter().find(|a| a.0 == *other).unwrap().1;
                c.notices.push(format!("El atajo {text} está repetido en {other} y {id}: vale para {other}"));
                continue;
            }
            c.keys.push((key, act));
        }
        c
    }

    pub fn action(&self, m: Modifiers, k: Key) -> Option<Action> {
        let m = plain(m);
        self.keys.iter().find(|((km, kk), _)| *kk == k && *km == m).map(|(_, a)| *a)
    }

    /// El atajo de una accion, como se escribe en un menu.
    pub fn key_text(&self, a: Action) -> String {
        let Some(((m, k), _)) = self.keys.iter().find(|x| x.1 == a) else { return String::new() };
        let k = match k {
            Key::Delete => "Supr",
            Key::Enter => "Intro",
            Key::Home => "Inicio",
            Key::End => "Fin",
            Key::Space => "Espacio",
            Key::Slash => "/",
            Key::Comma => ",",
            Key::Backslash => "\\",
            k => k.name(),
        };
        format!("{}{}{}{k}", if m.ctrl { "Ctrl+" } else { "" }, if m.alt { "Alt+" } else { "" }, if m.shift { "Mayús+" } else { "" })
    }

    pub fn session(&self) -> Session {
        let Some(s) = self.dir.as_ref().and_then(|d| std::fs::read_to_string(d.join("sesion.toml")).ok()) else { return Session::default() };
        toml::from_str(&s).unwrap_or_default()
    }

    /// Se escribe aparte y se renombra: un corte de luz no deja la sesion a medias.
    pub fn save_session(&self, s: &Session) -> Result<(), String> {
        let Some(d) = &self.dir else { return Ok(()) };
        let text = toml::to_string(s).map_err(|e| e.to_string())?;
        let tmp = d.join("sesion.toml.tmp");
        std::fs::File::create(&tmp).and_then(|mut f| f.write_all(text.as_bytes())).and_then(|()| std::fs::rename(&tmp, d.join("sesion.toml"))).map_err(|e| e.to_string())
    }
}

/// La carpeta de la configuracion y si es la del propio programa.
pub fn place() -> (Option<PathBuf>, bool) {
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
fn plain(m: Modifiers) -> Modifiers {
    Modifiers { alt: m.alt, ctrl: m.ctrl || m.command, shift: m.shift, mac_cmd: false, command: false }
}

fn parse_key(s: &str) -> Option<Shortcut> {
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
        _ => k,
    };
    let up = k.to_uppercase();
    Some((m, Key::from_name(k).or_else(|| Key::from_name(&up)).or_else(|| Key::ALL.iter().copied().find(|x| x.name().eq_ignore_ascii_case(k)))?))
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
    pub ancho_columna: f32,
    pub proporcion: f32,
    pub foco: usize,
    pub favoritos: Vec<PathBuf>,
    pub servidores: Vec<PathBuf>,
    pub bandeja: Vec<PathBuf>,
    pub bandeja_abierta: bool,
    /// Uno o dos.
    pub paneles: Vec<PaneSession>,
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
}

impl Default for Session {
    fn default() -> Self {
        Self { ocultos: false, orden: "nombre".into(), descendente: false, carpetas_primero: true, buscador_carpetas_primero: false, comprobar_copias: false, vista_previa: true, ancho_columna: 260.0, proporcion: 0.5, foco: 0, favoritos: Vec::new(), servidores: Vec::new(), bandeja: Vec::new(), bandeja_abierta: false, paneles: Vec::new() }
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
        assert_eq!(c.keys.len(), ACTIONS.len());
        assert_eq!(c.action(Modifiers::CTRL | Modifiers::COMMAND, Key::T), Some(Action::NewTab));
        assert_eq!(c.action(Modifiers::NONE, Key::T), None);
        // La plantilla que se acaba de crear es valida.
        assert_eq!(Config::from_dir(Some(d.clone()), true).notices, Vec::<String>::new());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn avisa_de_repetidos_y_errores_sin_tocar_el_archivo() {
        let d = dir("b");
        let text = "acento = \"#EAB308\"\n[atajos]\ncerrar_pestana = \"ctrl+t\"\nocultos = \"Ctrl+Pepe\"\nnada = \"F1\"\n";
        std::fs::write(d.join("config.toml"), text).unwrap();
        let c = Config::from_dir(Some(d.clone()), true);
        assert_eq!(c.accent, Color32::from_rgb(0xEA, 0xB3, 0x08));
        assert_eq!(c.notices.len(), 3, "{:?}", c.notices);
        assert_eq!(c.action(Modifiers::CTRL, Key::H), Some(Action::Hidden));
        std::fs::write(d.join("config.toml"), "roto = [").unwrap();
        assert_eq!(Config::from_dir(Some(d.clone()), true).notices.len(), 1);
        assert_eq!(std::fs::read_to_string(d.join("config.toml")).unwrap(), "roto = [");
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn la_sesion_va_y_vuelve() {
        let d = dir("c");
        let c = Config::from_dir(Some(d.clone()), true);
        let mut s = c.session();
        assert_eq!(s, Session::default());
        s.favoritos.push("/tmp/Año".into());
        s.paneles.push(PaneSession { activa: 0, pestanas: vec![TabSession { raiz: "/".into(), carpeta: "/tmp".into(), fijada: true }] });
        c.save_session(&s).unwrap();
        assert_eq!(c.session(), s);
        std::fs::remove_dir_all(d).unwrap();
    }
}
