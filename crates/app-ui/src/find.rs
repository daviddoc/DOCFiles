//! Un cuadro para tres cosas: saltar a lo frecuente, buscar en subcarpetas y dar ordenes por su nombre.

use std::ops::Range;
use std::path::PathBuf;

use core_search::{folders, fuzzy, Results, Search};
use core_vfs::plain;
use egui::scroll_area::ScrollSource;
use egui::{self, pos2, vec2, Align2, FontId, Key, Modifiers, Rect, ScrollArea, Sense, Stroke, StrokeKind, UiBuilder};

use crate::app::{plural, view_act, App, Cmd};
use crate::config::{Action, ACTIONS};
use crate::icons::Icon;
use crate::preview::Look;
use crate::tab::name_of;
use crate::view::{icon, line, sans, BG, BG2, DIM, HOVER, LINE, TEXT};

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Jump,
    Search,
    Commands,
    /// Elegir donde se va a buscar.
    Places,
    /// Elegir a donde mover o copiar.
    Dest,
}

pub enum Item {
    /// `fact`: lo que ocupa o cuando cambio, si se ha buscado por ello.
    Path { path: PathBuf, dir: bool, fact: String },
    /// Un sitio de la barra lateral. Con `disk`, una particion sin montar.
    Place { path: PathBuf, name: String, icon: Icon, section: &'static str, disk: String },
    Do { act: Order, text: String, key: String },
}

#[derive(Clone, Copy)]
pub enum Order {
    Act(Action),
    Script(usize),
    /// Su puesto entre los discos.
    Disk(usize, crate::app::Disk),
    /// Un ajuste: se cambia aqui mismo, o se abre su cuadro.
    Set(crate::settings::Set),
}

pub struct Finder {
    pub mode: Mode,
    pub text: String,
    /// Se busca en un sitio elegido antes, que se llama asi.
    place: Option<String>,
    /// Lo que se va leyendo del sitio señalado, por si es el que se elige, y desde cuando lo esta.
    ahead: Option<Search>,
    still: (PathBuf, std::time::Instant),
    items: Vec<Item>,
    /// Con que texto se hizo `items`.
    pub made: Option<String>,
    pub sel: usize,
    /// El usuario ha movido la seleccion: hay que respetarla cuando lleguen mas resultados.
    moved: bool,
    reveal: bool,
    fresh: bool,
    pub keys: Vec<(Modifiers, Key)>,
    /// Lo que se va a llevar, y como.
    pub send: Option<(core_ops::Kind, Vec<PathBuf>)>,
    /// Las carpetas de la ruta que se esta escribiendo.
    pub inside: crate::send::Inside,
    /// Se pulso Intro (con Ctrl o sin el) antes de tener la respuesta a lo escrito.
    enter: Option<bool>,
    search: Option<Search>,
    /// Algo ha cambiado en el disco y se esta volviendo a leer: hasta que acabe se deja lo que habia.
    stale: bool,
    /// Desde cuando se lee el arbol, hasta que se anota en el registro lo que ha tardado.
    since: Option<std::time::Instant>,
    /// Lo que se acaba de hacer con lo elegido, en lugar de la ayuda.
    pub said: Option<String>,
    /// El teclado esta en la lista, no en el texto: el espacio ya no escribe.
    pub list: bool,
    /// Lo ultimo recibido, sin la lista.
    state: Results,
}

const ROW: f32 = 26.0;
const ROWS: usize = 12;

impl Finder {
    /// La lista responde a lo que hay escrito.
    fn answered(&self) -> bool {
        self.made.as_deref().map(str::trim) == Some(self.text.trim())
    }
    /// Lo que sale para lo escrito, con lo primero señalado.
    pub fn filled(&mut self, items: Vec<Item>, text: String) {
        (self.items, self.made) = (items, Some(text));
        (self.sel, self.reveal, self.moved) = (0, true, false);
    }
}

impl App {
    pub fn find(&mut self, mode: Mode) {
        // El mismo atajo otra vez, cierra.
        if self.finder.as_ref().is_some_and(|f| f.mode == mode) {
            self.finder = None;
            return;
        }
        let text = self.finder.take().map_or(String::new(), |f| f.text);
        // Elegir otro sitio empieza de cero.
        let text = if mode == Mode::Places { String::new() } else { text };
        if mode == Mode::Commands {
            self.look_system();
        }
        let search = (mode == Mode::Search).then(|| self.search(self.layout_dir()));
        self.edit = None;
        self.input = None;
        self.quick = false;
        self.finder = Some(Finder { mode, text, place: None, ahead: None, still: (PathBuf::new(), std::time::Instant::now()), items: Vec::new(), made: None, sel: 0, moved: false, reveal: false, fresh: true, keys: Vec::new(), send: None, inside: Default::default(), enter: None, search, stale: false, since: Some(std::time::Instant::now()), said: None, list: false, state: Results::default() });
    }

    fn layout_dir(&self) -> PathBuf {
        let g = self.layout.groups();
        let g = g[self.focus.min(g.len() - 1)];
        g.tabs[g.active].dir().to_path_buf()
    }

    fn search(&self, dir: PathBuf) -> Search {
        let ctx = self.ctx.clone();
        Search::new(&dir, self.loader.view.hidden, self.found_dirs_first, move || ctx.request_repaint())
    }

    /// Buscar en un sitio que no es donde se esta.
    pub fn find_in(&mut self, dir: PathBuf, name: String) {
        let ahead = self.finder.take().and_then(|f| f.ahead).filter(|s| s.root() == dir);
        self.find(Mode::Search);
        let s = ahead.unwrap_or_else(|| self.search(dir));
        if let Some(f) = &mut self.finder {
            (f.search, f.place, f.text) = (Some(s), Some(name), String::new());
        }
    }

    /// Los sitios de la barra lateral que casan con lo escrito, los mas usados delante, y despues las carpetas frecuentes.
    pub fn places(&self, text: &str) -> Vec<Item> {
        // Aqui todo son carpetas: la barra sobra.
        let q = plain(folders(text).1);
        let mut v: Vec<(i32, usize, Item)> = Vec::new();
        let used: Vec<PathBuf> = self.frequent.find("", &[]).into_iter().filter(|v| v.dir).map(|v| v.path).collect();
        for (id, section) in std::iter::once((crate::side::TABS, self.pick_tabs().0)).chain(crate::side::SECTIONS).filter(|s| s.0 != "recientes") {
            for e in self.entries(id) {
                if crate::side::is_trash(&e.path) {
                    continue;
                }
                let Some(score) = fuzzy(&q, &plain(&e.name)) else { continue };
                // Las pestañas, delante de lo que casa igual, y en su orden.
                let rank = if id == crate::side::TABS { 0 } else { 1 + used.iter().position(|u| *u == e.path).unwrap_or(usize::MAX - 1) };
                // Al mismo sitio por dos caminos, el primero.
                if !e.path.as_os_str().is_empty() && v.iter().any(|x| matches!(&x.2, Item::Place { path, .. } if *path == e.path)) {
                    continue;
                }
                let disk = if e.path.as_os_str().is_empty() { e.disk.0 } else { String::new() };
                v.push((-score, rank, Item::Place { path: e.path, name: e.name, icon: e.icon, section, disk }));
            }
        }
        v.sort_by_key(|x| (x.0, x.1));
        let mut out: Vec<Item> = v.into_iter().map(|x| x.2).collect();
        let more: Vec<Item> = self.frequent.find(text, &[]).into_iter().filter(|v| v.dir && !out.iter().any(|i| matches!(i, Item::Place { path, .. } if *path == v.path))).take(30).map(|v| Item::Path { path: v.path, dir: true, fact: String::new() }).collect();
        out.extend(more);
        out
    }

    /// Lo elegido en el buscador, si la lista responde a lo escrito.
    pub fn found(&self) -> Option<(PathBuf, bool)> {
        let f = self.finder.as_ref().filter(|f| f.answered())?;
        if let Item::Path { path, dir, .. } = f.items.get(f.sel)? { Some((path.clone(), *dir)) } else { None }
    }

    /// Lo que hay que enseñar, si se esta enseñando.
    pub fn found_look(&self) -> Option<PathBuf> {
        let f = self.finder.as_ref().filter(|f| self.preview && !matches!(f.mode, Mode::Commands | Mode::Places | Mode::Dest))?;
        if let Item::Path { path, .. } = f.items.get(f.sel)? { Some(path.clone()) } else { None }
    }

    /// La carpeta elegida o, si es un archivo, la suya.
    pub fn found_dir(&self) -> Option<PathBuf> {
        let (p, dir) = self.found()?;
        if dir { Some(p) } else { core_vfs::up(&p) }
    }

    pub fn search_again(&mut self) {
        std::iter::once(&mut self.look).chain(&mut self.looks).for_each(Look::again);
        let (hidden, first, ctx) = (self.loader.view.hidden, self.found_dirs_first, self.ctx.clone());
        if let Some(f) = &mut self.finder {
            if f.said.is_some() {
                f.said = Some(self.status.clone());
            }
            if let Some(s) = &f.search {
                f.search = Some(Search::new(s.root(), hidden, first, move || ctx.request_repaint()));
                f.stale = true;
            }
        }
    }

    fn fill_finder(&mut self) {
        let here = self.tab().dir().to_path_buf();
        let picking = self.picking();
        // Los scripts que valen para lo elegido, por si se van a listar las ordenes.
        let mine: Vec<_> = if self.finder.as_ref().is_some_and(|f| f.mode == Mode::Commands && f.made.as_ref() != Some(&f.text)) && !self.scripts.is_empty() {
            let now = self.chosen();
            self.scripts.iter().enumerate().filter(|s| s.1.fits(&now)).map(|(i, s)| (Order::Script(i), s.nombre.clone(), s.key().map(crate::config::shown).unwrap_or_default())).collect()
        } else {
            Vec::new()
        };
        let sets = match &self.finder {
            Some(f) if f.mode == Mode::Commands && f.made.as_ref() != Some(&f.text) => self.set_orders(&plain(&f.text)),
            _ => Vec::new(),
        };
        let Some(f) = &mut self.finder else { return };
        if let Some(s) = &f.search {
            s.query(f.text.trim());
            let r = s.results();
            if !r.busy && r.seen > 0 {
                if let Some(t) = f.since.take() {
                    self.log.push(format!("           búsqueda en {}: {} leídos en {:.1} s", s.root().display(), plural(r.seen, "elemento", "elementos"), t.elapsed().as_secs_f32()));
                }
            }
            // Mientras no haya nada del texto nuevo se deja lo anterior, para que la lista no parpadee.
            if r.query != f.text.trim() || (r.busy && r.hits.is_empty() && !f.items.is_empty() && f.made.as_deref() != Some(&r.query)) {
                return;
            }
            if f.stale {
                if r.busy && f.made.as_deref() == Some(&r.query) {
                    return;
                }
                f.stale = false;
                f.state.found = usize::MAX;
            }
            if f.made.as_deref() == Some(&r.query) && r.found == f.state.found && r.busy == f.state.busy {
                f.state.seen = r.seen;
                return;
            }
            let new = f.made.as_deref() != Some(&r.query);
            let keep = if !new && f.moved { f.items.get(f.sel).and_then(|i| if let Item::Path { path, .. } = i { Some(path.clone()) } else { None }) } else { None };
            f.sel = keep.and_then(|k| r.hits.iter().position(|h| h.path == k)).unwrap_or(0);
            f.moved &= !new;
            f.reveal |= new;
            f.made = Some(r.query.clone());
            let sized = core_search::Facts::split(&r.query).0.sized();
            f.items = r.hits.iter().map(|h| Item::Path { path: h.path.clone(), dir: h.dir, fact: h.facts.map_or(String::new(), |(n, t)| if sized { crate::view::size(n) } else { crate::view::date(t) }) }).collect();
            f.state = Results { hits: Vec::new(), ..r };
            return;
        }
        if f.mode == Mode::Places {
            // Mientras se decide, se va leyendo el sitio señalado. En otros equipos no: cada uno es una conexion.
            if let Some(Item::Place { path, .. }) = f.items.get(f.sel) {
                const STILL: std::time::Duration = std::time::Duration::from_millis(250);
                if f.still.0 != *path {
                    f.still = (path.clone(), std::time::Instant::now());
                    self.ctx.request_repaint_after(STILL);
                } else if f.still.1.elapsed() >= STILL && !path.as_os_str().is_empty() && !core_remote::on_net(path) && f.ahead.as_ref().is_none_or(|s| s.root() != path) {
                    let ctx = self.ctx.clone();
                    f.ahead = Some(Search::new(path, self.loader.view.hidden, self.found_dirs_first, move || ctx.request_repaint()));
                }
            }
        }
        if f.mode == Mode::Dest {
            return self.fill_dest();
        }
        if f.made.as_ref() == Some(&f.text) {
            return;
        }
        if f.mode == Mode::Places {
            let text = f.text.clone();
            let items = self.places(&text);
            let Some(f) = &mut self.finder else { return };
            (f.items, f.made) = (items, Some(text));
            (f.sel, f.reveal, f.moved) = (0, true, false);
            return;
        }
        f.items = if f.mode == Mode::Jump {
            let more: Vec<PathBuf> = self.marks.iter().filter(|m| !crate::side::is_trash(&m.ruta)).map(|m| m.ruta.clone()).chain(self.drives.iter().filter(|d| !d.path.as_os_str().is_empty()).map(|d| d.path.clone())).collect();
            // Donde ya se esta no hace falta saltar.
            self.frequent.find(&f.text, &more).into_iter().filter(|v| v.path != here).take(100).map(|v| Item::Path { path: v.path, dir: v.dir, fact: String::new() }).collect::<Vec<_>>()
        } else {
            let q = plain(&f.text);
            let all = ACTIONS.iter().filter(|a| a.0 != Action::Commands && !(picking && crate::pick::blocked(a.0))).map(|a| (Order::Act(a.0), a.3.to_string(), self.cfg.key_text(a.0)));
            let all = {
                use crate::app::Disk;
                let disks = self.drives.iter().enumerate().filter(|d| !d.1.device.is_empty()).flat_map(|(i, d)| {
                    let on = !d.path.as_os_str().is_empty();
                    let v = [
                        #[cfg(target_os = "linux")]
                        (!on, Disk::Mount, "Montar"),
                        #[cfg(target_os = "linux")]
                        (on && d.path.as_os_str() != "/", Disk::Unmount, "Desmontar"),
                        (d.eject && (on || cfg!(target_os = "linux")), Disk::Eject, "Expulsar"),
                    ];
                    v.into_iter().filter(|x| x.0).map(move |(_, what, t)| (Order::Disk(i, what), format!("{t} «{}»", d.name), String::new()))
                });
                all.chain(disks).chain(mine)
            };
            let mut v: Vec<(i32, Item)> = all.filter_map(|(act, text, key)| Some((fuzzy(&q, &plain(&text))?, Item::Do { act, text, key }))).collect();
            v.extend(sets.into_iter().map(|(s, text, key, n)| (n, Item::Do { act: Order::Set(s), text, key })));
            v.sort_by_key(|x| -x.0);
            v.into_iter().map(|x| x.1).collect()
        };
        if f.mode == Mode::Jump && self.found_dirs_first {
            f.items.sort_by_key(|i| !matches!(i, Item::Path { dir: true, .. }));
        }
        f.made = Some(f.text.clone());
        (f.sel, f.reveal, f.moved) = (0, true, false);
    }

    /// Copiar, cortar y demas con lo elegido, sin cerrar el buscador.
    pub fn found_do(&mut self, a: Action) {
        let Some((p, _)) = self.found() else { return };
        match a {
            Action::Tick => {
                self.note(if self.shelf.contains(&p) { format!("Quitado de la bandeja: «{}»", name_of(&p)) } else { format!("En la bandeja: «{}»", name_of(&p)) });
                self.toggle_mark(vec![p]);
            }
            Action::ToShelf => {
                self.note(format!("En la bandeja: «{}»", name_of(&p)));
                self.to_shelf(vec![p]);
            }
            Action::CopyPath => self.clip_paths(&[p]),
            Action::Props => return self.open_props(vec![p]),
            _ => self.clip_files(vec![p], a == Action::Cut),
        }
        let s = self.status.clone();
        self.finder.as_mut().unwrap().said = Some(s);
    }
    pub fn found_open(&mut self, show: bool) {
        if let Some(i) = self.finder.as_ref().map(|f| f.sel) {
            self.choose(i, show);
        }
    }

    /// Las teclas que no son del cuadro de texto.
    fn finder_key(&mut self, m: Modifiers, k: Key) {
        match self.cfg.action(m, k) {
            Some(Action::Jump) => return self.find(Mode::Jump),
            Some(Action::Search) => return self.find(Mode::Search),
            Some(Action::Commands) => return self.find(Mode::Commands),
            Some(Action::SearchIn) => return self.find(Mode::Places),
            Some(Action::Play) => {
                // Sin la vista previa abierta se abre: es donde se ve y se para.
                if self.preview {
                    self.look.play();
                } else {
                    self.preview = true;
                    self.look.cue();
                }
                return;
            }
            Some(Action::Source) => return self.look.code(),
            Some(Action::Tick) => return self.found_do(Action::Tick),
            Some(Action::Look) => {
                self.preview ^= true;
                return;
            }
            Some(Action::Copy) if self.look.copy() => {
                if let Some(f) = &mut self.finder {
                    f.said = Some("Texto copiado".into());
                }
                return;
            }
            Some(a @ (Action::Copy | Action::Cut | Action::ToShelf | Action::CopyPath | Action::Props)) => return self.found_do(a),
            Some(Action::Menu) => return self.open_menu(None),
            Some(Action::Terminal) => {
                if let Some(d) = self.found_dir() {
                    self.cmds.push(Cmd::Terminal(d));
                }
                return;
            }
            _ => {}
        }
        if let Some(a) = view_act(m, k, false) {
            self.look.act("buscador", a);
            return;
        }
        let Some(f) = &mut self.finder else { return };
        f.enter = None;
        f.said = None;
        // Al pasar a la lista, lo que estuviera marcado en el texto deja de estarlo: Ctrl+C es ya para lo elegido.
        if let Some(mut st) = egui::TextEdit::load_state(&self.ctx, egui::Id::unique("buscar")) {
            let end = egui::text::CCursor::new(f.text.chars().count());
            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
            st.store(&self.ctx, egui::Id::unique("buscar"));
        }
        let last = f.items.len().saturating_sub(1);
        f.sel = match k {
            Key::ArrowDown => (f.sel + 1).min(last),
            // Por encima del primero esta el texto.
            Key::ArrowUp if f.sel == 0 => return if f.list { self.finder_text() },
            Key::ArrowUp => f.sel - 1,
            Key::PageDown => (f.sel + ROWS - 1).min(last),
            Key::PageUp => f.sel.saturating_sub(ROWS - 1),
            Key::Enter => {
                f.enter = Some(m.ctrl || m.command);
                return;
            }
            Key::Escape if self.look.unpick() => return,
            Key::Escape => {
                self.finder = None;
                return;
            }
            // Sin nada escrito, vuelve a elegir donde.
            Key::Backspace => return self.find(Mode::Places),
            Key::Tab if f.mode == Mode::Search && !f.list && !core_search::hints(&f.text).is_empty() => {
                f.text = core_search::complete(&f.text, core_search::hints(&f.text)[0].0);
                self.ctx.data_mut(|d| d.insert_temp(egui::Id::unique("buscar-al-final"), ()));
                return;
            }
            // Entra en la carpeta señalada: se ve lo que tiene y se sigue desde ahi.
            Key::Tab if f.mode == Mode::Dest => {
                if let Some(Item::Place { path, .. } | Item::Path { path, .. }) = f.items.get(f.sel) {
                    f.text = crate::send::typed(path);
                    self.ctx.data_mut(|d| d.insert_temp(egui::Id::unique("buscar-al-final"), ()));
                    self.ctx.request_repaint();
                }
                return;
            }
            Key::Tab if f.list => return self.finder_text(),
            Key::Tab => {
                f.list = !matches!(f.mode, Mode::Commands | Mode::Places | Mode::Dest) && !f.items.is_empty();
                return;
            }
            _ => return,
        };
        (f.moved, f.reveal) = (true, true);
        f.list = !matches!(f.mode, Mode::Commands | Mode::Places | Mode::Dest) && !f.items.is_empty();
    }

    /// De la lista al texto, con todo marcado: lo siguiente que se escriba lo sustituye.
    fn finder_text(&mut self) {
        let Some(f) = &mut self.finder else { return };
        f.list = false;
        let id = egui::Id::unique("buscar");
        let mut st = egui::TextEdit::load_state(&self.ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(f.text.chars().count()))));
        st.store(&self.ctx, id);
        self.ctx.memory_mut(|m| m.request_focus(id));
        // Con esta tecla no cambia nada mas: sin pedirlo, no se veria hasta la siguiente.
        self.ctx.request_repaint();
    }

    /// Si una tecla es de la lista, o cambia de modo, y no del texto que se escribe.
    pub fn finder_wants(&self, m: Modifiers, k: Key, list: bool, empty: bool) -> bool {
        let files = self.finder.as_ref().is_some_and(|f| !matches!(f.mode, Mode::Commands | Mode::Places | Mode::Dest));
        let marked = || egui::TextEdit::load_state(&self.ctx, egui::Id::unique("buscar")).and_then(|s| s.cursor.char_range()).is_some_and(|r| !r.is_empty());
        match self.cfg.action(m, k) {
            // Con texto marcado, copiar y cortar son del texto.
            Some(Action::Copy | Action::Cut) => return files && !marked(),
            Some(Action::ToShelf | Action::CopyPath | Action::Props | Action::Play | Action::Source | Action::Menu | Action::Terminal) => return files,
            // Escribiendo, el espacio separa palabras. En la lista, o sin nada escrito, enseña.
            Some(Action::Look | Action::Tick) => return files && (list || empty || k != Key::Space),
            _ => {}
        }
        // Sin nada que borrar, el retroceso es para volver a elegir donde se busca.
        if k == Key::Backspace && empty && m.is_none() && self.finder.as_ref().is_some_and(|f| f.place.is_some() && f.text.is_empty()) {
            return true;
        }
        if files && self.preview && view_act(m, k, false).is_some() {
            return true;
        }
        matches!(k, Key::ArrowDown | Key::ArrowUp | Key::PageDown | Key::PageUp | Key::Enter | Key::Escape | Key::Tab)
            || matches!(self.cfg.action(m, k), Some(Action::Jump | Action::Search | Action::Commands | Action::SearchIn))
    }

    /// `show`: en lugar de abrirlo, enseñarlo en su carpeta.
    fn choose(&mut self, i: usize, show: bool) {
        let Some(f) = &self.finder else { return };
        // Aun no ha llegado lo del texto escrito: abrir lo de antes seria abrir otra cosa.
        if !f.answered() && !(f.place.is_some() && f.text.trim().is_empty()) {
            return;
        }
        let side = self.focus;
        if f.place.is_some() && f.text.trim().is_empty() {
            // Nada escrito: el sitio mismo.
            let Some(path) = f.search.as_ref().map(|s| s.root().to_path_buf()) else { return };
            self.finder = None;
            return self.cmds.push(Cmd::Visit { side, path, dir: true, show: false });
        }
        let Some(item) = f.items.get(i) else { return };
        if let Item::Do { act: Order::Set(s), .. } = item {
            let s = *s;
            let Some(now) = self.set_flip(s) else {
                self.finder = None;
                return self.cmds.push(Cmd::Setting(s));
            };
            // Sigue abierto: se ve como queda, y otra vez lo deja como estaba.
            if let Some(f) = &mut self.finder {
                f.sel = i;
                if let Some(Item::Do { text, key, .. }) = f.items.get_mut(i) {
                    f.said = Some(format!("{}: {now}   Intro: cambiarlo otra vez   Esc: cerrar", text.rsplit(" › ").next().unwrap_or(text)));
                    *key = now;
                }
            }
            return self.ctx.request_repaint();
        }
        if let Some((kind, files)) = &f.send {
            let (Item::Place { path, .. } | Item::Path { path, .. }) = item else { return };
            let cmd = Cmd::Send(*kind, files.clone(), path.clone());
            self.finder = None;
            return self.cmds.push(cmd);
        }
        let cmd = match item {
            #[cfg(target_os = "linux")]
            Item::Place { disk, .. } if !disk.is_empty() => {
                self.search_there = !show;
                Cmd::Disk(crate::app::Disk::Mount, disk.clone())
            }
            // A una pestaña se va: ya se sabe lo que hay.
            Item::Place { path, name, section, .. } if !show && *section != self.pick_tabs().0 => {
                let (path, name) = (path.clone(), name.clone());
                return self.find_in(path, name);
            }
            Item::Place { path, .. } => Cmd::Visit { side, path: path.clone(), dir: true, show: false },
            Item::Path { path, dir, .. } => Cmd::Visit { side, path: path.clone(), dir: *dir, show },
            Item::Do { act: Order::Act(a), .. } => Cmd::Do(*a),
            Item::Do { act: Order::Script(i), .. } => Cmd::Script(*i, self.chosen().into_iter().map(|x| x.0).collect()),
            Item::Do { act: Order::Set(s), .. } => Cmd::Setting(*s),
            Item::Do { act: Order::Disk(i, what), .. } => match self.drives.get(*i) {
                Some(d) => Cmd::Disk(*what, d.device.clone()),
                None => return,
            },
        };
        self.finder = None;
        self.cmds.push(cmd);
    }

    pub fn finder_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        self.fill_finder();
        let Some(mut f) = self.finder.take() else { return };
        let accent = self.cfg.accent;
        let short = matches!(f.mode, Mode::Commands | Mode::Places | Mode::Dest);
        let show = self.preview && !short;
        let w = (main.width() - 40.0).min(if show { 1080.0 } else { 680.0 });
        let rows = if show { 18 } else { f.items.len().min(ROWS) }.min(((main.height() - 130.0) / ROW) as usize).max(1);
        let r = Rect::from_min_size(pos2((main.center().x - w / 2.0).round(), main.top() + 40.0), vec2(w, 38.0 + rows as f32 * ROW + 27.0));
        let mut chosen = None;
        // Un Intro de antes, que aun espera respuesta.
        let mut waited = f.enter.is_some();
        egui::Area::new(egui::Id::unique("buscador")).order(egui::Order::Foreground).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            let p = ui.painter().clone();
            p.rect_filled(r, 0.0, *BG2);
            p.rect_stroke(r, 0.0, Stroke::new(1.0, accent), StrokeKind::Outside);
            let hint = match (f.mode, &f.search) {
                (Mode::Search, Some(s)) => format!("Buscar en {} y sus subcarpetas", f.place.clone().unwrap_or_else(|| name_of(s.root()))),
                (Mode::Dest, _) => f.send.as_ref().map_or(String::new(), |(k, v)| format!("¿A dónde quieres {} {}?", if *k == core_ops::Kind::Move { "mover" } else { "copiar" }, if let [p] = &v[..] { format!("«{}»", name_of(p)) } else { plural(v.len(), "elemento", "elementos") })),
                (Mode::Places, _) => "¿Dónde quieres buscar?".into(),
                (Mode::Commands, _) => "¿Qué quieres hacer o ajustar?".into(),
                _ => "Ir a una carpeta o abrir un archivo frecuente".into(),
            };
            let tr = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(w - 12.0, 26.0));
            let resp = ui.put(tr, egui::TextEdit::singleline(&mut f.text).font(sans(14.0)).hint_text(hint).margin(egui::Margin::symmetric(6, 4)).background_color(*BG).id(egui::Id::unique("buscar")));
            if resp.changed() {
                (f.enter, f.said, f.list) = (None, None, false);
                waited = false;
            }
            if f.mode == Mode::Search && !f.list {
                if let Some(t) = hint_box(ui, tr.left_bottom() + vec2(0.0, 4.0), &f.text, accent) {
                    (f.text, f.enter, f.said) = (t, None, None);
                    ui.data_mut(|d| d.insert_temp(egui::Id::unique("buscar-al-final"), ()));
                }
            }
            // Lo completado por nosotros deja el cursor detras.
            if ui.data_mut(|d| d.remove_temp::<()>(egui::Id::unique("buscar-al-final"))).is_some() {
                let mut st = egui::TextEdit::load_state(ui.ctx(), resp.id).unwrap_or_default();
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(f.text.chars().count()))));
                st.store(ui.ctx(), resp.id);
                ui.ctx().request_repaint();
            }
            // Siempre con el teclado: no hay otra cosa que hacer aqui.
            if f.list {
                resp.surrender_focus();
            } else if !resp.has_focus() {
                resp.request_focus();
                ui.ctx().request_repaint();
            }
            if std::mem::take(&mut f.fresh) {
                let mut st = egui::TextEdit::load_state(ui.ctx(), resp.id).unwrap_or_default();
                let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(f.text.chars().count()));
                st.cursor.set_char_range(Some(all));
                st.store(ui.ctx(), resp.id);
                ui.ctx().request_repaint();
            }
            let mut list = Rect::from_min_size(pos2(r.left(), r.top() + 38.0), vec2(w, rows as f32 * ROW));
            if show {
                let right = list.with_min_x((list.left() + w * 0.44).round());
                list.max.x = right.left();
                if !f.items.is_empty() {
                    self.look.draw(ui, right.with_min_x(right.left() + 1.0), "buscador", accent);
                    // Con texto elegido en la vista previa, el teclado deja lo escrito.
                    f.list |= self.look.picked();
                }
                p.vline(right.left() + 0.5, right.y_range(), Stroke::new(1.0, *LINE));
            }
            if f.items.is_empty() {
                let msg = match f.mode {
                    Mode::Search if f.place.is_some() && f.text.trim().is_empty() => "Escribe lo que buscas. Intro: ir a este sitio. Retroceso: elegir otro.",
                    Mode::Search if f.text.trim().is_empty() => "Parte del nombre, en cualquier orden, o *.pdf. Con una barra al final, solo carpetas: informes/. Por datos: >10mb, :hoy, :foto",
                    Mode::Search if f.state.busy || f.state.query != f.text.trim() => "Buscando…",
                    Mode::Jump if f.text.is_empty() => "Aquí irán apareciendo las carpetas y los archivos que más uses.",
                    Mode::Dest if crate::send::route(&f.text).is_some() => "No hay ninguna carpeta que empiece así",
                    _ => "Nada coincide",
                };
                line(&p, pos2(list.left() + 14.0, list.top() + 13.0), msg, sans(13.0), *DIM, list.width() - 28.0);
            }
            ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
                ui.set_clip_rect(list);
                ui.spacing_mut().item_spacing.y = 0.0;
                let id = ui.scope_id().with("lista");
                let mut sa = ScrollArea::vertical().id_salt(id).auto_shrink(false).scroll_source(ScrollSource::MOUSE_WHEEL | ScrollSource::SCROLL_BAR);
                let key = egui::Id::unique("buscador-desplazamiento");
                let mut off: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(0.0);
                if std::mem::take(&mut f.reveal) {
                    let top = f.sel as f32 * ROW;
                    off = off.max(top + ROW - list.height()).min(top);
                    sa = sa.vertical_scroll_offset(off);
                }
                let root = f.search.as_ref().map(|s| s.root().to_path_buf());
                let out = sa.show_rows(ui, ROW, f.items.len(), |ui, range: Range<usize>| {
                    for i in range {
                        let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                        let p = ui.painter();
                        if i == f.sel {
                            self.menu_at = Some(rr.left_bottom() + vec2(36.0, 2.0));
                            p.rect_filled(rr, 0.0, accent.gamma_multiply(if f.list || short { 0.5 } else { 0.28 }));
                        } else if resp.hovered() {
                            p.rect_filled(rr, 0.0, *HOVER);
                        }
                        let y = rr.center().y;
                        match &f.items[i] {
                            Item::Place { path, name, icon, section, disk } => {
                                self.icons.draw(p, pos2(rr.left() + 20.0, y), 16.0, icon.clone(), !disk.is_empty());
                                let g = p.text(pos2(rr.right() - 14.0, y), Align2::RIGHT_CENTER, *section, sans(12.0), *DIM);
                                let (nw, _) = line(p, pos2(rr.left() + 36.0, y), name, sans(13.0), *TEXT, rr.width() * 0.5);
                                let more = if disk.is_empty() { path.display().to_string() } else { "sin montar".into() };
                                tail(p, pos2(rr.left() + 48.0 + nw, y), &more, g.left() - rr.left() - nw - 62.0);
                            }
                            Item::Path { path, dir, fact } => {
                                let end = if fact.is_empty() { 0.0 } else { p.text(pos2(rr.right() - 14.0, y), Align2::RIGHT_CENTER, fact, FontId::monospace(11.5), *DIM).width() + 12.0 };
                                icon(p, pos2(rr.left() + 20.0, y), *dir, accent);
                                let (nw, _) = line(p, pos2(rr.left() + 36.0, y), &name_of(path), sans(13.0), *TEXT, (rr.width() - end) * if end > 0.0 { 0.75 } else { 0.6 });
                                let up = path.parent().map_or(String::new(), |u| root.as_ref().and_then(|r| u.strip_prefix(r).ok()).unwrap_or(u).display().to_string());
                                tail(p, pos2(rr.left() + 48.0 + nw, y), &up, rr.width() - nw - 62.0 - end);
                                if resp.hovered() {
                                    resp.clone().on_hover_text(path.display().to_string());
                                }
                            }
                            Item::Do { act: Order::Set(_), text, key } => {
                                let g = p.layout_no_wrap(key.clone(), sans(12.5), *DIM).size().x.min(rr.width() * 0.4);
                                line(p, pos2(rr.right() - 14.0 - g, y), key, sans(12.5), *DIM, g + 1.0);
                                // El apartado, apagado: lo que se lee es el ajuste.
                                let (group, name) = text.split_once(" › ").unwrap_or(("", text));
                                let (nw, _) = line(p, pos2(rr.left() + 14.0, y), &format!("{group} › "), sans(13.0), *DIM, rr.width() * 0.3);
                                line(p, pos2(rr.left() + 14.0 + nw, y), name, sans(13.0), *TEXT, rr.width() - g - nw - 42.0);
                            }
                            Item::Do { text, key, .. } => {
                                line(p, pos2(rr.left() + 14.0, y), text, sans(13.0), *TEXT, rr.width() - 150.0);
                                p.text(pos2(rr.right() - 14.0, y), Align2::RIGHT_CENTER, key, FontId::monospace(11.5), *DIM);
                            }
                        }
                        // Una orden se da con un toque; un archivo se elige con uno y se abre con dos.
                        let orders = short;
                        if resp.double_clicked() || orders && resp.clicked() {
                            chosen = Some((i, ui.input(|i| i.modifiers.command)));
                        } else if resp.clicked() {
                            (f.sel, f.moved, f.said, f.list) = (i, true, None, true);
                        }
                        if resp.secondary_clicked() && !orders {
                            (f.sel, f.moved, f.said, f.list) = (i, true, None, true);
                            self.cmds.push(Cmd::Menu(resp.interact_pointer_pos()));
                        }
                    }
                });
                let off = out.state.clamped_offset().y;
                ui.data_mut(|d| d.insert_temp(key, off));
            });
            let foot = r.with_min_y(list.bottom());
            p.hline(foot.x_range(), foot.top() + 0.5, Stroke::new(1.0, *LINE));
            let mut right = foot.right() - 14.0;
            if f.mode == Mode::Search && !f.state.query.is_empty() {
                let s = &f.state;
                let mut t = if folders(&s.query).0 { plural(s.found, "carpeta", "carpetas") } else { plural(s.found, "encontrado", "encontrados") };
                if s.found > f.items.len() {
                    t += &format!(", se ven {}", f.items.len());
                }
                if s.busy {
                    t = format!("Buscando en {}…  {t}", plural(s.seen, "elemento", "elementos"));
                }
                right = p.text(pos2(right, foot.center().y), Align2::RIGHT_CENTER, t, sans(12.0), *DIM).left() - 14.0;
            }
            let help = if f.mode == Mode::Commands { "Intro: hacerlo   Esc: cerrar" } else if f.mode == Mode::Dest { "Intro: llevarlo ahí   Tab: ver sus carpetas   También puedes escribir una ruta" } else if f.mode == Mode::Places { if self.pick_tabs().1.is_empty() { "Intro: buscar ahí, o entrar si es una carpeta frecuente   Ctrl+Intro: ir sin buscar" } else { "Intro: ir a la pestaña o la carpeta, o buscar en el lugar   Ctrl+Intro: ir sin buscar" } } else { if f.list {
                "Tab: al texto   Espacio: marcar   Mayús+Espacio: vista previa   Intro: abrir   Ctrl+Intro: en su carpeta"
            } else if f.text.is_empty() {
                "Mayús+Espacio: vista previa   Intro: abrir   Ctrl+Intro: en su carpeta"
            } else {
                "Tab: a la lista   Intro: abrir   Ctrl+Intro: en su carpeta"
            } };
            let help = f.said.as_deref().unwrap_or(help);
            line(&p, pos2(foot.left() + 14.0, foot.center().y), help, sans(12.0), *DIM, right - foot.left() - 14.0);
        });
        // Pulsar fuera lo cierra.
        let out = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p)));
        if out && self.menu.is_none() {
            return;
        }
        let keys = std::mem::take(&mut f.keys);
        self.finder = Some(f);
        // Con lo recien escrito ya en el cuadro.
        self.fill_finder();
        if !keys.is_empty() {
            waited = false;
        }
        for (m, k) in keys {
            self.finder_key(m, k);
        }
        if let Some((show, f)) = self.finder.as_ref().and_then(|f| Some((f.enter?, f))) {
            // Lo que ya se veia se abre al momento. Si no, se espera al mejor resultado, no al primero que aparezca.
            let here = f.place.is_some() && f.text.trim().is_empty();
            if here || f.answered() && (!f.state.busy || !waited && !f.items.is_empty()) {
                let i = f.sel;
                self.finder.as_mut().unwrap().enter = None;
                self.choose(i, show);
            }
        }
        if let Some((i, show)) = chosen {
            self.choose(i, show);
        }
    }
}

/// Lo que se puede poner tras «:», «>» o «<», debajo de donde se escribe. Devuelve el texto completado con lo que se pulse.
pub fn hint_box(ui: &egui::Ui, at: egui::Pos2, text: &str, accent: egui::Color32) -> Option<String> {
    const H: f32 = 23.0;
    let v = core_search::hints(text);
    if v.is_empty() {
        return None;
    }
    let screen = ui.ctx().content_rect();
    let n = v.len().min(((screen.bottom() - at.y - 40.0) / H).max(3.0) as usize);
    let r = Rect::from_min_size(at, vec2(330.0, n as f32 * H + 24.0));
    let mut out = None;
    egui::Area::new(egui::Id::unique("datos")).order(egui::Order::Tooltip).fixed_pos(r.min).show(ui.ctx(), |ui| {
        ui.set_clip_rect(r.expand(1.0));
        ui.allocate_rect(r, Sense::click());
        let p = ui.painter().clone();
        p.rect(r, 0.0, *BG2, Stroke::new(1.0, *LINE), StrokeKind::Outside);
        for (i, (f, what)) in v.iter().take(n).enumerate() {
            let rr = Rect::from_min_size(r.min + vec2(0.0, i as f32 * H), vec2(r.width(), H));
            let resp = ui.interact(rr, ui.scope_id().with(i), Sense::click());
            if i == 0 || resp.hovered() {
                p.rect_filled(rr, 0.0, if i == 0 { accent.gamma_multiply(0.3) } else { *HOVER });
            }
            p.text(pos2(rr.left() + 12.0, rr.center().y), Align2::LEFT_CENTER, f, sans(13.0), *TEXT);
            line(&p, pos2(rr.left() + 96.0, rr.center().y), what, sans(12.5), *DIM, rr.width() - 104.0);
            if resp.clicked() {
                out = Some(core_search::complete(text, f));
            }
        }
        line(&p, pos2(r.left() + 12.0, r.bottom() - 12.0), "Tab: poner el primero   Se pueden juntar varios", sans(11.5), *DIM, r.width() - 20.0);
    });
    out
}

/// Una ruta que, si no cabe, pierde el principio: lo que distingue una de otra suele estar al final.
fn tail(p: &egui::Painter, at: egui::Pos2, s: &str, max: f32) {
    let font = sans(12.0);
    let fits = |t: &str| p.layout_no_wrap(t.into(), font.clone(), *DIM).size().x <= max;
    if fits(s) {
        line(p, at, s, font.clone(), *DIM, max);
        return;
    }
    let cuts: Vec<usize> = s.char_indices().map(|c| c.0).collect();
    let i = cuts.partition_point(|c| !fits(&format!("…{}", &s[*c..])));
    if let Some(c) = cuts.get(i) {
        line(p, at, &format!("…{}", &s[*c..]), font.clone(), *DIM, max + 4.0);
    }
}
