//! Los servidores en la ventana: conectarse, y seguir lo que se abre desde ellos con otro programa.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use core_ops::{Conflict, Kind};
use core_remote::near::{self, Near};
use core_remote::{arch, is_remote, is_unc, Addr, Cert, Scheme};
use egui::{self, pos2, vec2, Align2, Button, Key, Rect, RichText, Sense, Stroke, TextEdit};

use crate::app::{App, Msg};
use crate::panels::{Clash, Meta, RED};
use crate::tab::{name_of, Ask, Tab};
use crate::icons::Icon;
use crate::view::{line, sans, BG2, DIM, HOVER, TEXT};

/// El cuadro para conectarse.
#[derive(Default)]
pub struct Connect {
    addr: String,
    user: String,
    pass: String,
    keep: bool,
    /// Lo que ha fallado.
    error: String,
    cert: Option<Cert>,
    busy: bool,
    fresh: bool,
    /// Es la contraseña de un archivo comprimido.
    zip: bool,
    /// Es para una carpeta concreta que no se ha podido leer: la direccion no se toca.
    fixed: bool,
    /// Los equipos que han contestado, el señalado con el teclado y si se sigue buscando.
    near: Vec<Near>,
    pick: Option<usize>,
    /// Que busqueda es: las respuestas de una anterior no valen. Cero: ninguna.
    look: u64,
    looking: bool,
}

impl Connect {
    pub fn new() -> Self {
        Self { keep: true, fresh: true, ..Default::default() }
    }
    pub fn to(p: PathBuf) -> Self {
        let user = Addr::parse(&p).and_then(|a| a.user).unwrap_or_default();
        Self { zip: arch::is_arch(&p), addr: p.display().to_string(), user, fixed: true, ..Self::new() }
    }
}

/// Un archivo traido para abrirlo, y como estaba al traerlo.
pub struct Opened {
    pub local: PathBuf,
    remote: PathBuf,
    seen: Mark,
    /// Un cambio visto una vez: se espera a que deje de cambiar.
    maybe: Option<Mark>,
}
type Mark = (Option<SystemTime>, u64);

fn mark(p: &Path) -> Option<Mark> {
    std::fs::metadata(p).ok().map(|m| (m.modified().ok(), m.len()))
}

fn root(p: &Path) -> PathBuf {
    if let Some(z) = arch::split(p).and_then(|(f, _)| arch::enter(&f)) {
        return z;
    }
    Addr::parse(p).map_or_else(|| std::iter::successors(Some(p.to_path_buf()), |d| core_vfs::up(d)).last().unwrap(), |a| a.root())
}

/// «nas», «ana en nas (FTP)».
pub fn title(p: &Path) -> String {
    let Some(a) = Addr::parse(p) else { return name_of(p) };
    if a.scheme == Scheme::Mtp {
        return name_of(p);
    }
    let kind = match a.scheme {
        Scheme::Smb | Scheme::Mtp => "",
        Scheme::Ftp => " (FTP)",
        Scheme::Ftps => " (FTPS)",
    };
    format!("{}{}{kind}", a.user.map_or(String::new(), |u| format!("{u} en ")), a.host)
}

impl App {
    fn add_server(&mut self, p: &Path) {
        let r = root(p);
        if !arch::is_arch(&r) && !core_remote::phone::is(&r) && (is_remote(&r) || is_unc(&r)) && !self.servers.contains(&r) {
            self.servers.push(r);
        }
    }

    pub fn forget_server(&mut self, p: PathBuf) {
        self.servers.retain(|s| *s != p);
        self.note(format!("Olvidado {}", title(&p)));
        std::thread::spawn(move || core_remote::forget(&p));
    }

    /// Una direccion escrita en la barra de rutas.
    pub fn go_server(&mut self, side: usize, p: PathBuf, login: Option<(String, String)>) {
        self.note(format!("Conectando con {}…", title(&p)));
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let pass = login.as_ref().map_or(String::new(), |l| l.1.clone());
            let r = login.map_or(Ok(()), |(u, w)| core_remote::login(&p, &u, &w)).and_then(|()| core_vfs::stat(&p));
            let _ = tx.send(match r {
                Ok(e) => Msg::Go { side, path: p, file: !e.dir },
                Err(e) => match Ask::of(&e) {
                    Some(a) => Msg::Ask(p, a, pass),
                    None => Msg::Note(format!("{}: {}", p.display(), core_ops::explain(&e))),
                },
            });
            ctx.request_repaint();
        });
    }

    pub fn arrived(&mut self, p: &Path) {
        if core_remote::on_net(p) {
            self.add_server(p);
            if self.status.starts_with("Conectando con") {
                self.status.clear();
            }
        }
    }

    pub fn asked(&mut self, p: PathBuf, a: Ask, pass: String) {
        if self.connect.is_some() || self.finder.is_some() || self.input.is_some() {
            return;
        }
        self.status.clear();
        self.edit = None;
        self.quick = false;
        let mut c = Connect::to(p);
        c.pass = pass;
        c.show(a);
        self.connect = Some(c);
    }

    /// Pregunta que equipos hay en la red mientras el cuadro este abierto.
    fn look_near(&mut self) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let Some(c) = self.connect.as_mut().filter(|c| !c.fixed && !c.zip && !c.looking) else { return };
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        (c.look, c.looking, c.pick) = (id, true, None);
        c.near.clear();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            near::find(&mut |n| {
                let ok = tx.send(Msg::Near(id, Some(n))).is_ok();
                ctx.request_repaint();
                ok
            });
            let _ = tx.send(Msg::Near(id, None));
            ctx.request_repaint();
        });
    }

    pub fn near(&mut self, id: u64, n: Option<Near>) {
        let Some(c) = self.connect.as_mut().filter(|c| c.look == id) else { return };
        match n {
            Some(n) => {
                let was = c.pick.map(|i| c.near[i].clone());
                c.near.push(n);
                c.near.sort_by_key(|n| (n.name.to_lowercase(), n.scheme as u8));
                c.pick = was.and_then(|w| c.near.iter().position(|n| *n == w));
            }
            None => c.looking = false,
        }
    }

    fn send_login(&mut self) {
        let Some(c) = &mut self.connect else { return };
        let mut text = c.addr.trim().to_string();
        if !c.fixed && !text.contains("//") && !text.contains('\\') {
            // Solo el nombre del equipo: lo corriente es una carpeta compartida.
            text = format!("smb://{text}");
        }
        let Some((p, login)) = core_remote::clean(&text) else {
            c.error = "Esa dirección no vale. Por ejemplo: smb://nas, ftp://nas o ftps://nas".into();
            return;
        };
        if let (Some((u, w)), true) = (login, c.pass.is_empty()) {
            (c.user, c.pass) = (u, w);
        }
        if c.user.is_empty() {
            c.user = Addr::parse(&p).and_then(|a| a.user).unwrap_or_default();
        }
        (c.busy, c.cert) = (true, None);
        c.error.clear();
        let (user, pass, keep) = (c.user.trim().to_string(), c.pass.clone(), c.keep);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let zip = arch::is_arch(&p);
            let r = if zip { arch::unlock(&p, &pass) } else { core_remote::login(&p, &user, &pass) };
            let ok = r.is_ok();
            let _ = tx.send(Msg::Entered(p.clone(), r));
            ctx.request_repaint();
            // Despues de entrar: la cartera puede estar cerrada y pedir su clave.
            if ok && keep && !zip && !user.is_empty() && !core_remote::keep(&p, &user, &pass) {
                let _ = tx.send(Msg::Note("No se ha podido guardar la contraseña: DOCFiles la recordará hasta que lo cierres".into()));
                ctx.request_repaint();
            }
        });
    }

    pub fn entered(&mut self, p: PathBuf, r: std::io::Result<()>) {
        match r {
            Err(e) => {
                if let Some(c) = &mut self.connect {
                    (c.busy, c.fresh) = (false, true);
                    match Ask::of(&e) {
                        Some(a) => c.show(a),
                        None => c.error = core_ops::explain(&e),
                    }
                }
            }
            Ok(()) => {
                self.connect = None;
                // Era para extraer o comprobar: se sigue, sin entrar.
                if let Some((_, task)) = self.locked.take_if(|l| l.0 == p) {
                    self.queue.add(task);
                    return;
                }
                self.add_server(&p);
                let r = root(&p);
                self.note(format!("{} {}", if arch::is_arch(&r) { "Abierto" } else { "Conectado con" }, title(&r)));
                let l = &self.loader;
                let mut any = false;
                for c in self.layout.tabs_mut().flat_map(|t| t.cols.iter_mut()).filter(|c| c.dir.starts_with(&r) && (c.error.is_some() || !c.loaded)) {
                    any = true;
                    c.reload(l);
                }
                if !any {
                    let g = self.layout.group(self.focus);
                    if g.tab().pinned {
                        g.insert(usize::MAX, Tab::open(&p, l));
                    } else {
                        g.tab().go(&p, &p, l);
                    }
                }
            }
        }
    }

    /// Lo abierto desde un servidor ya esta aqui.
    pub fn open_copy(&mut self, local: &Path, remote: &Path) {
        // Lo de dentro de un comprimido no se puede devolver a su sitio.
        if let Some(seen) = mark(local).filter(|_| !arch::is_arch(remote)) {
            self.opened.push(Opened { local: local.into(), remote: remote.into(), seen, maybe: None });
        }
        self.frequent.visit(remote, false);
        if let Some(a) = self.open_with.remove(remote) {
            return self.start_with(a, &[local.into()]);
        }
        #[cfg(target_os = "linux")]
        if platform::apps::runs(local).is_some() {
            // Uno traido de fuera no se ejecuta sin mas.
            return self.note("Es un programa: cópialo a este equipo para ejecutarlo");
        }
        if let Err(e) = platform::open(local) {
            self.note(format!("No se pudo abrir: {e}"));
        }
    }

    /// Cada dos segundos mira si algo de lo abierto se ha guardado con cambios.
    pub fn watch_opened(&mut self) {
        const EVERY: Duration = Duration::from_secs(2);
        if self.opened.is_empty() {
            return;
        }
        let left = EVERY.saturating_sub(self.looked.elapsed());
        self.ctx.request_repaint_after(if left.is_zero() { EVERY } else { left });
        if !left.is_zero() {
            return;
        }
        self.looked = Instant::now();
        for o in &mut self.opened {
            // Hay programas que lo borran un momento al guardar.
            let Some(now) = mark(&o.local).filter(|m| *m != o.seen) else { continue };
            if o.maybe != Some(now) {
                o.maybe = Some(now);
                continue;
            }
            (o.seen, o.maybe) = (now, None);
            let c = Conflict { kind: Kind::Copy, src: o.local.clone(), dst: o.remote.clone() };
            let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Edited(Clash { src: Meta::of(&c.src), dst: Meta::of(&c.dst), c }));
                ctx.request_repaint();
            });
        }
    }

    pub fn connect_box(&mut self, ui: &mut egui::Ui, main: Rect) {
        let accent = self.cfg.accent;
        if self.connect.as_ref().is_some_and(|c| c.look == 0) {
            self.look_near();
        }
        let (mut chosen, mut again) = (None, false);
        let Some(c) = &mut self.connect else { return };
        let w = (main.width() - 40.0).min(440.0);
        let (mut go, mut close) = (false, false);
        let fresh = std::mem::take(&mut c.fresh);
        let area = egui::Area::new(egui::Id::unique("conectar")).order(egui::Order::Foreground).pivot(Align2::CENTER_TOP).fixed_pos(main.center_top() + vec2(0.0, 60.0));
        area.show(ui.ctx(), |ui| {
            egui::Frame::NONE.fill(*BG2).stroke(Stroke::new(1.0, accent)).inner_margin(16).show(ui, |ui| {
                ui.set_width(w - 32.0);
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(RichText::new(if c.zip { format!("Contraseña de «{}»", title(&root(Path::new(&c.addr)))) } else if c.fixed { "Identificarse en el servidor".into() } else { "Conectar con un equipo".into() }).size(14.0).color(*TEXT));
                ui.add_space(4.0);
                if !c.zip && !c.fixed {
                    // Con las flechas se pasa de la direccion a la lista.
                    let n = c.near.len();
                    ui.input(|i| {
                        if i.key_pressed(Key::ArrowDown) && n > 0 {
                            c.pick = Some(c.pick.map_or(0, |p| (p + 1).min(n - 1)));
                        } else if i.key_pressed(Key::ArrowUp) {
                            c.pick = c.pick.and_then(|p| p.checked_sub(1));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if c.looking { "En tu red: buscando…" } else if n == 0 { "En tu red: ninguno se anuncia. Escribe su dirección" } else { "En tu red" }).size(12.0).color(*DIM));
                        if !c.looking {
                            again = ui.small_button("Buscar otra vez").clicked();
                        }
                    });
                    let icons = self.icons.clone();
                    egui::ScrollArea::vertical().max_height(6.0 * 26.0).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (i, n) in c.near.iter().enumerate() {
                            let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                            let p = ui.painter();
                            if c.pick == Some(i) {
                                p.rect_filled(rr, 0.0, accent.gamma_multiply(0.45));
                            } else if resp.hovered() {
                                p.rect_filled(rr, 0.0, *HOVER);
                            }
                            let y = rr.center().y;
                            icons.draw(p, pos2(rr.left() + 16.0, y), 16.0, Icon::Server, false);
                            let kind = match n.scheme {
                                Scheme::Smb | Scheme::Mtp => "carpetas compartidas",
                                Scheme::Ftp => "FTP",
                                Scheme::Ftps => "FTPS",
                            };
                            let g = p.text(pos2(rr.right() - 8.0, y), Align2::RIGHT_CENTER, format!("{kind}   {}", n.ip), sans(12.0), *DIM);
                            line(p, pos2(rr.left() + 32.0, y), &n.name, sans(13.0), *TEXT, g.left() - rr.left() - 44.0);
                            if resp.clicked() {
                                chosen = Some(i);
                            }
                            if c.pick == Some(i) && ui.input(|i| i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowUp)) {
                                ui.scroll_to_rect(rr, None);
                            }
                        }
                    });
                    ui.add_space(4.0);
                }
                let field = |ui: &mut egui::Ui, name: &str, text: &mut String, hint: &str, secret: bool, on: bool| {
                    ui.label(RichText::new(name).size(12.0).color(*DIM));
                    ui.add_enabled(on, TextEdit::singleline(text).hint_text(hint).password(secret).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(6, 5)))
                };
                let busy = c.busy;
                let a = (!c.zip).then(|| field(ui, "Dirección", &mut c.addr, "smb://nas, ftp://nas o ftps://nas", false, !c.fixed && !busy));
                let u = (!c.zip).then(|| field(ui, "Usuario", &mut c.user, "En blanco, como invitado", false, !busy));
                let p = field(ui, "Contraseña", &mut c.pass, "", true, !busy);
                if a.as_ref().is_some_and(|a| a.changed()) {
                    c.pick = None;
                }
                if fresh {
                    let next = if c.zip || !c.user.is_empty() && (c.fixed || !c.error.is_empty()) {
                        // Tras un fallo, lo siguiente es escribir otra vez la contraseña.
                        let mut st = egui::TextEdit::load_state(ui.ctx(), p.id).unwrap_or_default();
                        let end = egui::text::CCursor::new(c.pass.chars().count());
                        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                        st.store(ui.ctx(), p.id);
                        Some(p)
                    } else if c.fixed {
                        u
                    } else {
                        a
                    };
                    next.inspect(|r| r.request_focus());
                }
                if !c.zip {
                    ui.checkbox(&mut c.keep, if cfg!(windows) { "Guardar la contraseña en el Administrador de credenciales" } else { "Guardar la contraseña en la cartera del sistema" });
                }
                if c.addr.trim_start().to_ascii_lowercase().starts_with("ftp:") {
                    ui.label(RichText::new("Con FTP sin cifrar, la contraseña y los archivos se pueden leer desde la misma red. Si tu servidor lo admite, usa ftps://").size(12.0).color(*DIM));
                }
                if !c.error.is_empty() {
                    ui.label(RichText::new(&c.error).size(12.5).color(*RED));
                }
                if let Some(k) = &c.cert {
                    ui.label(RichText::new(if k.changed { "El certificado de este servidor no es el que aceptaste. Si no lo has cambiado tú, alguien puede estar haciéndose pasar por él." } else { "Es la primera vez que te conectas a este servidor. Si puedes, comprueba que esta es la huella de su certificado (SHA-256):" }).size(12.5).color(if k.changed { *RED } else { *TEXT }));
                    ui.label(RichText::new(&k.print).monospace().size(11.0).color(*DIM));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let text = if busy { if c.zip { "Comprobando…" } else { "Conectando…" } } else if c.zip { "Aceptar (Intro)" } else if c.cert.is_some() { "Confiar y conectar" } else { "Conectar (Intro)" };
                    go = ui.add_enabled(!busy, Button::new(text)).clicked();
                    close = ui.button("Cancelar (Esc)").clicked();
                });
            });
        });
        ui.input(|i| {
            // Con un certificado por decidir, Intro no decide solo: tiene que ser el boton.
            go |= i.key_pressed(Key::Enter) && !busy(&self.connect) && !fresh;
            close |= i.key_pressed(Key::Escape);
        });
        if again {
            return self.look_near();
        }
        if go && chosen.is_none() {
            chosen = self.connect.as_ref().and_then(|c| c.pick);
        }
        if let (Some(i), false) = (chosen, close) {
            // Como al escribirla en la barra: con la cuenta guardada si la hay, y si no, la pide.
            let root = self.connect.as_ref().and_then(|c| core_remote::clean(&c.near.get(i)?.root()));
            self.connect = None;
            if let Some((p, _)) = root {
                self.go_server(self.focus, p, None);
            }
            return;
        }
        if close {
            self.connect = None;
        } else if go {
            if let Some((c, k)) = self.connect.as_ref().and_then(|c| Some((c, c.cert.as_ref()?))) {
                if let Some((p, _)) = core_remote::clean(&c.addr) {
                    core_remote::trust(&p, &k.print);
                    if c.pass.is_empty() {
                        // Solo faltaba el certificado: la cuenta puede estar guardada. Si no, ya se preguntara.
                        return self.entered(p, Ok(()));
                    }
                }
            }
            self.send_login();
        }
    }
}

fn busy(c: &Option<Connect>) -> bool {
    c.as_ref().is_some_and(|c| c.busy || c.cert.is_some())
}

impl Connect {
    fn show(&mut self, a: Ask) {
        match a {
            Ask::Login(l) => self.error = if l.wrong { "Usuario o contraseña incorrectos" } else { "Hace falta usuario y contraseña" }.into(),
            Ask::Trust(c) => self.cert = Some(c),
            Ask::Key(k) => self.error = if k.wrong { "La contraseña no es esa" } else { "" }.into(),
        }
    }
}
