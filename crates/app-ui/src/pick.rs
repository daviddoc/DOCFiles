//! El cuadro de abrir y guardar de otros programas: la misma ventana, con un panel debajo para el nombre y el tipo.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_ops::Task;
use egui::{self, pos2, vec2, Align2, Key, Modifiers, Rect, RichText, Sense, Stroke, TextEdit, UiBuilder};
use platform::portal::{Pick, Picked, Want};
use serde::{Deserialize, Serialize};

use crate::app::{App, Cmd};
use crate::config::{Action, Prefs, Session};
use crate::tab::{name_of, Loader, Mode, Tab, Views};
use crate::view::{line, sans, BG2, DIM, LINE, TEXT};

const FILE: &str = "selector.toml";

/// Lo que se recuerda del cuadro, aparte de la ventana normal.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Kept {
    ancho: f32,
    alto: f32,
    vista: Option<Mode>,
    orden: String,
    descendente: bool,
    ocultos: bool,
    vista_previa: bool,
    barra_lateral: bool,
    extension: bool,
    /// La ultima carpeta de cada programa.
    carpetas: Vec<(String, PathBuf)>,
}

impl Default for Kept {
    fn default() -> Self {
        Self { ancho: 980.0, alto: 660.0, vista: None, orden: "nombre".into(), descendente: false, ocultos: false, vista_previa: true, barra_lateral: true, extension: true, carpetas: Vec::new() }
    }
}

impl Kept {
    pub fn load(dir: Option<&Path>) -> Self {
        dir.and_then(|d| std::fs::read_to_string(d.join(FILE)).ok()).and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }
    fn save(&self, dir: Option<&Path>) {
        let (Some(d), Ok(t)) = (dir, toml::to_string(self)) else { return };
        let tmp = d.join("selector.toml.tmp");
        let _ = std::fs::write(&tmp, t).and_then(|()| std::fs::rename(&tmp, d.join(FILE)));
    }
}

/// Un tipo de archivo de los que ofrece el programa.
struct Kind {
    name: String,
    globs: Vec<Vec<char>>,
    /// La que se pone al guardar.
    ext: Option<String>,
}

/// Los comodines de siempre: `*`, `?` y `[aA]`. Sin distinguir mayusculas.
fn fits(p: &[char], s: &[char]) -> bool {
    match p.first() {
        None => s.is_empty(),
        Some('*') => (0..=s.len()).any(|i| fits(&p[1..], &s[i..])),
        Some('[') => {
            let Some(end) = p.iter().skip(2).position(|c| *c == ']').map(|i| i + 2) else { return s.first() == Some(&'[') && fits(&p[1..], &s[1..]) };
            let Some(c) = s.first() else { return false };
            let (not, set) = match p[1] {
                '!' | '^' => (true, &p[2..end]),
                _ => (false, &p[1..end]),
            };
            let mut hit = false;
            let mut i = 0;
            while i < set.len() {
                if set.get(i + 1) == Some(&'-') && i + 2 < set.len() {
                    hit |= (set[i]..=set[i + 2]).contains(c);
                    i += 3;
                } else {
                    hit |= set[i] == *c;
                    i += 1;
                }
            }
            hit != not && fits(&p[end + 1..], &s[1..])
        }
        Some('?') => !s.is_empty() && fits(&p[1..], &s[1..]),
        Some(c) => s.first() == Some(c) && fits(&p[1..], &s[1..]),
    }
}

fn low(s: &str) -> Vec<char> {
    s.to_lowercase().chars().collect()
}

/// «*.[pP][nN][gG]» es «png». `None` si no es solo una extension.
fn ext_of(g: &[char]) -> Option<String> {
    let mut out = String::new();
    let mut c = g.strip_prefix(&['*', '.'])?.iter();
    while let Some(x) = c.next() {
        match x {
            '[' => {
                let set: Vec<char> = c.by_ref().take_while(|x| **x != ']').copied().collect();
                out.push(*set.first().filter(|a| set.iter().all(|b| b == *a))?);
            }
            '*' | '?' => return None,
            x => out.push(*x),
        }
    }
    (!out.is_empty()).then_some(out)
}

fn kinds(p: &Pick) -> Vec<Kind> {
    p.filters
        .iter()
        .map(|(name, l)| {
            let mut globs = Vec::new();
            for (mime, s) in l {
                if *mime {
                    globs.extend(platform::apps::globs(s).iter().map(|g| low(g)));
                } else {
                    globs.push(low(s));
                }
            }
            // Las de los tipos, en el orden en que se suelen usar.
            let ext = globs.iter().filter_map(|g| ext_of(g)).max_by_key(|e| ["jpg", "txt", "html", "mp3", "mp4", "tif", "doc"].contains(&e.as_str()) as u8 * 2 + (ext_of(&globs[0]).as_ref() == Some(e)) as u8);
            Kind { name: name.clone(), globs, ext }
        })
        .collect()
}

impl Kind {
    fn has(&self, name: &str) -> bool {
        let n = low(name);
        self.globs.is_empty() || self.globs.iter().any(|g| fits(g, &n))
    }
    fn title(&self) -> String {
        // Algunos programas ya ponen las extensiones en el nombre.
        let exts: Vec<String> = self.globs.iter().filter_map(|g| ext_of(g)).collect();
        if self.name.contains("*.") || self.name.contains('(') || exts.is_empty() || exts.len() > 4 { self.name.clone() } else { format!("{} ({})", self.name, exts.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(" ")) }
    }
}

/// Que filas del panel de abajo se ven, y en que estado esta.
pub struct Picker {
    pub p: Pick,
    kinds: Vec<Kind>,
    filter: usize,
    kept: Kept,
    /// Los ajustes de la ventana normal, y como han quedado al abrir esta.
    was: (Session, Prefs),
    name: String,
    /// El teclado esta en el nombre.
    pub named: bool,
    /// Llevarlo al nombre, o quitarlo de el, en el proximo fotograma. Con el nombre, elegir solo lo de delante de la extension.
    want: Option<bool>,
    /// Habia otro cuadro encima, y donde estaba antes el teclado.
    boxed: bool,
    /// Lo elegido la ultima vez que se miro.
    seen: Option<(PathBuf, Vec<PathBuf>)>,
    /// Existe: falta decir si se reemplaza.
    over: Option<PathBuf>,
    /// «Guardar y mostrar»: al contestar, enseñarlo en la ventana normal.
    show: bool,
    /// Lo que se trae de un servidor, en su orden, y lo que ya ha llegado.
    far: Vec<(PathBuf, Option<PathBuf>)>,
    /// Lo elegido es una copia: su carpeta no es de ningun sitio al que volver.
    copy: bool,
    choices: Vec<(String, String)>,
    pub answer: Option<Picked>,
    told: bool,
    /// Las pestañas de la ventana normal, y si esta abierta ahora.
    tabs: (Vec<Spot>, bool),
    /// Este cuadro tenia el teclado la ultima vez que se miro.
    front: bool,
}

/// El nombre, la carpeta, y si es la que se tiene delante.
pub type Spot = (String, PathBuf, bool);

/// Las carpetas abiertas en la ventana normal, sin repetir: la que se tiene delante, la del otro panel y las demas.
fn open_tabs(s: &Session, local: bool) -> Vec<Spot> {
    let n = s.paneles.len();
    let focus = s.foco.min(n.saturating_sub(1));
    let order: Vec<_> = s.paneles.iter().skip(focus).chain(s.paneles.iter().take(focus)).collect();
    let front = order.iter().filter_map(|p| p.pestanas.get(p.activa));
    let rest = order.iter().flat_map(|p| p.pestanas.iter().enumerate().filter(|(i, _)| *i != p.activa).map(|x| x.1));
    let mut v: Vec<PathBuf> = Vec::new();
    let mut first = None;
    for t in front.chain(rest) {
        first.get_or_insert(&t.carpeta);
        // Ahi no puede guardar otro programa.
        if !t.carpeta.as_os_str().is_empty() && !v.contains(&t.carpeta) && !(local && core_remote::is_remote(&t.carpeta)) {
            v.push(t.carpeta.clone());
        }
    }
    let names: Vec<_> = v.iter().map(|p| name_of(p)).collect();
    v.iter()
        .zip(&names)
        .map(|(p, n)| {
            let up = core_vfs::up(p).filter(|_| names.iter().filter(|x| *x == n).count() > 1);
            (up.map_or(n.clone(), |u| format!("{n} ({})", name_of(&u))), p.clone(), first == Some(p))
        })
        .collect()
}

impl Picker {
    /// Se hace antes que nada: cambia con que se abre la ventana.
    pub fn new(p: Pick, dir: Option<&Path>, s: &mut Session) -> Self {
        let kept = Kept::load(dir);
        let was = s.clone();
        let a = &mut s.ajustes;
        a.vista = kept.vista.unwrap_or(match a.vista {
            Mode::Columns => Mode::Detail,
            m => m,
        });
        a.vista_previa_lado = kept.vista_previa;
        a.barra_lateral = kept.barra_lateral;
        a.barra_botones = true;
        (s.orden, s.descendente, s.ocultos) = (kept.orden.clone(), kept.descendente, kept.ocultos);
        s.bandeja_abierta = false;
        let local = p.dirs || p.want != Want::Open;
        let tabs = (open_tabs(&was, local), platform::one::alive(dir));
        s.paneles.clear();
        s.vistas.clear();
        s.foco = 0;
        // Eligiendo una carpeta no hay tipos que valgan.
        let kinds = if p.dirs || p.want == Want::SaveMany { Vec::new() } else { kinds(&p) };
        let choices = p.choices.iter().map(|c| (c.id.clone(), if c.value.is_empty() { c.options.first().map_or("false".into(), |o| o.0.clone()) } else { c.value.clone() })).collect();
        Self { filter: p.filter.min(kinds.len().saturating_sub(1)), kinds, name: p.name.clone(), named: p.want == Want::Save, want: Some(p.want == Want::Save), was: (was, a.clone()), kept, boxed: false, seen: None, over: None, show: false, far: Vec::new(), copy: false, choices, answer: None, told: false, tabs, front: true, p }
    }
    /// Donde se empieza: donde diga el programa y, si no, donde se estuvo con el la ultima vez.
    pub fn start(&self, home: PathBuf) -> PathBuf {
        let last = |a: &str| self.kept.carpetas.iter().find(|c| c.0 == a).map(|c| c.1.clone());
        [self.p.folder.clone(), last(&self.p.app)].into_iter().flatten().find(|d| d.is_dir()).unwrap_or(home)
    }
    pub fn title(&self) -> String {
        if !self.p.title.is_empty() {
            return self.p.title.clone();
        }
        match (self.p.want, self.p.dirs) {
            (Want::Save, _) => "Guardar como",
            (Want::Open, false) => "Abrir",
            _ => "Elegir una carpeta",
        }
        .into()
    }
    pub fn size(dir: Option<&Path>) -> [f32; 2] {
        let k = Kept::load(dir);
        [k.ancho.clamp(640.0, 4000.0), k.alto.clamp(420.0, 3000.0)]
    }
    /// Solo se elige una carpeta.
    fn folder(&self) -> bool {
        self.p.dirs || self.p.want == Want::SaveMany
    }
    /// Los servidores solo sirven para abrir, que se puede traer una copia: a otro programa no se le puede dar un sitio en el que guardar.
    pub fn local(&self) -> bool {
        self.folder() || self.p.want != Want::Open
    }
    /// Lo que se enseña en las listas, aparte de las carpetas.
    pub fn only(&self) -> Option<Arc<dyn Fn(&str) -> bool + Send + Sync>> {
        if self.folder() {
            return Some(Arc::new(|_| false));
        }
        let g = self.kinds.get(self.filter)?.globs.clone();
        if g.is_empty() || g.iter().any(|g| *g == ['*']) {
            return None;
        }
        Some(Arc::new(move |n| {
            let n = low(n);
            g.iter().any(|g| fits(g, &n))
        }))
    }
    fn ext(&self) -> Option<&str> {
        self.kinds.get(self.filter)?.ext.as_deref()
    }
    /// El nombre con la extension del tipo elegido, si no lleva ya una de las suyas.
    fn with_ext(&self, n: &str) -> String {
        match (self.kinds.get(self.filter), self.ext()) {
            (Some(k), Some(e)) if self.kept.extension && !k.has(n) => format!("{n}.{e}"),
            _ => n.into(),
        }
    }
    fn rows(&self) -> usize {
        1 + usize::from(!self.kinds.is_empty()) + usize::from(self.shows_ext() || !self.choices.is_empty())
    }
    fn shows_ext(&self) -> bool {
        self.p.want == Want::Save && self.ext().is_some()
    }
    pub fn height(&self) -> f32 {
        // Para guardar hay un boton mas.
        self.rows().max(if self.p.want == Want::Save { 3 } else { 2 }) as f32 * 32.0 + 16.0
    }
}

/// `"uno" "dos"`, o un solo nombre tal cual.
fn split(s: &str) -> Vec<String> {
    let s = s.trim();
    if s.starts_with('"') && s.ends_with('"') && s.len() > 1 {
        return s[1..s.len() - 1].split("\" \"").map(String::from).collect();
    }
    if s.is_empty() { Vec::new() } else { vec![s.into()] }
}

/// Uno que no exista: «foto (1).png».
fn free(dir: &Path, name: &std::ffi::OsStr) -> PathBuf {
    let p = dir.join(name);
    if std::fs::symlink_metadata(&p).is_err() {
        return p;
    }
    let (stem, ext) = (p.file_stem().unwrap_or_default().to_os_string(), p.extension().map(|e| e.to_os_string()));
    (1..)
        .map(|n| {
            let mut s = stem.clone();
            s.push(format!(" ({n})"));
            if let Some(e) = &ext {
                s.push(".");
                s.push(e);
            }
            dir.join(s)
        })
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .unwrap()
}

/// Lo que no pinta nada en este cuadro.
pub fn blocked(a: Action) -> bool {
    use Action::*;
    matches!(a, NewTab | NewWindow | CloseTab | Reopen | Theme | Days | DaysFiles | DaysPhoto | NextTab | PrevTab | PinTab | Split | CloneTab | InTab | InPane | Compare | Dupes | Activity | Shelf | ShelfList | ShelfCopy | ShelfMove | ShelfClear | ShelfBin | ShelfPack | RenameMany | Scripts | Terminal | Licences | Help | Props | Bar | Dolphin | MoveTo | CopyTo | LinkHere | LinkDesk | DiskProps)
}
/// Los elementos del menu contextual que tampoco.
const NOT: [&str; 15] = ["mover_a", "copiar_a", "acceso", "pestana", "otro_panel", "sistema", "ejecutar", "terminal", "bandeja", "bloque", "dos_paneles", "comparar", "ajustes", "ensenar", "con"];

impl App {
    pub fn picking(&self) -> bool {
        self.pick.is_some()
    }
    pub fn pick_hides(&self, id: &str) -> bool {
        self.picking() && (NOT.contains(&id) || id.contains(':') || id.starts_with("ark_"))
    }
    /// Los sitios de la red, que solo valen para abrir.
    pub fn pick_local(&self) -> bool {
        self.pick.as_ref().is_some_and(Picker::local)
    }
    /// Las pestañas de la ventana normal, y el titulo que les toca.
    pub fn pick_tabs(&self) -> (&'static str, &[Spot]) {
        match &self.pick {
            Some(p) => (if p.tabs.1 { "Pestañas" } else { "Últimas pestañas" }, &p.tabs.0),
            None => ("", &[]),
        }
    }
    /// Al volver de la ventana normal, puede haber otras.
    fn pick_tabs_again(&mut self) {
        let on = self.ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let Some(p) = &mut self.pick else { return };
        if on && !std::mem::replace(&mut p.front, on) {
            p.tabs = (open_tabs(&self.cfg.session(), p.local()), platform::one::alive(self.cfg.dir.as_deref()));
        }
        p.front = on;
    }
    /// A la carpeta que se tiene delante en la ventana normal; otra vez, a la siguiente.
    pub fn pick_jump(&mut self) {
        let here = self.tab().dir().to_path_buf();
        let side = self.focus;
        let Some(p) = &self.pick else { return };
        let v = &p.tabs.0;
        let next = v.iter().position(|t| t.1 == here).map_or(0, |i| (i + 1) % v.len());
        match v.get(next) {
            None => self.note("No hay pestañas de DOCFiles que valgan aquí"),
            Some(t) if t.1 == here => self.note("Ya estás en la única pestaña de DOCFiles"),
            Some(t) => {
                let s = format!("{} ({} de {})", t.0, next + 1, v.len());
                self.cmds.push(Cmd::Go(side, t.1.clone()));
                self.note(s);
            }
        }
    }
    pub fn pick_height(&self) -> f32 {
        self.pick.as_ref().map_or(0.0, Picker::height)
    }

    /// Lo que se escribe en el nombre se queda en el cuadro de texto; lo demas son atajos.
    pub fn pick_events(&mut self, raw: &mut egui::RawInput) -> bool {
        if !self.pick.as_ref().is_some_and(|p| p.named) || self.menu.is_some() || self.tune.is_some() || self.settings.is_some() || self.confirm.is_some() || self.quick {
            return false;
        }
        let mut out = Vec::new();
        for e in std::mem::take(&mut raw.events) {
            let mine = match &e {
                egui::Event::Key { key, modifiers: m, .. } => {
                    use Key::*;
                    let bare = !m.ctrl && !m.alt && !m.command;
                    if bare {
                        matches!(key, Enter | Escape | Tab | ArrowDown | ArrowUp | PageDown | PageUp) || key.name().len() > 1 && key.name().starts_with('F') && key.name()[1..].parse::<u8>().is_ok()
                    } else {
                        !(m.ctrl && !m.alt && matches!(key, A | C | X | V | Z | ArrowLeft | ArrowRight | Backspace | Delete | Home | End))
                    }
                }
                _ => false,
            };
            if let (true, egui::Event::Key { key, modifiers, pressed, .. }) = (mine, &e) {
                if *pressed {
                    self.press(*modifiers, *key);
                }
                continue;
            }
            out.push(e);
        }
        raw.events = out;
        true
    }

    /// Las teclas propias del cuadro. Devuelve si la tecla ya esta atendida.
    pub fn pick_key(&mut self, m: Modifiers, k: Key) -> bool {
        let filtered = !self.tab().col().filter.is_empty() || self.typing() || self.eye().picked() || self.quick || self.diagnostics || self.drag.is_some();
        let other = self.cfg.action(m, k) == Some(Action::OtherPane);
        let Some(p) = &mut self.pick else { return false };
        if p.over.is_some() {
            match k {
                Key::Enter => {
                    let f = p.over.take().unwrap();
                    self.pick_done(vec![f]);
                }
                Key::Escape => (p.over, p.want) = (None, Some(true)),
                _ => {}
            }
            return true;
        }
        let ctrl = m.ctrl || m.command;
        match k {
            // Para guardar, Ctrl+Intro ademas lo enseña.
            Key::Enter if ctrl => self.pick_accept_as(true),
            Key::Enter if p.named => self.pick_accept_as(false),
            Key::Escape if p.named || !filtered => self.pick_close(),
            Key::Tab if p.named || other => p.want = Some(!p.named),
            _ if other => p.want = Some(!p.named),
            // De un tipo de archivo a otro, sin soltar el teclado.
            Key::ArrowDown | Key::ArrowUp if ctrl && !m.alt && p.kinds.len() > 1 => {
                let n = p.kinds.len();
                let to = (p.filter + if k == Key::ArrowDown { 1 } else { n - 1 }) % n;
                self.pick_filter(to);
            }
            Key::ArrowDown | Key::ArrowUp | Key::PageDown | Key::PageUp if p.named => {
                p.want = Some(false);
                return false;
            }
            Key::Enter => {
                // En la lista: una carpeta se abre, y un archivo es el elegido.
                let c = self.tab().col();
                if c.cursor.filter(|i| c.sel.contains(i)).and_then(|i| c.entries.get(i)).is_some_and(|e| e.dir) {
                    return false;
                }
                self.pick_accept_as(false);
            }
            _ => return false,
        }
        true
    }

    fn pick_filter(&mut self, to: usize) {
        let Some(p) = &mut self.pick else { return };
        let old = p.ext().map(String::from);
        p.filter = to;
        // El nombre cambia de extension con el tipo.
        if let (true, Some(new), Want::Save) = (p.kept.extension, p.ext().map(String::from), p.p.want) {
            if let Some(stem) = old.and_then(|o| p.name.to_lowercase().ends_with(&format!(".{o}")).then(|| p.name[..p.name.len() - o.len() - 1].to_string())) {
                p.name = format!("{stem}.{new}");
            }
        }
        self.loader.only = p.only();
        self.reload_all();
    }

    pub fn pick_close(&mut self) {
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// El archivo sobre el que se ha pulsado dos veces, o el que se ha encontrado buscando.
    pub fn pick_file(&mut self, f: PathBuf) {
        let Some(p) = &mut self.pick else { return };
        match p.p.want {
            Want::Open if !p.p.dirs => self.pick_take(vec![f]),
            Want::Save => {
                p.show = false;
                p.name = name_of(&f);
                self.pick_save(f);
            }
            _ => {}
        }
    }

    fn pick_accept_as(&mut self, show: bool) {
        if let Some(p) = &mut self.pick {
            p.show = show && p.p.want == Want::Save;
        }
        self.pick_accept();
    }

    /// El boton de abrir o de guardar.
    fn pick_accept(&mut self) {
        let dir = self.tab().dir().to_path_buf();
        let sel = self.tab().col().selected();
        let Some(p) = &self.pick else { return };
        if p.folder() {
            let named: Vec<PathBuf> = if p.p.dirs { split(&p.name).iter().map(|n| resolve(&dir, n)).collect() } else { Vec::new() };
            let v = if p.named && !named.is_empty() { named } else if sel.is_empty() { vec![dir] } else { sel };
            let v = if p.p.many { v } else { v[..1].to_vec() };
            if let Some(b) = v.iter().find(|d| !d.is_dir()) {
                let b = format!("No existe la carpeta «{}»", name_of(b));
                return self.note(b);
            }
            if v.iter().any(|d| core_remote::is_remote(d)) {
                return self.note("Los demás programas no pueden usar una carpeta de un servidor ni de un teléfono");
            }
            let v = if p.p.want == Want::SaveMany { p.p.files.iter().map(|f| free(&v[0], f)).collect() } else { v };
            return self.pick_done(v);
        }
        let v: Vec<PathBuf> = split(&p.name).iter().map(|n| resolve(&dir, n)).collect();
        let Some(first) = v.first().cloned() else { return self.note(if p.p.want == Want::Save { "Falta el nombre" } else { "No hay ningún archivo elegido" }) };
        // Una carpeta escrita en el nombre es para ir a ella.
        if v.len() == 1 && !core_remote::is_remote(&first) && first.is_dir() {
            if let Some(p) = &mut self.pick {
                p.name = if p.p.want == Want::Save { p.p.name.clone() } else { String::new() };
            }
            return self.cmds.push(Cmd::Go(0, first));
        }
        if self.pick.as_ref().unwrap().p.want == Want::Save { self.pick_save(first) } else { self.pick_take(v) }
    }

    /// Abre eso, que puede haber que traerlo de un servidor.
    fn pick_take(&mut self, v: Vec<PathBuf>) {
        let Some(p) = &mut self.pick else { return };
        let v = if p.p.many { v } else { v[..1].to_vec() };
        if let Some(b) = v.iter().find(|f| !core_remote::is_remote(f) && !f.is_file()) {
            let b = if b.is_dir() { format!("«{}» es una carpeta", name_of(b)) } else { format!("No existe «{}»", name_of(b)) };
            return self.note(b);
        }
        p.far = v.iter().map(|f| (f.clone(), (!core_remote::is_remote(f)).then(|| f.clone()))).collect();
        let far: Vec<PathBuf> = p.far.iter().filter(|f| f.1.is_none()).map(|f| f.0.clone()).collect();
        if far.is_empty() {
            return self.pick_done(v);
        }
        self.note("Trayendo una copia…");
        far.into_iter().for_each(|f| self.queue.add(Task::Fetch(f)));
    }
    /// Ha llegado la copia de un servidor. Devuelve si era para esto.
    pub fn pick_got(&mut self, local: &Path, far: &Path) -> bool {
        let Some(p) = &mut self.pick else { return false };
        let Some(f) = p.far.iter_mut().find(|f| f.0 == far) else { return false };
        f.1 = Some(local.into());
        p.copy = true;
        if p.far.iter().all(|f| f.1.is_some()) {
            let v = std::mem::take(&mut p.far).into_iter().filter_map(|f| f.1).collect();
            self.pick_done(v);
        }
        true
    }

    fn pick_save(&mut self, f: PathBuf) {
        let Some(p) = &mut self.pick else { return };
        if core_remote::is_remote(&f) {
            return self.note("Los demás programas no pueden guardar en un servidor ni en un teléfono: guárdalo aquí y cópialo después");
        }
        let Some(n) = f.file_name().map(|n| n.to_string_lossy().into_owned()) else { return self.note("Ese nombre no vale") };
        let ext = p.with_ext(&n);
        // Sin tocar el nombre si ya esta bien: puede llevar signos que no son texto.
        let f = if ext == n { f } else { f.with_file_name(ext) };
        let up = f.parent().unwrap_or(Path::new("/"));
        if !up.is_dir() {
            let t = format!("No existe la carpeta {}", up.display());
            return self.note(t);
        }
        if f.is_dir() {
            return self.note("Ya hay una carpeta con ese nombre");
        }
        let there = std::fs::symlink_metadata(&f).is_ok();
        if !platform::portal::can_write(if there { &f } else { up }) {
            return self.note(if there { format!("No tienes permiso para cambiar «{}»", name_of(&f)) } else { format!("No tienes permiso para guardar en «{}»", name_of(up)) });
        }
        if there {
            (p.over, p.want) = (Some(f), Some(false));
        } else {
            self.pick_done(vec![f]);
        }
    }

    fn pick_done(&mut self, paths: Vec<PathBuf>) {
        let Some(p) = &mut self.pick else { return };
        p.answer = Some(Picked { filter: (!p.kinds.is_empty()).then_some(p.filter), choices: p.choices.clone(), paths });
        self.pick_close();
    }

    /// Al cerrarse: contesta al que lo pidio y apunta como se ha quedado.
    pub fn pick_end(&mut self) {
        let dir = self.tab().dir().to_path_buf();
        let v = self.loader.view;
        let mode = self.tab().mode;
        let r = self.ctx.input(|i| i.viewport().inner_rect);
        let zoom = self.ctx.zoom_factor();
        let Some(p) = &mut self.pick else { return };
        if std::mem::replace(&mut p.told, true) {
            return;
        }
        platform::portal::say(p.answer.as_ref());
        if let Some(f) = p.answer.as_ref().filter(|_| p.show).and_then(|a| a.paths.first()) {
            show_saved(self.cfg.dir.as_deref(), f);
        }
        let at = p.answer.as_ref().and_then(|a| a.paths.first()).filter(|_| !p.folder()).and_then(|f| f.parent()).map_or(dir, Path::to_path_buf);
        let k = &mut p.kept;
        if let Some(r) = r {
            (k.ancho, k.alto) = ((r.width() * zoom).round(), (r.height() * zoom).round());
        }
        k.vista = Some(mode);
        k.orden = crate::config::order_name(v.by).into();
        (k.descendente, k.ocultos) = (v.desc, v.hidden);
        (k.vista_previa, k.barra_lateral) = (self.prefs.vista_previa_lado, self.prefs.barra_lateral);
        if p.answer.is_some() && !p.copy && !core_remote::is_remote(&at) {
            k.carpetas.retain(|c| c.0 != p.p.app);
            k.carpetas.insert(0, (p.p.app.clone(), at));
            k.carpetas.truncate(100);
        }
        k.save(self.cfg.dir.as_deref());
        // Lo cambiado en los ajustes, que son los de siempre. Se lee otra vez lo que haya: la ventana normal puede estar abierta.
        let mut now = self.prefs.clone();
        let open = &p.was.1;
        (now.vista, now.vista_previa_lado, now.barra_lateral, now.barra_botones) = (open.vista, open.vista_previa_lado, open.barra_lateral, open.barra_botones);
        if now != *open {
            let was = self.cfg.session();
            let mut s = was.clone();
            let own = &p.was.0.ajustes;
            (now.vista, now.vista_previa_lado, now.barra_lateral, now.barra_botones) = (own.vista, own.vista_previa_lado, own.barra_lateral, own.barra_botones);
            s.ajustes = now;
            let _ = self.cfg.save_session(&was, &s, true);
        }
    }

    /// El panel de abajo.
    pub fn pick_panel(&mut self, ui: &mut egui::Ui, r: Rect, boxed: bool) {
        self.pick_tabs_again();
        let dir = self.tab().dir().to_path_buf();
        let c = self.tab().col();
        let sel = c.selected();
        // Con todo elegido, las carpetas no cuentan.
        let picks: Vec<String> = c.sel.iter().filter_map(|i| c.entries.get(*i)).filter(|e| !e.dir).map(|e| e.name.to_string_lossy().into_owned()).collect();
        let accent = self.cfg.accent;
        let Some(p) = &mut self.pick else { return };
        // El nombre sigue a lo que se elige en la lista.
        let folder = p.folder();
        let now = (dir.clone(), sel);
        if p.seen.as_ref() != Some(&now) {
            let first = p.seen.is_none();
            let v = &now.1;
            if p.p.dirs {
                p.name = match &v[..] {
                    [] => String::new(),
                    [one] => name_of(one),
                    v => v.iter().map(|f| format!("\"{}\"", name_of(f))).collect::<Vec<_>>().join(" "),
                };
            } else if !folder && !first && !picks.is_empty() && !p.named {
                // Con la ruta desde aqui: puede estar en una carpeta desplegada.
                p.name = match &picks[..] {
                    v if p.p.many && v.len() > 1 => v.iter().map(|f| format!("\"{f}\"")).collect::<Vec<_>>().join(" "),
                    v => v[0].clone(),
                };
            } else if !folder && !first && p.p.want == Want::Open && !p.named {
                p.name.clear();
            }
            p.seen = Some(now);
        }
        if boxed {
            p.boxed = true;
        } else if std::mem::take(&mut p.boxed) && p.want.is_none() && p.over.is_none() {
            // Al cerrarse lo que hubiera encima, para guardar se sigue por el nombre.
            p.want = Some(p.p.want == Want::Save);
        }
        ui.painter().rect_filled(r, 0.0, *BG2);
        ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, *LINE));
        ui.interact(r, ui.scope_id().with("elegir fondo"), Sense::click_and_drag());
        let (mut go, mut close, mut filter) = (false, false, None);
        if let Some(f) = &p.over {
            let dir = f.parent().map_or(String::new(), |d| format!("Ya está en {}.", d.display()));
            let n = crate::panels::modal(ui.ctx(), ui.ctx().content_rect(), "reemplazar", false, "¿Reemplazar el que ya existe?", &[name_of(f)], &dir, &["No (Esc)", "Reemplazar (Intro)"]);
            let no = n == Some(0);
            go = n == Some(1);
            if go {
                let f = p.over.take().unwrap();
                self.pick_done(vec![f]);
            } else if no {
                (p.over, p.want) = (None, Some(true));
            }
            return;
        }
        let ok = match (p.p.accept.as_str(), p.p.want) {
            ("", Want::Save | Want::SaveMany) => "Guardar",
            ("", Want::Open) if !folder => "Abrir",
            ("", _) => "Elegir",
            (a, _) => a,
        }
        .to_string();
        const LEFT: f32 = 76.0;
        const BUTTON: f32 = 136.0;
        let row = |i: usize| Rect::from_min_size(pos2(r.left() + 14.0, r.top() + 9.0 + i as f32 * 32.0), vec2(r.width() - 28.0, 28.0));
        let label = |ui: &egui::Ui, i: usize, t: &str| {
            ui.painter().text(row(i).left_center(), Align2::LEFT_CENTER, t, sans(12.5), *DIM);
        };
        let field = |i: usize| Rect::from_min_max(row(i).min + vec2(LEFT, 0.0), row(i).max - vec2(BUTTON + 10.0, 0.0));
        let mut named = false;
        if p.p.want == Want::SaveMany {
            label(ui, 0, "Archivos");
            let names = p.p.files.iter().map(|f| f.to_string_lossy()).collect::<Vec<_>>().join(", ");
            line(ui.painter(), field(0).left_center(), &names, sans(13.0), *TEXT, field(0).width());
        } else {
            label(ui, 0, if folder { "Carpeta" } else { "Nombre" });
            let id = egui::Id::unique("elegir nombre");
            let hint = if folder { format!("{} (en la que estás)", name_of(&dir)) } else { String::new() };
            let t = ui.put(field(0), TextEdit::singleline(&mut p.name).id(id).font(sans(13.0)).hint_text(hint).align(egui::Align2::LEFT_CENTER).margin(egui::Margin::symmetric(7, 5)));
            match p.want.take_if(|_| !boxed) {
                Some(true) => {
                    t.request_focus();
                    // Lo que se suele cambiar: el nombre sin la extension.
                    let n = p.name.chars().count();
                    let stem = p.name.rfind('.').filter(|i| *i > 0).map_or(n, |i| p.name[..i].chars().count());
                    let mut st = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(stem))));
                    st.store(ui.ctx(), id);
                    named = true;
                }
                Some(false) => t.surrender_focus(),
                None => named = t.has_focus(),
            }
        }
        p.named = named && !boxed;
        let button = |ui: &mut egui::Ui, i: usize, t: &str, main: bool| {
            let b = Rect::from_min_size(pos2(row(i).right() - BUTTON, row(i).top()), vec2(BUTTON, 28.0));
            let mut w = egui::Button::new(RichText::new(t).size(13.0));
            if main {
                w = w.fill(accent.gamma_multiply(0.6));
            }
            ui.put(b, w)
        };
        let saving = p.p.want == Want::Save;
        go |= button(ui, 0, &ok, true).on_hover_text(if saving { "Intro en el nombre" } else { "Intro en el nombre, o Ctrl+Intro en cualquier sitio" }).clicked();
        let show = saving && button(ui, 1, "Guardar y mostrar", false).on_hover_text("Ctrl+Intro: guarda y abre su carpeta en DOCFiles").clicked();
        close |= button(ui, if saving { 2 } else { 1 }, "Cancelar", false).on_hover_text("Esc").clicked();
        let mut i = 1;
        if !p.kinds.is_empty() {
            label(ui, i, "Tipo");
            let w = field(i);
            ui.scope_builder(UiBuilder::new().max_rect(w), |ui| {
                ui.spacing_mut().interact_size.y = 28.0;
                egui::ComboBox::from_id_salt("elegir tipo").width(w.width()).truncate().selected_text(p.kinds[p.filter].title()).show_ui(ui, |ui| {
                    for (n, k) in p.kinds.iter().enumerate() {
                        if ui.selectable_label(n == p.filter, k.title()).clicked() {
                            filter = Some(n);
                        }
                    }
                }).response.on_hover_text("Ctrl+↑ y Ctrl+↓: cambiar de tipo");
            });
            i += 1;
        }
        if p.shows_ext() || !p.choices.is_empty() {
            ui.scope_builder(UiBuilder::new().max_rect(field(i)), |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(e) = p.ext().filter(|_| p.p.want == Want::Save).map(String::from) {
                        ui.checkbox(&mut p.kept.extension, format!("Poner la extensión (.{e})"));
                        ui.add_space(12.0);
                    }
                    for (c, v) in p.p.choices.iter().zip(&mut p.choices) {
                        if c.options.is_empty() {
                            let mut on = v.1 == "true";
                            if ui.checkbox(&mut on, &c.label).changed() {
                                v.1 = on.to_string();
                            }
                        } else {
                            ui.label(RichText::new(&c.label).size(12.5).color(*DIM));
                            let now = c.options.iter().find(|o| o.0 == v.1).map_or("", |o| o.1.as_str());
                            egui::ComboBox::from_id_salt(&c.id).selected_text(now).show_ui(ui, |ui| {
                                for o in &c.options {
                                    ui.selectable_value(&mut v.1, o.0.clone(), &o.1);
                                }
                            });
                        }
                        ui.add_space(12.0);
                    }
                });
            });
        }
        if let Some(f) = filter {
            self.pick_filter(f);
        }
        if go || show {
            // Con el raton vale lo que ponga el nombre, este donde este el teclado.
            self.pick_accept_as(show);
        } else if close {
            self.pick_close();
        }
    }
}

/// A la ventana que haya; si no hay ninguna, se abre una. Lo guardado aun puede tardar en aparecer.
fn show_saved(dir: Option<&Path>, f: &Path) {
    let call = platform::one::Call { open: Vec::new(), show: vec![f.to_path_buf()], token: String::new() };
    if platform::one::send(dir, &call).is_ok() {
        return;
    }
    // Este es una copia: se abre el de verdad, que sabe donde esta lo suyo.
    let own = platform::portal::program(dir);
    let Some(exe) = own.clone().or_else(|| platform::update::exe().ok()) else { return };
    let mut c = std::process::Command::new(exe);
    if own.is_some() {
        c.env_remove(platform::portal::CONFIG);
    }
    // Sin la salida de este cuadro: por ella va la contestacion.
    c.arg(crate::start::SHOW).arg(f).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let _ = platform::window(&mut c);
}

fn resolve(dir: &Path, n: &str) -> PathBuf {
    if let Some((p, _)) = core_remote::clean(n) {
        return p;
    }
    let p = match platform::dnd::parse_uris(n.as_bytes()).0.pop() {
        Some(p) => p,
        None => match Path::new(n).strip_prefix("~") {
            Ok(r) => std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(r),
            _ => n.into(),
        },
    };
    if p.is_absolute() { p } else { crate::tab::join(dir, p.as_os_str()) }
}

/// La unica pestaña del cuadro.
pub fn tab(p: &Picker, home: PathBuf, l: &mut Loader) -> Tab {
    l.views = Views { normal: l.views.normal, seen: Vec::new() };
    l.only = p.only();
    Tab::open(&p.start(home), l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comodines() {
        let f = |g: &str, n: &str| fits(&low(g), &low(n));
        assert!(f("*.png", "Foto.PNG") && f("*", "x") && f("*.[pP][nN][gG]", "a.png") && f("a?c*", "abcd") && f("[a-c]*", "bz") && f("[!a]*", "b"));
        assert!(!f("*.png", "png") && !f("*.png", "a.png.txt") && !f("[!a]*", "a") && !f("?", ""));
        assert_eq!(ext_of(&low("*.[pP][nN][gG]")).as_deref(), Some("png"));
        assert_eq!(ext_of(&low("*.tar.gz")).as_deref(), Some("tar.gz"));
        assert_eq!((ext_of(&low("*")), ext_of(&low("*.p?g"))), (None, None));
    }

    fn picker(filters: &[(&str, &str)]) -> Picker {
        let p = Pick { want: Want::Save, filters: filters.iter().map(|(n, g)| (n.to_string(), g.split(' ').map(|g| (false, g.to_string())).collect())).collect(), ..Pick::default() };
        Picker::new(p, None, &mut Session::default())
    }

    #[test]
    fn las_pestañas_de_la_ventana() {
        use crate::config::{PaneSession, TabSession};
        let pane = |activa, v: &[&str]| PaneSession { activa, pestanas: v.iter().map(|c| TabSession { carpeta: c.into(), ..TabSession::default() }).collect() };
        let mut s = Session { paneles: vec![pane(1, &["/a", "/b/2026", "smb://nas/x"]), pane(0, &["/c/2026", "/a", "/d"])], foco: 1, ..Session::default() };
        let is = |s: &Session, local| open_tabs(s, local).into_iter().map(|t| (t.0, t.2)).collect::<Vec<_>>();
        let t = |n: &str, f| (n.to_string(), f);
        assert_eq!(is(&s, true), [t("2026 (c)", true), t("2026 (b)", false), t("a", false), t("d", false)]);
        assert_eq!(is(&s, false).len(), 5);
        // La que se tiene delante es la de un servidor, que no vale: ninguna va marcada.
        (s.foco, s.paneles[0].activa) = (0, 2);
        assert_eq!(is(&s, true)[0], t("2026 (c)", false));
        // Un foco de cuando habia dos paneles.
        s.paneles.truncate(1);
        s.foco = 1;
        assert_eq!(is(&s, true), [t("a", false), t("2026", false)]);
        assert!(is(&Session::default(), true).is_empty());
    }
    #[test]
    fn la_extension() {
        let mut p = picker(&[("Fotos", "*.jpeg *.jpg"), ("Todo", "*")]);
        assert_eq!((p.with_ext("a").as_str(), p.with_ext("a.JPEG").as_str(), p.with_ext("a.png").as_str()), ("a.jpg", "a.JPEG", "a.png.jpg"));
        p.kept.extension = false;
        assert_eq!(p.with_ext("a"), "a");
        (p.kept.extension, p.filter) = (true, 1);
        assert_eq!(p.with_ext("a"), "a");
        assert!(p.only().is_none());
        p.filter = 0;
        let only = p.only().unwrap();
        assert!(only("x.jpg") && !only("x.txt"));
    }

    #[test]
    fn nombres_escritos() {
        assert_eq!(split("a b.txt"), ["a b.txt"]);
        assert_eq!(split("\"a b.txt\" \"c\""), ["a b.txt", "c"]);
        assert!(split("  ").is_empty());
        assert_eq!(resolve(Path::new("/x"), "y/z"), Path::new("/x/y/z"));
        assert_eq!(resolve(Path::new("/x"), "/y"), Path::new("/y"));
        assert_eq!(resolve(Path::new("/x"), "file:///a%20b"), Path::new("/a b"));
        let d = std::env::temp_dir().join(format!("libre-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for want in ["a.png", "a (1).png", "a (2).png"] {
            let f = free(&d, "a.png".as_ref());
            assert_eq!(f, d.join(want));
            std::fs::write(f, "").unwrap();
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
