//! Avisar de que hay una version nueva, ponerla y volver a abrirse. El trabajo esta en `platform::update`.

use egui::{vec2, Align2, Sense, Stroke};
use std::sync::Arc;
use std::time::SystemTime;

use platform::update::{self, New, Way};

use super::*;

/// Con la ventana abierta dias, se vuelve a mirar al volver a ella.
const AGAIN: Duration = Duration::from_secs(6 * 3600);

pub struct Update {
    /// La que hay, si es mas nueva.
    pub new: Option<New>,
    /// Descargandose.
    pub way: Option<Arc<Way>>,
    /// Ya puesta: falta volver a abrirse.
    pub ready: Option<PathBuf>,
    /// Lo que se dijo la ultima vez que se busco a mano.
    pub said: String,
    /// El aviso se ha apartado: que no salga mas para esa.
    pub hidden: String,
    asking: bool,
    /// La hora de verdad, que tambien corre con el equipo dormido.
    last: SystemTime,
}
impl Default for Update {
    fn default() -> Self {
        Self { new: None, way: None, ready: None, said: String::new(), hidden: String::new(), asking: false, last: SystemTime::UNIX_EPOCH }
    }
}

impl App {
    /// Las ventanas de mas y el cuadro de abrir y guardar no se ocupan de esto.
    fn updates(&self) -> bool {
        !self.extra && !self.picking() && update::build().is_some()
    }

    /// Al abrir, y al volver a la ventana si hace mucho.
    pub(super) fn watch_updates(&mut self) {
        if !self.prefs.actualizaciones || !self.updates() || self.update.asking || self.update.way.is_some() || self.update.ready.is_some() {
            return;
        }
        let first = self.update.last == SystemTime::UNIX_EPOCH;
        let back = self.ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true))));
        // Si han atrasado el reloj, tambien toca.
        if first || back && self.update.last.elapsed().map_or(true, |t| t > AGAIN) {
            self.look_updates(false);
        }
    }

    /// `asked`: lo ha pedido el usuario, y hay que contestarle.
    pub fn look_updates(&mut self, asked: bool) {
        if asked {
            let why = if update::build().is_none() {
                "Esta es una compilación local: no se actualiza"
            } else if self.extra {
                "Se actualiza desde la ventana principal"
            } else {
                "Buscando actualizaciones…"
            };
            self.update.said = why.into();
            self.note(why);
        }
        if !self.updates() || self.update.way.is_some() {
            return;
        }
        // Si ya se estaba mirando sin pedirlo, se pregunta otra vez: esa no contestaria.
        self.update.asking = true;
        self.update.last = SystemTime::now();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            if !asked {
                // Al abrir, lo primero es la carpeta.
                std::thread::sleep(Duration::from_secs(5));
            }
            let _ = tx.send(Msg::Checked(asked, update::check()));
            ctx.request_repaint();
        });
    }

    pub(super) fn updates_checked(&mut self, asked: bool, r: Result<Option<New>, String>) {
        self.update.asking = false;
        let say = match &r {
            Ok(Some(n)) => format!("Hay una versión nueva: la {}", n.version),
            Ok(None) => format!("Tienes la última versión ({})", update::VERSION),
            Err(e) => format!("No se ha podido buscar: {e}"),
        };
        if asked {
            self.update.said = say.clone();
            self.update.hidden.clear();
            self.note(say);
        } else {
            // Sin red no se molesta a nadie, pero queda en el informe.
            self.log.push(format!("{:>7.1} s  Actualizaciones: {say}", self.t0.elapsed().as_secs_f32()));
        }
        if let Ok(n) = r {
            self.update.new = n;
        }
    }

    /// Lo que trae la version nueva.
    pub fn show_news(&mut self) {
        let Some(n) = &self.update.new else { return };
        let when = day(&n.date).map_or(String::new(), |d| format!("{d} · "));
        let head = format!("{when}{} · instalada: {}", crate::view::size(n.size), update::VERSION);
        self.open_news(&n.version.clone(), &head, &n.notes.clone());
    }

    /// Las versiones, en el navegador: la nueva si la hay.
    pub fn versions_page(&mut self) {
        let page = self.update.new.as_ref().map_or(update::PAGE.to_string(), |n| n.page.clone());
        if let Err(e) = platform::open(Path::new(&page)) {
            self.note(format!("No se ha podido abrir el navegador: {e}"));
        }
    }

    /// Hay algo que se cortaria al cerrar.
    fn occupied(&self) -> bool {
        #[cfg(target_os = "linux")]
        if core_remote::web::watched() {
            return true;
        }
        !self.queue.jobs().is_empty()
    }

    pub fn update_now(&mut self) {
        if self.occupied() {
            return self.note("Hay trabajos en curso o un vídeo abierto. Cuando acaben, vuelve a pulsar «Actualizar y reiniciar»");
        }
        if let Some(e) = self.update.ready.clone() {
            return self.reopen(&e);
        }
        let Some(n) = self.update.new.clone().filter(|_| self.update.way.is_none()) else { return };
        let way = Arc::new(Way::default());
        self.update.way = Some(way.clone());
        self.note(format!("Descargando la versión {}…", n.version));
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Updated(update::install(&n, &way)));
            ctx.request_repaint();
        });
    }

    pub(super) fn updated(&mut self, r: Result<PathBuf, String>) {
        self.update.way = None;
        match r {
            Ok(e) => {
                self.update.ready = Some(e.clone());
                if self.occupied() {
                    return self.note("La versión nueva ya está puesta. Reinicia cuando acaben los trabajos en curso, o se usará la próxima vez que abras DOCFiles");
                }
                self.reopen(&e);
            }
            Err(e) if e == "cancelado" => self.note("Descarga cancelada. Sigues con la versión que tenías"),
            Err(e) => {
                self.update.said = format!("No se ha podido actualizar: {e}");
                self.note(self.update.said.clone());
            }
        }
    }

    fn reopen(&mut self, exe: &Path) {
        if let Err(e) = update::restart(exe) {
            return self.note(format!("La versión nueva ya está puesta, pero no se ha podido abrir ({e}). Cierra DOCFiles y ábrelo de nuevo"));
        }
        self.leave();
    }

    /// El aviso, en la barra de estado. Devuelve hasta donde queda sitio.
    pub fn update_bar(&mut self, ui: &mut egui::Ui, r: Rect, right: f32) -> f32 {
        use crate::view::{sans, DIM, HOVER, TEXT, TRAIL};
        let y = r.center().y;
        let p = ui.painter().with_clip_rect(r);
        let accent = self.cfg.accent;
        // Una equis y, a su izquierda, lo demas.
        let cross = |ui: &mut egui::Ui, what: &str| {
            let b = Rect::from_center_size(pos2(right - 8.0, y), vec2(16.0, r.height()));
            let x = ui.interact(b, ui.scope_id().with("apartar"), Sense::click());
            let c = if x.hovered() { *TEXT } else { *DIM };
            for d in [1.0, -1.0] {
                p.line_segment([b.center() + vec2(-3.5, -3.5 * d), b.center() + vec2(3.5, 3.5 * d)], Stroke::new(1.3, c));
            }
            x.on_hover_text(what).clicked()
        };
        if let Some(w) = self.update.way.clone() {
            if cross(ui, "Cancelar la descarga") {
                w.stop.store(true, Relaxed);
            }
            ui.ctx().request_repaint_after(Duration::from_millis(200));
            let part = w.done.load(Relaxed) as f32 / self.update.new.as_ref().map_or(1, |n| n.size.max(1)) as f32;
            let bar = Rect::from_min_size(pos2(right - 130.0, y - 4.0), vec2(110.0, 8.0));
            p.rect_filled(bar, 0.0, *TRAIL);
            p.rect_filled(bar.with_max_x(bar.left() + bar.width() * part.min(1.0)), 0.0, accent);
            return p.text(pos2(bar.left() - 10.0, y), Align2::RIGHT_CENTER, format!("Actualización, {:.0} %", part * 100.0), sans(12.5), *TEXT).left() - 14.0;
        }
        let (text, button) = match (&self.update.ready, &self.update.new) {
            (Some(_), _) => ("La versión nueva está puesta".to_string(), "Reiniciar"),
            (None, Some(n)) if n.version != self.update.hidden => (format!("Versión {} disponible", n.version), "Actualizar y reiniciar"),
            _ => return right,
        };
        let mut x = right;
        if self.update.ready.is_none() {
            if cross(ui, "Ahora no") {
                self.update.hidden = self.update.new.as_ref().map_or(String::new(), |n| n.version.clone());
            }
            x -= 22.0;
        }
        let g = p.layout_no_wrap(button.into(), sans(12.5), *TEXT);
        let b = Rect::from_min_max(pos2(x - g.size().x - 18.0, r.top() + 3.0), pos2(x, r.bottom() - 2.0));
        let hit = ui.interact(b, ui.scope_id().with("actualizar"), Sense::click()).on_hover_text("Descarga la versión nueva, la comprueba y vuelve a abrir DOCFiles con tus pestañas");
        p.rect_filled(b, 0.0, if hit.hovered() { *HOVER } else { accent.gamma_multiply(0.45) });
        p.rect_stroke(b, 0.0, Stroke::new(1.0, accent), egui::StrokeKind::Inside);
        p.galley(pos2(b.left() + 9.0, y - g.size().y / 2.0), g, *TEXT);
        if hit.clicked() {
            self.update_now();
        }
        let g = p.layout_no_wrap(text, sans(12.5), *TEXT);
        let t = Rect::from_min_size(pos2(b.left() - 10.0 - g.size().x, r.top()), vec2(g.size().x, r.height()));
        p.galley(pos2(t.left(), y - g.size().y / 2.0), g, *TEXT);
        // El texto lleva a lo que trae.
        if self.update.new.is_some() {
            let hit = ui.interact(t, ui.scope_id().with("novedades"), Sense::click()).on_hover_text("Ver las novedades");
            if hit.hovered() {
                p.hline(t.x_range(), y + 8.0, Stroke::new(1.0, accent));
            }
            if hit.clicked() {
                self.show_news();
            }
        }
        t.left() - 14.0
    }
}

/// `2026-12-26T19:33:37Z`, como se dice.
pub fn day(t: &str) -> Option<String> {
    const MONTHS: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
    let mut p = t.get(..10)?.split('-').map(|n| n.parse::<usize>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    Some(format!("{d} de {} de {y}", MONTHS.get(m.checked_sub(1)?)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_fecha() {
        assert_eq!(day("2026-12-06T19:33:37Z").as_deref(), Some("6 de diciembre de 2026"));
        assert!(day("").is_none() && day("2026-13-06T").is_none() && day("2026-00-06").is_none() && day("26 de diciembre").is_none());
    }
}
