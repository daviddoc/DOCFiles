//! Fase 0 de DOCFiles: comprueba en un escritorio real lo unico que podia obligar a cambiar de biblioteca grafica.
//! Solo copia dentro de su carpeta de pruebas; no mueve, no borra y no sobrescribe nada.

mod wl;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Key, Pos2, Rect, Sense, Stroke, StrokeKind};

const BG: Color32 = Color32::from_rgb(0x12, 0x12, 0x14);
const BG2: Color32 = Color32::from_rgb(0x18, 0x18, 0x1B);
const LINE: Color32 = Color32::from_rgb(0x27, 0x27, 0x2A);
const TEXT: Color32 = Color32::from_rgb(0xE4, 0xE4, 0xE7);
const DIM: Color32 = Color32::from_rgb(0xA1, 0xA1, 0xAA);
const ACC: Color32 = Color32::from_rgb(0x3B, 0x82, 0xF6);
const OK: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
const TAB_H: f32 = 30.0;
const BAR_H: f32 = 26.0;
const ROW_H: f32 = 22.0;
const SIDE_W: f32 = 270.0;

struct Entry {
    name: String,
    dir: bool,
    size: u64,
}

struct Tab {
    /// `None`: la lista artificial de 100.000 elementos.
    dir: Option<PathBuf>,
    entries: Vec<Entry>,
    sel: BTreeSet<usize>,
    error: Option<String>,
}

impl Tab {
    fn open(dir: PathBuf) -> Self {
        let mut t = Self { dir: Some(dir), entries: Vec::new(), sel: BTreeSet::new(), error: None };
        t.reload();
        t
    }
    fn synthetic() -> Self {
        let entries = (0..100_000).map(|i| Entry { name: format!("elemento_{i:06}.txt"), dir: false, size: i * 37 % 900_000 }).collect();
        Self { dir: None, entries, sel: BTreeSet::new(), error: None }
    }
    fn reload(&mut self) {
        let Some(d) = &self.dir else { return };
        self.sel.clear();
        self.error = None;
        match std::fs::read_dir(d) {
            Ok(rd) => {
                self.entries = rd
                    .flatten()
                    .map(|e| {
                        let m = std::fs::metadata(e.path()).ok();
                        Entry { name: e.file_name().to_string_lossy().into_owned(), dir: m.as_ref().is_some_and(|m| m.is_dir()), size: m.map_or(0, |m| m.len()) }
                    })
                    .collect();
                self.entries.sort_by_cached_key(|e| (!e.dir, e.name.to_lowercase()));
            }
            Err(e) => {
                self.entries.clear();
                self.error = Some(e.to_string());
            }
        }
    }
    fn title(&self) -> String {
        match &self.dir {
            None => "100.000 elementos".into(),
            Some(d) => d.file_name().map_or("/".into(), |n| n.to_string_lossy().into_owned()),
        }
    }
}

struct TabGroup {
    tabs: Vec<Tab>,
    active: usize,
}

impl TabGroup {
    fn one(t: Tab) -> Self {
        Self { tabs: vec![t], active: 0 }
    }
    fn take(&mut self, i: usize) -> Tab {
        let t = self.tabs.remove(i);
        if self.active > i || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        t
    }
    fn insert(&mut self, i: usize, t: Tab) {
        let i = i.min(self.tabs.len());
        self.tabs.insert(i, t);
        self.active = i;
    }
}

/// El arbol del PRD: un panel o dos con divisor.
enum PaneLayout {
    Single(TabGroup),
    Split { left: TabGroup, right: TabGroup, ratio: f32 },
}

impl PaneLayout {
    fn group(&mut self, side: usize) -> &mut TabGroup {
        match self {
            Self::Single(g) => g,
            Self::Split { left, right, .. } => {
                if side == 0 {
                    left
                } else {
                    right
                }
            }
        }
    }
    fn is_split(&self) -> bool {
        matches!(self, Self::Split { .. })
    }
    /// Suelta la pestana `i` del unico panel en un borde. Si era la unica, se queda tambien donde estaba.
    fn split(&mut self, i: usize, to_right: bool) {
        let Self::Single(g) = self else { return };
        let moved = if g.tabs.len() > 1 { g.take(i) } else { g.tabs[0].dir.clone().map_or_else(Tab::synthetic, Tab::open) };
        let rest = std::mem::replace(g, TabGroup { tabs: Vec::new(), active: 0 });
        let moved = TabGroup::one(moved);
        let (left, right) = if to_right { (rest, moved) } else { (moved, rest) };
        *self = Self::Split { left, right, ratio: 0.5 };
    }
    /// Un panel sin pestanas desaparece. `true` si se ha pasado a un panel.
    fn collapse(&mut self) -> bool {
        let Self::Split { left, right, .. } = self else { return false };
        let keep = if left.tabs.is_empty() {
            right
        } else if right.tabs.is_empty() {
            left
        } else {
            return false;
        };
        let g = std::mem::replace(keep, TabGroup { tabs: Vec::new(), active: 0 });
        *self = Self::Single(g);
        true
    }
    fn join(&mut self) {
        if let Self::Split { left, right, .. } = self {
            left.tabs.append(&mut right.tabs);
            self.collapse();
        }
    }
}

const TESTS: [(&str, &str); 6] = [
    ("Recibir archivos", "Arrastra un archivo de Dolphin a un panel"),
    ("Recibir del navegador", "Arrastra una imagen o un enlace de una web"),
    ("Enviar a otra aplicación", "Arrastra un archivo de aquí a Dolphin o a una web"),
    ("Entre paneles", "Arrastra un archivo de un panel al otro"),
    ("Dividir", "Arrastra una pestaña al borde izquierdo o derecho"),
    ("Volver a un panel", "Arrastra la última pestaña al otro panel, o ciérrala"),
];

struct App {
    t0: Instant,
    first_ms: Option<f64>,
    dnd: Result<wl::Dnd, String>,
    root: PathBuf,
    layout: PaneLayout,
    tab_drag: Option<(usize, usize)>,
    /// Arrastre del sistema sobre la ventana: donde esta y que ofrece.
    over: Option<(Pos2, Vec<String>)>,
    /// Tras iniciar un arrastre el compositor se queda con el raton: hay que decirle a egui que el boton se solto.
    release_pointer: bool,
    own_landed_here: bool,
    done: [bool; 6],
    log: Vec<String>,
    copied: (Sender<String>, Receiver<String>),
    dirs: Vec<(Rect, PathBuf)>,
    panes: Vec<Rect>,
    gpu: String,
    auto: Option<(u32, f64, f32)>,
    scroll_ms: Option<f64>,
    status: String,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, t0: Instant) -> Self {
        let mut v = egui::Visuals::dark();
        v.panel_fill = BG;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACC;
        cc.egui_ctx.set_visuals(v);
        let ctx = cc.egui_ctx.clone();
        let dnd = wl::Dnd::new(cc, move || ctx.request_repaint());
        let gpu = cc.gl.as_ref().map_or("?".into(), |gl| {
            use eframe::glow::HasContext;
            // SAFETY: el contexto GL es el de la ventana y esta activo aqui.
            unsafe { gl.get_parameter_string(eframe::glow::RENDERER) }
        });
        let root = make_root();
        let layout = PaneLayout::Single(TabGroup { tabs: vec![Tab::open(root.join("A")), Tab::open(root.join("B"))], active: 0 });
        Self {
            t0, first_ms: None, dnd, root, layout, tab_drag: None, over: None, release_pointer: false, own_landed_here: false,
            done: [false; 6], log: Vec::new(), copied: std::sync::mpsc::channel(), dirs: Vec::new(), panes: Vec::new(), gpu,
            auto: None, scroll_ms: None, status: "Haz las seis pruebas de la derecha; se marcan solas.".into(),
        }
    }

    fn note(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.log.push(format!("{:>7.1} s  {}", self.t0.elapsed().as_secs_f32(), self.status));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let mut evs = Vec::new();
        if let Ok(d) = &self.dnd {
            evs.extend(d.rx.try_iter());
        }
        for e in evs {
            match e {
                wl::Ev::Enter { mimes, x, y } => {
                    self.log.push(format!("{:>7.1} s  entra un arrastre: {}", self.t0.elapsed().as_secs_f32(), mimes.join(" | ")));
                    self.over = Some((pos2(x, y), mimes));
                }
                wl::Ev::Motion { x, y } => {
                    if let Some(o) = &mut self.over {
                        o.0 = pos2(x, y);
                    }
                }
                wl::Ev::Leave => self.over = None,
                wl::Ev::DropFailed(e) => self.note(format!("No se pudo soltar: {e}")),
                wl::Ev::SourceEnd(ok) => {
                    if !ok {
                        self.note("Arrastre cancelado");
                    } else if !std::mem::take(&mut self.own_landed_here) {
                        self.done[2] = true;
                        self.note("Otra aplicación aceptó el archivo");
                    }
                }
                wl::Ev::Drop { x, y, mime, data, own } => self.dropped(pos2(x, y), &mime, data, own, ctx),
            }
        }
        while let Ok(s) = self.copied.1.try_recv() {
            self.note(s);
            for side in 0..=usize::from(self.layout.is_split()) {
                self.layout.group(side).tabs.iter_mut().for_each(Tab::reload);
            }
        }
    }

    fn dropped(&mut self, at: Pos2, mime: &str, data: Vec<u8>, own: bool, ctx: &egui::Context) {
        self.own_landed_here = own;
        let Some(dest) = self.target(at) else { return self.note("Suéltalo sobre un panel") };
        // La unica escritura permitida es dentro de la carpeta de pruebas.
        if !dest.starts_with(&self.root) {
            return self.note("Aquí no se copia: esta prueba solo escribe en su carpeta prueba-docfiles");
        }
        let (files, other) = if mime == wl::URI { wl::parse_uris(&data) } else { Default::default() };
        if !files.is_empty() {
            if files.iter().all(|f| f.parent() == Some(&dest)) {
                return self.note("Ya estaba en esa carpeta");
            }
            self.done[if own { 3 } else { 0 }] = true;
            self.note(format!("Copiando {} elemento(s)…", files.len()));
            let (tx, ctx) = (self.copied.0.clone(), ctx.clone());
            std::thread::spawn(move || {
                let bad: Vec<String> = files.iter().filter_map(|f| copy_into(f, &dest).err().map(|e| format!("{}: {e}", f.display()))).collect();
                let _ = tx.send(if bad.is_empty() { format!("Copiado(s) {} en {}", files.len(), dest.display()) } else { format!("Con errores: {}", bad.join("; ")) });
                ctx.request_repaint();
            });
        } else {
            let (name, bytes) = match mime.strip_prefix("image/") {
                _ if wl::file_name(mime).is_some() => (wl::file_name(mime).unwrap(), data),
                Some(ext) => (format!("imagen.{}", ext.split([';', '+']).next().unwrap_or("bin")), data),
                None if !other.is_empty() => ("enlace.txt".into(), other.join("\n").into_bytes()),
                None => ("texto.txt".into(), data),
            };
            let to = free_name(&dest, &name);
            match std::fs::write(&to, bytes) {
                Ok(()) => {
                    self.done[1] = true;
                    let _ = self.copied.0.send(format!("Guardado {} (llegó como {mime})", to.display()));
                    ctx.request_repaint();
                }
                Err(e) => self.note(format!("No se pudo guardar: {e}")),
            }
        }
    }

    /// La carpeta que recibe lo que se suelte en `at`: una carpeta de la lista o la del panel.
    fn target(&mut self, at: Pos2) -> Option<PathBuf> {
        if let Some((_, p)) = self.dirs.iter().find(|(r, _)| r.contains(at)) {
            return Some(p.clone());
        }
        let side = self.panes.iter().position(|r| r.contains(at))?;
        let g = self.layout.group(side);
        g.tabs[g.active].dir.clone()
    }

    fn report(&self) -> String {
        let env = |k: &str| std::env::var(k).unwrap_or_else(|_| "?".into());
        let mut s = format!(
            "INFORME FASE 0 DOCFILES {}\nEscritorio: {} | sesión: {} | GPU: {}\nArrastre Wayland: {}\nPrimer fotograma: {:.0} ms\nMemoria privada: {}\n",
            env!("CARGO_PKG_VERSION"), env("XDG_CURRENT_DESKTOP"), env("XDG_SESSION_TYPE"), self.gpu,
            self.dnd.as_ref().map_or_else(|e| format!("NO ({e})"), |_| "sí".into()),
            self.first_ms.unwrap_or(0.0), private_mb().map_or("?".into(), |m| format!("{m:.0} MB")),
        );
        if let Some(m) = self.scroll_ms {
            s += &format!("Desplazar 100.000 elementos: {m:.2} ms de CPU por fotograma\n");
        }
        for (t, d) in TESTS.iter().zip(self.done) {
            s += &format!("[{}] {}\n", if d { "x" } else { " " }, t.0);
        }
        s + "\nRegistro:\n" + &self.log.join("\n") + "\n"
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui, side: usize, r: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, BG2);
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, LINE));
        let mut x = r.left();
        let n = self.layout.group(side).tabs.len();
        let (mut close, mut active) = (None, None);
        let width = ((r.width() - 30.0) / n.max(1) as f32).clamp(48.0, 170.0);
        for i in 0..n {
            let g = self.layout.group(side);
            let (title, on) = (g.tabs[i].title(), g.active == i);
            let tr = Rect::from_min_size(pos2(x, r.top()), vec2(width, r.height() - 1.0));
            let resp = ui.interact(tr, ui.scope_id().with(("tab", side, i)), Sense::click_and_drag());
            let cr = Rect::from_center_size(pos2(tr.right() - 14.0, tr.center().y), vec2(18.0, 18.0));
            let c = ui.interact(cr, ui.scope_id().with(("cerrar", side, i)), Sense::click());
            if on {
                p.rect_filled(tr, 0.0, BG);
                p.hline(tr.x_range(), tr.top() + 1.0, Stroke::new(2.0, ACC));
            }
            p.vline(tr.right(), tr.y_range(), Stroke::new(1.0, LINE));
            p.with_clip_rect(tr.with_max_x(tr.right() - 26.0)).text(pos2(tr.left() + 10.0, tr.center().y), Align2::LEFT_CENTER, title, FontId::proportional(13.0), if on { TEXT } else { DIM });
            p.text(cr.center(), Align2::CENTER_CENTER, "×", FontId::proportional(15.0), if c.hovered() { TEXT } else { DIM });
            if c.clicked() {
                close = Some(i);
            } else if resp.clicked() {
                active = Some(i);
            }
            if resp.drag_started_by(egui::PointerButton::Primary) {
                self.tab_drag = Some((side, i));
            }
            x += width;
        }
        let pr = Rect::from_min_size(pos2(x, r.top()), vec2(28.0, r.height()));
        let plus = ui.interact(pr, ui.scope_id().with(("mas", side)), Sense::click());
        p.text(pr.center(), Align2::CENTER_CENTER, "+", FontId::proportional(16.0), if plus.hovered() { TEXT } else { DIM });
        let root = self.root.clone();
        let g = self.layout.group(side);
        if let Some(i) = active {
            g.active = i;
        }
        if plus.clicked() {
            let n = g.tabs.len();
            g.insert(n, Tab::open(root));
        }
        if let Some(i) = close {
            self.close_tab(side, i);
        }
    }

    fn close_tab(&mut self, side: usize, i: usize) {
        if !self.layout.is_split() && self.layout.group(0).tabs.len() == 1 {
            return;
        }
        self.layout.group(side).take(i);
        if self.layout.collapse() {
            self.done[5] = true;
            self.note("De vuelta a un panel");
        }
    }

    fn pane(&mut self, ui: &mut egui::Ui, side: usize, r: Rect) {
        let head = Rect::from_min_size(r.min, vec2(r.width(), BAR_H));
        let list = r.with_min_y(head.bottom());
        let over = self.over.as_ref().map(|o| o.0);
        let p = ui.painter().clone();
        let parent = {
            let g = self.layout.group(side);
            g.tabs[g.active].dir.as_deref().and_then(Path::parent).map(Path::to_path_buf)
        };
        let ur = Rect::from_min_size(head.min, vec2(28.0, BAR_H));
        let up = ui.interact(ur, ui.scope_id().with(("subir", side)), Sense::click()).on_hover_text("Subir una carpeta");
        let us = Stroke::new(1.3, if up.hovered() { TEXT } else { DIM });
        for x in [-4.0, 4.0] {
            p.line_segment([ur.center() + vec2(x, -1.0), ur.center() + vec2(0.0, -5.0)], us);
        }
        p.vline(ur.center().x, ur.center().y - 5.0..=ur.center().y + 5.0, us);
        let g = self.layout.group(side);
        let path = g.tabs[g.active].dir.as_ref().map_or("Lista artificial, sin archivos reales".into(), |d| d.display().to_string());
        p.with_clip_rect(head).text(pos2(ur.right() + 2.0, head.center().y), Align2::LEFT_CENTER, path, FontId::proportional(12.5), DIM);
        p.hline(r.x_range(), head.bottom() - 0.5, Stroke::new(1.0, LINE));

        let mut open = up.clicked().then_some(parent).flatten();
        let mut drag = None;
        let mut dirs = Vec::new();
        let auto = self.auto.map(|a| a.2);
        let tab = {
            let a = g.active;
            &mut g.tabs[a]
        };
        let id = ui.scope_id().with(("lista", side, tab.dir.clone()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(list).id_salt(id), |ui| {
            ui.set_clip_rect(list);
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Some(e) = &tab.error {
                ui.label(format!("  No se puede leer: {e}"));
                return;
            }
            let mut sa = egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL | egui::scroll_area::ScrollSource::SCROLL_BAR);
            if let (Some(off), None) = (auto, &tab.dir) {
                sa = sa.vertical_scroll_offset(off);
            }
            sa.show_rows(ui, ROW_H, tab.entries.len(), |ui, range| {
                for i in range {
                    let e = &tab.entries[i];
                    let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click_and_drag());
                    let sel = tab.sel.contains(&i);
                    let full = tab.dir.as_ref().map(|d| d.join(&e.name));
                    let hot = e.dir && over.is_some_and(|o| rr.contains(o));
                    let p = ui.painter();
                    if sel {
                        p.rect_filled(rr, 0.0, ACC.gamma_multiply(0.35));
                    } else if resp.hovered() {
                        p.rect_filled(rr, 0.0, BG2);
                    }
                    if hot {
                        p.rect_stroke(rr.shrink(1.0), 0.0, Stroke::new(1.0, ACC), StrokeKind::Inside);
                    }
                    icon(p, pos2(rr.left() + 16.0, rr.center().y), e.dir);
                    p.with_clip_rect(rr.with_max_x(rr.right() - 90.0).intersect(list)).text(pos2(rr.left() + 32.0, rr.center().y), Align2::LEFT_CENTER, &e.name, FontId::proportional(13.0), TEXT);
                    if !e.dir {
                        p.text(pos2(rr.right() - 14.0, rr.center().y), Align2::RIGHT_CENTER, size(e.size), FontId::monospace(12.0), DIM);
                    }
                    if e.dir {
                        if let Some(f) = &full {
                            dirs.push((rr.intersect(list), f.clone()));
                        }
                    }
                    if resp.double_clicked() && e.dir {
                        open = full;
                    } else if resp.clicked() {
                        if !ui.input(|i| i.modifiers.command) {
                            tab.sel.clear();
                        }
                        if !tab.sel.remove(&i) {
                            tab.sel.insert(i);
                        }
                    } else if resp.drag_started_by(egui::PointerButton::Primary) && tab.dir.is_some() {
                        if !sel {
                            tab.sel.clear();
                            tab.sel.insert(i);
                        }
                        drag = Some(tab.sel.iter().map(|&i| tab.dir.as_ref().unwrap().join(&tab.entries[i].name)).collect::<Vec<_>>());
                    }
                }
            });
        });
        if over.is_some_and(|o| list.contains(o)) && !dirs.iter().any(|(r, _)| over.is_some_and(|o| r.contains(o))) {
            p.rect_stroke(list.shrink(1.0), 0.0, Stroke::new(2.0, ACC), StrokeKind::Inside);
        }
        self.dirs.extend(dirs);
        if let Some(d) = open {
            let g = self.layout.group(side);
            g.tabs[g.active] = Tab::open(d);
        }
        if let Some(paths) = drag {
            self.own_landed_here = false;
            let n = paths.len();
            match &self.dnd {
                Ok(d) => {
                    d.start(paths);
                    self.release_pointer = true;
                    self.note(format!("Arrastrando {n} elemento(s)…"));
                }
                Err(e) => {
                    let e = format!("Sin arrastre: {e}");
                    self.note(e);
                }
            }
        }
    }

    /// Mientras se arrastra una pestana: la zona translucida, y al soltar, lo que toque.
    fn tab_dragging(&mut self, ui: &mut egui::Ui, area: Rect, bars: &[Rect]) {
        let Some((from, i)) = self.tab_drag else { return };
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let pos = ui.input(|i| i.pointer.interact_pos()).unwrap_or(Pos2::ZERO);
        let title = self.layout.group(from).tabs[i].title();
        let split = self.layout.is_split();
        enum Do {
            Split(bool),
            Move(usize, usize),
            Nothing,
        }
        let over_bar = bars.iter().position(|b| b.contains(pos));
        let edge = (area.width() * 0.25).min(260.0);
        let (what, zone) = if let Some(s) = over_bar {
            let n = self.layout.group(s).tabs.len();
            let w = ((bars[s].width() - 30.0) / n.max(1) as f32).clamp(48.0, 170.0);
            let at = (((pos.x - bars[s].left()) / w) as usize).min(n);
            (Do::Move(s, at), None)
        } else if !area.contains(pos) {
            (Do::Nothing, None)
        } else if !split && pos.x < area.left() + edge {
            (Do::Split(false), Some(area.with_max_x(area.center().x)))
        } else if !split && pos.x > area.right() - edge {
            (Do::Split(true), Some(area.with_min_x(area.center().x)))
        } else if split {
            match self.panes.iter().position(|r| r.contains(pos)) {
                Some(s) if s != from => (Do::Move(s, usize::MAX), Some(self.panes[s])),
                _ => (Do::Nothing, None),
            }
        } else {
            (Do::Nothing, None)
        };
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("arrastre-pestana")));
        if let Some(z) = zone {
            p.rect(z.shrink(4.0), 0.0, ACC.gamma_multiply(0.22), Stroke::new(1.0, ACC), StrokeKind::Inside);
        }
        let gr = Rect::from_min_size(pos + vec2(12.0, 8.0), vec2(150.0, 26.0));
        p.rect(gr, 0.0, BG2, Stroke::new(1.0, ACC), StrokeKind::Inside);
        p.with_clip_rect(gr).text(pos2(gr.left() + 8.0, gr.center().y), Align2::LEFT_CENTER, title, FontId::proportional(13.0), TEXT);
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.tab_drag = None;
            return;
        }
        if !ui.input(|i| i.pointer.any_released()) {
            return;
        }
        self.tab_drag = None;
        match what {
            Do::Split(right) => {
                self.layout.split(i, right);
                self.done[4] = true;
                self.note("Ventana dividida");
            }
            Do::Move(to, at) => {
                let t = self.layout.group(from).take(i);
                self.layout.group(to).insert(at, t);
                if self.layout.collapse() {
                    self.done[5] = true;
                    self.note("De vuelta a un panel");
                }
            }
            Do::Nothing => {}
        }
    }

    fn side_panel(&mut self, ui: &mut egui::Ui, r: Rect) {
        ui.painter().rect_filled(r, 0.0, BG2);
        ui.painter().vline(r.left() + 0.5, r.y_range(), Stroke::new(1.0, LINE));
        ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink(14.0)), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(egui::RichText::new("Pruebas de la fase 0").size(15.0).strong());
            ui.add_space(6.0);
            for (n, (t, how)) in TESTS.iter().enumerate() {
                let d = self.done[n];
                ui.horizontal(|ui| {
                    let (b, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
                    let (c, p) = (b.center(), ui.painter());
                    if d {
                        p.line_segment([c + vec2(-5.0, 0.0), c + vec2(-1.5, 4.0)], Stroke::new(1.8, OK));
                        p.line_segment([c + vec2(-1.5, 4.0), c + vec2(5.0, -4.0)], Stroke::new(1.8, OK));
                    } else {
                        p.circle_stroke(c, 4.5, Stroke::new(1.2, DIM));
                    }
                    ui.label(egui::RichText::new(*t).size(13.5).color(if d { OK } else { TEXT }));
                });
                ui.label(egui::RichText::new(*how).size(12.0).color(DIM));
                ui.add_space(5.0);
            }
            if let Err(e) = &self.dnd {
                ui.label(egui::RichText::new(format!("Arrastre no disponible: {e}")).color(Color32::from_rgb(0xF8, 0x71, 0x71)));
            }
            ui.add_space(4.0);
            if ui.button("Medir con 100.000 elementos").clicked() {
                let g = self.layout.group(0);
                let n = g.tabs.len();
                g.insert(n, Tab::synthetic());
                self.auto = Some((0, 0.0, 0.0));
            }
            if ui.button("Guardar informe").clicked() {
                let to = self.root.join("informe-fase0.txt");
                let s = self.report();
                match std::fs::write(&to, s) {
                    Ok(()) => self.note(format!("Informe en {}", to.display())),
                    Err(e) => self.note(format!("No se pudo guardar: {e}")),
                }
            }
            if let Some(m) = self.scroll_ms {
                ui.label(egui::RichText::new(format!("{m:.2} ms de CPU por fotograma")).size(12.0).color(DIM));
            }
        });
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        if std::mem::take(&mut self.release_pointer) {
            let pos = raw.events.iter().rev().find_map(|e| if let egui::Event::PointerMoved(p) = e { Some(*p) } else { None }).unwrap_or(pos2(-1.0, -1.0));
            raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
            raw.events.push(egui::Event::PointerGone);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let t = Instant::now();
        if self.first_ms.is_none() {
            self.first_ms = Some(self.t0.elapsed().as_secs_f64() * 1e3);
        }
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        let full = ctx.content_rect();
        ui.painter().rect_filled(full, 0.0, BG);
        let status = full.with_min_y(full.bottom() - BAR_H);
        let body = full.with_max_y(status.top());
        let side = body.with_min_x(body.right() - SIDE_W);
        let main = body.with_max_x(side.left());

        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Backslash)) {
            if self.layout.is_split() {
                self.layout.join();
            } else {
                let a = self.layout.group(0).active;
                self.layout.split(a, true);
            }
        }

        let split_x = match &self.layout {
            PaneLayout::Split { ratio, .. } => Some((main.left() + main.width() * ratio).round()),
            _ => None,
        };
        let cols: Vec<Rect> = match split_x {
            Some(x) => vec![main.with_max_x(x), main.with_min_x(x + 1.0)],
            None => vec![main],
        };
        self.dirs.clear();
        let bars: Vec<Rect> = cols.iter().map(|c| Rect::from_min_size(c.min, vec2(c.width(), TAB_H))).collect();
        self.panes = cols.iter().map(|c| c.with_min_y(c.top() + TAB_H)).collect();
        for s in 0..cols.len() {
            if s == 1 && !self.layout.is_split() {
                break;
            }
            self.tab_bar(ui, s, bars[s]);
            if s == 1 && !self.layout.is_split() {
                break;
            }
            self.pane(ui, s, self.panes[s]);
        }
        if let Some(x) = split_x {
            let r = Rect::from_min_max(pos2(x - 3.0, main.top() + TAB_H), pos2(x + 4.0, main.bottom()));
            let d = ui.interact(r, ui.scope_id().with("divisor"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            ui.painter().vline(x + 0.5, main.y_range(), Stroke::new(1.0, if d.hovered() || d.dragged() { ACC } else { LINE }));
            if let (true, Some(p), PaneLayout::Split { ratio, .. }) = (d.dragged(), d.interact_pointer_pos(), &mut self.layout) {
                *ratio = ((p.x - main.left()) / main.width()).clamp(0.15, 0.85);
            }
        }
        self.tab_dragging(ui, main.with_min_y(main.top() + TAB_H), &bars);
        self.side_panel(ui, side);
        ui.painter().rect_filled(status, 0.0, BG2);
        ui.painter().hline(status.x_range(), status.top() + 0.5, Stroke::new(1.0, LINE));
        ui.painter().with_clip_rect(status).text(pos2(status.left() + 10.0, status.center().y), Align2::LEFT_CENTER, &self.status, FontId::proportional(12.5), DIM);

        if let Some((n, sum, off)) = self.auto {
            let sum = sum + t.elapsed().as_secs_f64() * 1e3;
            if n >= 240 {
                self.auto = None;
                self.scroll_ms = Some(sum / f64::from(n + 1));
            } else {
                self.auto = Some((n + 1, sum, off + 1500.0));
                ctx.request_repaint();
            }
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        // El hilo del arrastre usa la conexion de la ventana: el proceso acaba antes de que se cierre.
        std::process::exit(0);
    }
}

fn icon(p: &egui::Painter, c: Pos2, dir: bool) {
    let s = Stroke::new(1.2, if dir { ACC } else { DIM });
    if dir {
        p.rect_stroke(Rect::from_center_size(c + vec2(0.0, 1.0), vec2(14.0, 10.0)), 0.0, s, StrokeKind::Inside);
        p.hline(c.x - 7.0..=c.x - 1.0, c.y - 5.5, s);
    } else {
        p.rect_stroke(Rect::from_center_size(c, vec2(10.0, 13.0)), 0.0, s, StrokeKind::Inside);
    }
}

fn size(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1_048_575 => format!("{:.1} KB", n as f64 / 1024.0),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
    .replace('.', ",")
}

/// La carpeta de pruebas, junto al programa (o en la temporal si ahi no se puede escribir).
fn make_root() -> PathBuf {
    let exe = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    for base in exe.into_iter().chain([std::env::temp_dir()]) {
        let r = base.join("prueba-docfiles");
        if std::fs::create_dir_all(r.join("A/Carpeta")).is_ok() && std::fs::create_dir_all(r.join("B")).is_ok() {
            for (n, t) in [("Año 2026.txt", "Un nombre con acento y espacio.\n"), ("#-ABIERT·cur.md", "Un nombre con almohadilla.\n"), ("notas.txt", "Archivo de prueba.\n")] {
                let f = r.join("A").join(n);
                if !f.exists() {
                    let _ = std::fs::write(f, t);
                }
            }
            return r;
        }
    }
    std::env::temp_dir()
}

fn free_name(dir: &Path, name: &str) -> PathBuf {
    let p = Path::new(name);
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    std::iter::once(dir.join(name))
        .chain((2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))))
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .unwrap()
}

fn copy_into(src: &Path, dir: &Path) -> std::io::Result<()> {
    if dir.starts_with(src) {
        return Err(std::io::Error::other("una carpeta no cabe dentro de sí misma"));
    }
    let name = src.file_name().ok_or_else(|| std::io::Error::other("sin nombre"))?;
    copy_tree(src, &free_name(dir, &name.to_string_lossy()))
}

fn copy_tree(src: &Path, to: &Path) -> std::io::Result<()> {
    let m = std::fs::symlink_metadata(src)?;
    if m.file_type().is_symlink() {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(std::fs::read_link(src)?, to);
    }
    if m.is_dir() {
        std::fs::create_dir(to)?;
        for e in std::fs::read_dir(src)? {
            let e = e?;
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        return Ok(());
    }
    if !m.is_file() {
        return Err(std::io::Error::other("no es un archivo normal"));
    }
    std::fs::copy(src, to).map(|_| ())
}

fn private_mb() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    let kb: f64 = s.lines().filter(|l| l.starts_with("Private_")).filter_map(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok()).sum();
    Some(kb / 1024.0)
}

fn main() -> eframe::Result {
    let t0 = Instant::now();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_app_id("docfiles-fase0").with_inner_size([1080.0, 640.0]).with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native("DOCFiles, fase 0", opts, Box::new(move |cc| Ok(Box::new(App::new(cc, t0)))))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn g(n: usize) -> TabGroup {
        TabGroup { tabs: (0..n).map(|_| Tab { dir: None, entries: vec![], sel: BTreeSet::new(), error: None }).collect(), active: 0 }
    }
    #[test]
    fn dividir_y_colapsar() {
        let mut l = PaneLayout::Single(g(2));
        l.split(1, true);
        assert!(l.is_split() && !l.collapse());
        let t = l.group(1).take(0);
        l.group(0).insert(9, t);
        assert!(l.collapse());
        assert_eq!(l.group(0).tabs.len(), 2);
        assert_eq!(l.group(0).active, 1);
    }
    #[test]
    fn copiar_no_sobrescribe() {
        let d = std::env::temp_dir().join(format!("f0-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a")).unwrap();
        std::fs::write(d.join("x.txt"), "1").unwrap();
        std::fs::write(d.join("a/x.txt"), "2").unwrap();
        copy_into(&d.join("x.txt"), &d.join("a")).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("a/x.txt")).unwrap(), "2");
        assert_eq!(std::fs::read_to_string(d.join("a/x (2).txt")).unwrap(), "1");
        assert!(copy_into(&d, &d.join("a")).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
