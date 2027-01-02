//! Lo de los ajustes que no cabe en una linea: los atajos, los elementos del menu y el tema de iconos.

use egui::{self, pos2, vec2, Align2, Key, Modifiers, Rect, ScrollArea, Sense, Stroke, StrokeKind};

use crate::app::App;
use crate::config::{plain, shown, Action, Shortcut, ACTIONS};
use crate::icons::Icon;
use crate::menu::Listed;
use crate::view::{line, sans, BG, BG2, DIM, HOVER, LINE, TEXT};

const ROW: f32 = 26.0;

enum What {
    Keys {
        text: String,
        /// Esperando la combinacion. `true`: ademas de las que ya tenga.
        wait: Option<bool>,
        /// La pulsada es de otra accion: falta decir si se le quita.
        clash: Option<(Shortcut, Action, bool)>,
        /// Por que no vale la que se ha pulsado.
        no: Option<String>,
    },
    Items(Vec<Listed>),
    /// La carpeta y el nombre de cada tema. La primera, vacia: el del escritorio.
    #[cfg(target_os = "linux")]
    Themes(Vec<(String, String)>),
}

pub struct Tune {
    what: What,
    sel: usize,
    reveal: bool,
    /// Lo que se esta arrastrando, y delante de que fila caeria.
    drag: Option<(usize, usize)>,
}

/// Las teclas que ya hacen siempre lo mismo.
pub fn taken(m: Modifiers, k: Key) -> Option<&'static str> {
    use Key::*;
    let bare = m.is_none() || m == Modifiers::SHIFT;
    match k {
        Enter | Escape | ArrowUp | ArrowDown | ArrowLeft | ArrowRight | Home | End | PageUp | PageDown | Backspace if bare => Some("Esa tecla es para moverse, abrir o volver, y no se puede cambiar"),
        Plus | Equals | Minus | Num0 | PageDown | PageUp if m == Modifiers::CTRL => Some("Esa combinación es del tamaño y las páginas de la vista previa"),
        k if bare && k.name().chars().count() == 1 && k.name().chars().all(char::is_alphanumeric) => Some("Una letra o un número sueltos sirven para filtrar: añade Ctrl o Alt"),
        _ => None,
    }
}

/// Si es solo una tecla de las que acompañan a otras.
pub fn helper(k: Key) -> bool {
    use Key::*;
    matches!(k, ShiftLeft | ShiftRight | ControlLeft | ControlRight | AltLeft | AltRight | SuperLeft | SuperRight | CapsLock | NumLock | ScrollLock)
}

impl Tune {
    fn new(what: What) -> Self {
        Self { what, sel: 0, reveal: true, drag: None }
    }
    pub fn keys() -> Self {
        Self::new(What::Keys { text: String::new(), wait: None, clash: None, no: None })
    }
    pub fn items(a: &App) -> Self {
        Self::new(What::Items(a.listed()))
    }
    #[cfg(target_os = "linux")]
    pub fn themes(p: &crate::config::Prefs) -> Self {
        let mut v = vec![(String::new(), "Los del escritorio".to_string())];
        v.extend(platform::theme::installed());
        let sel = p.iconos_tema.as_ref().and_then(|t| v.iter().position(|x| x.0 == *t)).unwrap_or(0);
        Self { sel, ..Self::new(What::Themes(v)) }
    }
    fn waiting(&self) -> bool {
        matches!(&self.what, What::Keys { wait, clash, .. } if wait.is_some() || clash.is_some())
    }
}

impl App {
    /// Las acciones que casan con lo escrito, por su nombre o por su atajo.
    fn tuned(&self, text: &str) -> Vec<Action> {
        let q = core_vfs::plain(text.trim());
        let hit = |a: &(Action, &str, &str, &str)| core_vfs::plain(a.3).contains(&q) || self.cfg.keys_of(a.0).iter().any(|k| core_vfs::plain(&shown(*k)).contains(&q));
        ACTIONS.iter().filter(|a| hit(a)).map(|a| a.0).collect()
    }

    fn tune_len(&self) -> usize {
        match self.tune.as_ref().map(|t| &t.what) {
            Some(What::Keys { text, .. }) => self.tuned(text).len(),
            Some(What::Items(v)) => v.len(),
            #[cfg(target_os = "linux")]
            Some(What::Themes(v)) => v.len(),
            None => 0,
        }
    }

    pub fn tune_text(&mut self, s: &str) {
        let Some(t) = self.tune.as_mut().filter(|t| !t.waiting()) else { return };
        if let What::Keys { text, no, .. } = &mut t.what {
            text.push_str(s);
            (t.sel, t.reveal, *no) = (0, true, None);
        }
    }

    /// Devuelve si la letra que escriba esa tecla ya esta atendida.
    pub fn tune_key(&mut self, m: Modifiers, k: Key) -> bool {
        let n = self.tune_len();
        let Some(t) = &mut self.tune else { return false };
        if t.waiting() {
            self.tune_catch(plain(m), k);
            return true;
        }
        if let What::Items(v) = &t.what {
            let to = match k {
                Key::ArrowUp if m.alt => t.sel.checked_sub(1),
                Key::ArrowDown if m.alt => Some(t.sel + 2).filter(|i| *i <= v.len()),
                _ => None,
            };
            if m.alt {
                if let Some(to) = to {
                    let from = t.sel;
                    self.item_move(from, to);
                }
                return false;
            }
        }
        match k {
            Key::ArrowDown => t.sel = (t.sel + 1).min(n.saturating_sub(1)),
            Key::ArrowUp => t.sel = t.sel.saturating_sub(1),
            Key::PageDown => t.sel = (t.sel + 12).min(n.saturating_sub(1)),
            Key::PageUp => t.sel = t.sel.saturating_sub(12),
            Key::Home => t.sel = 0,
            Key::End => t.sel = n.saturating_sub(1),
            Key::Enter => self.tune_go(),
            Key::Space if !matches!(t.what, What::Keys { .. }) => {
                self.tune_go();
                return true;
            }
            Key::Insert | Key::Delete | Key::F5 if matches!(t.what, What::Items(_)) => self.item_edit(k),
            Key::Insert => self.tune_wait(true),
            Key::Delete => self.tune_set(Some(Vec::new())),
            Key::F5 => self.tune_set(None),
            Key::Backspace => {
                if let What::Keys { text, .. } = &mut t.what {
                    text.pop();
                    t.sel = 0;
                }
            }
            Key::Escape => {
                // Primero se quita lo escrito.
                match &mut t.what {
                    What::Keys { text, .. } if !text.is_empty() => text.clear(),
                    _ => self.tune = None,
                }
            }
            _ => return false,
        }
        if let Some(t) = &mut self.tune {
            t.reveal = true;
        }
        false
    }

    /// Intro o un clic en la fila elegida.
    fn tune_go(&mut self) {
        let Some(t) = &self.tune else { return };
        let i = t.sel;
        match &t.what {
            What::Keys { .. } => self.tune_wait(false),
            What::Items(all) => {
                let Some(id) = all.get(i).filter(|l| !l.is_line()).map(|l| &l.id) else { return };
                let v = &mut self.prefs.menu_cambiado;
                match v.iter().position(|x| x == id) {
                    Some(i) => drop(v.remove(i)),
                    None => v.push(id.clone()),
                }
            }
            #[cfg(target_os = "linux")]
            What::Themes(v) => {
                let to = Some(v[i].0.clone()).filter(|x| !x.is_empty());
                if to != self.prefs.iconos_tema {
                    self.icons = crate::icons::Icons::new(&self.ctx, to.clone());
                    self.prefs.iconos_tema = to;
                }
            }
        }
    }

    /// Cambia de sitio un elemento del menu: cae delante del que esta en `to`.
    fn item_move(&mut self, from: usize, to: usize) {
        let Some(Tune { what: What::Items(v), sel, reveal, .. }) = &mut self.tune else { return };
        // Lo de dentro del submenu de Windows no se mueve, y nada se pone entre ello.
        let most = v.iter().take_while(|l| l.moves()).count();
        if from >= most {
            return self.note("El orden de ese submenú lo decide Windows");
        }
        let to = to.min(most);
        let l = v.remove(from);
        let at = if to > from { to - 1 } else { to };
        v.insert(at, l);
        (*sel, *reveal) = (at, true);
        self.items_kept();
    }
    /// Poner o quitar una raya, y volver al orden de siempre.
    fn item_edit(&mut self, k: Key) {
        if k == Key::F5 {
            self.prefs.menu_orden.clear();
            let v = self.listed();
            if let Some(t) = &mut self.tune {
                t.what = What::Items(v);
            }
            return;
        }
        let Some(Tune { what: What::Items(v), sel, .. }) = &mut self.tune else { return };
        let most = v.iter().take_while(|l| l.moves()).count();
        match k {
            Key::Insert => v.insert((*sel).min(most), Listed::line()),
            _ if v.get(*sel).is_some_and(Listed::is_line) => drop(v.remove(*sel)),
            _ => return,
        }
        self.items_kept();
    }
    fn items_kept(&mut self) {
        if let Some(Tune { what: What::Items(v), .. }) = &self.tune {
            self.prefs.menu_orden = v.iter().filter(|l| l.moves()).map(|l| l.id.clone()).collect();
        }
    }

    fn tune_action(&self) -> Option<Action> {
        let t = self.tune.as_ref()?;
        let What::Keys { text, .. } = &t.what else { return None };
        self.tuned(text).get(t.sel).copied()
    }

    fn tune_wait(&mut self, more: bool) {
        if self.tune_action().is_none() {
            return;
        }
        if let Some(Tune { what: What::Keys { wait, no, .. }, .. }) = &mut self.tune {
            (*wait, *no) = (Some(more), None);
        }
    }

    fn tune_set(&mut self, keys: Option<Vec<Shortcut>>) {
        let Some(a) = self.tune_action() else { return };
        let r = self.cfg.set_keys(a, keys.as_deref());
        if let Some(Tune { what: What::Keys { no, .. }, .. }) = &mut self.tune {
            *no = r.err();
        }
        #[cfg(windows)]
        self.rekey_jumper();
    }

    /// La combinacion pulsada, o la respuesta a si se le quita a otra accion.
    fn tune_catch(&mut self, m: Modifiers, k: Key) {
        let Some(a) = self.tune_action() else { return };
        let was = self.cfg.keys_of(a);
        let mine = self.scripts.iter().find(|s| s.key() == Some((m, k))).map(|s| s.nombre.clone());
        let owner = self.cfg.action(m, k).filter(|o| *o != a && self.cfg.keys_of(*o).contains(&(m, k)));
        let Some(Tune { what: What::Keys { wait, clash, no, .. }, .. }) = &mut self.tune else { return };
        let (key, more) = if let Some((key, other, more)) = *clash {
            match k {
                Key::Escape => {
                    *clash = None;
                    return;
                }
                Key::Enter => {}
                _ => return,
            }
            *clash = None;
            // Si la otra lo tenia puesto a mano hay que quitarselo; si era el de siempre, lo pierde sola.
            let rest: Vec<Shortcut> = self.cfg.keys_of(other).into_iter().filter(|x| *x != key).collect();
            if self.cfg.changed(other) {
                if let Err(e) = self.cfg.set_keys(other, Some(&rest)) {
                    *no = Some(e);
                    return;
                }
            }
            (key, more)
        } else {
            let more = wait.unwrap_or(false);
            if helper(k) {
                return;
            }
            if k == Key::Escape && m.is_none() {
                *wait = None;
                return;
            }
            if let Some(s) = taken(m, k) {
                *no = Some(s.into());
                return;
            }
            if let Some(s) = mine {
                *no = Some(format!("{} es de tu script «{s}»", shown((m, k))));
                return;
            }
            *wait = None;
            if let Some(o) = owner {
                *clash = Some(((m, k), o, more));
                return;
            }
            ((m, k), more)
        };
        let mut v = if more { was } else { Vec::new() };
        v.retain(|x| *x != key);
        v.push(key);
        self.tune_set(Some(v));
    }

    pub fn tune_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        let Some(mut t) = self.tune.take() else { return };
        let accent = self.cfg.accent;
        struct Line {
            icon: Option<Icon>,
            text: String,
            on: Option<bool>,
            /// Lo de la derecha, y si es lo que se ha cambiado.
            end: String,
            own: bool,
        }
        let row = |text: &str| Line { icon: None, text: text.into(), on: None, end: String::new(), own: false };
        let (title, hint, rows): (&str, &str, Vec<Line>) = match &t.what {
            What::Keys { text, .. } => (
                "Atajos de teclado",
                "Escribe para buscar   Esc: cerrar",
                self.tuned(text)
                    .into_iter()
                    .map(|a| Line { end: self.cfg.keys_of(a).iter().map(|k| shown(*k)).collect::<Vec<_>>().join("   "), own: self.cfg.changed(a), ..row(ACTIONS.iter().find(|x| x.0 == a).unwrap().3) })
                    .collect(),
            ),
            What::Items(v) => ("Elementos del menú contextual", "Arrastra para ordenar   Espacio: poner o quitar   Esc: cerrar", v.iter().map(|i| Line { icon: i.icon.clone(), on: (!i.is_line()).then(|| self.item(&i.id)), end: i.from.clone(), ..row(&i.text) }).collect()),
            #[cfg(target_os = "linux")]
            What::Themes(v) => (
                "Iconos",
                "Intro: usar estos   Esc: cerrar",
                v.iter().map(|x| Line { on: Some(self.prefs.iconos_tema.as_deref().unwrap_or("") == x.0), end: if x.0.is_empty() { String::new() } else { x.0.clone() }, ..row(&x.1) }).collect(),
            ),
        };
        t.sel = t.sel.min(rows.len().saturating_sub(1));
        let keys = matches!(t.what, What::Keys { .. });
        let items = matches!(t.what, What::Items(_));
        let (top, foot) = if keys { (68.0, 34.0) } else if items { (36.0, 34.0) } else { (36.0, 4.0) };
        let want = if keys { 560.0 } else { top + foot + rows.len() as f32 * ROW };
        let r = Rect::from_center_size(main.center(), vec2((main.width() - 60.0).min(620.0), want.min(main.height() - 40.0))).round();
        let (mut click, mut act) = (None, None);
        egui::Area::new(egui::Id::unique("afinar")).order(egui::Order::Tooltip).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            let p = ui.painter().clone();
            p.rect(r, 0.0, *BG2, Stroke::new(1.0, accent), StrokeKind::Outside);
            line(&p, pos2(r.left() + 14.0, r.top() + 17.0), title, sans(13.5), *TEXT, r.width() / 2.0);
            p.text(pos2(r.right() - 14.0, r.top() + 17.0), Align2::RIGHT_CENTER, hint, sans(12.0), *DIM);
            if let What::Keys { text, .. } = &t.what {
                let b = Rect::from_min_size(r.min + vec2(12.0, 34.0), vec2(r.width() - 24.0, 26.0));
                p.rect(b, 0.0, *BG, Stroke::new(1.0, *LINE), StrokeKind::Inside);
                let empty = text.is_empty();
                line(&p, pos2(b.left() + 8.0, b.center().y), if empty { "Nombre de la acción o atajo" } else { text }, sans(13.0), if empty { *DIM } else { *TEXT }, b.width() - 16.0);
            }
            let list = Rect::from_min_max(pos2(r.left(), r.top() + top), pos2(r.right(), r.bottom() - foot));
            ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
                ui.set_clip_rect(list);
                ui.spacing_mut().item_spacing.y = 0.0;
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    if let (Some(_), Some(m)) = (t.drag, ui.input(|i| i.pointer.interact_pos())) {
                        let by = if m.y < list.top() + ROW { 8.0 } else if m.y > list.bottom() - ROW { -8.0 } else { 0.0 };
                        if by != 0.0 {
                            ui.scroll_with_delta(vec2(0.0, by));
                            ui.ctx().request_repaint();
                        }
                    }
                    for (i, l) in rows.iter().enumerate() {
                        let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), if items { Sense::click_and_drag() } else { Sense::click() });
                        let p = ui.painter();
                        if items {
                            if resp.drag_started() {
                                (t.drag, t.sel) = (Some((i, i)), i);
                            }
                            if let (Some(d), Some(m)) = (&mut t.drag, ui.input(|i| i.pointer.interact_pos())) {
                                // La mitad de arriba de una fila es delante de ella.
                                if rr.y_range().contains(m.y) {
                                    d.1 = if m.y < rr.center().y { i } else { i + 1 };
                                }
                                if d.1 == i || d.1 == i + 1 && i + 1 == rows.len() {
                                    p.hline(rr.x_range(), if d.1 == i { rr.top() + 1.0 } else { rr.bottom() - 1.0 }, Stroke::new(2.0, accent));
                                }
                            }
                        }
                        if i == t.sel {
                            p.rect_filled(rr, 0.0, accent.gamma_multiply(0.35));
                            if t.reveal {
                                ui.scroll_to_rect(rr, None);
                            }
                        } else if resp.hovered() {
                            p.rect_filled(rr, 0.0, *HOVER);
                        }
                        let p = ui.painter();
                        let (y, mut x) = (rr.center().y, rr.left() + 14.0);
                        if items && l.on.is_none() {
                            p.hline(rr.x_range().shrink(14.0), y, Stroke::new(1.0, *DIM));
                        }
                        if let Some(on) = l.on {
                            let b = Rect::from_center_size(pos2(x + 7.0, y), vec2(14.0, 14.0));
                            p.rect(b, 0.0, if on { accent } else { *BG }, Stroke::new(1.0, if on { accent } else { *DIM }), StrokeKind::Inside);
                            if on {
                                let c = b.center();
                                p.add(egui::Shape::line(vec![c + vec2(-3.5, 0.0), c + vec2(-1.0, 3.0), c + vec2(4.0, -3.0)], Stroke::new(1.6, *TEXT)));
                            }
                            x += 26.0;
                        }
                        if let Some(ic) = &l.icon {
                            self.icons.draw(p, pos2(x + 8.0, y), 16.0, ic.clone(), false);
                            x += 26.0;
                        }
                        let (mut end, mut color) = (l.end.clone(), if l.own { accent } else { *DIM });
                        if let What::Keys { wait, clash, .. } = &t.what {
                            if i == t.sel && wait.is_some() {
                                (end, color) = ("Pulsa las teclas…   Esc: dejarlo".into(), *TEXT);
                            } else if let Some((k, o, _)) = clash.as_ref().filter(|_| i == t.sel) {
                                let o = ACTIONS.iter().find(|a| a.0 == *o).unwrap().3;
                                (end, color) = (format!("{} es de «{o}».   Intro: quitárselo   Esc: dejarlo", shown(*k)), *TEXT);
                            } else if end.is_empty() {
                                end = "sin atajo".into();
                            }
                        }
                        let g = p.text(pos2(rr.right() - 16.0, y), Align2::RIGHT_CENTER, end, sans(12.5), color);
                        line(p, pos2(x, y), &l.text, sans(13.0), *TEXT, g.left() - x - 12.0);
                        if resp.clicked() {
                            click = Some(i);
                        }
                    }
                });
            });
            if keys || items {
                let no = if let What::Keys { no, .. } = &t.what { no.as_ref() } else { None };
                let f = r.with_min_y(r.bottom() - foot);
                p.hline(f.x_range(), f.top() + 0.5, Stroke::new(1.0, *LINE));
                if let Some(s) = no {
                    line(&p, pos2(f.left() + 14.0, f.center().y), s, sans(12.5), *TEXT, f.width() - 28.0);
                } else {
                    let mut x = f.left() + 6.0;
                    let own = [(Key::Enter, "Cambiar (Intro)"), (Key::Insert, "Añadir otro (Insert)"), (Key::Delete, "Dejar sin atajo (Supr)"), (Key::F5, "El de siempre (F5)")];
                    let order = [(Key::ArrowUp, "Subir (Alt+↑)"), (Key::ArrowDown, "Bajar (Alt+↓)"), (Key::Insert, "Poner una raya (Insert)"), (Key::Delete, "Quitar la raya (Supr)"), (Key::F5, "Orden de siempre (F5)")];
                    for (k, s) in if keys { own.to_vec() } else { order.to_vec() } {
                        let w = p.layout_no_wrap(s.into(), sans(12.5), *DIM).size().x + 20.0;
                        let b = Rect::from_min_size(pos2(x, f.top() + 5.0), vec2(w, f.height() - 9.0));
                        let resp = ui.interact(b, ui.scope_id().with(s), Sense::click());
                        p.text(b.center(), Align2::CENTER_CENTER, s, sans(12.5), if resp.hovered() { *TEXT } else { *DIM });
                        if resp.clicked() {
                            act = Some(k);
                        }
                        x += w;
                    }
                }
            }
        });
        t.reveal = false;
        // Cerca del borde, la lista se mueve sola al arrastrar; al soltar, cae donde esta la linea.
        let drop = if ui.input(|i| i.pointer.any_released()) { t.drag.take() } else { None };
        let waiting = t.waiting();
        let out = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p)));
        if waiting && (click.is_some() || act.is_some() || out) {
            // Con el raton en otra cosa, se deja de esperar.
            if let What::Keys { wait, clash, .. } = &mut t.what {
                (*wait, *clash) = (None, None);
            }
        } else if out {
            return;
        }
        if let Some(i) = click {
            t.sel = i;
        }
        self.tune = Some(t);
        if click.is_some() {
            self.tune_go();
        }
        if let Some((from, to)) = drop.filter(|d| d.1 != d.0 && d.1 != d.0 + 1) {
            self.item_move(from, to);
        }
        if let Some(k) = act {
            self.tune_key(if matches!(k, Key::ArrowUp | Key::ArrowDown) { Modifiers::ALT } else { Modifiers::NONE }, k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn teclas_que_no_se_tocan() {
        let n = Modifiers::NONE;
        assert!(taken(n, Key::Enter).is_some() && taken(Modifiers::SHIFT, Key::ArrowUp).is_some() && taken(n, Key::A).is_some() && taken(n, Key::Num3).is_some() && taken(Modifiers::CTRL, Key::Plus).is_some());
        assert!(taken(Modifiers::CTRL, Key::A).is_none() && taken(n, Key::F3).is_none() && taken(n, Key::Space).is_none() && taken(n, Key::Slash).is_none() && taken(Modifiers::ALT, Key::Home).is_none());
        // Ninguno de los de siempre es de los prohibidos.
        let c = crate::config::Config::from_dir(None, true);
        assert!(ACTIONS.iter().flat_map(|a| c.keys_of(a.0)).all(|(m, k)| taken(m, k).is_none()));
    }
}
