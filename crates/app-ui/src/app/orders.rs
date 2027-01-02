//! Las ordenes: lo que hace cada accion con nombre y cada boton.

use super::*;

impl App {
    /// Quita el panel que se haya quedado sin pestañas. El que queda conserva sus anchos.
    pub fn collapse(&mut self) -> bool {
        let left = self.layout.is_split() && self.layout.group(0).tabs.is_empty();
        let gone = self.layout.collapse();
        if gone && left {
            self.widths.swap(0, 1);
        }
        gone
    }

    pub(super) fn act(&mut self, a: Action) {
        let f = self.focus;
        if self.picking() && crate::pick::blocked(a) {
            return self.note("Aquí no se puede: esta ventana es para elegir un archivo");
        }
        match a {
            Action::NewTab => {
                let d = self.tab().dir().to_path_buf();
                self.run(Cmd::NewTab(f, d));
            }
            Action::NewWindow => self.new_window(),
            Action::CloseTab => {
                let i = self.layout.group(f).active;
                self.run(Cmd::Close(f, i));
            }
            Action::NextTab | Action::PrevTab => {
                let g = self.layout.group(f);
                let n = g.tabs.len();
                let i = (g.active + if a == Action::NextTab { 1 } else { n - 1 }) % n;
                self.run(Cmd::Tab(f, i));
            }
            Action::PinTab => {
                let i = self.layout.group(f).active;
                self.run(Cmd::Pin(f, i));
            }
            Action::Split => {
                if self.layout.is_split() {
                    self.layout.join(f);
                    if f == 1 {
                        self.widths.swap(0, 1);
                    }
                    self.focus = 0;
                } else {
                    let i = self.layout.group(0).active;
                    self.layout.split(i, true, &self.loader);
                    self.focus = 1;
                }
            }
            Action::OtherPane => {
                if self.layout.is_split() {
                    self.focus = 1 - f;
                }
            }
            Action::EditPath => {
                let text = self.tab().dir().display().to_string();
                self.edit = Some(Edit { side: f, text, fresh: true, ..Default::default() });
            }
            Action::Hidden => {
                self.loader.view.hidden ^= true;
                self.reload_all();
            }
            Action::Reload => self.reload_all(),
            Action::SelectAll if (self.quick || self.eye().picked()) && self.eye().pick_all() => {}
            Action::SelectAll => {
                let l = &self.loader;
                let t = self.layout.group(f).tab();
                let c = t.active;
                t.cols[c].sel = (0..t.cols[c].entries.len()).collect();
                t.follow(c, l);
            }
            Action::Days => self.run(Cmd::Group(core_vfs::Days::All)),
            Action::DaysFiles => self.run(Cmd::Group(core_vfs::Days::Files)),
            Action::DaysPhoto => {
                let d = self.tab().dir().to_path_buf();
                let on = self.loader.views.by_photo(&d);
                self.run(Cmd::GroupPhoto(!on));
            }
            Action::Invert => {
                let l = &self.loader;
                let t = self.layout.group(f).tab();
                let c = t.active;
                t.cols[c].sel = (0..t.cols[c].entries.len()).filter(|i| !t.cols[c].sel.contains(i)).collect();
                t.follow(c, l);
            }
            Action::Theme => self.switch_theme(),
            Action::Reopen => {
                let Some((side, i, root, dir, mode)) = self.closed.pop() else { return self.note("No hay ninguna pestaña cerrada") };
                // Su panel puede no estar ya.
                let side = side.min(self.layout.count() - 1);
                let t = Tab::chain(&root, &dir, false, Some(mode), &self.loader);
                self.layout.group(side).insert(i, t);
                self.focus = side;
            }
            Action::Home => {
                let d = self.prefs.inicio.clone().unwrap_or_else(home);
                self.run(Cmd::Go(f, d));
            }
            Action::Back | Action::Forward => {
                let l = &self.loader;
                self.layout.group(f).tab().travel(a == Action::Forward, l);
            }
            Action::Up => {
                let Some(d) = core_vfs::up(self.tab().dir()) else { return };
                let l = &self.loader;
                let t = self.layout.group(f).tab();
                // Desde las columnas se sigue en columnas.
                if t.mode == Show::Columns && !t.cols.iter().any(|c| c.dir == d) {
                    t.go_as(&d, &d, Show::Columns, l);
                } else {
                    self.run(Cmd::Go(f, d));
                }
            }
            Action::Side => self.prefs.barra_lateral ^= true,
            Action::LastCol => self.cycle_preview(),
            Action::ViewIcons | Action::ViewList | Action::ViewDetail | Action::ViewColumns => {
                let m = match a {
                    Action::ViewIcons => Show::Icons,
                    Action::ViewList => Show::List,
                    Action::ViewDetail => Show::Detail,
                    _ => Show::Columns,
                };
                let t = self.layout.group(f).tab();
                t.set_mode(m, &self.loader);
                let d = t.dir().to_path_buf();
                self.loader.views.remember(&d, |o| o.mode = Some(m));
                self.icons.trim();
                self.typing = None;
            }
            Action::Copy if self.eye().copy() => self.note("Texto copiado"),
            Action::Copy | Action::Cut => {
                let paths = self.tab().col().selected();
                if paths.is_empty() {
                    return self.note("No hay nada elegido");
                }
                self.clip_files(paths, a == Action::Cut);
            }
            Action::CopyDir => {
                let d = self.tab().dir().to_path_buf();
                self.clip_paths(&[d]);
            }
            Action::CopyPath => {
                let mut paths = self.tab().col().selected();
                if paths.is_empty() {
                    paths.push(self.tab().dir().to_path_buf());
                }
                self.clip_paths(&paths);
            }
            Action::Rename | Action::RenameMany | Action::New | Action::Trash | Action::Delete if is_arch(self.tab().dir()) => self.note(core_remote::READ_ONLY),
            Action::Paste => {
                let d = self.tab().dir().to_path_buf();
                self.paste_into(d);
            }
            Action::Menu => self.open_menu(None),
            Action::Terminal => {
                let d = self.tab().dir().to_path_buf();
                self.run(Cmd::Terminal(d));
            }
            Action::Undo => match self.undo.pop() {
                Some((title, steps, _)) if steps.is_empty() => self.note(format!("No se puede deshacer lo hecho fuera de este equipo: {title}")),
                Some((title, steps, _)) => self.queue.add(Task::Undo { title, steps }),
                None => self.note("No hay nada que deshacer"),
            },
            Action::Rename => {
                let c = self.tab().col();
                let Some(e) = c.cursor.and_then(|i| c.entries.get(i)) else { return self.note("No hay nada elegido") };
                let i = Input { col: c.id, place: c.dir.clone(), from: Some(e.name.clone()), dir: e.dir, text: e.label().into_owned(), fresh: true };
                c.reveal = true;
                self.input = Some(i);
            }
            Action::RenameMany => self.rename_many(None),
            Action::Compare => self.compare(),
            Action::Dupes => self.dupes(),
            Action::Activity => self.acts_toggle(),
            Action::New => {
                let c = self.tab().col();
                self.input = Some(Input { col: c.id, place: c.dir.clone(), from: None, dir: false, text: String::new(), fresh: true });
                self.tab().reveal = true;
            }
            Action::Trash | Action::Delete => {
                let v = self.tab().col().selected();
                if v.is_empty() {
                    return self.note("No hay nada elegido");
                }
                if a == Action::Delete || v.iter().any(|p| core_ops::no_trash(p)) {
                    self.confirm = Some(v);
                } else {
                    self.leave_selection();
                    self.queue.add(Task::Trash(v));
                }
            }
            Action::Pack => {
                let v = self.tab().col().selected();
                self.pack_ask(v);
            }
            Action::PackInto => {
                let v = self.tab().col().selected();
                self.add_ask(v);
            }
            Action::Unpack | Action::UnpackDrop | Action::UnpackTo | Action::Test => {
                let v = self.tab().col().selected();
                let v = self.archives_of(&v);
                self.run(match a {
                    Action::Unpack => Cmd::UnpackHere(v),
                    Action::UnpackDrop => Cmd::UnpackDrop(v),
                    Action::UnpackTo => Cmd::UnpackAsk(v),
                    _ => Cmd::TestArchives(v),
                });
            }
            Action::Filter => {
                let id = self.tab().col().id;
                self.typing = Some(id);
            }
            Action::Jump => self.find(Mode::Jump),
            Action::Search => self.find(Mode::Search),
            Action::Commands => self.find(Mode::Commands),
            Action::Look => {
                if self.quick || self.under_cursor().is_some() {
                    self.quick ^= true;
                } else {
                    self.note("No hay nada elegido");
                }
            }
            Action::Play => {
                if !self.eye().play() {
                    self.note("No hay ningún audio ni vídeo en la vista previa");
                }
            }
            Action::Source => self.eye().code(),
            Action::SearchIn => self.find(Mode::Places),
            Action::CloneTab => {
                let d = self.tab().dir().to_path_buf();
                self.run(Cmd::NewTab(f, d));
            }
            Action::InTab | Action::InPane => {
                // Un comprimido tambien es una carpeta. Sin ninguna elegida, en la que se esta.
                let c = self.tab().col();
                let one = c.sel.first().filter(|_| c.sel.len() == 1).and_then(|i| Some((c.path(*i)?, c.entries[*i].dir)));
                let d = one.and_then(|(p, dir)| if dir { Some(p) } else { core_remote::arch::enter(&p) }).unwrap_or_else(|| self.tab().dir().to_path_buf());
                self.run(if a == Action::InTab { Cmd::NewTab(f, d) } else { Cmd::GoOther(f, d) });
            }
            Action::Mark => {
                let c = self.tab().col();
                let one = c.sel.first().filter(|i| c.sel.len() == 1 && c.entries[**i].dir).and_then(|i| c.path(*i));
                let d = one.unwrap_or_else(|| self.tab().dir().to_path_buf());
                self.note(if self.marks.iter().any(|m| m.ruta == d) { format!("«{}» ya está en Lugares", crate::tab::name_of(&d)) } else { format!("En Lugares: «{}»", crate::tab::name_of(&d)) });
                self.run(Cmd::Favorite(d));
            }
            Action::ByName | Action::BySize | Action::ByDate | Action::ByType => self.run(Cmd::Sort(match a {
                Action::ByName => SortBy::Name,
                Action::BySize => SortBy::Size,
                Action::ByDate => SortBy::Date,
                _ => SortBy::Type,
            })),
            Action::ShelfCopy | Action::ShelfMove | Action::ShelfBin | Action::ShelfPack if self.shelf.is_empty() => self.note("La bandeja está vacía"),
            Action::ShelfBin => self.run(Cmd::ShelfBin),
            Action::ShelfPack => self.run(Cmd::ShelfPack),
            Action::Tick => self.mark(),
            Action::ShelfCopy => self.run(Cmd::Unload(Kind::Copy)),
            Action::ShelfMove => self.run(Cmd::Unload(Kind::Move)),
            Action::ShelfList => {
                self.prefs.bandeja_lista ^= true;
                if !self.shelf_open {
                    self.run(Cmd::Do(Action::Shelf));
                }
            }
            Action::ShelfClear => self.run(Cmd::Unshelve(None)),
            Action::Scripts => self.editor = Some(Default::default()),
            Action::Bar => self.open_bar(),
            Action::Help => self.toggle_help(),
            Action::MoveTo | Action::CopyTo => {
                let v = self.tab().col().selected();
                self.run(Cmd::SendAsk(if a == Action::MoveTo { Kind::Move } else { Kind::Copy }, v));
            }
            Action::LinkHere | Action::LinkDesk => {
                let v = self.tab().col().selected();
                let d = (a == Action::LinkHere).then(|| self.tab().dir().to_path_buf());
                self.run(Cmd::Link(v, d));
            }
            Action::DiskProps => {
                let d = self.tab().dir().to_path_buf();
                match self.disk_of(&d) {
                    Some(d) => self.open_disk(d),
                    None => self.note("Esta carpeta no está en un disco de este equipo"),
                }
            }
            Action::Props => {
                let v = self.chosen().into_iter().map(|x| x.0).collect();
                self.open_props(v);
            }
            Action::Update => self.look_updates(true),
            Action::Licences => self.about = Some(crate::about::About::new()),
            Action::Keys => self.tune = Some(crate::tune::Tune::keys()),
            Action::MenuItems => self.tune = Some(crate::tune::Tune::items(self)),
            Action::Forget => self.run(Cmd::Forget),
            #[cfg(target_os = "linux")]
            Action::Dolphin => self.import_places(),
            #[cfg(target_os = "linux")]
            Action::Dialog if self.picking() => self.pick_jump(),
            #[cfg(not(windows))]
            Action::Dialog => self.note(format!("Se usa en la ventana de abrir y guardar de los demás programas. Allí, {} va a la carpeta que tienes aquí", self.cfg.key_text(Action::Dialog))),
            #[cfg(windows)]
            Action::Dialog => self.note(format!("Se usa en los demás programas: con su cuadro de abrir o guardar delante, pulsa {}", self.cfg.key_text(Action::Dialog))),
            Action::Connect => self.connect = if self.connect.is_some() { None } else { Some(Connect::new()) },
            Action::Settings => self.open_settings(),
            Action::Shelf => {
                self.shelf_open ^= true;
                self.jobs_open &= !self.shelf_open;
                self.shelf_auto = false;
            }
            Action::Diagnostics => {
                self.diagnostics ^= true;
                self.memory = platform::private_bytes();
            }
        }
    }

    pub(super) fn run(&mut self, c: Cmd) {
        // En el cuadro de otro programa, abrir es elegir, y no hay mas que una pestaña.
        let c = match c {
            Cmd::Open(p) | Cmd::OpenOut(p) if self.picking() => return self.pick_file(p),
            Cmd::NewTab(s, p) | Cmd::GoOther(s, p) if self.picking() => Cmd::Go(s, p),
            c => c,
        };
        let l = &self.loader;
        match c {
            Cmd::Click { side, col, row, toggle, range } => {
                self.focus = side;
                self.typing = None;
                self.layout.group(side).tab().click(col, row, toggle, range, l);
            }
            Cmd::Column(side, col) => {
                self.focus = side;
                let t = self.layout.group(side).tab();
                t.cols[col].sel.clear();
                t.cols[col].cursor = None;
                t.active = col;
                t.follow(col, l);
            }
            Cmd::Unfold(side, i) => {
                self.focus = side;
                self.layout.group(side).tab().col().unfold(i, l);
            }
            Cmd::Band(side, sel) => {
                self.focus = side;
                self.typing = None;
                let c = self.layout.group(side).tab().col();
                c.cursor = sel.last().copied().filter(|i| *i < c.entries.len());
                c.anchor = sel.first().copied().unwrap_or(0);
                c.sel = sel;
            }
            // Un comprimido es una carpeta, venga la orden de donde venga.
            Cmd::Open(p) => {
                let f = self.focus;
                let t = self.layout.group(f).tab();
                if t.col().selected() == [p.clone()] && t.into(l) {
                    return;
                }
                match core_remote::arch::enter(&p) {
                    Some(z) => self.run(Cmd::Go(f, z)),
                    None => self.open(&p),
                }
            }
            Cmd::OpenOut(p) => self.open(&p),
            Cmd::Beside => {
                if let Some(m) = self.drop_menu.take_if(|m| m.slot.is_some()) {
                    self.place(m.files, m.slot.unwrap());
                }
            }
            Cmd::Menu(at) => self.open_menu(at),
            Cmd::OpenWith(a, files) => self.open_as(Some(*a), files),
            #[cfg(windows)]
            Cmd::Choose(p) => self.open_as(None, vec![p]),
            Cmd::Terminal(d) => {
                if core_remote::is_remote(&d) {
                    self.note(if is_arch(&d) { "Dentro de un comprimido no se puede abrir una terminal" } else { "Ahí no se puede abrir una terminal" });
                } else if let Err(e) = platform::apps::terminal(&d) {
                    self.note(format!("No se pudo abrir la terminal: {e}"));
                }
            }
            #[cfg(target_os = "linux")]
            Cmd::Run(p, how) => self.launch(&p, how),
            #[cfg(target_os = "linux")]
            Cmd::Service(p, files) => {
                if let Err(e) = platform::apps::menus::launch(&p, &files) {
                    self.note(format!("No se pudo hacer «{}»: {e}", p.name));
                }
            }
            Cmd::Script(i, files) => self.run_script(i, files),
            Cmd::Setting(s) => self.open_setting(s),
            #[cfg(windows)]
            Cmd::ShellDo(id) => {
                if let Some(Ok(a)) = self.shell.1.take() {
                    a.choose(id);
                }
            }
            Cmd::PasteInto(d) => self.paste_into(d),
            Cmd::Found(show) => self.found_open(show),
            Cmd::FoundDo(a) => self.found_do(a),
            Cmd::Disk(what, dev) => {
                let old = self.drives.iter().find(|d| d.device == dev).map(|d| d.path.clone()).unwrap_or_default();
                let mount = what != Disk::Eject && cfg!(target_os = "linux") && old.as_os_str().is_empty();
                if !mount && !old.as_os_str().is_empty() {
                    // Que no seamos nosotros quienes lo tienen abierto.
                    self.quick = false;
                    self.vanish(&old, None);
                }
                self.note(if mount { "Montando…" } else { "Terminando de escribir y soltando…" });
                let (tx, ctx, side) = (self.tx.clone(), self.ctx.clone(), self.focus);
                std::thread::spawn(move || {
                    #[cfg(target_os = "linux")]
                    use platform::disks;
                    #[cfg(windows)]
                    use platform::shell_menu as disks;
                    let (r, said) = match what {
                        #[cfg(target_os = "linux")]
                        Disk::Mount => (disks::mount(&dev).map(Some), "Montado"),
                        #[cfg(target_os = "linux")]
                        Disk::Unmount => (disks::unmount(&dev).map(|()| None), "Desmontado"),
                        Disk::Eject => (disks::eject(&dev).map(|()| None), "Ya se puede sacar"),
                    };
                    let _ = tx.send(Msg::Mounted(mount.then_some(side), r, said));
                    ctx.request_repaint();
                });
            }
            Cmd::Send(kind, files, dest) => self.receive(files, dest, Some(kind == Kind::Move), Pos2::ZERO),
            Cmd::SendAsk(kind, files) => self.send_ask(kind, files),
            Cmd::Link(files, dir) => self.make_links(files, dir),
            Cmd::CopyPaths(v) => self.clip_paths(&v),
            Cmd::Props(v) => self.open_props(v),
            Cmd::DiskProps(d) => self.open_disk(d),
            Cmd::Visit { side, path, dir, show } => {
                let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                // Puede estar en un disco de red apagado: se mira fuera de la interfaz.
                std::thread::spawn(move || {
                    let gone = core_vfs::stat(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
                    let _ = tx.send(match (gone, show, dir) {
                        (true, ..) => Msg::Gone(path),
                        (_, false, false) => Msg::Open(path),
                        // Un disco no tiene carpeta donde enseñarlo.
                        _ => Msg::Go { side, file: show && core_vfs::up(&path).is_some(), path },
                    });
                    ctx.request_repaint();
                });
            }
            Cmd::Login(p) => self.connect = Some(Connect::to(p)),
            Cmd::ForgetServer(p) => self.forget_server(p),
            Cmd::Forget => {
                self.frequent.clear();
                self.note("Olvidadas las carpetas y los archivos frecuentes");
            }
            Cmd::Refilter(side, t) => {
                self.focus = side;
                let id = self.tab().col().id;
                self.typing = Some(id);
                self.set_filter(t);
            }
            Cmd::Unfilter(side, col) => {
                self.typing = None;
                self.focus = side;
                let t = self.layout.group(side).tab();
                t.active = col;
                t.filter(String::new(), l);
            }
            Cmd::Go(side, p) => {
                self.focus = side;
                let t = self.layout.group(side).tab();
                // Si la carpeta ya es una de las columnas, se vuelve a ella sin perder las anteriores.
                if let Some(i) = t.cols.iter().position(|c| c.dir == p) {
                    self.run(Cmd::Column(side, i));
                } else {
                    t.go(&p, &p, l);
                }
            }
            Cmd::GoOther(side, p) => {
                if self.layout.is_split() {
                    self.layout.group(1 - side).insert(usize::MAX, Tab::open(&p, l));
                    self.focus = 1 - side;
                } else {
                    let i = self.layout.group(0).active;
                    let n = self.layout.group(0).tabs.len();
                    self.layout.group(0).insert(usize::MAX, Tab::open(&p, l));
                    self.layout.split(n, true, l);
                    self.layout.group(0).active = i;
                    self.focus = 1;
                }
            }
            Cmd::NewTab(side, p) => {
                self.focus = side;
                self.layout.group(side).insert(usize::MAX, Tab::open(&p, l));
            }
            Cmd::Tab(side, i) => {
                self.focus = side;
                let g = self.layout.group(side);
                if g.active != i {
                    g.active = i;
                    // Las pestanas de detras no se vigilan: se ponen al dia al volver a ellas.
                    g.tab().cols.iter_mut().for_each(|c| c.reload(l));
                }
            }
            Cmd::Close(side, i) => {
                let split = self.layout.is_split();
                let g = self.layout.group(side);
                if g.tabs[i].pinned {
                    self.note("La pestaña está fijada: suéltala antes de cerrarla");
                } else if split || g.tabs.len() > 1 {
                    let t = g.take(i);
                    if self.closed.len() == 30 {
                        self.closed.remove(0);
                    }
                    self.closed.push((side, i, t.cols[0].dir.clone(), t.dir().to_path_buf(), t.mode));
                    if self.collapse() {
                        self.focus = 0;
                    }
                }
            }
            Cmd::Retry(side) => self.retry(side),
            Cmd::Leave(side) => {
                let i = self.layout.group(side).active;
                self.shut(side, i);
            }
            Cmd::Pin(side, i) => self.layout.group(side).toggle_pin(i),
            Cmd::Sort(by) => {
                let d = self.tab().dir().to_path_buf();
                let v = self.loader.view_of(&d);
                let new = (by, if v.by == by { !v.desc } else { matches!(by, SortBy::Size | SortBy::Date) });
                if self.picking() {
                    // El cuadro de abrir tiene un orden para todo.
                    (self.loader.view.by, self.loader.view.desc) = new;
                    return self.reload_all();
                }
                self.loader.views.remember(&d, |o| if v.days.on() { o.days = Some(new) } else { o.order = Some(new) });
                self.reload_dir(&d);
            }
            Cmd::Group(_) if self.picking() => {}
            Cmd::GroupPhoto(_) if self.picking() => {}
            Cmd::GroupPhoto(photo) => {
                let d = self.tab().dir().to_path_buf();
                // Si no estaba agrupada, lo queda: es para eso.
                self.loader.views.remember(&d, |o| {
                    o.days = o.days.or(Some((SortBy::Date, true)));
                    o.photo = photo;
                });
                self.reload_dir(&d);
                if photo && (core_remote::on_net(&d) || core_remote::arch::is_arch(&d)) {
                    self.note("Aquí se usa la fecha del archivo: habría que traer cada foto");
                }
            }
            Cmd::Group(g) => {
                let d = self.tab().dir().to_path_buf();
                let on = g != self.loader.view_of(&d).days;
                // Dentro de cada dia, lo ultimo arriba; al pasar de una forma a otra, como estuviera.
                self.loader.views.remember(&d, |o| {
                    (o.days, o.files) = if on { (o.days.or(Some((SortBy::Date, true))), g == core_vfs::Days::Files) } else { (None, false) };
                    o.photo &= on;
                });
                self.reload_dir(&d);
                if on && self.tab().mode == Show::Columns {
                    self.note("Agrupada por fecha. En la vista de columnas no se ven los títulos");
                }
            }
            Cmd::Unsort => {
                let d = self.tab().dir().to_path_buf();
                self.loader.views.remember(&d, |o| (o.order, o.days, o.files) = (None, None, false));
                self.reload_dir(&d);
            }
            Cmd::Do(a) => self.act(a),
            Cmd::Favorite(p) => {
                if !self.marks.iter().any(|m| m.ruta == p) {
                    self.marks.push(Mark::new(p));
                }
            }
            Cmd::Unfavorite(p) => {
                self.marks.retain(|m| m.ruta != p);
                self.mark_edit = None;
            }
            Cmd::Fold(id) => match self.prefs.plegadas.iter().position(|o| *o == id) {
                Some(i) => drop(self.prefs.plegadas.remove(i)),
                None => self.prefs.plegadas.push(id),
            },
            Cmd::OpenTrash => {
                if let Err(e) = platform::trash() {
                    self.note(format!("No se pudo abrir la papelera: {e}"));
                }
            }
            Cmd::Drag(paths) => {
                self.log.push(format!("{:>7.1} s  se arrastra {}", self.t0.elapsed().as_secs_f32(), plural(paths.len(), "elemento", "elementos")));
                if self.dnd.from_the_start() {
                    self.take_out(&paths);
                    self.dnd.start(&paths);
                    self.release_pointer = true;
                } else {
                    self.drag = Some(paths);
                }
            }
            Cmd::Drop(k) => {
                if let (Some(m), Some(kind)) = (self.drop_menu.take(), k) {
                    self.queue.add(Task::Transfer { kind, items: m.files, dest: m.dest });
                }
            }
            Cmd::Resolve(h) => {
                let n = if self.clash_all { self.clashes.len() } else { 1 }.min(self.clashes.len());
                let v: Vec<_> = self.clashes.drain(..n).map(|c| (c.c, h)).collect();
                self.clash_all = false;
                if self.clashes.is_empty() {
                    self.status.clear();
                }
                if h != Choice::Skip && !v.is_empty() {
                    let from: Vec<_> = v.iter().map(|x| x.0.src.clone()).collect();
                    self.resolve_load(Task::Resolve(v), &from);
                }
            }
            Cmd::UnpackHere(v) => self.unpack_here(v),
            Cmd::UnpackDrop(v) => self.unpack_drop(v),
            Cmd::UnpackSeven(v) => self.unpack_seven(v),
            Cmd::PackAsk(v) => self.pack_ask(v),
            Cmd::PackGo => self.pack_go(),
            Cmd::AddAsk(v) => self.add_ask(v),
            Cmd::AddGo => self.add_go(),
            Cmd::UnpackAsk(v) => self.unpack_ask(v),
            Cmd::UnpackTo => self.unpack_named(),
            Cmd::TestArchives(v) => {
                if v.is_empty() {
                    return self.note("No hay ningún comprimido elegido");
                }
                self.queue.add(Task::Test(v));
            }
            Cmd::Confirm(yes) => {
                let shelf = std::mem::take(&mut self.confirm_shelf);
                if let (Some(v), true) = (self.confirm.take(), yes) {
                    if shelf {
                        self.shelf_bin(v);
                    } else {
                        self.leave_selection();
                        self.queue.add(Task::Delete(v));
                    }
                }
            }
            Cmd::Name(ok) => self.named(ok),
            Cmd::RenameShelf => self.rename_many(Some(self.shelf.clone())),
            Cmd::Unload(kind) => self.unload(kind),
            Cmd::ShelfBin => self.shelf_ask_bin(),
            Cmd::ShelfPack => self.shelf_pack(),
            Cmd::Unshelve(i) => match i {
                Some(i) if i < self.shelf.len() => drop(self.shelf.remove(i)),
                _ => self.shelf.clear(),
            },
            Cmd::Measure => {
                self.measured = None;
                self.tab().col().off = 0.0;
                self.measure = Some(Measure { frames: 0, start: Instant::now(), cpu: 0.0 });
            }
            Cmd::Report => self.report(),
        }
    }

    pub fn switch_theme(&mut self) {
        self.prefs.tema_claro ^= true;
        crate::ink::set_light(self.prefs.tema_claro);
        crate::view::style(&self.ctx, self.cfg.accent);
        // Los de un solo color llevan el del texto.
        self.icons = crate::icons::Icons::new(&self.ctx, self.prefs.iconos_tema.clone());
    }

    pub fn go_text(&mut self, side: usize, text: &str) {
        let t = text.trim().trim_matches('"');
        if let Some((p, login)) = core_remote::clean(t) {
            return self.go_server(side, p, login);
        }
        let mut p = match dnd::parse_uris(t.as_bytes()).0.pop() {
            Some(p) => p,
            None => PathBuf::from(t),
        };
        if let Ok(r) = p.strip_prefix("~") {
            p = home().join(r);
        }
        if p.is_relative() {
            p = self.layout.group(side).tab().dir().join(p);
        }
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let p = tidy(&p);
            let _ = tx.send(match core_vfs::stat(&p) {
                Ok(e) => Msg::Go { side, path: p, file: !e.dir },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Msg::Note(format!("No existe {}", p.display())),
                Err(e) => Msg::Note(format!("{}: {}", p.display(), core_ops::explain(&e))),
            });
            ctx.request_repaint();
        });
    }
}
