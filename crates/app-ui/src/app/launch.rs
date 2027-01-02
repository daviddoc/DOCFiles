//! Abrir: archivos con su programa, carpetas que pide otro y ventanas nuevas.

use super::*;

/// Como se dice que se trae algo para abrirlo.
fn bringing(p: &Path) -> &'static str {
    if is_arch(p) {
        "Sacando"
    } else if core_remote::phone::is(p) {
        "Trayendo del teléfono"
    } else {
        "Trayendo del servidor"
    }
}

impl App {
    pub fn open(&mut self, p: &Path) {
        self.quick = false;
        // Uno a una carpeta se abre aqui; Windows lo llevaria al Explorador.
        #[cfg(windows)]
        if let Some(path) = core_ops::linked_folder(p).filter(|_| !core_remote::is_remote(p)) {
            return self.cmds.push(Cmd::Visit { side: self.focus, path, dir: true, show: false });
        }
        #[cfg(target_os = "linux")]
        if core_remote::is_remote(p) && !is_arch(p) && !core_remote::phone::is(p) && core_preview::VIDEOS.contains(&core_preview::ext(p).as_str()) {
            return self.watch_there(p.into());
        }
        if core_remote::is_remote(p) {
            self.note(format!("{} «{}»…", bringing(p), crate::tab::name_of(p)));
            return self.queue.add(Task::Fetch(p.into()));
        }
        #[cfg(target_os = "linux")]
        if let Some(r) = platform::apps::runs(p) {
            // KDE se niega a abrir desde otro programa algo que se ejecuta.
            return if r == platform::apps::Runs::Program(true) { self.launch(p, Launch::Direct) } else { self.ask_run(p, r) };
        }
        match open_plain(p) {
            Ok(()) => {
                self.frequent.visit(p, false);
                if let Some(d) = core_vfs::up(p) {
                    self.frequent.visit(&d, true);
                }
            }
            Err(e) => self.note(format!("No se pudo abrir: {e}")),
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn launch(&mut self, p: &Path, how: Launch) {
        use platform::apps::{allow, read, run};
        let r = match how {
            Launch::Direct => run(p, false),
            Launch::Console => run(p, true),
            Launch::Allow => allow(p).and_then(|()| match platform::apps::runs(p) {
                Some(platform::apps::Runs::Program(true)) => run(p, false),
                _ => Err("este disco no guarda ese permiso".into()),
            }),
            Launch::Read => read(p),
        };
        match r {
            Ok(()) => {
                self.frequent.visit(p, false);
                if how != Launch::Read {
                    self.note(format!("En marcha: «{}»", crate::tab::name_of(p)));
                }
            }
            Err(e) => self.note(format!("No se pudo {}: {e}", if how == Launch::Read { "abrir" } else { "ejecutar" })),
        }
    }

    /// Un video de un servidor se abre sin traerlo: el reproductor va pidiendo lo que enseña. Si el que hay no sabe, se trae como lo demas.
    #[cfg(target_os = "linux")]
    pub(super) fn watch_there(&mut self, p: PathBuf) {
        self.note(format!("Abriendo «{}»…", crate::tab::name_of(&p)));
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = core_remote::stat(&p).and_then(|i| core_remote::web::share(&p, i.size, true)).map(|u| platform::play(&u, &core_preview::ext(&p)));
            let _ = tx.send(match r {
                Ok(played) => Msg::Played(p, played),
                Err(e) => Msg::Note(format!("No se pudo abrir: {}", core_ops::explain(&e))),
            });
            ctx.request_repaint();
        });
    }

    /// Una carpeta cuenta como visitada al rato de estar en ella; las de paso, no.
    pub(super) fn count_visit(&mut self) {
        const STAY: Duration = Duration::from_millis(1500);
        #[cfg(windows)]
        self.feed_jumper();
        let t = self.layout.group(self.focus).tab();
        if t.dir() != self.dwell.0 {
            self.dwell = (t.dir().to_path_buf(), Instant::now(), false);
            self.ctx.request_repaint_after(STAY);
        } else if !self.dwell.2 {
            let left = STAY.saturating_sub(self.dwell.1.elapsed());
            if !left.is_zero() {
                self.ctx.request_repaint_after(left);
            } else if t.col().loaded {
                self.dwell.2 = true;
                if t.col().error.is_none() {
                    self.frequent.visit(&self.dwell.0, true);
                }
            }
        }
    }

    /// Abre con un programa elegido, o con el que se elija en el cuadro del sistema.
    pub fn open_as(&mut self, with: Option<platform::apps::Program>, files: Vec<PathBuf>) {
        if let Some(p) = files.first().filter(|p| core_remote::is_remote(p)) {
            // Lo de un servidor o un comprimido se trae antes.
            self.note(format!("{} «{}»…", bringing(p), crate::tab::name_of(p)));
            self.open_with.insert(p.clone(), with);
            return self.queue.add(Task::Fetch(p.clone()));
        }
        for f in files.iter().take(10) {
            self.frequent.visit(f, f.is_dir());
        }
        self.start_with(with, &files);
    }

    pub fn start_with(&mut self, with: Option<platform::apps::Program>, files: &[PathBuf]) {
        const MAX: usize = 200;
        // Con cientos de archivos no se abren cientos de ventanas.
        let files = &files[..files.len().min(10)];
        let r = match &with {
            Some(a) => platform::apps::launch(a, files),
            #[cfg(windows)]
            None => platform::apps::choose(&files[0]),
            #[cfg(not(windows))]
            None => platform::open(&files[0]),
        };
        if let Err(e) = r {
            return self.note(format!("No se pudo abrir: {e}"));
        }
        let Some(a) = with else { return };
        let ext = core_preview::ext(&files[0]);
        let mut u = match self.programs.iter().position(|u| u.programa == a.id && u.tipo == ext) {
            Some(i) => self.programs.remove(i),
            None => Use { programa: a.id, tipo: ext, veces: 0 },
        };
        u.veces += 1;
        self.programs.push(u);
        if self.programs.len() > MAX {
            self.programs.remove(0);
        }
    }

    /// Lo que llega de fuera va a esta ventana, que pasa delante.
    pub(super) fn called(&mut self, c: platform::one::Call) {
        self.dnd.raise(&c.token);
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        if c.open.is_empty() && c.show.is_empty() {
            return;
        }
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        // Puede estar en un disco apagado: se mira fuera de la interfaz.
        std::thread::spawn(move || {
            let at = |p: PathBuf| core_remote::phone::settle(&p);
            // Lo que va a escribir otro programa puede no estar todavia.
            let late: Vec<PathBuf> = c.show.iter().filter(|p| !core_remote::is_remote(p) && !p.exists()).cloned().collect();
            for (p, show) in c.open.into_iter().map(|p| (p, false)).chain(c.show.into_iter().map(|p| (p, true))).map(|(p, s)| (at(p), s)) {
                let file = show || !core_remote::is_remote(&p) && std::fs::metadata(&p).is_ok_and(|m| !m.is_dir());
                let up = core_vfs::up(&p).filter(|_| file);
                let _ = tx.send(match up {
                    Some(d) => Msg::Come(d, Some(p)),
                    None => Msg::Come(p, None),
                });
            }
            ctx.request_repaint();
            for f in late {
                for _ in 0..100 {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    if f.exists() {
                        if let Some(d) = core_vfs::up(&f) {
                            let _ = tx.send(Msg::Appeared(d, f));
                            ctx.request_repaint();
                        }
                        break;
                    }
                }
            }
        });
    }

    /// Una carpeta en su pestaña: la que ya la tuviera, o una nueva.
    pub(super) fn come(&mut self, dir: PathBuf, file: Option<PathBuf>) {
        (self.quick, self.finder) = (false, None);
        let at = self.layout.groups().iter().enumerate().flat_map(|(s, g)| g.tabs.iter().enumerate().map(move |(i, t)| (s, i, t))).find(|x| x.2.dir() == dir).map(|x| (x.0, x.1));
        match at {
            Some((s, i)) => self.run(Cmd::Tab(s, i)),
            None => self.run(Cmd::NewTab(self.focus, dir)),
        }
        if let Some(f) = file {
            let l = &self.loader;
            self.layout.group(self.focus).tab().go_file(&f, l);
        }
    }

    /// Otra ventana, con la carpeta en la que se esta.
    pub(super) fn new_window(&mut self) {
        let d = self.tab().dir().to_path_buf();
        let r = platform::update::exe().and_then(|e| platform::window(std::process::Command::new(e).arg(crate::start::NEW).arg(d).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())));
        match r {
            Ok(mut c) => drop(std::thread::spawn(move || c.wait())),
            Err(e) => self.note(format!("No se pudo abrir otra ventana: {e}")),
        }
    }
}

/// Atiende el «Mostrar en la carpeta» de los demas programas, si DOCFiles es el gestor del escritorio.
#[cfg(target_os = "linux")]
pub(super) fn attend(tell: impl FnMut(platform::one::Call) + Send + 'static) {
    std::thread::spawn(move || {
        if platform::manager::Setup::new().is_some_and(|s| s.on()) {
            let _ = platform::manager::serve(None, tell);
        }
    });
}

/// Con el programa del sistema.
pub(super) fn open_plain(p: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if ["exe", "msi"].contains(&core_preview::ext(p).as_str()) {
        return platform::apps::read(p).map_err(|_| "es un programa de Windows y hace falta Wine".into());
    }
    platform::open(p)
}
