//! La actividad: que se esta copiando, sincronizando o quitando, como ha ido cada cosa, y el informe del final.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use core_ops::{Again, Deed, Done, Fate, Info, Line, Task, What, MOST};
use egui::{self, pos2, vec2, Align2, Button, Color32, FontId, Key, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit};

use crate::icons::{Icon, Tool};
use crate::app::{home, plural, App, Cmd};
use crate::ink::{bright, AMBER, GREEN};
use crate::panels::{left, RED};
use crate::tab::name_of;
use crate::view::{line, sans, size, BG, BG2, DIM, HOVER, LINE, TEXT};

const ROW: f32 = 24.0;
/// Los informes que se guardan solos.
const KEEP: usize = 30;
/// Los trabajos acabados que se recuerdan.
const JOBS: usize = 200;

/// Uno acabado.
pub struct Past {
    info: Info,
    secs: f64,
    bytes: u64,
    cancelled: bool,
    /// Lo que se puede volver a intentar.
    again: Option<Again>,
    at: DateTime<Local>,
}

#[derive(Clone, Copy)]
enum Row {
    /// Un trabajo ocupa dos renglones; `true`, el segundo.
    Job(u64, bool),
    Line(u64, u32),
    /// Los que no se han apuntado con su nombre.
    More(usize),
}

struct Save {
    path: String,
    csv: bool,
    fresh: bool,
}

#[derive(Default)]
pub struct Acts {
    past: Vec<Past>,
    /// Los trabajos desplegados.
    open: HashSet<u64>,
    only_bad: bool,
    rows: Vec<Row>,
    /// De que son las filas, y cuando se hicieron.
    made: Option<(u64, Instant)>,
    /// El de la ventana, y lo que se ve en ella.
    pub show: Option<u64>,
    only: Option<Fate>,
    list: Vec<u32>,
    listed: Option<(u64, Instant)>,
    save: Option<Save>,
    /// Guardandose, y donde ha quedado.
    saving: Option<u64>,
    said: Option<(bool, String)>,
    /// Desde cuando no se encuentra el de la ventana.
    lost: Option<Instant>,
    /// Acabado sin mirarlo.
    fresh: Option<u64>,
}

fn word(f: Fate, d: Deed) -> &'static str {
    match (f, d) {
        (Fate::Queued, _) => "En cola",
        (Fate::Doing, Deed::Copy) => "Copiando…",
        (Fate::Doing, Deed::Move) => "Moviendo…",
        (Fate::Doing, Deed::Replace) => "Sustituyendo…",
        (Fate::Doing, Deed::Remove) => "Borrando…",
        (Fate::Doing, Deed::Folder) => "Creando…",
        (Fate::Done, Deed::Copy) => "Copiado",
        (Fate::Done, Deed::Move) => "Movido",
        (Fate::Done, Deed::Replace) => "Sustituido",
        (Fate::Done, Deed::Remove) => "Borrado",
        (Fate::Done, Deed::Folder) => "Creada",
        (Fate::Doing, Deed::Bin) => "A la papelera…",
        (Fate::Done, Deed::Bin) => "A la papelera",
        (Fate::Skipped, _) => "Sin tocar",
        (Fate::Failed, _) => "Problema",
    }
}
fn deed(d: Deed) -> &'static str {
    match d {
        Deed::Copy => "Copiar",
        Deed::Move => "Mover",
        Deed::Replace => "Sustituir",
        Deed::Remove => "Borrar",
        Deed::Folder => "Crear la carpeta",
        Deed::Bin => "Llevar a la papelera",
    }
}
fn ink(f: Fate, accent: Color32) -> Color32 {
    match f {
        Fate::Queued => *DIM,
        Fate::Doing => bright(accent),
        Fate::Done => *GREEN,
        Fate::Skipped => *AMBER,
        Fate::Failed => *RED,
    }
}

/// Lo que falla, arriba; despues lo que se esta haciendo y lo que espera; lo ya hecho, al final, con lo ultimo delante.
fn order(v: &[Line], fits: impl Fn(Fate) -> bool) -> Vec<u32> {
    let mut out = Vec::new();
    for f in [Fate::Failed, Fate::Doing, Fate::Queued, Fate::Skipped, Fate::Done].into_iter().filter(|f| fits(*f)) {
        let at = out.len();
        out.extend(v.iter().enumerate().filter(|l| l.1.fate == f).map(|l| l.0 as u32));
        if f == Fate::Done {
            out[at..].reverse();
        }
    }
    out
}

/// Donde esta, contado desde la carpeta que se sincroniza.
fn rel<'p>(p: &'p Path, what: &What) -> &'p Path {
    match what {
        What::Sync { from, to } => p.strip_prefix(from).or_else(|_| p.strip_prefix(to)).unwrap_or(p),
        _ => p,
    }
}

/// «120 hechos, 2 sin tocar, 1 problema».
fn sum(n: [usize; 5]) -> String {
    let mut v = vec![plural(n[2], "hecho", "hechos")];
    if n[3] > 0 {
        v.push(format!("{} sin tocar", plural(n[3], "", "").trim_end()));
    }
    if n[4] > 0 {
        v.push(plural(n[4], "problema", "problemas"));
    }
    v.join(", ")
}

fn lasted(s: f64) -> String {
    match s.round() as u64 {
        0 => "menos de 1 s".into(),
        s @ 1..60 => format!("{s} s"),
        s @ 60..3600 => format!("{} min {} s", s / 60, s % 60),
        s => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

impl Past {
    fn kept(&self) -> bool {
        matches!(self.info.what, What::Sync { .. } | What::Spare)
    }
    fn head(&self) -> &'static str {
        if self.info.what == What::Spare { "Duplicados quitados" } else { "Sincronización" }
    }
    /// El nombre del informe, sin la extension.
    fn name(&self) -> String {
        let when = self.at.format("%Y-%m-%d %H.%M.%S");
        match &self.info.what {
            What::Sync { to, .. } => format!("{when} Sincronización de {}", name_of(to)),
            _ => format!("{when} Duplicados"),
        }
    }

    fn text(&self, csv: bool) -> String {
        let t = self.info.progress.track.look();
        let more = t.n.iter().sum::<usize>().saturating_sub(t.lines.len());
        let lines = order(&t.lines, |_| true);
        let lines = lines.iter().map(|i| &t.lines[*i as usize]);
        if csv {
            // Excel en español separa con punto y coma, y sin la marca del principio no acierta con las tildes.
            let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
            let mut s = "\u{feff}Estado;Qué;Elemento;Tamaño (bytes);Motivo\r\n".to_string();
            for l in lines {
                s += &format!("{};{};{};{};{}\r\n", q(word(l.fate, l.deed)), q(deed(l.deed)), q(&l.path.display().to_string()), l.size, q(&l.note));
            }
            if more > 0 {
                s += &format!("{};;{};;\r\n", q("Hecho"), q(&format!("… y {} más, sin detallar", plural(more, "", "").trim_end())));
            }
            return s;
        }
        let esc = |s: &str| s.chars().flat_map(|c| if "\\`*_[]<>|#~".contains(c) { vec!['\\', c] } else if c.is_control() { vec![' '] } else { vec![c] }).collect::<String>();
        let mut s = format!("# {}\n\n", self.head());
        s += &format!("- **Fecha:** {}\n", self.at.format("%d/%m/%Y %H:%M"));
        if let What::Sync { from, to } = &self.info.what {
            s += &format!("- **Origen:** {}\n- **Destino:** {}\n", esc(&from.display().to_string()), esc(&to.display().to_string()));
        }
        s += &format!("- **Resultado:** {}{}\n- **Duración:** {}\n", sum(t.n), if self.cancelled { ". Se canceló a medias" } else { "" }, lasted(self.secs));
        if self.info.what != What::Spare && self.bytes > 0 {
            s += &format!("- **Copiado:** {}\n", size(self.bytes));
        }
        for (f, title) in [(Fate::Failed, "Con problemas"), (Fate::Skipped, "Sin tocar"), (Fate::Done, "Hechos")] {
            let v: Vec<&Line> = lines.clone().filter(|l| l.fate == f).collect();
            if v.is_empty() {
                continue;
            }
            let why = f != Fate::Done;
            s += &format!("\n## {title}: {}\n\n| Elemento | Qué | {} |\n| --- | --- | --- |\n", plural(t.n[f as usize], "", "").trim_end(), if why { "Motivo" } else { "Tamaño" });
            for l in v {
                s += &format!("| {} | {} | {} |\n", esc(&rel(&l.path, &self.info.what).display().to_string()), if why { deed(l.deed) } else { word(f, l.deed) }, if why { esc(&l.note) } else if l.deed == Deed::Folder { String::new() } else { size(l.size) });
            }
        }
        if more > 0 {
            s += &format!("\nY {} más hechos, que no se detallan.\n", plural(more, "", "").trim_end());
        }
        s
    }
}

/// Deja los ultimos. Solo mira los que tienen nombre de informe.
fn prune(dir: &Path) {
    let ours = |n: &str| n.ends_with(".md") && n.len() > 23 && n.chars().zip("0000-00-00 00.00.00 ".chars()).all(|(c, m)| if m == '0' { c.is_ascii_digit() } else { c == m });
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_name().to_str().is_some_and(ours)).map(|e| e.path()).collect();
    v.sort();
    for p in v.iter().take(v.len().saturating_sub(KEEP)) {
        let _ = std::fs::remove_file(p);
    }
}

/// Un boton de texto a la derecha de una fila. Devuelve donde empieza, y si se ha pulsado.
fn link(ui: &egui::Ui, row: Rect, x: f32, id: impl egui::AsIdSalt, text: &str, color: Color32) -> (f32, bool) {
    let g = ui.painter().layout_no_wrap(text.into(), sans(12.5), color);
    let b = Rect::from_min_max(pos2(x - g.size().x - 12.0, row.top() + 1.0), pos2(x, row.bottom() - 1.0));
    let r = ui.interact(b, ui.scope_id().with(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if r.hovered() {
        ui.painter().rect_filled(b, 0.0, *HOVER);
    }
    ui.painter().galley(b.center() - g.size() / 2.0, g, color);
    (b.left() - 4.0, r.clicked())
}

/// Una cosa de un trabajo.
fn item(ui: &mut egui::Ui, r: Rect, l: &Line, what: &What, accent: Color32, id: (u64, u32)) {
    let p = ui.painter().clone();
    let resp = ui.interact(r, ui.scope_id().with(("cosa", id)), Sense::click());
    if resp.hovered() {
        p.rect_filled(r, 0.0, *HOVER);
    }
    let (y, color) = (r.center().y, ink(l.fate, accent));
    p.rect_filled(Rect::from_center_size(pos2(r.left() + 14.0, y), vec2(8.0, 8.0)), if l.fate == Fate::Queued { 4.0 } else { 0.0 }, color);
    // Lo que importa es el motivo; si no lo hay, como va.
    let wide = r.width() * 0.42;
    let state = if l.note.is_empty() { word(l.fate, l.deed) } else { &l.note };
    let x = r.right() - wide;
    let (_, cut) = line(&p, pos2(x, y), state, sans(12.5), color, wide - 90.0);
    if l.size > 0 {
        p.text(pos2(r.right() - 12.0, y), Align2::RIGHT_CENTER, size(l.size), FontId::monospace(11.5), *DIM);
    }
    let path = rel(&l.path, what);
    let name = name_of(path) + if l.deed == Deed::Folder { "/" } else { "" };
    let room = x - r.left() - 40.0;
    let (w, short) = line(&p, pos2(r.left() + 28.0, y), &name, sans(13.0), if l.fate == Fate::Queued { *DIM } else { *TEXT }, room);
    if let Some(up) = core_vfs::up(path).map(|u| u.display().to_string()).filter(|u| !u.is_empty() && room - w > 60.0) {
        line(&p, pos2(r.left() + 40.0 + w, y), &up, sans(12.0), *DIM, room - w - 20.0);
    }
    if cut || short || resp.hovered() {
        resp.on_hover_text(if l.note.is_empty() { l.path.display().to_string() } else { format!("{}\n{}", l.path.display(), l.note) });
    }
}

impl App {
    fn act_past(&self, id: u64) -> Option<&Past> {
        self.acts.past.iter().find(|p| p.info.id == id)
    }
    fn act_info(&self, jobs: &[Info], id: u64) -> Option<Info> {
        jobs.iter().find(|j| j.id == id).cloned().or_else(|| self.act_past(id).map(|p| p.info.clone()))
    }

    /// Un trabajo ha acabado: se apunta.
    pub fn act_done(&mut self, d: &mut Done) {
        if self.acts.saving == Some(d.id) {
            self.acts.saving = None;
            self.acts.said = Some(match (&d.select, d.errors.first()) {
                (Some(p), _) => (true, format!("Guardado en {}", p.display())),
                (_, e) => (false, format!("No se ha podido guardar: {}", e.cloned().unwrap_or_default())),
            });
        }
        let n = d.progress.track.look().n;
        if d.out.is_some() || n.iter().sum::<usize>() == 0 || d.what == What::Other && n[4] == 0 {
            return;
        }
        let info = Info { id: d.id, what: d.what.clone(), title: d.title.clone(), waiting: false, progress: d.progress.clone() };
        let p = Past { info, secs: d.secs, bytes: d.bytes, cancelled: d.cancelled, again: d.again.take(), at: Local::now() };
        if p.kept() {
            if self.acts.show != Some(d.id) {
                self.acts.fresh = Some(d.id);
            }
            if let Some(dir) = self.reports().filter(|_| self.prefs.informes) {
                let (name, text) = (core_ops::clean_name(&format!("{}.md", p.name())), p.text(false));
                std::thread::spawn(move || {
                    let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(name), text));
                    prune(&dir);
                });
            }
        }
        self.acts.past.push(p);
        // Entre todos, no mas de los que caben en uno. De los antiguos, primero se olvida lo que fue bien.
        let sum = |a: &Acts| a.past.iter().map(|p| p.info.progress.track.look().lines.len()).sum::<usize>();
        for i in 0..self.acts.past.len().saturating_sub(1) {
            if sum(&self.acts) <= MOST {
                break;
            }
            self.acts.past[i].info.progress.track.slim();
        }
        while self.acts.past.len() > JOBS || self.acts.past.len() > 1 && sum(&self.acts) > MOST * 2 {
            self.acts.past.remove(0);
        }
        self.acts.made = None;
    }

    fn reports(&self) -> Option<PathBuf> {
        self.cfg.dir.as_ref().map(|d| d.join("informes"))
    }

    /// Abre la ventana de ese trabajo.
    pub fn act_show(&mut self, id: u64) {
        let a = &mut self.acts;
        (a.show, a.only, a.listed, a.save, a.said) = (Some(id), None, None, None, None);
        if a.fresh == Some(id) {
            a.fresh = None;
        }
    }

    pub fn acts_toggle(&mut self) {
        self.jobs_open ^= true;
        self.shelf_open &= !self.jobs_open;
        self.acts.made = None;
    }

    /// Lo que se dice en la barra de abajo cuando no hay nada en marcha: el texto, el color, y si es un informe sin mirar.
    pub fn act_note(&self) -> Option<(String, Color32, Option<u64>)> {
        if let Some(p) = self.acts.fresh.and_then(|id| self.act_past(id)) {
            let bad = p.info.progress.track.look().n[4];
            return Some(("Ver el informe".into(), if bad > 0 { *RED } else { *GREEN }, Some(p.info.id)));
        }
        let bad = self.acts.past.last()?.info.progress.track.look().n[4];
        Some(if bad > 0 { (plural(bad, "problema", "problemas"), *RED, None) } else { ("Actividad".into(), *DIM, None) })
    }

    fn act_rows(&mut self, jobs: &[Info]) {
        let all: Vec<Info> = jobs.iter().cloned().chain(self.acts.past.iter().rev().map(|p| p.info.clone())).collect();
        let stamp = all.iter().fold(all.len() as u64, |s, j| s.wrapping_mul(31).wrapping_add(j.progress.track.look().stamp ^ j.id << 40));
        if self.acts.made.is_some_and(|m| m.0 == stamp || m.1.elapsed() < Duration::from_millis(250)) {
            return;
        }
        let a = &mut self.acts;
        a.made = Some((stamp, Instant::now()));
        a.rows.clear();
        for j in &all {
            let t = j.progress.track.look();
            if a.only_bad && t.n[4] == 0 {
                continue;
            }
            a.rows.extend([Row::Job(j.id, false), Row::Job(j.id, true)]);
            if !a.open.contains(&j.id) && !a.only_bad {
                continue;
            }
            let bad = a.only_bad;
            a.rows.extend(order(&t.lines, |f| !bad || f == Fate::Failed).into_iter().map(|i| Row::Line(j.id, i)));
            let more = t.n.iter().sum::<usize>().saturating_sub(t.lines.len());
            if more > 0 && !bad {
                a.rows.push(Row::More(more));
            }
        }
    }

    /// Lo que mide el panel desplegado sobre la barra de abajo.
    pub fn acts_height(&mut self, jobs: &[Info], room: f32) -> f32 {
        self.act_rows(jobs);
        self.low_height(self.acts.rows.len().max(1) as f32 * ROW + 42.0, room)
    }

    pub fn acts_panel(&mut self, ui: &mut egui::Ui, r: Rect, jobs: &[Info]) {
        let accent = self.cfg.accent;
        ui.painter().rect_filled(r, 0.0, *BG2);
        ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, *LINE));
        // Un clic en un hueco del panel no llega a las columnas.
        ui.interact(r, ui.scope_id().with("actividad fondo"), Sense::click_and_drag());
        let head = r.with_max_y(r.top() + 36.0);
        let (mut x, shut) = link(ui, head, r.right() - 8.0, "act cerrar", "×", *DIM);
        if shut {
            self.jobs_open = false;
        }
        if !self.acts.past.is_empty() {
            let (n, hit) = link(ui, head, x, "act vaciar", "Vaciar", *DIM);
            x = n;
            if hit {
                self.acts.past.clear();
                (self.acts.fresh, self.acts.made) = (None, None);
            }
        }
        if let Some(d) = self.reports().filter(|d| d.is_dir()) {
            let (n, hit) = link(ui, head, x, "act informes", "Informes guardados", *DIM);
            x = n;
            if hit {
                self.cmds.push(Cmd::NewTab(self.focus, d));
            }
        }
        let bad: usize = jobs.iter().chain(self.acts.past.iter().map(|p| &p.info)).map(|j| j.progress.track.look().n[4]).sum();
        if bad > 0 || self.acts.only_bad {
            let t = if self.acts.only_bad { "Ver todo".into() } else { format!("Solo los problemas ({bad})") };
            let (n, hit) = link(ui, head, x, "act malos", &t, *RED);
            x = n;
            if hit {
                self.acts.only_bad ^= true;
                self.acts.made = None;
            }
        }
        self.icons.draw(ui.painter(), pos2(r.left() + 20.0, head.center().y), 16.0, Icon::Tool(Tool::Clock), false);
        let (w, _) = line(ui.painter(), pos2(r.left() + 34.0, head.center().y), "Actividad", sans(13.0), *TEXT, 120.0);
        let now = match jobs.len() {
            0 => "desde que abriste DOCFiles".into(),
            n => format!("{} en marcha", plural(n, "trabajo", "trabajos")),
        };
        line(ui.painter(), pos2(r.left() + 44.0 + w, head.center().y), &now, sans(12.5), *DIM, x - r.left() - w - 60.0);
        let body = Rect::from_min_max(pos2(r.left(), head.bottom()), pos2(r.right(), r.bottom() - 4.0));
        let rows = std::mem::take(&mut self.acts.rows);
        if rows.is_empty() {
            line(ui.painter(), pos2(r.left() + 12.0, body.top() + 12.0), if self.acts.only_bad { "No hay ningún problema" } else { "Aquí saldrá lo que copies, muevas, borres o comprimas" }, sans(12.5), *DIM, r.width() - 24.0);
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            ui.set_clip_rect(body);
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().id_salt("actividad").auto_shrink(false).show_rows(ui, ROW, rows.len(), |ui, range| {
                // Con solo el segundo renglon a la vista, tambien se dibuja entero; una vez.
                let mut drawn = None;
                for n in range {
                    let (rr, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                    match rows[n] {
                        Row::Job(id, _) if drawn == Some(id) => {}
                        Row::Job(id, low) => {
                            drawn = Some(id);
                            let top = rr.top() - if low { ROW } else { 0.0 };
                            let rr = Rect::from_min_size(pos2(rr.left(), top), vec2(rr.width(), ROW * 2.0));
                            if let Some(j) = self.act_info(jobs, id) {
                                self.act_job(ui, rr, &j, jobs.iter().any(|j| j.id == id));
                            }
                        }
                        Row::Line(id, i) => {
                            let Some(j) = self.act_info(jobs, id) else { continue };
                            let l = j.progress.track.look().lines.get(i as usize).cloned();
                            if let Some(l) = l {
                                item(ui, rr.with_min_x(rr.left() + 18.0), &l, &j.what, accent, (id, i));
                            }
                        }
                        Row::More(n) => {
                            line(ui.painter(), pos2(rr.left() + 46.0, rr.center().y), &format!("… y {} más, sin detallar", plural(n, "", "").trim_end()), sans(12.5), *DIM, rr.width() - 60.0);
                        }
                    }
                }
            });
        });
        if self.acts.rows.is_empty() {
            self.acts.rows = rows;
        }
    }

    /// La fila de un trabajo: que es, como va y lo que se puede hacer. Se despliega al pulsarla.
    fn act_job(&mut self, ui: &mut egui::Ui, r: Rect, j: &Info, live: bool) {
        let accent = self.cfg.accent;
        let p = ui.painter().clone();
        let resp = ui.interact(r, ui.scope_id().with(("trabajo", j.id)), Sense::click());
        if resp.hovered() {
            p.rect_filled(r, 0.0, *HOVER);
        }
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, *LINE));
        let (n, kind) = {
            let t = j.progress.track.look();
            (t.n, t.lines.first().map(|l| l.deed))
        };
        let mut x = r.right() - 8.0;
        let mid = Rect::from_min_max(pos2(r.left(), r.center().y - 13.0), pos2(r.right(), r.center().y + 13.0));
        let mut button = |ui: &egui::Ui, id: &str, t: &str, color: Color32| {
            let (nx, hit) = link(ui, mid, x, (id, j.id), t, color);
            ui.painter().rect_stroke(Rect::from_min_max(pos2(nx + 4.0, mid.top() + 1.0), pos2(x, mid.bottom() - 1.0)), 0.0, Stroke::new(1.0, *LINE), StrokeKind::Inside);
            x = nx - 2.0;
            hit
        };
        if live {
            if button(ui, "act cancelar", "Cancelar", *TEXT) {
                self.queue.cancel(j.id);
            }
            if !j.waiting {
                let paused = j.progress.pause.load(Relaxed);
                if button(ui, "act pausar", if paused { "Seguir" } else { "Pausar" }, *TEXT) {
                    j.progress.pause.store(!paused, Relaxed);
                }
            }
        } else {
            // Se deshace en orden: solo lo ultimo.
            if self.undo.last().is_some_and(|u| u.2 == j.id && !u.1.is_empty()) && button(ui, "act deshacer", "Deshacer", *TEXT) {
                self.cmds.push(Cmd::Do(crate::config::Action::Undo));
            }
            if self.act_past(j.id).is_some_and(|a| a.again.is_some()) && button(ui, "act otra vez", "Reintentar", *TEXT) {
                self.act_retry(j.id);
            }
        }
        if matches!(j.what, What::Sync { .. } | What::Spare) && button(ui, "act informe", if live { "Ver en grande" } else { "Informe" }, bright(accent)) {
            self.act_show(j.id);
        }
        // La flecha, lo que es, y como va.
        let c = pos2(r.left() + 14.0, r.center().y);
        let d = if self.acts.open.contains(&j.id) || self.acts.only_bad { [vec2(-3.5, -1.5), vec2(0.0, 2.0), vec2(3.5, -1.5)] } else { [vec2(-1.5, -3.5), vec2(2.0, 0.0), vec2(-1.5, 3.5)] };
        p.add(egui::Shape::line(d.map(|d| c + d).to_vec(), Stroke::new(1.2, *DIM)));
        let icon = match (&j.what, kind) {
            (What::Sync { .. }, _) => Tool::Compare,
            (What::Spare | What::Delete, _) | (_, Some(Deed::Bin | Deed::Remove)) => Tool::Bin,
            _ if j.title.starts_with("Extraer") => Tool::Paste,
            _ if j.title.starts_with("Comprimir") || j.title.starts_with("Añadir") => Tool::Shelf,
            (_, Some(Deed::Move)) => Tool::Forward,
            _ => Tool::Copy,
        };
        self.icons.draw(&p, pos2(r.left() + 34.0, r.center().y), 16.0, Icon::Tool(icon), false);
        let (left, room) = (r.left() + 52.0, x - r.left() - 64.0);
        let (top, low) = (r.top() + 15.0, r.top() + 32.0);
        let (_, cut) = line(&p, pos2(left, top), &j.title, sans(13.0), *TEXT, room);
        if live {
            let (done, total) = (j.progress.done.load(Relaxed), j.progress.total.load(Relaxed));
            let part = (done as f32 / total.max(1) as f32).min(1.0);
            let mut s = if j.waiting { "En espera".into() } else if j.progress.pause.load(Relaxed) { "En pausa".into() } else if total == 0 { "Preparando…".into() } else { format!("{:.0} %", part * 100.0) };
            if let Some(v) = self.speed.get(&j.id).filter(|v| v.rate > 0.0 && !j.progress.pause.load(Relaxed) && !matches!(j.what, What::Spare | What::Delete | What::Other)) {
                s = format!("{s}, {}. {} de {} a {}/s", crate::panels::left(total.saturating_sub(done) as f64 / v.rate), size(done), size(total), size(v.rate as u64));
            }
            line(&p, pos2(left, low), &s, sans(12.0), *DIM, room);
            if !j.waiting && total > 0 {
                let b = Rect::from_min_size(pos2(left, r.bottom() - 7.0), vec2(room.max(20.0), 3.0));
                p.rect_filled(b, 0.0, *LINE);
                p.rect_filled(b.with_max_x(b.left() + b.width() * part), 0.0, accent);
            }
        } else if let Some(d) = self.act_past(j.id) {
            let color = if n[4] > 0 { *RED } else if d.cancelled || n[3] > 0 { *AMBER } else { *GREEN };
            let s = format!("{}{}", if d.cancelled { "Cancelado: " } else { "" }, sum(n));
            let (w, _) = line(&p, pos2(left, low), &s, sans(12.0), color, room);
            line(&p, pos2(left + w + 10.0, low), &d.at.format("%H:%M").to_string(), sans(12.0), *DIM, (room - w - 10.0).max(0.0));
        }
        if resp.clicked() {
            if !self.acts.open.remove(&j.id) {
                self.acts.open.insert(j.id);
            }
            self.acts.made = None;
        }
        if cut {
            resp.on_hover_text(&j.title);
        }
    }

    /// Prueba otra vez lo que se ha quedado sin hacer. Devuelve el primer trabajo nuevo.
    fn act_retry(&mut self, id: u64) -> Option<u64> {
        let a = self.acts.past.iter_mut().find(|p| p.info.id == id).and_then(|p| p.again.take())?;
        let mut first = None;
        for t in a.tasks() {
            let n = self.queue_again(t);
            first.get_or_insert(n);
        }
        first
    }

    /// La barra y los numeros de uno en marcha, acabando en `x`. Devuelve donde empieza.
    fn act_bar(&self, p: &egui::Painter, j: &Info, x: f32, y: f32) -> f32 {
        let (done, total) = (j.progress.done.load(Relaxed), j.progress.total.load(Relaxed));
        let part = (done as f32 / total.max(1) as f32).min(1.0);
        let mut s = if j.waiting { "En espera".into() } else if total == 0 { String::new() } else { format!("{:.0} %", part * 100.0) };
        if let Some(v) = self.speed.get(&j.id).filter(|v| v.rate > 0.0 && !matches!(j.what, What::Spare | What::Delete | What::Other)) {
            s = format!("{s}   {}/s   {} de {}   {}", size(v.rate as u64), size(done), size(total), left(total.saturating_sub(done) as f64 / v.rate));
        }
        let g = p.text(pos2(x, y), Align2::RIGHT_CENTER, s, FontId::monospace(11.5), *DIM);
        if j.waiting || total == 0 {
            return g.left();
        }
        let b = Rect::from_min_size(pos2(g.left() - 170.0, y - 4.0), vec2(160.0, 8.0));
        p.rect_filled(b, 0.0, *LINE);
        p.rect_filled(b.with_max_x(b.left() + b.width() * part), 0.0, self.cfg.accent);
        b.left()
    }

    /// La ventana de una sincronizacion o de quitar duplicados: mientras se hace, y el informe del final.
    pub fn report_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        let Some(id) = self.acts.show else { return };
        let jobs = self.queue.jobs();
        let Some(j) = self.act_info(&jobs, id) else {
            // Acaba de terminar y su aviso esta de camino, o se quito de la cola sin empezar.
            if self.acts.lost.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(2) {
                (self.acts.show, self.acts.lost) = (None, None);
            }
            self.ctx.request_repaint_after(Duration::from_millis(100));
            return;
        };
        self.acts.lost = None;
        let live = jobs.iter().any(|x| x.id == id);
        let accent = self.cfg.accent;
        // Las filas, no mas de cuatro veces por segundo.
        let (n, now) = {
            let t = j.progress.track.look();
            if self.acts.listed.is_none_or(|l| l.0 != t.stamp && l.1.elapsed() > Duration::from_millis(if live { 250 } else { 0 })) {
                let only = self.acts.only;
                self.acts.list = order(&t.lines, |f| only.is_none_or(|o| o == f));
                self.acts.listed = Some((t.stamp, Instant::now()));
            }
            (t.n, t.now.clone())
        };
        if live {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let (mut close, mut retry, mut save, mut scroll) = (false, false, false, 0.0);
        let r = Rect::from_center_size(main.center(), vec2((main.width() - 40.0).min(1180.0), main.height() - 30.0)).round();
        let page = (r.height() - 220.0).max(ROW);
        if self.acts.save.is_none() {
            ui.memory_mut(|m| {
                if let Some(f) = m.focused() {
                    m.surrender_focus(f);
                }
            });
        }
        for k in ui.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Key { key, pressed: true, .. } = e { Some(*key) } else { None }).collect::<Vec<_>>()) {
            match k {
                Key::Escape if self.acts.save.is_some() => self.acts.save = None,
                Key::Enter if self.acts.save.is_some() => save = true,
                _ if self.acts.save.is_some() => {}
                Key::Escape => close = true,
                Key::Enter if !live => close = true,
                Key::ArrowDown => scroll += ROW,
                Key::ArrowUp => scroll -= ROW,
                Key::PageDown => scroll += page,
                Key::PageUp => scroll -= page,
                Key::Home => scroll = f32::MIN,
                Key::End => scroll = f32::MAX,
                _ => {}
            }
        }
        egui::Area::new(egui::Id::unique("informe")).order(egui::Order::Foreground).fixed_pos(r.min).show(ui.ctx(), |ui| {
            ui.set_clip_rect(r.expand(1.0));
            ui.allocate_rect(r, Sense::click_and_drag());
            let p = ui.painter().clone();
            let edge = if live { accent } else if n[4] > 0 { *RED } else { *GREEN };
            p.rect(r, 0.0, *BG2, Stroke::new(1.0, edge), StrokeKind::Outside);
            let inner = r.shrink(14.0);
            let past = self.act_past(id);
            let title = match (&j.what, live, past.is_some_and(|p| p.cancelled)) {
                (What::Spare, true, _) => "Quitando duplicados",
                (_, true, _) if j.waiting => "Esperando a que acabe otro trabajo",
                (_, true, _) => "Sincronizando",
                (_, _, true) => "Cancelado",
                (What::Spare, ..) if n[4] == 0 => "Duplicados quitados",
                _ if n[4] == 0 => "Sincronización terminada",
                _ => "Terminado, con problemas",
            };
            p.text(inner.left_top() + vec2(0.0, 9.0), Align2::LEFT_CENTER, title, sans(17.0), if live { *TEXT } else { edge });
            let y = inner.top() + 36.0;
            if let What::Sync { from, to } = &j.what {
                line(&p, pos2(inner.left(), y), &format!("{}  →  {}", from.display(), to.display()), sans(12.5), *DIM, inner.width());
            } else {
                line(&p, pos2(inner.left(), y), &j.title, sans(12.5), *DIM, inner.width());
            }
            let y = y + 26.0;
            if live {
                let x = self.act_bar(&p, &j, inner.right(), y);
                let s = now.map_or(String::new(), |(f, d)| format!("{} {}", word(Fate::Doing, d).trim_end_matches('…'), rel(&f, &j.what).display()));
                line(&p, pos2(inner.left(), y), &s, sans(13.0), bright(accent), x - inner.left() - 16.0);
            } else if let Some(d) = past {
                let mut s = format!("{}. Ha tardado {}", sum(n), lasted(d.secs));
                if d.bytes > 0 && j.what != What::Spare {
                    s += &format!(" y se han copiado {}", size(d.bytes));
                }
                line(&p, pos2(inner.left(), y), &s, sans(13.0), *TEXT, inner.width());
            }
            // Los grupos, que ademas filtran la lista.
            let tabs = Rect::from_min_max(pos2(inner.left(), y + 16.0), pos2(inner.right(), y + 42.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(tabs).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let all: usize = n.iter().sum();
                let mut to = None;
                let mut chip = |ui: &mut egui::Ui, t: &str, k: usize, color: Color32, f: Option<Fate>, on: bool| {
                    let b = Button::new(RichText::new(format!("{t} {}", plural(k, "", "").trim_end())).size(12.5).color(color)).fill(if on { *HOVER } else { *BG }).stroke(Stroke::new(1.0, if on { color } else { *LINE }));
                    if ui.add(b).clicked() {
                        to = Some(f);
                    }
                };
                chip(ui, "Todo", all, *TEXT, None, self.acts.only.is_none());
                for (f, t) in [(Fate::Failed, "Con problemas"), (Fate::Doing, "En curso"), (Fate::Queued, "En cola"), (Fate::Skipped, "Sin tocar"), (Fate::Done, "Hechos")] {
                    let on = self.acts.only == Some(f);
                    if n[f as usize] > 0 || on {
                        chip(ui, t, n[f as usize], ink(f, accent), Some(f), on);
                    }
                }
                if let Some(f) = to {
                    (self.acts.only, self.acts.listed) = (f, None);
                    scroll = f32::MIN;
                }
            });
            let foot = inner.with_min_y(inner.bottom() - 30.0);
            let form = self.acts.save.is_some();
            let body = Rect::from_min_max(pos2(inner.left(), tabs.bottom() + 8.0), pos2(inner.right(), foot.top() - if form { 42.0 } else { 6.0 }));
            p.rect(body, 0.0, *BG, Stroke::new(1.0, *LINE), StrokeKind::Inside);
            let list = std::mem::take(&mut self.acts.list);
            ui.scope_builder(egui::UiBuilder::new().max_rect(body.shrink(1.0)), |ui| {
                ui.set_clip_rect(body.shrink(1.0));
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut sa = ScrollArea::vertical().id_salt("informe lista").auto_shrink(false);
                let key = ui.make_persistent_id("informe-off");
                if scroll != 0.0 {
                    let off: f32 = ui.data(|d| d.get_temp(key).unwrap_or(0.0));
                    sa = sa.vertical_scroll_offset((off + scroll).clamp(0.0, (list.len() as f32 * ROW - body.height() + 2.0).max(0.0)));
                }
                let out = sa.show_rows(ui, ROW, list.len(), |ui, range| {
                    for i in range {
                        let (rr, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                        let l = j.progress.track.look().lines.get(list[i] as usize).cloned();
                        if let Some(l) = l {
                            item(ui, rr, &l, &j.what, accent, (id, list[i]));
                        }
                    }
                });
                ui.data_mut(|d| d.insert_temp(key, out.state.clamped_offset().y));
            });
            if self.acts.list.is_empty() {
                self.acts.list = list;
            }
            if let Some(s) = &mut self.acts.save {
                let at = Rect::from_min_max(pos2(inner.left(), foot.top() - 36.0), pos2(inner.right(), foot.top() - 8.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    save |= ui.add(Button::new("Guardar (Intro)").fill(accent.gamma_multiply(0.6))).clicked();
                    for (csv, t, h) in [(true, "CSV", "Una tabla para Excel o LibreOffice"), (false, "Markdown", "Un texto para leer, con sus tablas")] {
                        if ui.selectable_label(s.csv == csv, t).on_hover_text(h).clicked() {
                            s.csv = csv;
                            let stem = s.path.strip_suffix(".md").or(s.path.strip_suffix(".csv")).unwrap_or(&s.path);
                            s.path = format!("{stem}.{}", if csv { "csv" } else { "md" });
                        }
                    }
                    let e = ui.add(TextEdit::singleline(&mut s.path).font(sans(13.0)).desired_width(ui.available_width() - 8.0));
                    if std::mem::take(&mut s.fresh) {
                        e.request_focus();
                    }
                });
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(foot).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                if live {
                    close |= ui.add(Button::new("Seguir de fondo (Esc)").fill(accent.gamma_multiply(0.6))).on_hover_text("Podrás ver el informe desde la barra de abajo").clicked();
                    if !j.waiting {
                        let paused = j.progress.pause.load(Relaxed);
                        if ui.button(if paused { "Seguir" } else { "Pausar" }).clicked() {
                            j.progress.pause.store(!paused, Relaxed);
                        }
                    }
                    if ui.button("Cancelar").on_hover_text("Lo que ya está hecho se queda").clicked() {
                        self.queue.cancel(id);
                    }
                    return;
                }
                close |= ui.add(Button::new("Cerrar (Esc)").fill(accent.gamma_multiply(0.6))).clicked();
                if let Some(a) = self.act_past(id).and_then(|p| p.again.as_ref()) {
                    retry |= ui.button(format!("Reintentar {}", plural(a.len(), "elemento", "elementos"))).on_hover_text("Lo que no se ha hecho. Lo que haya cambiado desde que se miró no se toca").clicked();
                }
                if self.act_past(id).is_some() && ui.button("Guardar el informe…").clicked() {
                    self.acts.said = None;
                    self.acts.save = if form { None } else { Some(self.save_form(id)) };
                }
                if let Some((ok, s)) = &self.acts.said {
                    ui.label(RichText::new(s).size(12.5).color(if *ok { *GREEN } else { *RED }));
                }
            });
        });
        if save {
            self.save_report(id);
        } else if retry {
            if let Some(id) = self.act_retry(id) {
                self.act_show(id);
            }
        } else if close {
            (self.acts.show, self.acts.save) = (None, None);
        }
    }

    fn save_form(&self, id: u64) -> Save {
        let docs = platform::places().into_iter().map(|p| p.path).find(|p| p.file_name().is_some_and(|n| n == "Documentos" || n == "Documents")).unwrap_or_else(home);
        let name = self.act_past(id).map_or(String::new(), Past::name);
        Save { path: docs.join(core_ops::clean_name(&format!("{name}.md"))).display().to_string(), csv: false, fresh: true }
    }

    fn save_report(&mut self, id: u64) {
        let Some(s) = &self.acts.save else { return };
        let path = PathBuf::from(s.path.trim());
        let (Some(dir), Some(name)) = (core_vfs::up(&path).filter(|_| path.is_absolute() || core_remote::is_remote(&path)), core_vfs::base(&path)) else {
            self.acts.said = Some((false, "Escribe la ruta entera, con el nombre del archivo".into()));
            return;
        };
        let Some(data) = self.act_past(id).map(|p| p.text(s.csv).into_bytes()) else { return };
        // Si ya hay uno con ese nombre, se guarda al lado con un numero.
        self.acts.saving = Some(self.queue.send(Task::Save { dir, name: name.to_string_lossy().into_owned(), data }));
        self.acts.save = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn past() -> Past {
        let p = Arc::new(core_ops::Progress::default());
        let t = &p.track;
        for (n, d, f, w) in [("a/uno.txt", Deed::Copy, Fate::Done, ""), ("a", Deed::Folder, Fate::Done, ""), ("b|_x.txt", Deed::Replace, Fate::Failed, "sin permiso"), ("c;\"d\".txt", Deed::Remove, Fate::Skipped, "Ya no estaba")] {
            let q = Path::new("/de").join(n);
            t.plan_to(d, &q, 2048);
            t.end(&q, f, w);
        }
        t.finish("");
        let what = What::Sync { from: "/de".into(), to: "/a/Copia".into() };
        Past { info: Info { id: 1, what, title: "x".into(), waiting: false, progress: p }, secs: 75.4, bytes: 4096, cancelled: false, again: None, at: DateTime::from_timestamp(1_800_000_000, 0).unwrap().into() }
    }

    #[test]
    fn el_informe() {
        let p = past();
        let s = p.text(false);
        assert!(s.starts_with("# Sincronización\n") && s.contains("- **Origen:** /de\n") && s.contains("- **Resultado:** 2 hechos, 1 sin tocar, 1 problema\n- **Duración:** 1 min 15 s\n"), "{s}");
        // Lo que falla, lo primero; y un nombre raro no rompe la tabla.
        assert!(s.find("## Con problemas: 1").unwrap() < s.find("## Sin tocar: 1").unwrap() && s.contains("| b\\|\\_x.txt | Sustituir | sin permiso |\n"), "{s}");
        assert!(s.contains("| a/uno.txt | Copiado | 2,0 KB |\n") && s.contains("| a | Creada |  |\n"), "{s}");
        // En Windows, lo unido lleva la otra barra.
        let c = p.text(true).replace('\\', "/");
        assert!(c.starts_with("\u{feff}Estado;") && c.contains("\"Sin tocar\";\"Borrar\";\"/de/c;\"\"d\"\".txt\";2048;\"Ya no estaba\"\r\n"), "{c}");
        assert_eq!(c.lines().count(), 5);
        assert!(p.name().ends_with(" Sincronización de Copia"));
    }
    #[test]
    fn el_orden() {
        let p = past();
        let t = p.info.progress.track.look();
        assert_eq!(order(&t.lines, |_| true), [2, 3, 1, 0]);
        assert_eq!(order(&t.lines, |f| f == Fate::Failed), [2]);
    }
    #[test]
    fn solo_los_ultimos() {
        let d = std::env::temp_dir().join(format!("informes-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for i in 0..KEEP + 5 {
            std::fs::write(d.join(format!("2026-12-{:02} 10.00.{:02} Duplicados.md", 1 + i / 10, i)), "").unwrap();
        }
        std::fs::write(d.join("notas mías.md"), "").unwrap();
        prune(&d);
        let v: HashSet<String> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert!(v.len() == KEEP + 1 && v.contains("notas mías.md") && !v.contains("2026-12-01 10.00.04 Duplicados.md") && v.contains("2026-12-01 10.00.05 Duplicados.md"));
        std::fs::remove_dir_all(d).unwrap();
    }
}
