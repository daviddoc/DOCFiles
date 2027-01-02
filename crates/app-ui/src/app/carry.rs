//! Arrastrar, soltar, copiar y pegar.

use super::*;

impl App {
    pub(super) fn drops(&mut self) {
        let scale = if self.dnd.pixels() { self.ctx.pixels_per_point() } else { self.ctx.zoom_factor() };
        let at = |x: f32, y: f32| pos2(x / scale, y / scale);
        for e in self.dnd.events() {
            match e {
                Ev::Enter { mimes, x, y } => {
                    self.log.push(format!("{:>7.1} s  entra un arrastre: {}", self.t0.elapsed().as_secs_f32(), mimes.join(" | ")));
                    self.over = Some(at(x, y));
                }
                Ev::Motion { x, y } => self.over = Some(at(x, y)),
                Ev::Leave => self.over = None,
                Ev::DropFailed(e) => self.note(format!("No se pudo soltar: {e}")),
                Ev::SourceEnd(ok) => self.log.push(format!("{:>7.1} s  arrastre {}", self.t0.elapsed().as_secs_f32(), if ok { "aceptado" } else { "cancelado" })),
                Ev::ClipLost => {
                    self.cut.clear();
                    self.clip = None;
                }
                Ev::PasteEmpty => {
                    if self.paste_to.take().is_some() {
                        self.note("No hay nada que pegar");
                    }
                }
                Ev::Paste { mime, data, cut } => self.pasted(&mime, data, cut),
                Ev::Drop { x, y, mime, data, mv } => {
                    let at = at(x, y);
                    if let (Some((_, i)), true) = (self.slot(at), mime == dnd::URI) {
                        let files = dnd::asked(dnd::parse_uris(&data).0);
                        self.over = None;
                        self.place(files, i);
                        continue;
                    }
                    let shelf = self.on_shelf(at);
                    if shelf && mime == dnd::URI {
                        let files = dnd::parse_uris(&data).0;
                        self.to_shelf(files);
                        continue;
                    }
                    let Some(dest) = self.target(at) else {
                        self.note("Suéltalo sobre una carpeta");
                        continue;
                    };
                    let (files, urls) = if mime == dnd::URI { dnd::parse_uris(&data) } else { Default::default() };
                    if !files.is_empty() {
                        self.receive(files, dest, mv, at);
                        continue;
                    }
                    let (name, bytes) = match (dnd::file_name(&mime), mime.strip_prefix("image/")) {
                        (Some(n), _) => (n.to_string(), data),
                        (_, Some(ext)) => (format!("imagen.{}", ext.split([';', '+']).next().unwrap_or("bin")), data),
                        _ if !urls.is_empty() => ("enlace.txt".into(), urls.join("\n").into_bytes()),
                        _ => ("texto.txt".into(), data),
                    };
                    self.queue.add(Task::Save { dir: dest, name, data: bytes });
                }
            }
        }
    }

    /// Un hueco entre dos lugares, si es ahi donde se esta.
    pub fn slot(&self, at: Pos2) -> Option<(Rect, usize)> {
        self.slots.iter().find(|s| s.0.contains(at)).copied()
    }

    /// Pone unas carpetas en la barra lateral. Se mira aparte si lo son: pueden estar en un servidor.
    pub(super) fn place(&self, files: Vec<PathBuf>, at: usize) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let n = files.len();
            let dirs: Vec<PathBuf> = files.into_iter().filter(|p| core_vfs::up(p).is_none() || core_vfs::stat(p).is_ok_and(|e| e.dir)).collect();
            let odd = dirs.len() < n;
            let _ = tx.send(Msg::Placed(dirs, at, odd));
            ctx.request_repaint();
        });
    }

    pub(super) fn placed(&mut self, dirs: Vec<PathBuf>, at: usize, odd: bool) {
        if dirs.is_empty() {
            return self.note("En la barra lateral solo se pueden poner carpetas");
        }
        let mut i = at.min(self.marks.len());
        let mut was = false;
        for d in dirs {
            // Si ya estaba, cambia de sitio, con su nombre y su icono.
            let m = match self.marks.iter().position(|m| m.ruta == d) {
                Some(k) => {
                    was = true;
                    i -= usize::from(k < i);
                    self.marks.remove(k)
                }
                None => Mark::new(d),
            };
            self.marks.insert(i, m);
            i += 1;
        }
        self.prefs.plegadas.retain(|s| s != "lugares");
        self.note(if odd { "Añadidas las carpetas; los archivos, no" } else if was { "Ya estaba: se ha cambiado de sitio" } else { "Añadido a la barra lateral" });
    }

    pub fn target(&self, at: Pos2) -> Option<PathBuf> {
        self.targets.iter().rev().find(|(r, _)| r.contains(at)).map(|(_, p)| p.clone())
    }

    /// Algo soltado en `dest`. Si no se ha dicho con una tecla ni en la configuracion, se pregunta si copiar o mover.
    pub fn receive(&mut self, files: Vec<PathBuf>, dest: PathBuf, mv: Option<bool>, at: Pos2) {
        let files = dnd::asked(files);
        // De un comprimido solo se puede copiar: no hay nada que preguntar.
        let mv = if files.iter().any(|f| is_arch(f)) { Some(false) } else { mv };
        let into = core_remote::arch::split(&dest).map(|x| x.0);
        if into.as_ref().is_some_and(|z| files.contains(z)) {
            // Casi siempre es un arrastre que no ha salido de su fila.
            return self.note("Un comprimido no se puede añadir a sí mismo");
        }
        // Lo que ya esta en esa carpeta, o es esa carpeta, no se toca: casi siempre es un arrastre sin querer.
        let files: Vec<PathBuf> = files.into_iter().filter(|f| core_vfs::up(f).as_ref() != Some(&dest) && *f != dest).collect();
        if files.is_empty() {
            return self.note("Ya está en esa carpeta");
        }
        match mv.or(self.cfg.on_drop) {
            Some(_) if into.is_some() => self.queue.add(Task::Transfer { kind: Kind::Copy, items: files, dest }),
            Some(m) => self.queue.add(Task::Transfer { kind: if m { Kind::Move } else { Kind::Copy }, items: files, dest }),
            None => {
                // Soltado en un lugar, puede que lo que se quisiera fuera ponerlo al lado.
                let slot = self.mark_rects.iter().find(|m| m.0.contains(at)).map(|m| m.1);
                self.drop_menu = Some(DropMenu { at, files, dest, slot });
                // Para poder responder con el teclado, si el escritorio lo permite.
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
    }

    fn on_shelf(&self, p: Pos2) -> bool {
        [self.shelf_rect, self.shelf_tab].into_iter().flatten().any(|r| r.contains(p))
    }

    pub fn to_shelf(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return self.note("No hay nada elegido");
        }
        for f in files {
            if !self.shelf.contains(&f) {
                self.shelf.push(f);
            }
        }
        self.shelf_auto |= !self.shelf_open;
        // El hueco de abajo es para una cosa o la otra.
        (self.shelf_open, self.jobs_open) = (true, false);
    }

    pub(super) fn pasted(&mut self, mime: &str, data: Vec<u8>, cut: bool) {
        let found = self.paste_found.take();
        // En Windows, lo de un servidor se copia como texto: el portapapeles de archivos solo admite los suyos.
        let ours = match &self.clip {
            Some(Clip::Files { paths, cut }) if mime != dnd::URI && !mime.starts_with("image/") && paths.iter().any(|p| core_remote::is_remote(p)) && String::from_utf8_lossy(&data).trim_matches('\0') == lines(paths) => Some(*cut),
            _ => None,
        };
        if let Some(cut) = ours {
            self.paste_found = found;
            let c = self.clip.clone().unwrap();
            return self.pasted(dnd::URI, c.data(dnd::URI).into_bytes(), cut);
        }
        let Some(dest) = self.paste_to.take().or(found.filter(|_| mime == dnd::URI)) else {
            // Se pego en un cuadro de texto.
            if !mime.starts_with("image/") {
                let s = String::from_utf8_lossy(&data);
                self.inject.push(egui::Event::Paste(s.trim_matches('\0').lines().next().unwrap_or("").to_string()));
            }
            return;
        };
        let (files, _) = if mime == dnd::URI { dnd::parse_uris(&data) } else { Default::default() };
        let files = dnd::asked(files);
        if !files.is_empty() {
            // En un comprimido se copia siempre: lo cortado sigue cortado.
            let cut = cut && !is_arch(&dest);
            if cut {
                // Solo se puede mover una vez.
                self.dnd.forget();
                self.cut.clear();
                self.clip = None;
            }
            if let Some(f) = &mut self.finder {
                f.said = Some(format!("{} {} en {}", if cut { "Moviendo" } else { "Copiando" }, plural(files.len(), "elemento", "elementos"), dest.display()));
            }
            self.queue.add(Task::Transfer { kind: if cut { Kind::Move } else { Kind::Copy }, items: files, dest });
            return;
        }
        let name = match (dnd::file_name(mime), mime.strip_prefix("image/")) {
            (Some(n), _) => n.to_string(),
            (_, ext) => format!("paste_{}.{}", chrono::Local::now().format("%Y-%m-%d_%H%M%S"), ext.map_or("txt", |e| e.split([';', '+']).next().unwrap_or("bin"))),
        };
        self.queue.add(Task::Save { dir: dest, name, data });
    }

    /// Lo elegido va a desaparecer: el cursor pasa al siguiente, o al anterior si era el ultimo.
    pub fn leave_selection(&mut self) {
        let l = &self.loader;
        let t = self.layout.group(self.focus).tab();
        let c = t.active;
        let col = &mut t.cols[c];
        let (first, last) = (col.sel.first().copied().unwrap_or(0), col.sel.last().copied().unwrap_or(0));
        // Lo que hay dentro de una carpeta desplegada se va con ella.
        let deep = |i: usize| crate::tab::depth(&col.entries[i].name);
        let next = (last + 1..col.entries.len()).find(|i| deep(*i) <= deep(last)).or(first.checked_sub(1));
        match next {
            Some(i) => t.click(c, i, false, false, l),
            None => {
                col.sel.clear();
                col.cursor = None;
                t.follow(c, l);
            }
        }
    }

    /// Va sacando de los comprimidos lo que quiza pida otro programa.
    pub(super) fn take_out(&mut self, paths: &[PathBuf]) {
        if paths.iter().any(|p| is_arch(p)) {
            self.queue.add(Task::Out(paths.to_vec()));
        }
    }

    pub fn clip_files(&mut self, paths: Vec<PathBuf>, cut: bool) {
        let cut = cut && !paths.iter().any(|p| is_arch(p));
        self.take_out(&paths);
        let what = if let [p] = &paths[..] { format!("«{}»", crate::tab::name_of(p)) } else { plural(paths.len(), "elemento", "elementos") };
        self.note(format!("{} {what}", if cut { "Para mover:" } else { "Para copiar:" }));
        self.cut = if cut { paths.iter().cloned().collect() } else { HashSet::new() };
        let far = cfg!(windows) && paths.iter().any(|p| core_remote::is_remote(p));
        let c = Clip::Files { paths, cut };
        self.dnd.copy(match &c {
            Clip::Files { paths, .. } if far => Clip::Text(lines(paths)),
            c => c.clone(),
        });
        self.clip = Some(c);
    }

    pub fn clip_paths(&mut self, paths: &[PathBuf]) {
        let s = paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
        self.note(format!("Ruta copiada: {}", s.replace('\n', "  ")));
        self.cut.clear();
        self.clip = Some(Clip::Text(s.clone()));
        self.dnd.copy(Clip::Text(s));
    }

    pub(super) fn paste_into(&mut self, dir: PathBuf) {
        self.paste_to = Some(dir);
        if !self.dnd.paste() {
            match self.clip.clone() {
                Some(c @ Clip::Files { cut, .. }) => self.pasted(dnd::URI, c.data(dnd::URI).into_bytes(), cut),
                Some(Clip::Text(s)) => self.pasted("text/plain", s.into_bytes(), false),
                None => self.note("No hay nada que pegar"),
            }
        }
    }

    /// Arrastre dentro de la ventana en Windows y X11; al salir de ella pasa a llevarlo el sistema.
    pub(super) fn inner_drag(&mut self) {
        if self.leaving.is_some() && !self.ctx.input(|i| i.pointer.primary_down()) {
            self.leaving = None;
            self.note("Los archivos aún se estaban sacando del comprimido: prueba otra vez");
        }
        if self.drag.is_none() {
            return;
        }
        let (pos, down) = self.ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let inside = pos.filter(|p| self.ctx.content_rect().contains(*p));
        self.over = inside;
        match inside {
            Some(p) if !down => {
                let files = self.drag.take().unwrap();
                self.over = None;
                if let Some((_, i)) = self.slot(p) {
                    return self.place(files, i);
                }
                match self.target(p) {
                    _ if self.on_shelf(p) => self.to_shelf(files),
                    Some(d) => {
                        let m = self.ctx.input(|i| i.modifiers);
                        let mv = if m.shift { Some(true) } else if m.ctrl { Some(false) } else { None };
                        self.receive(files, d, mv, p);
                    }
                    None => self.note("Suéltalo sobre una carpeta"),
                }
            }
            Some(_) => {}
            None => {
                let files = self.drag.take().unwrap();
                self.log.push(format!("{:>7.1} s  sale de la ventana ({pos:?})", self.t0.elapsed().as_secs_f32()));
                if files.iter().any(|f| is_arch(f)) {
                    self.take_out(&files);
                    self.leaving = Some(files);
                } else if cfg!(windows) && files.iter().any(|f| core_remote::is_remote(f)) {
                    self.note("Windows no deja arrastrar a otro programa lo que está en un FTP: cópialo antes a una carpeta tuya");
                } else if self.dnd.error().is_none() {
                    self.release_pointer = true;
                    self.dnd.start(&files);
                }
            }
        }
    }
}

/// Las direcciones, una por linea.
pub(super) fn lines(p: &[PathBuf]) -> String {
    p.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n")
}
