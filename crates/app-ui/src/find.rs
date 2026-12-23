//! Un cuadro para tres cosas: saltar a lo frecuente, buscar en subcarpetas y dar ordenes por su nombre.

use std::ops::Range;
use std::path::PathBuf;

use core_search::{fuzzy, Results, Search};
use core_vfs::{plain, SortBy};
use eframe::egui::scroll_area::ScrollSource;
use eframe::egui::{self, pos2, vec2, Align2, FontId, Key, Modifiers, Rect, ScrollArea, Sense, Stroke, StrokeKind, UiBuilder};

use crate::app::{plural, view_act, App, Cmd};
use crate::config::{Action, ACTIONS};
use crate::preview::Look;
use crate::tab::name_of;
use crate::view::{icon, line, sans, BG, BG2, DIM, HOVER, LINE, TEXT};

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Jump,
    Search,
    Commands,
}

pub enum Item {
    Path { path: PathBuf, dir: bool },
    Do { act: Order, text: String, key: String },
}

#[derive(Clone, Copy)]
pub enum Order {
    Act(Action),
    Sort(SortBy),
    Forget,
}

pub struct Finder {
    pub mode: Mode,
    pub text: String,
    items: Vec<Item>,
    /// Con que texto se hizo `items`.
    made: Option<String>,
    sel: usize,
    /// El usuario ha movido la seleccion: hay que respetarla cuando lleguen mas resultados.
    moved: bool,
    reveal: bool,
    fresh: bool,
    pub keys: Vec<(Modifiers, Key)>,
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
}

impl App {
    pub fn find(&mut self, mode: Mode) {
        // El mismo atajo otra vez, cierra.
        if self.finder.as_ref().is_some_and(|f| f.mode == mode) {
            self.finder = None;
            return;
        }
        let text = self.finder.take().map_or(String::new(), |f| f.text);
        let search = (mode == Mode::Search).then(|| {
            let ctx = self.ctx.clone();
            let dir = self.tab().dir().to_path_buf();
            Search::new(&dir, self.loader.view.hidden, self.found_dirs_first, move || ctx.request_repaint())
        });
        self.edit = None;
        self.input = None;
        self.quick = false;
        self.finder = Some(Finder { mode, text, items: Vec::new(), made: None, sel: 0, moved: false, reveal: false, fresh: true, keys: Vec::new(), enter: None, search, stale: false, since: Some(std::time::Instant::now()), said: None, list: false, state: Results::default() });
    }

    /// Lo elegido en el buscador, si la lista responde a lo escrito.
    pub fn found(&self) -> Option<(PathBuf, bool)> {
        let f = self.finder.as_ref().filter(|f| f.answered())?;
        if let Item::Path { path, dir } = f.items.get(f.sel)? { Some((path.clone(), *dir)) } else { None }
    }

    /// Lo que hay que enseñar, si se esta enseñando.
    pub fn found_look(&self) -> Option<PathBuf> {
        let f = self.finder.as_ref().filter(|f| self.preview && f.mode != Mode::Commands)?;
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
            f.items = r.hits.iter().map(|h| Item::Path { path: h.path.clone(), dir: h.dir }).collect();
            f.state = Results { hits: Vec::new(), ..r };
            return;
        }
        if f.made.as_ref() == Some(&f.text) {
            return;
        }
        f.items = if f.mode == Mode::Jump {
            let more: Vec<PathBuf> = self.marks.iter().filter(|m| !crate::side::is_trash(&m.ruta)).map(|m| m.ruta.clone()).chain(self.drives.iter().filter(|d| !d.path.as_os_str().is_empty()).map(|d| d.path.clone())).collect();
            // Donde ya se esta no hace falta saltar.
            self.frequent.find(&f.text, &more).into_iter().filter(|v| v.path != here).take(100).map(|v| Item::Path { path: v.path, dir: v.dir }).collect::<Vec<_>>()
        } else {
            let q = plain(&f.text);
            let sorts = [(SortBy::Name, "Ordenar por nombre"), (SortBy::Size, "Ordenar por tamaño"), (SortBy::Date, "Ordenar por fecha"), (SortBy::Type, "Ordenar por tipo")];
            let all = ACTIONS.iter().filter(|a| a.0 != Action::Commands).map(|a| (Order::Act(a.0), a.3, self.cfg.key_text(a.0)));
            let all = all.chain(sorts.map(|(by, t)| (Order::Sort(by), t, String::new()))).chain([(Order::Forget, "Olvidar las carpetas y los archivos frecuentes", String::new())]);
            let mut v: Vec<(i32, Item)> = all.filter_map(|(act, t, key)| Some((fuzzy(&q, &plain(t))?, Item::Do { act, text: t.into(), key }))).collect();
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
            Action::ToShelf => {
                self.note(format!("En la bandeja: «{}»", name_of(&p)));
                self.to_shelf(vec![p]);
            }
            Action::CopyPath => self.clip_paths(&[p]),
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
            Some(Action::Look) => {
                self.preview ^= true;
                return;
            }
            Some(a @ (Action::Copy | Action::Cut | Action::ToShelf | Action::CopyPath)) => return self.found_do(a),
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
            Key::ArrowUp => f.sel.saturating_sub(1),
            Key::PageDown => (f.sel + ROWS - 1).min(last),
            Key::PageUp => f.sel.saturating_sub(ROWS - 1),
            Key::Enter => {
                f.enter = Some(m.ctrl || m.command);
                return;
            }
            Key::Escape => {
                self.finder = None;
                return;
            }
            Key::Tab => {
                f.list = !f.list && f.mode != Mode::Commands && !f.items.is_empty();
                return;
            }
            _ => return,
        };
        (f.moved, f.reveal) = (true, true);
        f.list = f.mode != Mode::Commands && !f.items.is_empty();
    }

    /// Si una tecla es de la lista, o cambia de modo, y no del texto que se escribe.
    pub fn finder_wants(&self, m: Modifiers, k: Key, list: bool, empty: bool) -> bool {
        let files = self.finder.as_ref().is_some_and(|f| f.mode != Mode::Commands);
        let marked = || egui::TextEdit::load_state(&self.ctx, egui::Id::unique("buscar")).and_then(|s| s.cursor.char_range()).is_some_and(|r| !r.is_empty());
        match self.cfg.action(m, k) {
            // Con texto marcado, copiar y cortar son del texto.
            Some(Action::Copy | Action::Cut) => return files && !marked(),
            Some(Action::ToShelf | Action::CopyPath | Action::Play | Action::Source | Action::Menu | Action::Terminal) => return files,
            // Escribiendo, el espacio separa palabras. En la lista, o sin nada escrito, enseña.
            Some(Action::Look) => return files && (list || empty || k != Key::Space),
            _ => {}
        }
        if files && self.preview && view_act(m, k, false).is_some() {
            return true;
        }
        matches!(k, Key::ArrowDown | Key::ArrowUp | Key::PageDown | Key::PageUp | Key::Enter | Key::Escape | Key::Tab)
            || matches!(self.cfg.action(m, k), Some(Action::Jump | Action::Search | Action::Commands))
    }

    /// `show`: en lugar de abrirlo, enseñarlo en su carpeta.
    fn choose(&mut self, i: usize, show: bool) {
        let Some(f) = &self.finder else { return };
        // Aun no ha llegado lo del texto escrito: abrir lo de antes seria abrir otra cosa.
        if !f.answered() {
            return;
        }
        let Some(item) = f.items.get(i) else { return };
        let side = self.focus;
        let cmd = match item {
            Item::Path { path, dir } => Cmd::Visit { side, path: path.clone(), dir: *dir, show },
            Item::Do { act: Order::Act(a), .. } => Cmd::Do(*a),
            Item::Do { act: Order::Sort(by), .. } => Cmd::Sort(*by),
            Item::Do { act: Order::Forget, .. } => Cmd::Forget,
        };
        self.finder = None;
        self.cmds.push(cmd);
    }

    pub fn finder_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        self.fill_finder();
        let Some(mut f) = self.finder.take() else { return };
        let accent = self.cfg.accent;
        let show = self.preview && f.mode != Mode::Commands;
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
            p.rect_filled(r, 0.0, BG2);
            p.rect_stroke(r, 0.0, Stroke::new(1.0, accent), StrokeKind::Outside);
            let hint = match (f.mode, &f.search) {
                (Mode::Search, Some(s)) => format!("Buscar en {} y sus subcarpetas", name_of(s.root())),
                (Mode::Commands, _) => "¿Qué quieres hacer?".into(),
                _ => "Ir a una carpeta o abrir un archivo frecuente".into(),
            };
            let tr = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(w - 12.0, 26.0));
            let resp = ui.put(tr, egui::TextEdit::singleline(&mut f.text).font(sans(14.0)).hint_text(hint).margin(egui::Margin::symmetric(6, 4)).background_color(BG).id(egui::Id::unique("buscar")));
            if resp.changed() {
                (f.enter, f.said, f.list) = (None, None, false);
                waited = false;
            }
            // Siempre con el teclado: no hay otra cosa que hacer aqui.
            if f.list {
                resp.surrender_focus();
            } else if !resp.has_focus() {
                resp.request_focus();
            }
            if std::mem::take(&mut f.fresh) {
                let mut st = egui::TextEdit::load_state(ui.ctx(), resp.id).unwrap_or_default();
                let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(f.text.chars().count()));
                st.cursor.set_char_range(Some(all));
                st.store(ui.ctx(), resp.id);
            }
            let mut list = Rect::from_min_size(pos2(r.left(), r.top() + 38.0), vec2(w, rows as f32 * ROW));
            if show {
                let right = list.with_min_x((list.left() + w * 0.44).round());
                list.max.x = right.left();
                if !f.items.is_empty() {
                    self.look.draw(ui, right.with_min_x(right.left() + 1.0), "buscador", accent);
                }
                p.vline(right.left() + 0.5, right.y_range(), Stroke::new(1.0, LINE));
            }
            if f.items.is_empty() {
                let msg = match f.mode {
                    Mode::Search if f.text.trim().is_empty() => "Escribe parte del nombre. Vale *.pdf, y varias palabras en cualquier orden.",
                    Mode::Search if f.state.busy || f.state.query != f.text.trim() => "Buscando…",
                    Mode::Jump if f.text.is_empty() => "Aquí irán apareciendo las carpetas y los archivos que más uses.",
                    _ => "Nada coincide",
                };
                line(&p, pos2(list.left() + 14.0, list.top() + 13.0), msg, sans(13.0), DIM, list.width() - 28.0);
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
                            p.rect_filled(rr, 0.0, accent.gamma_multiply(if f.list || f.mode == Mode::Commands { 0.5 } else { 0.28 }));
                        } else if resp.hovered() {
                            p.rect_filled(rr, 0.0, HOVER);
                        }
                        let y = rr.center().y;
                        match &f.items[i] {
                            Item::Path { path, dir } => {
                                icon(p, pos2(rr.left() + 20.0, y), *dir, accent);
                                let (nw, _) = line(p, pos2(rr.left() + 36.0, y), &name_of(path), sans(13.0), TEXT, rr.width() * 0.6);
                                let up = path.parent().map_or(String::new(), |u| root.as_ref().and_then(|r| u.strip_prefix(r).ok()).unwrap_or(u).display().to_string());
                                tail(p, pos2(rr.left() + 48.0 + nw, y), &up, rr.width() - nw - 62.0);
                                if resp.hovered() {
                                    resp.clone().on_hover_text(path.display().to_string());
                                }
                            }
                            Item::Do { text, key, .. } => {
                                line(p, pos2(rr.left() + 14.0, y), text, sans(13.0), TEXT, rr.width() - 150.0);
                                p.text(pos2(rr.right() - 14.0, y), Align2::RIGHT_CENTER, key, FontId::monospace(11.5), DIM);
                            }
                        }
                        // Una orden se da con un toque; un archivo se elige con uno y se abre con dos.
                        let orders = f.mode == Mode::Commands;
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
            p.hline(foot.x_range(), foot.top() + 0.5, Stroke::new(1.0, LINE));
            let mut right = foot.right() - 14.0;
            if f.mode == Mode::Search && !f.state.query.is_empty() {
                let s = &f.state;
                let mut t = plural(s.found, "encontrado", "encontrados");
                if s.found > f.items.len() {
                    t += &format!(", se ven {}", f.items.len());
                }
                if s.busy {
                    t = format!("Buscando en {}…  {t}", plural(s.seen, "elemento", "elementos"));
                }
                right = p.text(pos2(right, foot.center().y), Align2::RIGHT_CENTER, t, sans(12.0), DIM).left() - 14.0;
            }
            let help = if f.mode == Mode::Commands { "Intro: hacerlo   Esc: cerrar" } else { if f.list || f.text.is_empty() {
                "Espacio: vista previa   Intro: abrir   Ctrl+Intro: en su carpeta"
            } else {
                "Tab: a la lista   Intro: abrir   Ctrl+Intro: en su carpeta"
            } };
            let help = f.said.as_deref().unwrap_or(help);
            line(&p, pos2(foot.left() + 14.0, foot.center().y), help, sans(12.0), DIM, right - foot.left() - 14.0);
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
            if f.answered() && (!f.state.busy || !waited && !f.items.is_empty()) {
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

/// Una ruta que, si no cabe, pierde el principio: lo que distingue una de otra suele estar al final.
fn tail(p: &egui::Painter, at: egui::Pos2, s: &str, max: f32) {
    let font = sans(12.0);
    let fits = |t: &str| p.layout_no_wrap(t.into(), font.clone(), DIM).size().x <= max;
    if fits(s) {
        line(p, at, s, font.clone(), DIM, max);
        return;
    }
    let cuts: Vec<usize> = s.char_indices().map(|c| c.0).collect();
    let i = cuts.partition_point(|c| !fits(&format!("…{}", &s[*c..])));
    if let Some(c) = cuts.get(i) {
        line(p, at, &format!("…{}", &s[*c..]), font.clone(), DIM, max + 4.0);
    }
}
