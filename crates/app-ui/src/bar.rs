//! La barra de botones de arriba y la ventana para cambiarla.

use egui::{self, pos2, vec2, Align2, Key, Rect, ScrollArea, Sense, Stroke, StrokeKind, UiBuilder};

use crate::app::{App, Cmd};
use crate::config::{Action, ACTIONS};
use crate::find::Mode as Find;
use crate::icons::{Icon, Tool};
use crate::tab::Mode;
use crate::view::{line, sans, BG2, DIM, HOVER, LINE, TEXT};

/// Una raya, y un hueco que empuja lo que tenga detras hacia el final.
const LINE_ID: &str = "|";
const GAP_ID: &str = "<>";

/// La de siempre. Por el nombre que tiene cada accion en `config.toml`.
const NORMAL: [&str; 17] = ["atras", "adelante", "subir", "carpeta_personal", LINE_ID, "vista_iconos", "vista_lista", "vista_detallada", "vista_columnas", GAP_ID, "comparar", "dos_paneles", "ultima_columna", "buscar", "buscar_en", "duplicados", "ajustes"];

const WIDE: f32 = 36.0;
const THIN: f32 = 13.0;

/// El icono de cada accion.
pub fn tool(a: Action) -> Tool {
    use Action::*;
    match a {
        NewTab | Reopen | CloneTab | InTab | NewWindow => Tool::Tab,
        CloseTab | Delete => Tool::Delete,
        Invert => Tool::Invert,
        Pack | PackInto => Tool::Shelf,
        Unpack | UnpackDrop | UnpackTo => Tool::Paste,
        Test => Tool::Compare,
        Days | DaysFiles | DaysPhoto => Tool::Days,
        Theme => Tool::Theme,
        NextTab | Forward | MoveTo => Tool::Forward,
        PrevTab | Back => Tool::Back,
        Up => Tool::Up,
        PinTab => Tool::Pin,
        Split | OtherPane | InPane => Tool::Split,
        EditPath => Tool::Text,
        Hidden => Tool::Eye,
        Reload | Update => Tool::Reload,
        SelectAll => Tool::All,
        Home => Tool::Home,
        Side => Tool::Side,
        LastCol | Look => Tool::Look,
        Diagnostics => Tool::Info,
        Cut => Tool::Cut,
        Copy | ShelfCopy | CopyTo => Tool::Copy,
        Paste | ShelfMove => Tool::Paste,
        Tick => Tool::Shelf,
        ShelfBin => Tool::Shelf,
        ShelfPack => Tool::Paste,
        Undo => Tool::Undo,
        Rename => Tool::Rename,
        RenameMany => Tool::Bulk,
        New => Tool::New,
        Trash => Tool::Bin,
        CopyPath | CopyDir | LinkHere | LinkDesk => Tool::Path,
        Shelf | ShelfList => Tool::Tray,
        ShelfClear => Tool::Delete,
        Filter => Tool::Filter,
        Jump | Forget => Tool::Clock,
        Search => Tool::Search,
        SearchIn => Tool::SearchIn,
        Dupes => Tool::Dupes,
        Activity => Tool::Clock,
        Commands => Tool::Commands,
        Settings => Tool::Settings,
        Connect => Tool::Net,
        Play => Tool::Run,
        Source => Tool::Code,
        ViewIcons => Tool::Icons,
        ViewList => Tool::List,
        ViewDetail => Tool::Detail,
        ViewColumns => Tool::Columns,
        Compare => Tool::Compare,
        Terminal => Tool::Terminal,
        Menu | MenuItems => Tool::Menu,
        Mark => Tool::Star,
        ByName | BySize | ByDate | ByType => Tool::Sort,
        Keys => Tool::Keys,
        Scripts => Tool::Code,
        Licences | Help | Props | DiskProps => Tool::Info,
        Bar => Tool::Bar,
        #[cfg(target_os = "linux")]
        Dolphin => Tool::Star,
        Dialog => Tool::Open,
    }
}

enum What {
    Line,
    Gap,
    Do(Action),
    Script(usize),
}

pub fn normal() -> Vec<String> {
    NORMAL.iter().map(|s| s.to_string()).collect()
}

/// Donde empieza cada uno y cuantos caben. Los huecos se reparten lo que sobra; si falta sitio, los del final van al menu.
fn place(w: &[Option<f32>], room: f32, more: f32) -> (Vec<f32>, usize) {
    let need: f32 = w.iter().flatten().sum();
    let gaps = w.iter().filter(|x| x.is_none()).count();
    let (gap, n) = if need <= room {
        ((room - need) / gaps.max(1) as f32, w.len())
    } else {
        let mut x = 0.0;
        (0.0, w.iter().take_while(|w| { x += w.unwrap_or(0.0); x <= room - more }).count())
    };
    let mut x = 0.0;
    let at = w.iter().map(|w| { let a = x; x += w.unwrap_or(gap); a }).collect();
    (at, n)
}

/// La ventana. A la izquierda lo que se puede poner y a la derecha lo que hay.
pub struct Editor {
    text: String,
    /// El teclado esta en lo que hay.
    right: bool,
    sel: [usize; 2],
    reveal: bool,
    /// El que se arrastra, y a donde iria.
    drag: Option<usize>,
}

impl App {
    fn bar_ids(&self) -> Vec<String> {
        self.prefs.barra.clone().unwrap_or_else(normal)
    }
    fn set_bar(&mut self, v: Vec<String>) {
        // Igual que la de siempre: asi le llegaran los botones que se añadan en otras versiones.
        self.prefs.barra = (v != normal()).then_some(v);
    }
    fn bar_what(&self, id: &str) -> Option<What> {
        match id {
            LINE_ID => Some(What::Line),
            GAP_ID => Some(What::Gap),
            _ => match id.strip_prefix("script:") {
                Some(n) => self.scripts.iter().position(|s| s.nombre == n).map(What::Script),
                None => ACTIONS.iter().find(|a| a.1 == id).map(|a| What::Do(a.0)),
            },
        }
    }
    /// Su nombre, su icono y su atajo.
    fn bar_name(&self, id: &str) -> (String, Option<Icon>, String) {
        match self.bar_what(id) {
            Some(What::Line) => ("Separador".into(), None, "una raya".into()),
            Some(What::Gap) => ("Hueco".into(), None, "lleva lo de detrás a la derecha".into()),
            Some(What::Do(a)) => (ACTIONS.iter().find(|x| x.0 == a).map_or("", |x| x.3).into(), Some(Icon::Tool(tool(a))), self.cfg.key_text(a)),
            Some(What::Script(i)) => (self.scripts[i].nombre.clone(), Some(self.scripts[i].icon()), "tu script".into()),
            None => (id.trim_start_matches("script:").into(), None, "ya no existe".into()),
        }
    }

    pub fn tool_bar(&mut self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, *BG2);
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, *LINE));
        let bg = ui.interact(r, ui.scope_id().with("barra"), Sense::click());
        let (split, picking) = (self.layout.is_split(), self.picking());
        let shown = |w: &What| match w {
            What::Do(a) => (split || *a != Action::Compare) && !(picking && crate::pick::blocked(*a)),
            What::Script(_) => !picking,
            _ => true,
        };
        let mut v: Vec<(usize, What)> = Vec::new();
        for (i, w) in self.bar_ids().iter().enumerate().filter_map(|(i, id)| Some((i, self.bar_what(id)?))).filter(|x| shown(&x.1)) {
            // Una raya que ya no separa nada, porque lo suyo no sale ahora, sobra.
            if !(matches!(w, What::Line) && v.last().is_none_or(|l| matches!(l.1, What::Line))) {
                v.push((i, w));
            }
        }
        let area = Rect::from_min_max(pos2(r.left() + 6.0, r.top()), pos2(r.right() - 6.0, r.bottom()));
        let wide: Vec<Option<f32>> = v.iter().map(|x| match x.1 {
            What::Line => Some(THIN),
            What::Gap => None,
            _ => Some(WIDE),
        }).collect();
        let (at, fit) = place(&wide, area.width(), 26.0);
        let mut remove = None;
        for ((i, w), x) in v.iter().zip(&at).take(fit) {
            let x = area.left() + x;
            if let What::Line = w {
                p.vline((x + THIN / 2.0).round() - 0.5, r.top() + 9.0..=r.bottom() - 9.0, Stroke::new(1.0, LINE.gamma_multiply(1.6)));
            }
            if matches!(w, What::Line | What::Gap) {
                continue;
            }
            let b = Rect::from_min_size(pos2(x, r.top() + 3.0), vec2(34.0, r.height() - 7.0));
            let (can, lit) = self.bar_state(w);
            let resp = ui.interact(b, ui.scope_id().with(("boton", *i)), Sense::click());
            if lit {
                p.rect(b, 0.0, self.cfg.accent.gamma_multiply(0.25), Stroke::new(1.0, self.cfg.accent.gamma_multiply(0.7)), StrokeKind::Inside);
            } else if can && resp.hovered() {
                p.rect_filled(b, 0.0, *HOVER);
            }
            let (name, icon, key) = self.bar_name(&self.bar_ids()[*i]);
            if let Some(icon) = icon {
                self.icons.draw(&p, b.center(), 22.0, icon, !can);
            }
            if resp.clicked() && can {
                self.bar_go(w);
            }
            if picking {
                resp.on_hover_text(if key.is_empty() { name } else { format!("{name} ({key})") });
                continue;
            }
            resp.context_menu(|ui| {
                if ui.button(format!("Quitar «{name}»")).clicked() {
                    remove = Some(*i);
                }
                self.bar_menu(ui);
            });
            resp.on_hover_text(if key.is_empty() { name } else { format!("{name} ({key})") });
        }
        if fit < v.len() {
            let b = Rect::from_min_max(pos2(area.right() - 24.0, r.top() + 3.0), pos2(area.right(), r.bottom() - 4.0));
            let resp = ui.interact(b, ui.scope_id().with("mas botones"), Sense::click());
            if resp.hovered() {
                p.rect_filled(b, 0.0, *HOVER);
            }
            for dx in [-3.5, 2.5] {
                let c = b.center() + vec2(dx, 0.0);
                p.add(egui::Shape::line(vec![c + vec2(-1.5, -4.0), c + vec2(2.0, 0.0), c + vec2(-1.5, 4.0)], Stroke::new(1.4, *TEXT)));
            }
            egui::Popup::menu(&resp).show(|ui| {
                for (i, w) in v.iter().skip(fit).filter(|x| !matches!(x.1, What::Line | What::Gap)) {
                    let (name, _, key) = self.bar_name(&self.bar_ids()[*i]);
                    if ui.add_enabled(self.bar_state(w).0, egui::Button::new(name).shortcut_text(key)).clicked() {
                        self.bar_go(w);
                    }
                }
            });
            resp.on_hover_text("Los botones que no caben");
        }
        // En el cuadro de abrir y guardar no se cambia.
        if !picking {
            bg.context_menu(|ui| self.bar_menu(ui));
        }
        if let Some(i) = remove {
            let mut v = self.bar_ids();
            v.remove(i);
            self.set_bar(v);
        }
    }

    fn bar_menu(&mut self, ui: &mut egui::Ui) {
        if ui.button("Cambiar los botones…").clicked() {
            self.cmds.push(Cmd::Do(Action::Bar));
        }
        if ui.add_enabled(self.prefs.barra.is_some(), egui::Button::new("Volver a los de siempre")).clicked() {
            self.prefs.barra = None;
        }
    }

    fn bar_go(&mut self, w: &What) {
        match w {
            What::Do(a) => self.cmds.push(Cmd::Do(*a)),
            What::Script(i) => self.cmds.push(Cmd::Script(*i, self.chosen().into_iter().map(|x| x.0).collect())),
            _ => {}
        }
    }

    /// Si sirve ahora, y si esta puesto.
    fn bar_state(&mut self, w: &What) -> (bool, bool) {
        use Action::*;
        let a = match w {
            What::Do(a) => *a,
            What::Script(i) => return (self.scripts[*i].fits(&self.chosen()), false),
            _ => return (false, false),
        };
        let split = self.layout.is_split();
        let hidden = self.loader.view.hidden;
        let finder = |m: Find| self.finder.as_ref().is_some_and(|f| f.mode == m);
        let (search, places, jump, orders) = (finder(Find::Search), finder(Find::Places), finder(Find::Jump), finder(Find::Commands));
        let t = self.layout.group(self.focus).tab();
        let mode = t.mode;
        let can = match a {
            Back => t.can_back(),
            Forward => t.can_next(),
            Reopen => !self.closed.is_empty(),
            Up => core_vfs::up(t.dir()).is_some(),
            OtherPane | Compare => split,
            Cut | Copy | Tick | Trash | Delete => !t.col().sel.is_empty(),
            _ => true,
        };
        let grouped = self.loader.view_of(t.dir()).days;
        let lit = match a {
            ViewIcons => mode == Mode::Icons,
            ViewList => mode == Mode::List,
            ViewDetail => mode == Mode::Detail,
            ViewColumns => mode == Mode::Columns,
            Split => split,
            LastCol => self.shared_look() || if mode == Mode::Columns { self.last_col } else { self.prefs.vista_previa_lado },
            Side => self.prefs.barra_lateral,
            Hidden => hidden,
            Shelf => self.shelf_open,
            Theme => self.prefs.tema_claro,
            Days => grouped == core_vfs::Days::All,
            DaysFiles => grouped == core_vfs::Days::Files,
            Search => search,
            SearchIn => places,
            Jump => jump,
            Commands => orders,
            Settings => self.settings.is_some(),
            Compare => self.compare.is_some(),
            Dupes => self.dupes.is_some(),
            Look => self.quick,
            Diagnostics => self.diagnostics,
            _ => false,
        };
        (can, lit)
    }

    pub fn open_bar(&mut self) {
        self.prefs.barra_botones = true;
        self.bar_edit = Some(Editor { text: String::new(), right: true, sel: [0, 0], reveal: true, drag: None });
    }

    pub fn bar_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        let Some(mut e) = self.bar_edit.take() else { return };
        let accent = self.cfg.accent;
        let mut ids = self.bar_ids();
        let old = ids.clone();
        let (mut add, mut del, mut reset, mut close, mut by) = (false, false, false, false, 0isize);
        const ROW: f32 = 26.0;
        let left = |text: &str, ids: &[String], a: &Self| -> Vec<String> {
            let q = core_vfs::plain(text.trim());
            [LINE_ID, GAP_ID].iter().map(|s| s.to_string()).chain(ACTIONS.iter().map(|a| a.1.to_string())).chain(a.scripts.iter().map(|s| s.id()))
                .filter(|id| [LINE_ID, GAP_ID].contains(&id.as_str()) || !ids.contains(id)).filter(|id| core_vfs::plain(&a.bar_name(id).0).contains(&q)).collect()
        };
        let mut all = left(&e.text, &ids, self);
        ui.input(|i| {
            for ev in &i.events {
                match ev {
                    egui::Event::Text(t) => {
                        e.text.push_str(t);
                        (e.right, e.sel[0], e.reveal) = (false, 0, true);
                    }
                    egui::Event::Key { key, pressed: true, modifiers: m, .. } => {
                        let side = usize::from(e.right);
                        let n = if e.right { ids.len() } else { all.len() };
                        let s = &mut e.sel[side];
                        match key {
                            Key::ArrowDown if m.ctrl => by = 1,
                            Key::ArrowUp if m.ctrl => by = -1,
                            Key::ArrowDown => *s = (*s + 1).min(n.saturating_sub(1)),
                            Key::ArrowUp => *s = s.saturating_sub(1),
                            Key::PageDown => *s = (*s + 10).min(n.saturating_sub(1)),
                            Key::PageUp => *s = s.saturating_sub(10),
                            Key::Home => *s = 0,
                            Key::End => *s = n.saturating_sub(1),
                            Key::ArrowLeft => e.right = false,
                            Key::ArrowRight => e.right = true,
                            Key::Tab => e.right ^= true,
                            Key::Enter if !e.right => add = true,
                            Key::Insert => add = true,
                            Key::Delete => del = true,
                            Key::F5 => reset = true,
                            Key::Backspace => drop(e.text.pop()),
                            Key::Escape if !e.text.is_empty() => e.text.clear(),
                            Key::Escape => close = true,
                            _ => {}
                        }
                        e.reveal = true;
                    }
                    _ => {}
                }
            }
        });
        all = if add { all } else { left(&e.text, &ids, self) };
        e.sel[0] = e.sel[0].min(all.len().saturating_sub(1));
        e.sel[1] = e.sel[1].min(ids.len().saturating_sub(1));
        let r = Rect::from_center_size(main.center(), vec2((main.width() - 40.0).min(860.0), (main.height() - 40.0).min(560.0))).round();
        egui::Area::new(egui::Id::unique("botones")).order(egui::Order::Tooltip).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            let p = ui.painter().clone();
            p.rect(r, 0.0, *BG2, Stroke::new(1.0, accent), StrokeKind::Outside);
            line(&p, pos2(r.left() + 14.0, r.top() + 17.0), "Botones de la barra", sans(13.5), *TEXT, 300.0);
            p.text(pos2(r.right() - 14.0, r.top() + 17.0), Align2::RIGHT_CENTER, "← →: de una lista a otra   Esc: cerrar", sans(12.0), *DIM);
            let mid = (r.left() + r.width() * 0.5).round();
            let (top, bottom) = (r.top() + 62.0, r.bottom() - 34.0);
            p.vline(mid + 0.5, r.top() + 34.0..=bottom, Stroke::new(1.0, *LINE));
            let head = |x: f32, t: &str, on: bool| line(&p, pos2(x + 14.0, r.top() + 48.0), t, sans(12.5), if on { *TEXT } else { *DIM }, r.width() * 0.5 - 28.0);
            head(r.left(), &if e.text.is_empty() { "Se pueden añadir (escribe para buscar)".to_string() } else { format!("Se pueden añadir: {}", e.text) }, !e.right);
            head(mid, "En la barra (arrástralos para ordenarlos)", e.right);
            let mut drop_at = None;
            for side in 0..2 {
                let area = if side == 0 { Rect::from_min_max(pos2(r.left(), top), pos2(mid, bottom)) } else { Rect::from_min_max(pos2(mid + 1.0, top), pos2(r.right(), bottom)) };
                let list = if side == 0 { &all } else { &ids };
                ui.scope_builder(UiBuilder::new().max_rect(area).id_salt(side), |ui| {
                    ui.set_clip_rect(area);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ScrollArea::vertical().id_salt(("botones", side)).auto_shrink(false).show(ui, |ui| {
                        for (i, id) in list.iter().enumerate() {
                            let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), if side == 1 { Sense::click_and_drag() } else { Sense::click() });
                            let p = ui.painter();
                            if i == e.sel[side] {
                                p.rect_filled(rr, 0.0, accent.gamma_multiply(if e.right == (side == 1) { 0.4 } else { 0.15 }));
                                if e.reveal && e.right == (side == 1) {
                                    ui.scroll_to_rect(rr, None);
                                }
                            } else if resp.hovered() {
                                p.rect_filled(rr, 0.0, *HOVER);
                            }
                            let p = ui.painter();
                            let (name, icon, key) = self.bar_name(id);
                            let c = pos2(rr.left() + 22.0, rr.center().y);
                            match (icon, id.as_str()) {
                                (Some(icon), _) => self.icons.draw(p, c, 16.0, icon, false),
                                (None, LINE_ID) => drop(p.vline(c.x, c.y - 7.0..=c.y + 7.0, Stroke::new(1.0, *TEXT))),
                                (None, GAP_ID) => {
                                    p.line_segment([c - vec2(7.0, 0.0), c + vec2(7.0, 0.0)], Stroke::new(1.0, *TEXT));
                                    for d in [-1.0, 1.0] {
                                        let t = c + vec2(7.0 * d, 0.0);
                                        p.add(egui::Shape::line(vec![t + vec2(-3.0 * d, -3.0), t, t + vec2(-3.0 * d, 3.0)], Stroke::new(1.0, *TEXT)));
                                    }
                                }
                                _ => {}
                            }
                            let g = p.layout_no_wrap(key.clone(), sans(11.5), *DIM).size().x.min(rr.width() * 0.5);
                            line(p, pos2(rr.right() - 14.0 - g, c.y), &key, sans(11.5), *DIM, g + 1.0);
                            line(p, pos2(rr.left() + 42.0, c.y), &name, sans(13.0), *TEXT, rr.width() - g - 64.0);
                            if resp.clicked() || resp.drag_started() {
                                (e.right, e.sel[side]) = (side == 1, i);
                            }
                            if resp.double_clicked() {
                                (add, del) = (side == 0, side == 1);
                            }
                            if resp.drag_started() {
                                e.drag = Some(i);
                            }
                            if let (1, Some(from), Some(at)) = (side, e.drag, ui.input(|i| i.pointer.interact_pos())) {
                                // Encima de una fila, o por debajo de la ultima.
                                if rr.y_range().contains(at.y) || i + 1 == list.len() && at.y > rr.bottom() {
                                    let to = i + usize::from(at.y > rr.center().y);
                                    if to != from && to != from + 1 {
                                        p.hline(rr.x_range(), if to > i { rr.bottom() - 1.0 } else { rr.top() + 1.0 }, Stroke::new(2.0, accent));
                                    }
                                    drop_at = Some((from, to));
                                }
                            }
                        }
                    });
                });
            }
            if e.drag.is_some() && !ui.input(|i| i.pointer.primary_down()) {
                e.drag = None;
                if let Some((from, to)) = drop_at {
                    let x = ids.remove(from);
                    let to = if to > from { to - 1 } else { to };
                    ids.insert(to, x);
                    e.sel[1] = to;
                }
            }
            let foot = r.with_min_y(bottom);
            p.hline(foot.x_range(), foot.top() + 0.5, Stroke::new(1.0, *LINE));
            let mut x = foot.left() + 6.0;
            for (n, t) in ["Añadir (Intro)", "Quitar (Supr)", "Subir (Ctrl+↑)", "Bajar (Ctrl+↓)", "Volver a los de siempre (F5)"].into_iter().enumerate() {
                let w = p.layout_no_wrap(t.into(), sans(12.5), *DIM).size().x + 20.0;
                let b = Rect::from_min_size(pos2(x, foot.top() + 5.0), vec2(w, 25.0));
                let resp = ui.interact(b, ui.scope_id().with(("pie", n)), Sense::click());
                p.text(b.center(), Align2::CENTER_CENTER, t, sans(12.5), if resp.hovered() { *TEXT } else { *DIM });
                if resp.clicked() {
                    match n {
                        0 => add = true,
                        1 => del = true,
                        2 => by = -1,
                        3 => by = 1,
                        _ => reset = true,
                    }
                }
                x += w;
            }
        });
        e.reveal = false;
        if add {
            if let Some(id) = all.get(e.sel[0]).cloned() {
                // Detras del elegido en la barra.
                let at = if ids.is_empty() { 0 } else { (e.sel[1] + 1).min(ids.len()) };
                ids.insert(at, id);
                e.sel[1] = at;
            }
        } else if del && !ids.is_empty() {
            ids.remove(e.sel[1]);
        } else if by != 0 && !ids.is_empty() {
            let to = e.sel[1].saturating_add_signed(by).min(ids.len() - 1);
            ids.swap(e.sel[1], to);
            (e.sel[1], e.right) = (to, true);
        }
        if reset {
            ids = normal();
        }
        if ids != old {
            self.set_bar(ids);
            ui.ctx().request_repaint();
        }
        let out = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p)));
        if !close && !out {
            self.bar_edit = Some(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_de_siempre_existe() {
        for id in NORMAL.iter().filter(|i| ![LINE_ID, GAP_ID].contains(i)) {
            assert!(ACTIONS.iter().any(|a| a.1 == *id), "{id}");
        }
    }

    #[test]
    fn los_huecos_y_lo_que_no_cabe() {
        let b = Some(36.0);
        assert_eq!(place(&[b, None, b], 100.0, 26.0), (vec![0.0, 36.0, 64.0], 3));
        assert_eq!(place(&[b, None, b, None, b], 118.0, 26.0).0, [0.0, 36.0, 41.0, 77.0, 82.0]);
        assert_eq!(place(&[b, b, Some(13.0), b], 100.0, 26.0).1, 2);
        assert_eq!(place(&[], 100.0, 26.0), (vec![], 0));
    }
}
