//! El dibujo de un documento con formato: titulos, listas, tablas e imagenes.

use core_preview::{Block, Image, Span};
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, pos2, vec2, Color32, FontData, FontFamily, FontId, Rect, Sense, Stroke};

use crate::preview::Kit;
use crate::view::{BG2, DIM, LINE, TEXT};

const BOLD: &str = "negrita";

/// La letra de las listas de archivos.
pub const LIST: &str = "paneles";

/// Una letra del sistema, con su archivo apuntado para no tener que buscarlo en cada arranque.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Face {
    pub nombre: String,
    pub archivo: std::path::PathBuf,
    pub indice: u32,
}

/// Las que lleva el programa: Ubuntu, de entrada en la interfaz, y DejaVu Sans Mono, en los paneles.
pub const OWN: [&str; 2] = ["Ubuntu", "DejaVu Sans Mono"];

/// Las letras, que van comprimidas en el ejecutable, y las elegidas del sistema. Lo que le falte a una lo pone la siguiente.
/// Devuelve tambien las que no se han podido leer.
pub fn fonts(ui: Option<&Face>, list: Option<&Face>) -> (egui::FontDefinitions, Vec<String>) {
    let mut f = egui::FontDefinitions::empty();
    let mut bad = Vec::new();
    let mut add = |name: &str, z: &[u8], scale: f32| {
        let mut b = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::DeflateDecoder::new(z), &mut b).expect("letra dañada");
        f.font_data.insert(name.into(), std::sync::Arc::new(FontData::from_owned(b).tweak(egui::FontTweak { scale, ..Default::default() })));
    };
    add("dejavu", include_bytes!(concat!(env!("OUT_DIR"), "/dejavu")), 1.0);
    add("ubuntu", include_bytes!(concat!(env!("OUT_DIR"), "/ubuntu")), 1.0);
    add("iconos", include_bytes!(concat!(env!("OUT_DIR"), "/iconos")), 0.9);
    let mut pick = |face: Option<&Face>, own: &str| -> String {
        let Some(c) = face else { return own.into() };
        if c.nombre == OWN[0] && c.archivo.as_os_str().is_empty() {
            return "ubuntu".into();
        }
        if c.nombre == OWN[1] && c.archivo.as_os_str().is_empty() {
            return "dejavu".into();
        }
        // Una letra dañada cerraria el programa al dibujar: se prueba antes.
        match std::fs::read(&c.archivo).ok().filter(|b| core_preview::font_ok(b, c.indice)) {
            Some(b) => {
                let mut d = FontData::from_owned(b);
                d.index = c.indice;
                f.font_data.insert(c.nombre.clone(), std::sync::Arc::new(d));
                c.nombre.clone()
            }
            None => {
                bad.push(c.nombre.clone());
                own.into()
            }
        }
    };
    let (ui, list) = (pick(ui, "ubuntu"), pick(list, "dejavu"));
    let v = |first: &str, rest: &[&str]| std::iter::once(first).chain(rest.iter().copied().filter(|r| *r != first)).map(String::from).collect::<Vec<_>>();
    f.families.insert(FontFamily::Monospace, v("dejavu", &["ubuntu", "iconos"]));
    f.families.insert(FontFamily::Proportional, v(&ui, &["ubuntu", "dejavu", "iconos"]));
    f.families.insert(FontFamily::Name(LIST.into()), v(&list, &["dejavu", "ubuntu", "iconos"]));
    (f, bad)
}

static ADDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Se han cambiado las letras: la negrita hay que ponerla otra vez.
pub fn changed(ctx: &egui::Context) {
    if ADDED.swap(false, std::sync::atomic::Ordering::Relaxed) {
        bold(ctx);
    }
}

/// egui no trae una letra negrita: se usa la del sistema, si esta.
pub fn bold(ctx: &egui::Context) {
    if !ADDED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        let win = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        let files = [
            format!(r"{win}\Fonts\segoeuib.ttf"), format!(r"{win}\Fonts\arialbd.ttf"), "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf".into(), "/usr/share/fonts/truetype/ubuntu/Ubuntu-B.ttf".into(),
            "/usr/share/fonts/noto/NotoSans-Bold.ttf".into(), "/usr/share/fonts/google-noto/NotoSans-Bold.ttf".into(), "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".into(),
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf".into(), "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf".into(),
        ];
        if let Some(b) = files.iter().find_map(|f| std::fs::read(f).ok()) {
            use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
            ctx.add_font(FontInsert::new(BOLD, FontData::from_owned(b), vec![InsertFontFamily { family: FontFamily::Name(BOLD.into()), priority: FontPriority::Highest }]));
        }
    }
}

fn heading(l: u8) -> f32 {
    [22.0, 18.5, 16.5, 15.0, 14.0, 14.0][usize::from(l.clamp(1, 6)) - 1]
}

fn job(ctx: &egui::Context, v: &[Span], pt: f32, strong: bool, w: f32) -> LayoutJob {
    let family = FontFamily::Name(BOLD.into());
    // Llega un fotograma despues de pedirla.
    let have = ctx.fonts(|f| f.families().contains(&family));
    let mut j = LayoutJob::default();
    j.wrap.max_width = w;
    for s in v {
        let b = s.bold || strong;
        let font = if s.code { FontId::monospace(pt * 0.92) } else if b && have { FontId::new(pt, family.clone()) } else { FontId::proportional(pt) };
        let color = if s.link.is_some() { Color32::from_rgb(0x8A, 0xB4, 0xF8) } else if b { Color32::WHITE } else { TEXT };
        let mut f = TextFormat::simple(font, color);
        f.italics = s.italic;
        f.line_height = Some(pt * 1.45);
        if s.code {
            f.background = BG2;
        }
        if s.link.is_some() {
            f.underline = Stroke::new(1.0, color.gamma_multiply(0.6));
        }
        j.append(&s.text, 0.0, f);
    }
    j
}

fn letters(v: &[Span]) -> usize {
    v.iter().map(|s| s.text.len()).sum()
}

/// Lo que ocupara, a ojo: se corrige al dibujarlo.
pub fn guess(b: &Block, w: f32, z: f32) -> f32 {
    let lines = |n: usize, pt: f32| ((n as f32 * pt * z * 0.5 / w.max(50.0)).ceil().max(1.0)) * pt * z * 1.45;
    match b {
        Block::Heading(l, v) => lines(letters(v), heading(*l)) + 20.0 * z,
        Block::Para(v) => lines(letters(v), 14.0) + 8.0 * z,
        Block::List { items, .. } => items.iter().flatten().map(|b| guess(b, w - 24.0 * z, z)).sum(),
        Block::Code(c) => c.lines().count() as f32 * 17.0 * z + 24.0 * z,
        Block::Quote(q) => q.iter().map(|b| guess(b, w - 20.0, z)).sum(),
        Block::Table { rows, .. } => rows.len() as f32 * 28.0 * z + 16.0,
        Block::Rule => 24.0 * z,
        Block::Image(i) => shown(i, w, z).y + 16.0,
    }
}

fn shown(i: &Image, w: f32, z: f32) -> egui::Vec2 {
    // Las fotos de un documento suelen estar pensadas para el papel: a unos 130 puntos por pulgada se ven como en el.
    let s = vec2(i.width as f32, i.height as f32) * 0.75 * z;
    s * (w / s.x).min(1.0)
}

fn text(ui: &mut egui::Ui, j: LayoutJob) {
    ui.add(egui::Label::new(j).selectable(false));
}

pub fn block(ui: &mut egui::Ui, b: &Block, w: f32, z: f32, kit: &mut Kit, accent: Color32) {
    let ctx = ui.ctx().clone();
    match b {
        Block::Heading(l, v) => {
            ui.add_space(12.0 * z);
            text(ui, job(&ctx, v, heading(*l) * z, true, w));
            ui.add_space(8.0 * z);
        }
        Block::Para(v) => {
            text(ui, job(&ctx, v, 14.0 * z, false, w));
            ui.add_space(8.0 * z);
        }
        Block::List { ordered, start, items } => {
            for (i, item) in items.iter().enumerate() {
                let o = ui.cursor().min;
                let mark = if *ordered { format!("{}.", *start as usize + i) } else { "•".into() };
                let f = FontId::proportional(14.0 * z);
                ui.painter().text(pos2(o.x + 18.0 * z, o.y + 14.0 * z * 0.72), egui::Align2::RIGHT_CENTER, mark, f, DIM);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(26.0 * z);
                    ui.vertical(|ui| item.iter().for_each(|b| block(ui, b, w - 26.0 * z, z, kit, accent)));
                });
            }
        }
        Block::Code(c) => {
            let mut j = LayoutJob::simple(c.clone(), FontId::monospace(12.0 * z), TEXT, w - 20.0);
            j.wrap.break_anywhere = true;
            let g = ui.painter().layout_job(j);
            let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 16.0), Sense::hover());
            ui.painter().rect_filled(r, 0.0, BG2);
            ui.painter().galley(r.min + vec2(10.0, 8.0), g, TEXT);
            ui.add_space(10.0 * z);
        }
        Block::Quote(q) => {
            let o = ui.cursor().min;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(18.0 * z);
                ui.vertical(|ui| q.iter().for_each(|b| block(ui, b, w - 18.0 * z, z, kit, accent)));
            });
            ui.painter().vline(o.x + 4.0, o.y..=ui.cursor().min.y - 8.0 * z, Stroke::new(3.0, LINE));
        }
        Block::Table { rows, header } => table(ui, rows, *header, w, z),
        Block::Rule => {
            let (r, _) = ui.allocate_exact_size(vec2(w, 24.0 * z), Sense::hover());
            ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, DIM.gamma_multiply(0.6)));
        }
        Block::Image(i) => {
            let s = shown(i, w, z);
            let (r, resp) = ui.allocate_exact_size(s, Sense::hover());
            match kit.picture(i, s.x, &ctx) {
                Some(t) => drop(ui.painter().image(t, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE)),
                None => drop(ui.painter().rect_filled(r, 0.0, BG2)),
            }
            if !i.alt.is_empty() {
                resp.on_hover_text(&i.alt);
            }
            ui.add_space(10.0 * z);
        }
    }
}

fn table(ui: &mut egui::Ui, rows: &[Vec<Vec<Span>>], header: bool, w: f32, z: f32) {
    let ctx = ui.ctx().clone();
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    if n == 0 {
        return;
    }
    let mut need = vec![4.0f32; n];
    for r in rows {
        for (c, v) in r.iter().enumerate() {
            need[c] = need[c].max(letters(v).min(60) as f32);
        }
    }
    // Lo justo si cabe; si no, se reparte segun lo que lleva cada columna.
    let natural: f32 = need.iter().map(|c| c * 7.5 * z + 18.0).sum();
    let k = (w / natural).min(1.0);
    let ws: Vec<f32> = need.iter().map(|c| (c * 7.5 * z + 18.0) * k).collect();
    for (i, r) in rows.iter().enumerate() {
        let gs: Vec<_> = r.iter().enumerate().map(|(c, v)| ui.painter().layout_job(job(&ctx, v, 13.0 * z, header && i == 0, (ws[c] - 14.0).max(20.0)))).collect();
        let h = gs.iter().map(|g| g.size().y).fold(18.0 * z, f32::max) + 8.0;
        let (rr, _) = ui.allocate_exact_size(vec2(ws.iter().sum(), h), Sense::hover());
        if header && i == 0 {
            ui.painter().rect_filled(rr, 0.0, BG2);
        }
        let line = Stroke::new(1.0, DIM.gamma_multiply(0.4));
        let mut x = rr.left();
        ui.painter().vline(x, rr.y_range(), line);
        for (c, cw) in ws.iter().enumerate() {
            if let Some(g) = gs.get(c) {
                ui.painter().galley(pos2(x + 7.0, rr.top() + 4.0), g.clone(), TEXT);
            }
            x += cw;
            ui.painter().vline(x, rr.y_range(), line);
        }
        if i == 0 {
            ui.painter().hline(rr.x_range(), rr.top(), line);
        }
        ui.painter().hline(rr.x_range(), rr.bottom(), line);
    }
    ui.add_space(12.0 * z);
}
