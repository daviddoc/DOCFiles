//! El menu contextual, con el raton o con el teclado: en los paneles y en el buscador.

use std::path::{Path, PathBuf};

use core_remote::arch;
use core_vfs::SortBy;
use eframe::egui::{self, pos2, vec2, Align2, Key, Pos2, Rect, Sense, Stroke, StrokeKind};
use platform::apps::Program;

use crate::app::{App, Cmd};
use crate::config::Action;
use crate::icons::Icon;
use crate::tab::{name_of, Mode};
use crate::view::{line, sans, BG2, DIM, HOVER, LINE, TEXT};

const ROW: f32 = 25.0;
const GAP: f32 = 9.0;

pub enum Sub {
    With(Vec<PathBuf>),
    #[cfg(target_os = "linux")]
    Every(Vec<PathBuf>),
    Sort,
}

enum What {
    Line,
    Do(Vec<Cmd>),
    Sub(Sub),
}

struct Row {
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
}

pub struct Menu {
    levels: Vec<Level>,
    /// Lo ultimo que señalo el raton: quieto, manda el teclado.
    mouse: Option<Pos2>,
}

fn row(text: impl Into<String>, cmds: Vec<Cmd>) -> Row {
    Row { text: text.into(), key: String::new(), icon: None, on: false, what: What::Do(cmds) }
}
fn sub(text: &str, s: Sub) -> Row {
    Row { what: What::Sub(s), ..row(text, Vec::new()) }
}
fn split() -> Row {
    Row { what: What::Line, ..row("", Vec::new()) }
}

impl Level {
    fn new(rows: Vec<Row>, at: Pos2, from: usize) -> Self {
        Self { rows, sel: None, at, rect: Rect::NOTHING, off: 0.0, reveal: true, from, left: f32::NAN }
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
            if !matches!(self.rows[i as usize].what, What::Line) {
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
        if let Some(i) = (0..n).map(|k| (from + k) % n).find(|i| !matches!(self.rows[*i].what, What::Line) && core_vfs::plain(&self.rows[*i].text).starts_with(&c)) {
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
        let mut l = Level::new(rows, at.or(self.menu_at).unwrap_or(pos2(200.0, 200.0)), 0);
        if at.is_none() {
            l.step(1);
        }
        self.menu = Some(Menu { levels: vec![l], mouse: None });
    }

    fn act_row(&self, text: &str, a: Action) -> Row {
        Row { key: self.cfg.key_text(a), ..row(text, vec![Cmd::Do(a)]) }
    }

    fn pane_menu(&mut self) -> Vec<Row> {
        let side = self.focus;
        let t = self.layout.group(side).tab();
        let (flat, dir) = (t.mode != Mode::Columns, t.dir().to_path_buf());
        let c = t.col();
        let paths = c.selected();
        let one = c.cursor.filter(|i| c.sel.contains(i)).or(c.sel.first().copied()).and_then(|i| Some((c.path(i)?, c.entries[i].dir)));
        let local = |p: &Path| !core_remote::is_remote(p);
        let Some((p, is_dir)) = one.filter(|_| !paths.is_empty()) else { return self.empty_menu(&dir) };
        let files = paths.iter().all(|p| !core_remote::is_remote(p)) || !is_dir && paths.len() == 1;
        let mut v = Vec::new();
        let zip = (!is_dir).then(|| arch::enter(&p)).flatten();
        if is_dir {
            if flat {
                v.push(row("Abrir", vec![Cmd::Go(side, p.clone())]));
            }
            v.push(row("Abrir en otra pestaña", vec![Cmd::NewTab(side, p.clone())]));
            v.push(row("Abrir en el otro panel", vec![Cmd::GoOther(side, p.clone())]));
        } else if let Some(z) = &zip {
            v.push(row("Entrar", vec![Cmd::Open(p.clone())]));
            v.push(row("Abrir en otra pestaña", vec![Cmd::NewTab(side, z.clone())]));
        } else {
            v.push(row("Abrir", paths.iter().take(10).cloned().map(Cmd::OpenOut).collect()));
        }
        if is_dir || zip.is_some() {
            v.push(row("Abrir con el programa del sistema", vec![Cmd::OpenOut(p.clone())]));
        }
        if files && (!is_dir || cfg!(target_os = "linux")) {
            v.push(sub("Abrir con", Sub::With(paths.clone())));
        }
        let here = if is_dir { &p } else { &dir };
        if local(here) {
            v.push(Row { key: if is_dir { String::new() } else { self.cfg.key_text(Action::Terminal) }, ..row("Abrir terminal aquí", vec![Cmd::Terminal(here.clone())]) });
        }
        v.push(split());
        v.extend([("Cortar", Action::Cut), ("Copiar", Action::Copy), ("Pegar", Action::Paste)].map(|(t, a)| self.act_row(t, a)));
        v.push(split());
        v.extend([("Renombrar", Action::Rename), ("Renombrar en bloque…", Action::RenameMany), ("Copiar la ruta", Action::CopyPath), ("Añadir a la bandeja", Action::ToShelf)].map(|(t, a)| self.act_row(t, a)));
        if is_dir {
            v.push(row("Añadir a Lugares", vec![Cmd::Favorite(p)]));
        }
        v.push(split());
        v.push(self.act_row("Llevar a la papelera", Action::Trash));
        v
    }

    fn empty_menu(&self, dir: &Path) -> Vec<Row> {
        let hidden = self.loader.view.hidden;
        let mut v = vec![self.act_row("Crear…", Action::New), self.act_row("Pegar", Action::Paste), split()];
        if !core_remote::is_remote(dir) {
            v.push(self.act_row("Abrir terminal aquí", Action::Terminal));
        }
        v.push(row("Añadir esta carpeta a Lugares", vec![Cmd::Favorite(dir.into())]));
        v.push(split());
        v.push(sub("Ordenar por", Sub::Sort));
        v.push(Row { on: hidden, ..self.act_row("Mostrar archivos ocultos", Action::Hidden) });
        v.push(self.act_row("Actualizar", Action::Reload));
        v
    }

    fn found_menu(&self) -> Vec<Row> {
        let Some((p, is_dir)) = self.found() else { return Vec::new() };
        let Some(dir) = self.found_dir() else { return Vec::new() };
        let key = |a| self.cfg.key_text(a);
        let mut v = vec![Row { key: "Intro".into(), ..row("Abrir", vec![Cmd::Found(false)]) }, Row { key: "Ctrl+Intro".into(), ..row("Enseñar en su carpeta", vec![Cmd::Found(true)]) }];
        if !is_dir || cfg!(target_os = "linux") && !core_remote::is_remote(&p) {
            v.push(sub("Abrir con", Sub::With(vec![p])));
        }
        if !core_remote::is_remote(&dir) {
            v.push(Row { key: key(Action::Terminal), ..row("Abrir terminal aquí", vec![Cmd::Terminal(dir.clone())]) });
        }
        v.push(split());
        v.extend([("Cortar", Action::Cut), ("Copiar", Action::Copy)].map(|(t, a)| Row { key: key(a), ..row(t, vec![Cmd::FoundDo(a)]) }));
        if !arch::is_arch(&dir) {
            v.push(Row { key: key(Action::Paste), ..row(format!("Pegar en «{}»", name_of(&dir)), vec![Cmd::PasteInto(dir)]) });
        }
        v.push(split());
        v.extend([("Copiar la ruta", Action::CopyPath), ("Añadir a la bandeja", Action::ToShelf)].map(|(t, a)| Row { key: key(a), ..row(t, vec![Cmd::FoundDo(a)]) }));
        v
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
            #[cfg(target_os = "linux")]
            Sub::Every(files) => platform::apps::every().into_iter().map(|a| with(a, files)).collect(),
            Sub::Sort => {
                let now = self.loader.view.by;
                [(SortBy::Name, "Nombre"), (SortBy::Size, "Tamaño"), (SortBy::Date, "Fecha"), (SortBy::Type, "Tipo")].map(|(by, t)| Row { on: now == by, ..row(t, vec![Cmd::Sort(by)]) }).into()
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
            What::Line => {}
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
        let Some(mut m) = self.menu.take() else { return };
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
                let w = |t: &str, s: f32| if t.is_empty() { 0.0 } else { p.layout_no_wrap(t.into(), sans(s), TEXT).size().x };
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
                p.rect(r.expand(4.0), 0.0, BG2, Stroke::new(1.0, accent), StrokeKind::Inside);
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
                        p.hline(rr.x_range(), rr.center().y.round() + 0.5, Stroke::new(1.0, LINE));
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
                        p.rect_filled(rr, 0.0, HOVER);
                    }
                    let c = rr.center().y;
                    if let Some(ic) = &row.icon {
                        icons.draw(&p, pos2(rr.left() + 18.0, c), 16.0, ic.clone(), false);
                    } else if row.on {
                        let b = pos2(rr.left() + 18.0, c);
                        p.add(egui::Shape::line(vec![b + vec2(-4.0, 0.0), b + vec2(-1.0, 3.5), b + vec2(5.0, -3.5)], Stroke::new(1.6, TEXT)));
                    }
                    line(&p, pos2(rr.left() + left, c), &row.text, sans(13.0), TEXT, w - left - 24.0);
                    if matches!(row.what, What::Sub(_)) {
                        let a = pos2(rr.right() - 12.0, c);
                        p.add(egui::Shape::line(vec![a + vec2(-2.0, -4.0), a + vec2(2.0, 0.0), a + vec2(-2.0, 4.0)], Stroke::new(1.3, DIM)));
                    } else {
                        p.text(pos2(rr.right() - 10.0, c), Align2::RIGHT_CENTER, &row.key, sans(11.5), DIM);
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
}
