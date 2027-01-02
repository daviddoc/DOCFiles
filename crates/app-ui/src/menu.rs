//! El menu contextual, con el raton o con el teclado: en los paneles y en el buscador.

use std::path::{Path, PathBuf};

use core_ops::Kind;
use core_remote::arch;
use core_vfs::SortBy;
use egui::{self, pos2, vec2, Align2, Key, Pos2, Rect, Sense, Stroke, StrokeKind};
use platform::apps::Program;

use crate::app::{App, Cmd};
use crate::config::Action;
use crate::icons::{Icon, Tool};
use crate::tab::{name_of, Mode};
use crate::view::{line, sans, BG2, DIM, HOVER, LINE, TEXT};

const ROW: f32 = 25.0;
const GAP: f32 = 9.0;

pub enum Sub {
    With(Vec<PathBuf>),
    #[cfg(target_os = "linux")]
    Every(Vec<PathBuf>),
    Sort,
    Days,
    /// A donde mover o copiar.
    Send(Kind, Vec<PathBuf>),
    /// Donde poner el acceso directo.
    Link(Vec<PathBuf>),
    /// Lo que otros han puesto en un mismo submenu.
    Group(Vec<Other>, Vec<PathBuf>),
    /// Las opciones del Explorador: se le preguntan al abrirlo.
    #[cfg(windows)]
    Ask(Vec<PathBuf>),
    #[cfg(windows)]
    Shell(Vec<platform::shell_menu::Item>),
}

/// Algo del menu que no es nuestro: un script del usuario o lo que añade otro programa.
#[derive(Clone)]
pub struct Other {
    id: String,
    group: String,
    text: String,
    key: String,
    icon: Option<Icon>,
    what: Extra,
}
#[derive(Clone)]
enum Extra {
    Script(usize),
    #[cfg(target_os = "linux")]
    Service(Box<Program>),
}

/// Un elemento, para la lista de los ajustes.
pub struct Listed {
    pub id: String,
    pub text: String,
    pub icon: Option<Icon>,
    /// De donde sale, si no es nuestro.
    pub from: String,
}

impl Listed {
    pub fn line() -> Self {
        Self { id: LINE_ID.into(), text: String::new(), icon: None, from: String::new() }
    }
    pub fn is_line(&self) -> bool {
        self.id == LINE_ID
    }
    /// Lo que esta dentro del submenu de Windows va en el orden que diga Windows.
    pub fn moves(&self) -> bool {
        !self.id.starts_with("win:")
    }
}

enum What {
    Line,
    /// Una explicacion, que no se puede elegir.
    #[cfg_attr(windows, allow(dead_code))]
    Say,
    Do(Vec<Cmd>),
    Sub(Sub),
}

struct Row {
    /// De los que se pueden quitar en los ajustes. Vacio: siempre esta.
    id: String,
    text: String,
    key: String,
    icon: Option<Icon>,
    /// Marcado, en los que se ponen y se quitan.
    on: bool,
    what: What,
}

struct Level {
    rows: Vec<Row>,
    sel: Option<usize>,
    /// Donde se ha pedido, y donde ha cabido.
    at: Pos2,
    rect: Rect,
    off: f32,
    reveal: bool,
    /// La fila del nivel anterior de la que sale, y donde empieza ese nivel.
    from: usize,
    left: f32,
    /// Espera la respuesta del Explorador, y si se ha abierto con el teclado.
    #[cfg(windows)]
    asked: bool,
    #[cfg(windows)]
    keys: bool,
}

/// Como se abre un archivo que se puede ejecutar.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq)]
pub enum Launch {
    Direct,
    Console,
    /// Darle permiso antes.
    Allow,
    /// Con el programa que abre los de su tipo.
    Read,
}

pub struct Menu {
    levels: Vec<Level>,
    /// Lo ultimo que señalo el raton: quieto, manda el teclado.
    mouse: Option<Pos2>,
}

fn row(text: impl Into<String>, cmds: Vec<Cmd>) -> Row {
    Row { id: String::new(), text: text.into(), key: String::new(), icon: None, on: false, what: What::Do(cmds) }
}
fn sub(text: &str, s: Sub) -> Row {
    Row { what: What::Sub(s), ..row(text, Vec::new()) }
}
/// Un elemento que se puede quitar o poner.
fn it(id: &'static str, r: Row) -> Row {
    Row { id: id.into(), icon: ITEMS.iter().find(|i| i.0 == id).map(|i| Icon::Tool(i.2)), ..r }
}
/// Los elementos: el identificador, que es lo que se guarda; el nombre; el icono, y si estan puestos mientras no se diga otra cosa.
pub const ITEMS: [(&str, &str, Tool, bool); 42] = [
    ("abrir", "Abrir", Tool::Open, true),
    ("ejecutar", if cfg!(windows) { "Ejecutar (solo en Linux)" } else { "Ejecutar" }, Tool::Run, true),
    ("ensenar", "Enseñar en su carpeta (en el buscador)", Tool::Show, true),
    ("pestana", "Abrir en otra pestaña", Tool::Tab, true),
    ("otro_panel", "Abrir en el otro panel", Tool::Split, true),
    ("sistema", "Abrir con el programa del sistema", Tool::Show, true),
    ("con", "Abrir con", Tool::With, true),
    ("terminal", "Abrir terminal aquí", Tool::Terminal, true),
    ("vista_previa", "Vista previa", Tool::Look, false),
    ("extraer_aqui", "Extraer aquí", Tool::Paste, true),
    ("extraer_borrar", "Extraer aquí y borrar el comprimido", Tool::Paste, true),
    ("extraer_en", "Extraer en…", Tool::Paste, true),
    ("comprobar", "Comprobar el comprimido", Tool::Compare, true),
    ("extraer_7z", "Extraer aquí con 7-Zip", Tool::Paste, true),
    ("comprimir", "Comprimir…", Tool::Shelf, true),
    ("anadir_comprimido", "Añadir a un comprimido…", Tool::Shelf, true),
    ("crear", "Crear…", Tool::New, true),
    ("cortar", "Cortar", Tool::Cut, true),
    ("copiar", "Copiar", Tool::Copy, true),
    ("pegar", "Pegar", Tool::Paste, true),
    ("deshacer", "Deshacer", Tool::Undo, false),
    ("mover_a", "Mover a", Tool::Forward, true),
    ("copiar_a", "Copiar a", Tool::Copy, true),
    ("renombrar", "Renombrar", Tool::Rename, true),
    ("bloque", "Renombrar en bloque…", Tool::Bulk, true),
    ("ruta", "Copiar la ruta", Tool::Path, true),
    ("bandeja", "Marcar (bandeja)", Tool::Shelf, true),
    ("lugares", "Añadir a Lugares", Tool::Star, true),
    ("acceso", "Crear acceso directo", Tool::Path, true),
    ("ordenar", "Ordenar por", Tool::Sort, true),
    ("agrupar", "Agrupar por fecha", Tool::Days, true),
    ("ocultos", "Mostrar archivos ocultos", Tool::Eye, true),
    ("actualizar", "Actualizar", Tool::Reload, true),
    ("papelera", "Llevar a la papelera", Tool::Bin, true),
    ("borrar", "Borrar para siempre", Tool::Delete, false),
    ("propiedades", "Propiedades", Tool::Info, true),
    ("todo", "Seleccionar todo", Tool::All, false),
    ("subir", "Subir una carpeta", Tool::Up, false),
    ("buscar", "Buscar en las subcarpetas", Tool::Search, false),
    ("dos_paneles", "Uno o dos paneles", Tool::Split, false),
    ("comparar", "Comparar los dos paneles", Tool::Compare, false),
    ("ajustes", "Ajustes", Tool::Settings, false),
];
/// Los que llevan una raya delante, en el orden de siempre.
const LINES: [&str; 7] = ["extraer_aqui", "crear", "renombrar", "ordenar", "papelera", "propiedades", "todo"];
/// Una raya, en el orden que se guarda.
pub const LINE_ID: &str = "-";

/// Pone las filas en el orden del usuario. Lo que no este en el, como un script nuevo, se queda detras de lo que tuviera delante.
fn arrange(rows: Vec<Row>, order: &[String]) -> Vec<Row> {
    if order.is_empty() {
        return rows;
    }
    let mut last = 0;
    let mut v: Vec<(usize, Row)> = Vec::new();
    for r in rows.into_iter().filter(|r| !matches!(r.what, What::Line)) {
        last = order.iter().position(|o| *o == r.id).unwrap_or(last);
        v.push((last, r));
    }
    v.sort_by_key(|x| x.0);
    let mut out = Vec::new();
    let mut was = None;
    for (at, r) in v {
        if was.is_some_and(|w: usize| order[w..at].iter().any(|o| o == LINE_ID)) {
            out.push(split());
        }
        was = Some(at);
        out.push(r);
    }
    out
}

/// El orden guardado, con lo que le falte puesto detras de lo que lo lleva delante en el de siempre.
fn filled(saved: &[String], all: &[String]) -> Vec<String> {
    if saved.is_empty() {
        return all.to_vec();
    }
    let mut v = saved.to_vec();
    for (i, id) in all.iter().enumerate().filter(|x| x.1 != LINE_ID) {
        if !v.contains(id) {
            let before = all[..i].iter().rev().find(|b| *b != LINE_ID).and_then(|b| v.iter().position(|x| x == b));
            v.insert(before.map_or(0, |b| b + 1), id.clone());
        }
    }
    v
}

/// Quita lo que no se quiere, y las rayas que se queden sin nada que separar.
fn tidy(rows: Vec<Row>, on: impl Fn(&str) -> bool) -> Vec<Row> {
    let mut v: Vec<Row> = Vec::new();
    for r in rows.into_iter().filter(|r| r.id.is_empty() || on(&r.id)) {
        if !matches!(r.what, What::Line) || v.last().is_some_and(|l| !matches!(l.what, What::Line)) {
            v.push(r);
        }
    }
    if v.last().is_some_and(|l| matches!(l.what, What::Line)) {
        v.pop();
    }
    v
}

#[cfg(windows)]
fn say(t: &str) -> Row {
    Row { what: What::Say, ..row(t, Vec::new()) }
}
fn split() -> Row {
    Row { what: What::Line, ..row("", Vec::new()) }
}

impl Level {
    fn new(rows: Vec<Row>, at: Pos2, from: usize) -> Self {
        Self { rows, sel: None, at, rect: Rect::NOTHING, off: 0.0, reveal: true, from, left: f32::NAN, #[cfg(windows)] asked: false, #[cfg(windows)] keys: false }
    }
    fn height(&self) -> f32 {
        self.rows.iter().map(|r| if matches!(r.what, What::Line) { GAP } else { ROW }).sum()
    }
    /// La siguiente fila que se puede elegir, dando la vuelta.
    fn step(&mut self, by: isize) {
        let n = self.rows.len() as isize;
        let mut i = self.sel.map_or(if by > 0 { -1 } else { n }, |i| i as isize);
        for _ in 0..n {
            i = (i + by).rem_euclid(n);
            if !matches!(self.rows[i as usize].what, What::Line | What::Say) {
                (self.sel, self.reveal) = (Some(i as usize), true);
                return;
            }
        }
    }
    /// La siguiente que empieza por esa letra.
    fn letter(&mut self, c: char) {
        let n = self.rows.len();
        let from = self.sel.map_or(0, |i| i + 1);
        let c = core_vfs::plain(&c.to_string());
        if let Some(i) = (0..n).map(|k| (from + k) % n).find(|i| !matches!(self.rows[*i].what, What::Line | What::Say) && core_vfs::plain(&self.rows[*i].text).starts_with(&c)) {
            (self.sel, self.reveal) = (Some(i), true);
        }
    }
}

impl App {
    /// Abre el menu de lo que este elegido. `at`: donde ha pulsado el raton; con el teclado, junto a lo elegido.
    pub fn open_menu(&mut self, at: Option<Pos2>) {
        let rows = if self.finder.is_some() { self.found_menu() } else { self.pane_menu() };
        if rows.is_empty() {
            return;
        }
        let rows = tidy(arrange(rows, &self.prefs.menu_orden), |id| self.item(id));
        if rows.is_empty() {
            return self.note("Has quitado todos los elementos de este menú: vuelve a ponerlos en los ajustes");
        }
        let mut l = Level::new(rows, at.or(self.menu_at).unwrap_or(pos2(200.0, 200.0)), 0);
        if at.is_none() {
            l.step(1);
        }
        self.menu = Some(Menu { levels: vec![l], mouse: None });
    }

    /// Si ese elemento del menu esta puesto.
    pub fn item(&self, id: &str) -> bool {
        if self.pick_hides(id) {
            return false;
        }
        let normal = ITEMS.iter().find(|i| i.0 == id).is_none_or(|i| i.3);
        normal != self.prefs.menu_cambiado.iter().any(|c| c == id)
    }

    fn act_row(&self, id: &'static str, a: Action) -> Row {
        let text = ITEMS.iter().find(|i| i.0 == id).map_or("", |i| i.1);
        it(id, Row { key: self.cfg.key_text(a), ..row(text, vec![Cmd::Do(a)]) })
    }

    /// Pregunta que hacer con un archivo que se puede ejecutar.
    #[cfg(target_os = "linux")]
    pub fn ask_run(&mut self, p: &Path, r: platform::apps::Runs) {
        use platform::apps::Runs;
        let go = |t: &str, tool: Tool, how: Launch| Row { icon: Some(Icon::Tool(tool)), ..row(t, vec![Cmd::Run(p.into(), how)]) };
        let mut v = vec![Row { what: What::Say, ..row(if r == Runs::Program(false) { format!("«{}» no tiene permiso para ejecutarse", name_of(p)) } else { format!("«{}» se puede ejecutar", name_of(p)) }, Vec::new()) }, split()];
        match r {
            Runs::Program(false) => v.push(go("Darle permiso y ejecutarlo", Tool::Run, Launch::Allow)),
            Runs::Entry => v.extend([go("Ejecutar", Tool::Run, Launch::Direct), go("Abrir como texto", Tool::Open, Launch::Read)]),
            _ => v.extend([go("Abrir", Tool::Open, Launch::Read), go("Ejecutar", Tool::Run, Launch::Direct), go("Ejecutar en una terminal", Tool::Terminal, Launch::Console)]),
        }
        v.push(Row { key: "Esc".into(), ..row("Nada", Vec::new()) });
        let mut l = Level::new(v, self.menu_at.unwrap_or(self.ctx.content_rect().center() - vec2(150.0, 60.0)), 0);
        l.step(1);
        self.menu = Some(Menu { levels: vec![l], mouse: None });
    }

    fn show_rows(&mut self, rows: Vec<Row>, at: Pos2, on: Option<usize>) {
        let mut l = Level::new(rows, at, 0);
        l.sel = on;
        self.menu = Some(Menu { levels: vec![l], mouse: None });
    }

    /// Las carpetas de una de la ruta, con la que se tiene delante ya señalada.
    pub fn kids_menu(&mut self, side: usize, at: Pos2, now: &Path, v: Result<Vec<PathBuf>, String>) {
        match v {
            Err(e) => self.note(format!("No se puede leer esa carpeta: {e}")),
            Ok(v) if v.is_empty() => self.note("No hay carpetas que enseñar"),
            Ok(v) => {
                let on = v.iter().position(|p| p == now);
                self.show_rows(v.into_iter().map(|p| Self::go_row(side, p)).collect(), at, on);
            }
        }
    }
    /// Las de la ruta que no caben, de dentro a fuera.
    pub fn hidden_menu(&mut self, side: usize, v: Vec<PathBuf>, at: Pos2) {
        self.show_rows(v.into_iter().map(|p| Self::go_row(side, p)).collect(), at, None);
    }
    fn go_row(side: usize, p: PathBuf) -> Row {
        Row { icon: Some(crate::icons::arch(&p).unwrap_or_else(|| Icon::Place(p.clone()))), ..row(name_of(&p), vec![Cmd::Go(side, p)]) }
    }

    /// El boton derecho en una carpeta de la ruta.
    pub fn part_menu(&mut self, side: usize, p: &Path, at: Pos2) {
        let own = vec![p.to_path_buf()];
        let go = |t: &str, tool, c| Row { icon: Some(Icon::Tool(tool)), ..row(t, vec![c]) };
        let mut v = Vec::new();
        if !self.picking() {
            v.extend([go("Abrir en otra pestaña", Tool::Tab, Cmd::NewTab(side, p.into())), go("Abrir en el otro panel", Tool::Split, Cmd::GoOther(side, p.into())), split()]);
        }
        v.push(go("Copiar la dirección", Tool::Path, Cmd::CopyPaths(own.clone())));
        if !self.picking() {
            if !core_remote::is_remote(p) {
                v.push(go("Abrir terminal aquí", Tool::Terminal, Cmd::Terminal(p.into())));
            }
            v.extend([go("Añadir a Lugares", Tool::Star, Cmd::Favorite(p.into())), split(), go("Propiedades", Tool::Info, Cmd::Props(own))]);
        }
        self.show_rows(v, at, None);
    }

    fn pane_menu(&mut self) -> Vec<Row> {
        let side = self.focus;
        let t = self.layout.group(side).tab();
        let (flat, dir) = (t.mode != Mode::Columns, t.dir().to_path_buf());
        let c = t.col();
        let paths = c.selected();
        let one = c.cursor.filter(|i| c.sel.contains(i)).or(c.sel.first().copied()).and_then(|i| Some((c.path(i)?, c.entries[i].dir)));
        let local = |p: &Path| !core_remote::is_remote(p);
        let Some((p, is_dir)) = one.filter(|_| !paths.is_empty()) else {
            let mut v = self.empty_menu(&dir);
            v.extend(self.others(&[(dir, true)], true));
            v.extend(self.extra());
            return v;
        };
        let files = paths.iter().all(|p| !core_remote::is_remote(p)) || !is_dir && paths.len() == 1;
        let mut v = Vec::new();
        let zip = (!is_dir).then(|| arch::enter(&p)).flatten();
        if is_dir {
            if flat {
                v.push(it("abrir", row("Abrir", vec![Cmd::Go(side, p.clone())])));
            }
            v.push(it("pestana", row("Abrir en otra pestaña", vec![Cmd::NewTab(side, p.clone())])));
            v.push(it("otro_panel", row("Abrir en el otro panel", vec![Cmd::GoOther(side, p.clone())])));
        } else if let Some(z) = &zip {
            v.push(it("abrir", row("Entrar", vec![Cmd::Open(p.clone())])));
            v.push(it("pestana", row("Abrir en otra pestaña", vec![Cmd::NewTab(side, z.clone())])));
        } else {
            #[cfg(target_os = "linux")]
            let runs = if paths.len() == 1 && local(&p) { platform::apps::runs(&p) } else { None };
            #[cfg(not(target_os = "linux"))]
            let runs: Option<()> = None;
            match runs {
                #[cfg(target_os = "linux")]
                Some(r) => {
                    use platform::apps::Runs;
                    let go = |t: &str, how| row(t, vec![Cmd::Run(p.clone(), how)]);
                    if !matches!(r, Runs::Program(_)) {
                        v.push(it("abrir", go("Abrir", Launch::Read)));
                    }
                    v.push(it("ejecutar", if r == Runs::Program(false) { go("Darle permiso y ejecutarlo", Launch::Allow) } else { go("Ejecutar", Launch::Direct) }));
                    if matches!(r, Runs::Program(true) | Runs::Script) {
                        v.push(Row { icon: Some(Icon::Tool(Tool::Terminal)), ..it("ejecutar", go("Ejecutar en una terminal", Launch::Console)) });
                    }
                }
                _ => v.push(it("abrir", row("Abrir", paths.iter().take(10).cloned().map(Cmd::OpenOut).collect()))),
            }
        }
        if is_dir || zip.is_some() {
            v.push(it("sistema", row("Abrir con el programa del sistema", vec![Cmd::OpenOut(p.clone())])));
        }
        if files && (!is_dir || cfg!(target_os = "linux")) {
            v.push(it("con", sub("Abrir con", Sub::With(paths.clone()))));
        }
        let here = if is_dir { &p } else { &dir };
        if local(here) {
            v.push(it("terminal", Row { key: if is_dir { String::new() } else { self.cfg.key_text(Action::Terminal) }, ..row("Abrir terminal aquí", vec![Cmd::Terminal(here.clone())]) }));
        }
        v.push(self.act_row("vista_previa", Action::Look));
        let packed = self.archives_of(&paths);
        if zip.is_some() && !packed.is_empty() {
            v.push(split());
            if local(&p) {
                v.push(it("extraer_aqui", row("Extraer aquí", vec![Cmd::UnpackHere(packed.clone())])));
                v.push(it("extraer_borrar", row("Extraer aquí y borrar el comprimido", vec![Cmd::UnpackDrop(packed.clone())])));
            }
            v.push(it("extraer_en", row("Extraer en…", vec![Cmd::UnpackAsk(packed.clone())])));
            v.push(it("comprobar", row("Comprobar el comprimido", vec![Cmd::TestArchives(packed.clone())])));
            if local(&p) && crate::unpack::seven().is_some() {
                v.push(it("extraer_7z", row("Extraer aquí con 7-Zip", vec![Cmd::UnpackSeven(packed)])));
            }
        }
        if !self.picking() && crate::packing::can(&paths) {
            if zip.is_none() {
                v.push(split());
            }
            v.push(it("comprimir", row("Comprimir…", vec![Cmd::PackAsk(paths.clone())])));
            v.push(it("anadir_comprimido", row("Añadir a un comprimido…", vec![Cmd::AddAsk(paths.clone())])));
        }
        v.push(split());
        v.extend([("cortar", Action::Cut), ("copiar", Action::Copy), ("pegar", Action::Paste), ("deshacer", Action::Undo)].map(|(t, a)| self.act_row(t, a)));
        v.extend(Self::send_rows(&paths));
        v.push(split());
        v.extend([("renombrar", Action::Rename), ("bloque", Action::RenameMany), ("ruta", Action::CopyPath), ("bandeja", Action::Tick)].map(|(t, a)| self.act_row(t, a)));
        if paths.iter().all(|f| self.shelf.contains(f)) {
            if let Some(r) = v.iter_mut().find(|r| r.id == "bandeja") {
                r.text = "Quitar la marca (bandeja)".into();
            }
        }
        if is_dir {
            v.push(it("lugares", row("Añadir a Lugares", vec![Cmd::Favorite(p)])));
        }
        v.extend(Self::link_row(&paths));
        v.extend(self.others(&self.chosen(), false));
        v.push(split());
        v.extend([("papelera", Action::Trash), ("borrar", Action::Delete)].map(|(t, a)| self.act_row(t, a)));
        v.push(split());
        v.push(self.act_row("propiedades", Action::Props));
        v.extend(self.extra());
        v
    }

    /// Lo que no es de lo elegido, sino de la ventana. Solo sale si se pone en los ajustes.
    fn extra(&self) -> Vec<Row> {
        std::iter::once(split()).chain([("todo", Action::SelectAll), ("subir", Action::Up), ("buscar", Action::Search), ("dos_paneles", Action::Split), ("comparar", Action::Compare), ("ajustes", Action::Settings)].map(|(t, a)| self.act_row(t, a))).collect()
    }

    fn empty_menu(&self, dir: &Path) -> Vec<Row> {
        let hidden = self.loader.view.hidden;
        let mut v = vec![self.act_row("crear", Action::New), self.act_row("pegar", Action::Paste), self.act_row("deshacer", Action::Undo), split()];
        if !core_remote::is_remote(dir) {
            v.push(self.act_row("terminal", Action::Terminal));
        }
        v.push(it("lugares", row("Añadir esta carpeta a Lugares", vec![Cmd::Favorite(dir.into())])));
        v.push(split());
        v.push(it("ordenar", sub("Ordenar por", Sub::Sort)));
        if !self.picking() {
            v.push(it("agrupar", Row { on: self.loader.view_of(dir).days.on(), ..sub("Agrupar por fecha", Sub::Days) }));
        }
        v.push(Row { on: hidden, ..self.act_row("ocultos", Action::Hidden) });
        v.push(self.act_row("actualizar", Action::Reload));
        v.push(split());
        v.push(self.act_row("propiedades", Action::Props));
        v
    }

    fn found_menu(&self) -> Vec<Row> {
        let Some((p, is_dir)) = self.found() else { return Vec::new() };
        let Some(dir) = self.found_dir() else { return Vec::new() };
        let key = |a| self.cfg.key_text(a);
        let own = vec![p.clone()];
        let more = self.others(&[(p.clone(), is_dir)], false);
        let mut v = vec![it("abrir", Row { key: "Intro".into(), ..row("Abrir", vec![Cmd::Found(false)]) }), it("ensenar", Row { key: "Ctrl+Intro".into(), ..row("Enseñar en su carpeta", vec![Cmd::Found(true)]) })];
        if !is_dir || cfg!(target_os = "linux") && !core_remote::is_remote(&p) {
            v.push(it("con", sub("Abrir con", Sub::With(vec![p]))));
        }
        if !core_remote::is_remote(&dir) {
            v.push(it("terminal", Row { key: key(Action::Terminal), ..row("Abrir terminal aquí", vec![Cmd::Terminal(dir.clone())]) }));
        }
        v.push(split());
        v.extend([("cortar", "Cortar", Action::Cut), ("copiar", "Copiar", Action::Copy)].map(|(id, t, a)| it(id, Row { key: key(a), ..row(t, vec![Cmd::FoundDo(a)]) })));
        if !arch::is_arch(&dir) || arch::split(&dir).is_some_and(|x| arch::takes(&x.0)) {
            v.push(it("pegar", Row { key: key(Action::Paste), ..row(format!("Pegar en «{}»", name_of(&dir)), vec![Cmd::PasteInto(dir)]) }));
        }
        v.extend(Self::send_rows(&own));
        v.push(split());
        v.extend(Self::link_row(&own));
        v.extend([("ruta", "Copiar la ruta", Action::CopyPath), ("bandeja", if self.shelf.contains(&own[0]) { "Quitar la marca (bandeja)" } else { "Marcar (bandeja)" }, Action::Tick)].map(|(id, t, a)| it(id, Row { key: key(a), ..row(t, vec![Cmd::FoundDo(a)]) })));
        v.extend(more);
        v.push(split());
        v.push(it("propiedades", Row { key: key(Action::Props), ..row("Propiedades", vec![Cmd::FoundDo(Action::Props)]) }));
        v
    }

    fn send_rows(files: &[PathBuf]) -> Vec<Row> {
        // De un comprimido solo se puede copiar.
        let mut v = vec![it("copiar_a", sub("Copiar a", Sub::Send(Kind::Copy, files.to_vec())))];
        if !files.iter().any(|f| arch::is_arch(f)) {
            v.insert(0, it("mover_a", sub("Mover a", Sub::Send(Kind::Move, files.to_vec()))));
        }
        v
    }

    fn link_row(files: &[PathBuf]) -> Option<Row> {
        (!files.iter().any(|f| core_remote::is_remote(f))).then(|| it("acceso", sub("Crear acceso directo", Sub::Link(files.to_vec()))))
    }

    /// Los scripts del usuario y lo que añaden otros programas, con lo que comparte submenu junto.
    fn others(&self, files: &[(PathBuf, bool)], here: bool) -> Vec<Row> {
        if self.picking() || files.is_empty() || files.iter().any(|f| core_remote::is_remote(&f.0)) {
            return Vec::new();
        }
        let paths: Vec<PathBuf> = files.iter().map(|f| f.0.clone()).collect();
        #[cfg_attr(windows, allow(unused_mut))]
        let mut all: Vec<Other> = self.scripts.iter().enumerate().filter(|s| s.1.fits(files)).map(|(i, s)| Other { id: s.id(), group: s.submenu.clone(), text: s.nombre.clone(), key: s.key().map(crate::config::shown).unwrap_or_default(), icon: Some(s.icon()), what: Extra::Script(i) }).collect();
        #[cfg(target_os = "linux")]
        {
            use platform::apps::menus;
            // Lo de comprimir es para lo elegido, no para la carpeta en la que se esta.
            let ark = if here { Vec::new() } else { menus::ark(files.iter().all(|f| !f.1 && arch::enter(&f.0).is_some())) };
            all.extend(ark.into_iter().chain(menus::for_files(&paths)).map(|s| Other { id: s.id, group: s.group, text: s.program.name.clone(), key: String::new(), icon: (!s.program.icon.is_empty()).then(|| Icon::Named(s.program.icon.clone())), what: Extra::Service(Box::new(s.program)) }));
        }
        let mut v: Vec<Row> = vec![split()];
        let mut done: Vec<String> = Vec::new();
        let on: Vec<Other> = all.into_iter().filter(|o| self.item(&o.id)).collect();
        for o in &on {
            if o.group.is_empty() {
                v.push(Self::other(o, &paths));
            } else if !done.contains(&o.group) {
                done.push(o.group.clone());
                let same: Vec<Other> = on.iter().filter(|x| x.group == o.group).cloned().collect();
                v.push(Row { id: o.id.clone(), icon: o.icon.clone(), ..sub(&o.group, Sub::Group(same, paths.clone())) });
            }
        }
        #[cfg(windows)]
        if paths.iter().all(|p| p.parent() == paths[0].parent()) && !here {
            v.push(Row { id: "windows".into(), icon: Some(Icon::Tool(Tool::With)), ..sub("Más opciones de Windows", Sub::Ask(paths)) });
        }
        #[cfg(target_os = "linux")]
        let _ = here;
        v
    }

    fn other(o: &Other, files: &[PathBuf]) -> Row {
        let cmd = match &o.what {
            Extra::Script(i) => Cmd::Script(*i, files.to_vec()),
            #[cfg(target_os = "linux")]
            Extra::Service(p) => Cmd::Service(p.clone(), files.to_vec()),
        };
        Row { id: o.id.clone(), key: o.key.clone(), icon: o.icon.clone(), ..row(o.text.clone(), vec![cmd]) }
    }

    /// Todo lo que puede salir en el menu, en su orden y con las rayas. Lo que ponen otros va en medio; lo de dentro del submenu de Windows, al final.
    pub fn listed(&self) -> Vec<Listed> {
        let (inner, rest): (Vec<Listed>, Vec<Listed>) = self.every_item().into_iter().partition(|l| !l.moves());
        let (own, more): (Vec<&Listed>, Vec<&Listed>) = rest.iter().partition(|l| ITEMS.iter().any(|i| i.0 == l.id));
        let mut all: Vec<String> = Vec::new();
        for l in own {
            // Los scripts y lo de otros programas salen antes de la papelera.
            if l.id == "papelera" {
                all.extend(more.iter().map(|m| m.id.clone()));
            }
            if LINES.contains(&l.id.as_str()) {
                all.push(LINE_ID.into());
            }
            all.push(l.id.clone());
        }
        let mut rest = rest;
        let mut v: Vec<Listed> = Vec::new();
        for id in filled(&self.prefs.menu_orden, &all) {
            if id == LINE_ID {
                v.push(Listed::line());
            } else if let Some(i) = rest.iter().position(|l| l.id == id) {
                v.push(rest.swap_remove(i));
            }
        }
        v.extend(inner);
        v
    }

    fn every_item(&self) -> Vec<Listed> {
        let mut v: Vec<Listed> = ITEMS.iter().map(|i| Listed { id: i.0.into(), text: i.1.into(), icon: Some(Icon::Tool(i.2)), from: String::new() }).collect();
        v.extend(self.scripts.iter().map(|s| Listed { id: s.id(), text: s.nombre.clone(), icon: Some(s.icon()), from: "tu script".into() }));
        #[cfg(target_os = "linux")]
        {
            use platform::apps::menus;
            let mut ark = menus::ark(true);
            ark.dedup_by(|a, b| a.id == b.id);
            let named = |i: &str| (!i.is_empty()).then(|| Icon::Named(i.into()));
            v.extend(ark.into_iter().map(|s| Listed { icon: named(&s.program.icon), id: s.id, text: s.group, from: "Ark".into() }));
            v.extend(menus::services().into_iter().map(|s| Listed { icon: named(&s.program.icon), id: s.id, text: s.program.name, from: if s.group.is_empty() { "de Dolphin".into() } else { format!("de Dolphin, en «{}»", s.group) } }));
        }
        #[cfg(windows)]
        {
            v.push(Listed { id: "windows".into(), text: "Más opciones de Windows".into(), icon: Some(Icon::Tool(Tool::With)), from: String::new() });
            v.extend(self.prefs.menu_visto.iter().map(|t| Listed { id: format!("win:{t}"), text: t.clone(), icon: None, from: "de Windows".into() }));
        }
        v
    }

    /// Pregunta al Explorador, en otro hilo.
    #[cfg(windows)]
    fn shell_ask(&mut self, files: Vec<PathBuf>) {
        self.shell = (self.shell.0 + 1, None);
        let (n, tx, ctx) = (self.shell.0, self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(crate::app::Msg::Shell(n, platform::shell_menu::ask(&files)));
            ctx.request_repaint();
        });
    }

    /// Las opciones del Explorador, sin las que se han quitado.
    #[cfg(windows)]
    fn shell_rows(&self, v: &[platform::shell_menu::Item], top: bool) -> Vec<Row> {
        let rows = v.iter().map(|i| {
            if i.line {
                split()
            } else {
                Row { id: if top { format!("win:{}", i.text) } else { String::new() }, ..if i.sub.is_empty() { row(i.text.clone(), vec![Cmd::ShellDo(i.id)]) } else { sub(&i.text, Sub::Shell(i.sub.clone())) } }
            }
        });
        let v = tidy(rows.collect(), |id| self.item(id));
        if v.is_empty() { vec![say("No hay ninguna")] } else { v }
    }

    /// Ha llegado la respuesta: ocupa el sitio del «Leyendo…».
    #[cfg(windows)]
    pub fn shell_came(&mut self, r: Result<platform::shell_menu::Asked, String>) {
        let rows = match &r {
            Ok(a) => {
                for i in a.items.iter().filter(|i| !i.line) {
                    if !self.prefs.menu_visto.contains(&i.text) && self.prefs.menu_visto.len() < 100 {
                        self.prefs.menu_visto.push(i.text.clone());
                    }
                }
                self.shell_rows(&a.items, true)
            }
            Err(e) => vec![say(&format!("No se pudo: {e}"))],
        };
        self.shell.1 = Some(r);
        if let Some(l) = self.menu.as_mut().and_then(|m| m.levels.iter_mut().find(|l| l.asked)) {
            (l.rows, l.sel, l.asked) = (rows, None, false);
            if std::mem::take(&mut l.keys) {
                l.step(1);
            }
        }
    }

    fn sub_rows(&self, s: &Sub) -> Vec<Row> {
        let with = |a: Program, files: &[PathBuf]| Row { icon: (!a.icon.is_empty()).then(|| Icon::Named(a.icon.clone())), ..row(a.name.clone(), vec![Cmd::OpenWith(Box::new(a), files.to_vec())]) };
        match s {
            Sub::With(files) => {
                let ext = core_preview::ext(&files[0]);
                let uses = |a: &Program| self.programs.iter().find(|u| u.programa == a.id && u.tipo == ext).map_or(0, |u| u.veces);
                let mut all = platform::apps::programs(&files[0]);
                // Los mas usados, delante; los demas, como los da el sistema.
                all.sort_by_key(|a| std::cmp::Reverse(uses(a)));
                let mut v: Vec<Row> = all.into_iter().take(14).map(|a| with(a, files)).collect();
                if !v.is_empty() {
                    v.push(split());
                }
                #[cfg(target_os = "linux")]
                v.push(sub("Otro programa", Sub::Every(files.clone())));
                #[cfg(windows)]
                v.push(row("Elegir otro programa…", vec![Cmd::Choose(files[0].clone())]));
                v
            }
            Sub::Group(v, files) => v.iter().map(|o| Self::other(o, files)).collect(),
            #[cfg(windows)]
            Sub::Ask(_) => vec![say("Leyendo…")],
            #[cfg(windows)]
            Sub::Shell(v) => self.shell_rows(v, false),
            #[cfg(target_os = "linux")]
            Sub::Every(files) => platform::apps::every().into_iter().map(|a| with(a, files)).collect(),
            Sub::Days => {
                use core_vfs::Days;
                let g = &self.layout.groups()[self.focus];
                let now = self.loader.view_of(g.tabs[g.active].dir()).days;
                let of = |d, t, a| Row { on: now == d, key: self.cfg.key_text(a), ..row(t, vec![Cmd::Group(d)]) };
                let mut v = vec![of(Days::All, "Archivos y carpetas", Action::Days), of(Days::Files, "Solo archivos", Action::DaysFiles)];
                let photo = self.loader.views.by_photo(g.tabs[g.active].dir());
                v.extend([split(), Row { on: now.on() && !photo, ..row("Por la fecha del archivo", vec![Cmd::GroupPhoto(false)]) }]);
                v.push(Row { on: photo, key: self.cfg.key_text(Action::DaysPhoto), ..row("Por la fecha de la foto", vec![Cmd::GroupPhoto(true)]) });
                if now.on() {
                    v.extend([split(), row("Sin agrupar", vec![Cmd::Group(now)])]);
                }
                v
            }
            Sub::Send(kind, files) => {
                let (marks, tabs) = self.dests(files);
                let go = |(name, icon, path): (String, Icon, PathBuf)| Row { icon: Some(icon), ..row(name, vec![Cmd::Send(*kind, files.clone(), path)]) };
                let mut v: Vec<Row> = marks.into_iter().map(go).collect();
                v.push(split());
                v.extend(tabs.into_iter().map(go));
                v.push(split());
                let key = self.cfg.key_text(if *kind == Kind::Move { Action::MoveTo } else { Action::CopyTo });
                v.push(Row { key, icon: Some(Icon::Tool(Tool::Search)), ..row("Elegir carpeta…", vec![Cmd::SendAsk(*kind, files.clone())]) });
                tidy(v, |_| true)
            }
            Sub::Link(files) => vec![
                Row { key: self.cfg.key_text(Action::LinkHere), ..row("Aquí", vec![Cmd::Link(files.clone(), core_vfs::up(&files[0]))]) },
                Row { key: self.cfg.key_text(Action::LinkDesk), ..row("En el Escritorio", vec![Cmd::Link(files.clone(), None)]) },
            ],
            Sub::Sort => {
                let g = &self.layout.groups()[self.focus];
                let dir = g.tabs[g.active].dir();
                let now = self.loader.view_of(dir).by;
                let mut v: Vec<Row> = [(SortBy::Name, "Nombre"), (SortBy::Size, "Tamaño"), (SortBy::Date, "Fecha"), (SortBy::Type, "Tipo")].map(|(by, t)| Row { on: now == by, ..row(t, vec![Cmd::Sort(by)]) }).into();
                if self.loader.views.own(dir).is_some_and(|o| o.order.is_some() || o.days.is_some()) {
                    v.extend([split(), row("Como las demás carpetas", vec![Cmd::Unsort])]);
                }
                v
            }
        }
    }

    /// Lo que hace la fila elegida: su orden, o abrir lo que lleva dentro. `keys`: con el teclado, que deja ya elegida la primera.
    fn menu_go(&mut self, keys: bool) {
        let Some(m) = &mut self.menu else { return };
        let n = m.levels.len() - 1;
        let l = &mut m.levels[n];
        let Some(i) = l.sel else { return };
        match &mut l.rows[i].what {
            What::Line | What::Say => {}
            What::Do(c) => {
                let c = std::mem::take(c);
                self.menu = None;
                self.cmds.extend(c);
                self.ctx.request_repaint();
            }
            What::Sub(_) => {
                let at = pos2(l.rect.right() - 2.0, l.rect.top() + l.rows[..i].iter().map(|r| if matches!(r.what, What::Line) { GAP } else { ROW }).sum::<f32>() - l.off);
                let l = &self.menu.as_ref().unwrap().levels[n];
                let What::Sub(s) = &l.rows[i].what else { return };
                let left = l.rect.left();
                let mut new = Level::new(self.sub_rows(s), at, i);
                new.left = left;
                if keys {
                    new.step(1);
                }
                #[cfg(windows)]
                if let Sub::Ask(files) = s {
                    let files = files.clone();
                    (new.asked, new.keys) = (true, keys);
                    self.shell_ask(files);
                }
                self.menu.as_mut().unwrap().levels.push(new);
            }
        }
    }

    pub fn menu_key(&mut self, k: Key) {
        let Some(m) = &mut self.menu else { return };
        let n = m.levels.len();
        let l = &mut m.levels[n - 1];
        let page = ((l.rect.height() / ROW) as isize - 1).max(1);
        match k {
            Key::ArrowDown => l.step(1),
            Key::ArrowUp => l.step(-1),
            Key::Tab => l.step(1),
            Key::Home => {
                l.sel = None;
                l.step(1);
            }
            Key::End => {
                l.sel = None;
                l.step(-1);
            }
            Key::PageDown | Key::PageUp => {
                let by = if k == Key::PageDown { 1 } else { -1 };
                for _ in 0..page {
                    let was = l.sel;
                    l.step(by);
                    // Sin dar la vuelta.
                    if was.is_some_and(|w| (l.sel.unwrap_or(w) as isize - w as isize) * by < 0) {
                        l.sel = was;
                        break;
                    }
                }
            }
            Key::ArrowRight if l.sel.is_some_and(|i| matches!(l.rows[i].what, What::Sub(_))) => self.menu_go(true),
            Key::ArrowLeft if n > 1 => drop(m.levels.pop()),
            Key::Enter | Key::Space => self.menu_go(true),
            Key::Escape if n > 1 => drop(m.levels.pop()),
            Key::Escape | Key::Menu => self.menu = None,
            Key::F10 => self.menu = None,
            _ => {}
        }
    }
    pub fn menu_text(&mut self, t: &str) {
        if let (Some(l), Some(c)) = (self.menu.as_mut().and_then(|m| m.levels.last_mut()), t.chars().next().filter(|c| c.is_alphanumeric())) {
            l.letter(c);
        }
    }

    pub fn menu_box(&mut self, ui: &mut egui::Ui) {
        let Some(mut m) = self.menu.take() else {
            // Cerrado sin elegir nada: el proceso que preguntaba ya no hace falta.
            #[cfg(windows)]
            if self.cmds.is_empty() {
                self.shell.1 = None;
            }
            return;
        };
        let (screen, accent) = (self.ctx.content_rect().shrink(4.0), self.cfg.accent);
        let icons = self.icons.clone();
        let pos = ui.input(|i| i.pointer.latest_pos());
        let moved = pos != m.mouse && m.mouse.is_some();
        m.mouse = pos.or(Some(Pos2::ZERO));
        let (mut open, mut run, mut keep) = (None, false, m.levels.len());
        for (n, l) in m.levels.iter_mut().enumerate() {
            let p = ui.painter();
            let has = l.rows.iter().any(|r| r.icon.is_some() || r.on);
            let left = if has { 34.0 } else { 14.0 };
            let wide = l.rows.iter().map(|r| {
                let w = |t: &str, s: f32| if t.is_empty() { 0.0 } else { p.layout_no_wrap(t.into(), sans(s), *TEXT).size().x };
                left + w(&r.text, 13.0) + 30.0 + w(&r.key, 11.5)
            });
            let w = wide.fold(170.0, f32::max).min(420.0).round();
            let (all, room) = (l.height(), screen.height() - 8.0);
            let h = all.min(room);
            // Si no cabe a la derecha o abajo, se corre; uno de dentro, al otro lado.
            let x = if l.at.x + w <= screen.right() { l.at.x } else if n > 0 { l.left - w + 2.0 } else { screen.right() - w }.max(screen.left());
            l.rect = Rect::from_min_size(pos2(x, l.at.y.min(screen.bottom() - h - 8.0).max(screen.top())), vec2(w, h)).round();
            let r = l.rect;
            egui::Area::new(egui::Id::unique(("menu", n))).order(egui::Order::Tooltip).fixed_pos(r.min).show(ui.ctx(), |ui| {
                ui.set_clip_rect(r.expand(5.0));
                ui.allocate_rect(r, Sense::click_and_drag());
                let p = ui.painter().clone();
                p.rect(r.expand(4.0), 0.0, *BG2, Stroke::new(1.0, accent), StrokeKind::Inside);
                if all > h && pos.is_some_and(|p| r.contains(p)) {
                    l.off -= ui.input(|i| i.smooth_scroll_delta().y);
                }
                let mut y = 0.0;
                if let (true, Some(s)) = (std::mem::take(&mut l.reveal), l.sel) {
                    let top: f32 = l.rows[..s].iter().map(|r| if matches!(r.what, What::Line) { GAP } else { ROW }).sum();
                    l.off = l.off.max(top + ROW - h).min(top);
                }
                l.off = l.off.clamp(0.0, all - h);
                ui.set_clip_rect(r);
                let p = p.with_clip_rect(r);
                for (i, row) in l.rows.iter().enumerate() {
                    let high = if matches!(row.what, What::Line) { GAP } else { ROW };
                    let rr = Rect::from_min_size(pos2(r.left(), r.top() + y - l.off), vec2(w, high));
                    y += high;
                    if !rr.intersects(r) {
                        continue;
                    }
                    if matches!(row.what, What::Line) {
                        p.hline(rr.x_range(), rr.center().y.round() + 0.5, Stroke::new(1.0, *LINE));
                        continue;
                    }
                    if matches!(row.what, What::Say) {
                        line(&p, pos2(rr.left() + 12.0, rr.center().y), &row.text, sans(12.5), *DIM, w - 20.0);
                        continue;
                    }
                    let resp = ui.interact(rr.intersect(r), ui.scope_id().with(i), Sense::click());
                    if moved && resp.hovered() && l.sel != Some(i) {
                        l.sel = Some(i);
                        keep = keep.min(n + 1);
                        if matches!(row.what, What::Sub(_)) {
                            open = Some(n);
                        }
                    }
                    if l.sel == Some(i) {
                        p.rect_filled(rr, 0.0, accent.gamma_multiply(0.45));
                    } else if resp.hovered() {
                        p.rect_filled(rr, 0.0, *HOVER);
                    }
                    let c = rr.center().y;
                    if let Some(ic) = row.icon.as_ref().filter(|_| !row.on) {
                        icons.draw(&p, pos2(rr.left() + 18.0, c), 16.0, ic.clone(), false);
                    } else if row.on {
                        let b = pos2(rr.left() + 18.0, c);
                        p.add(egui::Shape::line(vec![b + vec2(-4.0, 0.0), b + vec2(-1.0, 3.5), b + vec2(5.0, -3.5)], Stroke::new(1.6, *TEXT)));
                    }
                    line(&p, pos2(rr.left() + left, c), &row.text, sans(13.0), *TEXT, w - left - 24.0);
                    if matches!(row.what, What::Sub(_)) {
                        let a = pos2(rr.right() - 12.0, c);
                        p.add(egui::Shape::line(vec![a + vec2(-2.0, -4.0), a + vec2(2.0, 0.0), a + vec2(-2.0, 4.0)], Stroke::new(1.3, *DIM)));
                    } else {
                        p.text(pos2(rr.right() - 10.0, c), Align2::RIGHT_CENTER, &row.key, sans(11.5), *DIM);
                    }
                    if resp.clicked() {
                        l.sel = Some(i);
                        keep = keep.min(n + 1);
                        (open, run) = (Some(n), true);
                    }
                }
            });
        }
        let out = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !m.levels.iter().any(|l| l.rect.expand(4.0).contains(p))));
        if out {
            self.ctx.request_repaint();
            return;
        }
        // Un nivel solo sigue abierto mientras siga elegida la fila de la que sale.
        while m.levels.len() > keep || m.levels.len() > 1 && m.levels[m.levels.len() - 2].sel != Some(m.levels[m.levels.len() - 1].from) {
            m.levels.pop();
        }
        let last = m.levels.len() - 1;
        self.menu = Some(m);
        if open == Some(last) || run {
            self.menu_go(false);
            self.ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moverse_por_el_menu() {
        let mut l = Level::new(vec![row("Abrir", vec![]), split(), row("Copiar", vec![]), row("Cortar", vec![]), split()], Pos2::ZERO, 0);
        let mut go = |by| {
            l.step(by);
            l.sel.unwrap()
        };
        assert_eq!([go(1), go(1), go(1), go(1), go(-1)], [0, 2, 3, 0, 3]);
        l.letter('c');
        assert_eq!(l.sel, Some(2));
        l.letter('C');
        assert_eq!(l.sel, Some(3));
        l.letter('z');
        assert_eq!((l.sel, l.height()), (Some(3), 3.0 * ROW + 2.0 * GAP));
    }
    #[test]
    fn ordenar_elementos() {
        let all = || vec![it("abrir", row("Abrir", vec![])), split(), it("copiar", row("Copiar", vec![])), Row { id: "nuevo".into(), ..row("Nuevo", vec![]) }, split(), it("papelera", row("Papelera", vec![]))];
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let names = |o: &[&str]| arrange(all(), &s(o)).iter().map(|r| if matches!(r.what, What::Line) { "-".into() } else { r.text.clone() }).collect::<Vec<_>>().join(" ");
        assert_eq!(names(&[]), "Abrir - Copiar Nuevo - Papelera");
        // Lo que no sale en este menu no estorba, y una raya de mas no se repite.
        assert_eq!(names(&["papelera", "-", "cortar", "-", "copiar", "abrir"]), "Papelera - Copiar Nuevo Abrir");
        assert_eq!(filled(&s(&["c", "-", "a"]), &s(&["a", "b", "-", "c", "d"])), ["c", "d", "-", "a", "b"]);
        assert!(LINES.iter().all(|l| ITEMS.iter().any(|i| i.0 == *l)));
    }
    #[test]
    fn quitar_elementos() {
        let all = || vec![it("abrir", row("Abrir", vec![])), split(), it("copiar", row("Copiar", vec![])), split(), it("papelera", row("Papelera", vec![])), row("fijo", vec![])];
        let names = |off: &[&str]| tidy(all(), |id| !off.contains(&id)).iter().map(|r| if matches!(r.what, What::Line) { "-".into() } else { r.text.clone() }).collect::<Vec<_>>().join(" ");
        assert_eq!(names(&[]), "Abrir - Copiar - Papelera fijo");
        assert_eq!(names(&["copiar"]), "Abrir - Papelera fijo");
        assert_eq!(names(&["abrir", "copiar", "papelera"]), "fijo");
        let mut ids: Vec<_> = ITEMS.iter().map(|i| i.0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ITEMS.len());
    }
}
