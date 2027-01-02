//! Lo que llega de los hilos de trabajo y del disco.

use super::*;

impl App {
    pub(super) fn messages(&mut self) {
        let mut cost = None;
        while let Ok(l) = self.loader.rx.try_recv() {
            let t = Instant::now();
            let took = l.took;
            let mut fail = None;
            let failed = l.result.is_err() && l.sub.is_none();
            let ask = l.result.as_ref().err().and_then(Ask::of);
            let mut r = Some(l.result);
            for t in self.layout.tabs_mut() {
                if t.fill(l.col, l.sub.as_deref(), &mut r, l.days, l.more, &self.loader) {
                    fail = fail.or(t.fail.take());
                    if let (true, Some(c)) = (failed, t.cols.iter().find(|c| c.id == l.col)) {
                        self.watcher.forget(&c.dir);
                    }
                    break;
                }
            }
            if let Some(e) = fail {
                self.note(format!("No se puede desplegar: {e}"));
            }
            // Se pregunta sin que haya que pedirlo, si es lo que se esta mirando.
            if let (Some(a), Some(c)) = (ask, self.tab().cols.last().filter(|c| c.id == l.col)) {
                let d = c.dir.clone();
                self.asked(d, a, String::new());
            }
            cost = cost.max(Some(took + t.elapsed()));
        }
        self.cost = cost.unwrap_or(self.cost);
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Changed(d, names) => self.touch(d, names),
                Msg::Note(s) => self.note(s),
                Msg::Places(p) => self.system_places(p),
                Msg::Families(v) => self.families = v,
                Msg::Face(list, f) => self.set_font(list, f),
                Msg::Drives(d) => self.drives_now(d),
                Msg::Server(s, up) => self.server_said(s, up),
                Msg::Checked(asked, r) => self.updates_checked(asked, r),
                Msg::Updated(r) => self.updated(r),
                Msg::Phones(v) => {
                    // Al darle permiso en su pantalla vuelve a conectarse: lo que estuviera esperando se lee otra vez.
                    let ids = |v: &[core_remote::phone::Phone]| v.iter().map(|p| (p.host.clone(), p.id.clone())).collect::<Vec<_>>();
                    let new = ids(&v) != ids(&self.phones);
                    self.phones_now(&v);
                    self.phones = v;
                    if new {
                        self.reload_phones(false);
                    }
                }
                Msg::Go { side, path, file } => {
                    self.arrived(&path);
                    let side = side.min(self.layout.count() - 1);
                    let t = self.layout.group(side).tab();
                    if file {
                        t.go_file(&path, &self.loader);
                    } else {
                        t.go(&path, &path, &self.loader);
                    }
                }
                #[cfg(windows)]
                Msg::Jumped(s) => self.jumped(s),
                Msg::Call(c) => self.called(c),
                Msg::Come(d, f) => self.come(d, f),
                // Solo si se sigue en su carpeta: no se saca a nadie de donde este.
                Msg::Appeared(d, f) => {
                    if self.tab().dir() == d {
                        let l = &self.loader;
                        self.layout.group(self.focus).tab().go_file(&f, l);
                    }
                }
                #[cfg(target_os = "linux")]
                Msg::Manager(on, r) => {
                    self.manager = r.is_ok() == on;
                    if self.manager && !self.extra {
                        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                        attend(move |c| {
                            let _ = tx.send(Msg::Call(c));
                            ctx.request_repaint();
                        });
                    }
                    self.note(match r {
                        Err(e) => format!("No se pudo: {e}"),
                        Ok(()) if on => "Hecho: las carpetas se abren con DOCFiles. Si Dolphin está abierto, ciérralo para que «Mostrar en la carpeta» cambie también".into(),
                        Ok(()) => "Hecho: vuelve el gestor de antes".into(),
                    });
                }
                Msg::Open(p) => self.cmds.push(Cmd::Open(p)),
                Msg::Gone(p) => {
                    self.frequent.forget(&p);
                    self.note(format!("Ya no existe {}", p.display()));
                }
                Msg::Done(d, c) => self.finished(d, c),
                Msg::Ask(p, a, w) => self.asked(p, a, w),
                Msg::Near(id, n) => self.near(id, n),
                Msg::Entered(p, r) => self.entered(p, r),
                #[cfg(target_os = "linux")]
                Msg::Played(p, true) => {
                    self.note(format!("Viendo «{}» desde el servidor. No cierres DOCFiles mientras", crate::tab::name_of(&p)));
                    self.frequent.visit(&p, false);
                }
                #[cfg(target_os = "linux")]
                Msg::Played(p, false) => {
                    self.note(format!("Tu reproductor solo abre archivos de este equipo: trayendo «{}»…", crate::tab::name_of(&p)));
                    self.queue.add(Task::Fetch(p));
                }
                Msg::Dupes(id, r) => self.dupes_found(id, r),
                Msg::Compared(id, r) => self.compared(id, r),
                Msg::Placed(dirs, at, odd) => self.placed(dirs, at, odd),
                #[cfg(target_os = "linux")]
                Msg::Portal(on, r) => {
                    self.portal = r.is_ok() == on;
                    self.note(match (r, on) {
                        (Err(e), true) => format!("No se pudo: {e}"),
                        (Err(e), false) => format!("No se pudo quitar: {e}"),
                        (Ok(()), true) => "Hecho. Los programas que estén abiertos hay que cerrarlos y volver a abrirlos".into(),
                        (Ok(()), false) => "Hecho: vuelve el cuadro de siempre".into(),
                    });
                }
                Msg::Scripted(name, None, console) => {
                    if !console {
                        self.note(format!("Terminado: «{name}»"));
                    }
                }
                Msg::Scripted(name, Some(e), _) => self.note(format!("«{name}» no ha ido bien: {e}")),
                #[cfg(windows)]
                Msg::Shell(n, r) => {
                    if n == self.shell.0 && self.menu.is_some() {
                        self.shell_came(r);
                    }
                }
                Msg::Mounted(side, r, said) => match r {
                    Err(e) => {
                        self.search_there = false;
                        self.note(format!("No se pudo: {e}"));
                    }
                    Ok(p) => {
                        self.note(said);
                        self.drives_now(platform::drives());
                        if let (Some(side), Some(p)) = (side, p) {
                            let side = side.min(self.layout.count() - 1);
                            if std::mem::take(&mut self.search_there) {
                                let name = crate::tab::name_of(&p);
                                self.find_in(p, name);
                            } else {
                                self.cmds.push(Cmd::Go(side, p));
                            }
                        }
                    }
                },
                Msg::Kids(side, at, now, v) => self.kids_menu(side, at, &now, v),
                Msg::Bulk(id, l) => self.bulk_loaded(id, l),
                Msg::Photos(id, v, last) => self.bulk_photos(id, v, last),
                Msg::Edited(c) => {
                    self.clashes.retain(|x| x.c != c.c);
                    self.clashes.push(c);
                }
            }
        }
        // Los avisos llegan a rafagas: como mucho una lectura cada 200 ms, y mas espaciadas si leer la carpeta cuesta. Asi, una enorme a la que
        // no paran de llegar cosas no se lleva mas que una parte de un nucleo.
        if !self.dirty.is_empty() {
            let gap = (self.cost * 8).clamp(Duration::from_millis(200), Duration::from_secs(3));
            let wait = gap.saturating_sub(self.flushed.elapsed());
            if wait.is_zero() {
                let dirty = std::mem::take(&mut self.dirty);
                self.flushed = Instant::now();
                self.quiet.store((self.t0.elapsed() + gap).as_millis() as u64, Relaxed);
                if dirty.contains_key(Path::new("")) {
                    self.reload_all();
                }
                for l in std::iter::once(&mut self.look).chain(&mut self.looks) {
                    dirty.iter().for_each(|(d, names)| l.changed(d, names));
                }
                for t in self.layout.tabs_mut() {
                    t.cols.iter_mut().for_each(|c| c.refresh(&dirty, &self.loader));
                }
            } else {
                self.ctx.request_repaint_after(wait);
            }
        }
    }

    pub(super) fn named(&mut self, ok: bool) {
        let Some(mut i) = self.input.take() else { return };
        let same = i.from.as_ref().is_some_and(|f| f.to_string_lossy() == i.text);
        if !ok || same || i.text.trim().is_empty() {
            return;
        }
        if is_arch(&i.place) {
            return self.note(core_remote::READ_ONLY);
        }
        let Some(from) = &i.from else {
            return self.queue.add(Task::Create { dir: i.place, text: i.text });
        };
        // Un error que ya se ve venir no cierra el cuadro.
        let taken = self.layout.tabs_mut().flat_map(|t| t.cols.iter()).find(|c| c.id == i.col).is_some_and(|c| c.has(from, &i.text));
        let bad = core_ops::valid_name(&i.text).err().map(String::from).or(taken.then(|| format!("Ya hay algo que se llama «{}»", i.text)));
        if let Some(e) = bad {
            self.note(e);
            i.fresh = true;
            self.input = Some(i);
            return;
        }
        self.queue.add(Task::Rename { from: join(&i.place, from), name: i.text });
    }

    /// Una carpeta que hay que volver a leer, y que ha cambiado en ella.
    pub(super) fn touch(&mut self, d: PathBuf, names: Changed) {
        let was = self.dirty.remove(&d);
        self.dirty.insert(d, both(was, names));
    }

    pub(super) fn touch_one(&mut self, p: &Path) {
        if let (Some(d), Some(n)) = (core_vfs::up(p), core_vfs::base(p)) {
            self.touch(d, Some(HashSet::from([n])));
        }
    }

    pub(super) fn finished(&mut self, mut d: Done, clashes: Vec<Clash>) {
        self.loaded(&d);
        self.act_done(&mut d);
        if let Some((asked, got)) = d.out {
            if got.is_empty() && self.clip.is_some() {
                self.note("Dentro de DOCFiles puedes pegarlo; para otro programa es mucho, o no se ha podido sacar: sácalo antes a una carpeta");
            }
            let ours = matches!(&self.clip, Some(Clip::Files { paths, .. }) if *paths == asked);
            dnd::given(asked.clone(), got.clone());
            if cfg!(windows) && ours && !got.is_empty() {
                self.dnd.copy(Clip::Files { paths: got.clone(), cut: false });
            }
            if self.leaving.take().is_some_and(|l| l == asked) && !got.is_empty() {
                self.release_pointer = true;
                self.dnd.start(&got);
            }
            return;
        }
        // Donde no hay avisos del sistema (red), se releen las carpetas tocadas.
        d.touched.iter().for_each(|d| self.touch(d.clone(), None));
        if let Some((local, remote)) = d.open.as_ref().filter(|(l, r)| !self.pick_got(l, r)) {
            self.open_copy(local, remote);
        }
        for s in d.steps.iter().take(500) {
            match s {
                Step::Moved { from, to } => [from, to].into_iter().for_each(|p| self.touch_one(p)),
                Step::Created(p) | Step::MadeDir(p) | Step::RemovedDir(p) | Step::Trashed { path: p, .. } | Step::Mode { path: p, .. } => self.touch_one(p),
            }
        }
        // Dentro de un comprimido no hay avisos del sistema.
        if d.undo || !d.steps.is_empty() || !d.touched.is_empty() {
            let inside: Vec<PathBuf> = self.layout.tabs_mut().flat_map(|t| t.cols.iter()).filter(|c| is_arch(&c.dir)).map(|c| c.dir.clone()).collect();
            inside.into_iter().for_each(|d| self.touch(d, None));
        }
        let asking = d.locked.is_some();
        if let Some((archive, rest)) = d.locked.take() {
            let dest = d.dest.take();
            self.ask_key(archive, match dest {
                Some(dest) if is_arch(&dest) => Task::Transfer { kind: core_ops::Kind::Copy, items: rest, dest },
                Some(dest) if d.drop => Task::ExtractDrop { archives: rest, dest },
                Some(dest) => Task::Extract { archives: rest, dest },
                None => Task::Test(rest),
            });
        }
        let name = d.title.strip_prefix("Deshacer: ").unwrap_or(&d.title);
        let mut s = match (d.cancelled, d.undo, d.ok) {
            (true, ..) => format!("Cancelado: {name}"),
            (_, true, _) => format!("Deshecho: {name}"),
            (_, _, 0) if asking => format!("Falta la contraseña: {name}"),
            (_, _, ok) if ok > 0 && d.errors.is_empty() && d.title.starts_with("Comprobar") => format!("Sin problemas: {}", &name["Comprobar ".len()..]),
            (_, _, 0) if d.errors.is_empty() && clashes.is_empty() => format!("Sin cambios: {name}"),
            (_, _, 0) => name.to_string(),
            _ => {
                let mut s = format!("Hecho: {name}");
                if d.volumes > 1 {
                    s += &format!(", en {} volúmenes", d.volumes);
                }
                // Con poco, la velocidad no dice nada.
                if d.bytes >= 5 << 20 && d.volumes == 0 && d.checked == 0 && d.secs > 0.0 {
                    s += &format!(" ({} a {}/s)", crate::view::size(d.bytes), crate::view::size((d.bytes as f64 / d.secs) as u64));
                } else if d.checked > 0 {
                    s += &format!(" ({})", plural(d.checked as usize, "copia comprobada", "copias comprobadas"));
                }
                s
            }
        };
        if !clashes.is_empty() {
            s += &format!(". {} por decidir", plural(clashes.len(), "nombre repetido", "nombres repetidos"));
        }
        if let Some(e) = d.errors.first() {
            s += &format!(". {}: {e}", plural(d.errors.len(), "error", "errores"));
        }
        if !d.errors.is_empty() && d.title.starts_with("Extraer") && crate::unpack::seven().is_some() {
            s += ". Puedes probar «Extraer aquí con 7-Zip»";
        }
        self.note(s);
        for e in d.errors.iter().skip(1).take(50) {
            self.log.push(format!("           {e}"));
        }
        self.clashes.extend(clashes);
        if !d.steps.is_empty() || !d.touched.is_empty() {
            self.search_again();
        }
        // La carpeta que se crea para guardar es para guardar en ella.
        if let Some(p) = d.select.clone().filter(|p| self.picking() && d.ok > 0 && d.title.starts_with("Crear") && p.is_dir()) {
            return self.cmds.push(Cmd::Go(0, p));
        }
        if let Some((dir, name)) = d.select.as_ref().and_then(|p| Some((core_vfs::up(p)?, core_vfs::base(p)?))) {
            let l = &self.loader;
            let t = self.layout.group(self.focus).tab();
            if let Some((c, name)) = t.cols.iter_mut().find_map(|c| c.rel(&dir, &name).map(|n| (c, n))) {
                c.pick(name, l);
            }
        }
        if !d.undo && (d.lasting || !d.steps.is_empty()) {
            // Sin pasos: se dice que no se puede, en vez de deshacer lo anterior sin querer.
            self.undo.push((d.title, if d.lasting { Vec::new() } else { d.steps }, d.id));
            if self.undo.len() > 50 {
                self.undo.remove(0);
            }
        }
    }
}
