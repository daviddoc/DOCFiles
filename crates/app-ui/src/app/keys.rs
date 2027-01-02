//! El teclado: que hace cada tecla segun lo que haya delante.

use super::*;

impl App {
    pub(super) fn keyboard(&mut self) {
        let keys = std::mem::take(&mut self.keys);
        // La letra que contesta a una pregunta no es tambien el principio de un filtro.
        let asked = self.drop_menu.is_some() || self.confirm.is_some() || self.unpack_to.is_some() || self.pack_box.is_some() || self.add_to.is_some() || self.settings.is_some();
        let mut used = false;
        let boxed = |a: &Self| a.edit.is_some() || a.input.is_some() || a.finder.is_some() || a.connect.is_some() || a.bulk.is_some() || a.compare.is_some() || a.acts.show.is_some() || a.mark_edit.is_some() || a.fonts.is_some() || a.editor.is_some() || a.about.is_some() || a.bar_edit.is_some() || a.props.is_some() || a.disk_box.is_some();
        let before = boxed(self);
        for p in keys {
            if !before && boxed(self) {
                // Una tecla de este mismo fotograma ha abierto un cuadro: lo demas ya es para el.
                self.inject.push(match p {
                    Press::Text(t) if std::mem::take(&mut used) => {
                        drop(t);
                        continue;
                    }
                    Press::Text(t) => egui::Event::Text(t),
                    Press::Key(modifiers, key) => {
                        used = false;
                        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
                    }
                });
                self.ctx.request_repaint();
                continue;
            }
            let (m, k) = match p {
                Press::Text(t) => {
                    if self.tune.is_some() {
                        if !std::mem::take(&mut used) {
                            self.tune_text(&t);
                        }
                        continue;
                    }
                    if self.menu.is_some() {
                        if !std::mem::take(&mut used) {
                            self.menu_text(&t);
                        }
                        continue;
                    }
                    if self.settings.is_some() && self.finder.is_none() && self.confirm.is_none() && self.drop_menu.is_none() {
                        if !std::mem::take(&mut used) {
                            self.settings_text(&t);
                        }
                        continue;
                    }
                    if !std::mem::take(&mut used) && !asked && self.finder.is_none() {
                        self.type_filter(&t);
                    }
                    continue;
                }
                Press::Key(m, k) => (m, k),
            };
            used = false;
            if self.tune.is_some() {
                used = self.tune_key(m, k);
                continue;
            }
            if self.menu.is_some() {
                self.menu_key(k);
                used = k == Key::Space;
                continue;
            }
            // Lo primero es contestar: lo demas espera.
            if self.confirm.is_some() {
                if matches!(k, Key::Enter | Key::Escape) {
                    self.run(Cmd::Confirm(k == Key::Enter));
                }
                used = true;
                continue;
            }
            if let Some(f) = &mut self.finder {
                // Se atienden despues del cuadro de texto: un Intro no puede adelantarse a las letras que lleva delante.
                f.keys.push((m, k));
                continue;
            }
            // Con algo por decidir, el teclado es para decidirlo.
            if self.drop_menu.is_some() {
                let into = self.drop_menu.as_ref().is_some_and(|m| is_arch(&m.dest));
                match k {
                    Key::Enter | Key::A if into => self.run(Cmd::Drop(Some(Kind::Copy))),
                    Key::M | Key::C if into => {}
                    Key::M => self.run(Cmd::Drop(Some(Kind::Move))),
                    Key::C => self.run(Cmd::Drop(Some(Kind::Copy))),
                    Key::L => self.run(Cmd::Beside),
                    Key::Escape => self.run(Cmd::Drop(None)),
                    _ => {}
                }
                continue;
            }
            if self.settings.is_some() && self.cfg.action(m, k) != Some(Action::Settings) {
                // El espacio que abre la lista de letras no es ya parte de lo que se busca en ella.
                used = self.settings_key(m, k) && k == Key::Space;
                continue;
            }
            if !self.quick && self.pick_key(m, k) {
                used = true;
                continue;
            }
            // Con algo sonando, las flechas con Ctrl lo adelantan o lo atrasan.
            if (m.ctrl || m.command) && !m.alt && !m.shift && self.eye().on() && matches!(k, Key::ArrowLeft | Key::ArrowRight) {
                self.eye().skip(if k == Key::ArrowLeft { -5.0 } else { 5.0 });
                used = true;
                continue;
            }
            if let Some(a) = view_act(m, k, self.quick) {
                // Sin vista previa que ampliar, se amplian los iconos.
                if let (Act::In | Act::Out | Act::Fit, false) = (a, self.looking()) {
                    let (at, _) = self.zoom_at().unwrap_or_default();
                    let icons = self.tab().mode == Show::Icons;
                    self.zoom(match a {
                        Act::In => 1,
                        Act::Out => -1,
                        _ => if icons { 3 - at as i32 } else { 1 - at as i32 },
                    });
                    used = true;
                    continue;
                }
                let place = if self.quick { "visor" } else { "columna" };
                self.eye().act(place, a);
                used = true;
                continue;
            }
            let typing = self.typing();
            // Una letra suelta con un filtro a medias es del filtro, aunque sea un atajo.
            if let Some(a) = self.cfg.action(m, k).filter(|_| !typing || m.ctrl || m.alt || k.name().chars().count() > 1 && !matches!(k, Key::Space | Key::Tab)) {
                self.act(a);
                used = true;
                continue;
            }
            if self.script_key((crate::config::plain(m), k)) {
                used = true;
                continue;
            }
            if typing && !m.ctrl && !m.alt {
                match k {
                    Key::Backspace => {
                        let mut s = self.tab().col().filter.clone();
                        if s.pop().is_none() {
                            self.typing = None;
                        }
                        self.set_filter(s);
                        continue;
                    }
                    Key::Escape => {
                        self.typing = None;
                        self.set_filter(String::new());
                        continue;
                    }
                    Key::Enter => {
                        self.typing = None;
                        // Se entra en la carpeta y el filtro ya ha hecho su trabajo.
                        let t = self.layout.group(self.focus).tab();
                        if t.col().cursor.and_then(|i| t.col().entries.get(i)).is_some_and(|e| e.dir) {
                            self.set_filter(String::new());
                        }
                    }
                    Key::Tab if !core_search::hints(&self.tab().col().filter).is_empty() => {
                        let s = self.tab().col().filter.clone();
                        self.set_filter(core_search::complete(&s, core_search::hints(&s)[0].0));
                        continue;
                    }
                    // Como en el buscador: del texto a la lista.
                    Key::Tab => {
                        self.typing = None;
                        continue;
                    }
                    Key::ArrowDown | Key::ArrowUp | Key::ArrowLeft | Key::ArrowRight | Key::PageDown | Key::PageUp | Key::Home | Key::End => self.typing = None,
                    _ => continue,
                }
            }
            // Lo primero que quita Esc es el texto elegido en la vista previa.
            if k == Key::Escape && self.eye().unpick() {
                continue;
            }
            let k = match k {
                _ if !self.cfg.vim || m.ctrl || m.alt => k,
                Key::H => Key::ArrowLeft,
                Key::J => Key::ArrowDown,
                Key::K => Key::ArrowUp,
                Key::L => Key::ArrowRight,
                _ => k,
            };
            // En el visor, las cuatro flechas pasan de archivo en archivo.
            if self.quick && !m.ctrl && !m.alt {
                if let Some(by) = match k {
                    Key::ArrowDown | Key::ArrowRight => Some(1),
                    Key::ArrowUp | Key::ArrowLeft => Some(-1),
                    _ => None,
                } {
                    self.look_next(by);
                    continue;
                }
            }
            let (page, shift) = (self.page, m.shift);
            let l = &self.loader;
            let t = self.layout.group(self.focus).tab();
            match k {
                Key::ArrowDown => t.arrow(0, 1, shift, l),
                Key::ArrowUp => t.arrow(0, -1, shift, l),
                Key::PageDown => t.step(page, shift, l),
                Key::PageUp => t.step(-page, shift, l),
                Key::Home => t.step(isize::MIN / 2, shift, l),
                Key::End => t.step(isize::MAX / 2, shift, l),
                Key::ArrowRight => t.arrow(1, 0, shift, l),
                Key::ArrowLeft => t.arrow(-1, 0, shift, l),
                Key::Backspace => t.left(l),
                Key::Enter => {
                    let c = t.col();
                    if let Some(i) = c.cursor.filter(|i| c.entries.get(*i).is_some_and(|e| e.dir)) {
                        if t.mode == Show::Columns {
                            t.right(l);
                        } else if let Some(p) = t.col().path(i) {
                            t.go(&p, &p, l);
                        }
                    } else if !t.into(l) {
                        let c = t.col();
                        // Un Intro con cientos de archivos elegidos no debe abrir cientos de ventanas.
                        let files = c.selected();
                        self.cmds.extend(files.into_iter().take(10).map(Cmd::Open));
                    }
                }
                Key::Escape if self.quick => self.quick = false,
                Key::Escape => {
                    if !t.col().filter.is_empty() {
                        t.filter(String::new(), l);
                    }
                    self.tab_drag = None;
                    self.drag = None;
                    self.diagnostics = false;
                }
                _ => {}
            }
        }
    }

    /// Se esta escribiendo el filtro de la columna activa.
    pub fn typing(&mut self) -> bool {
        let id = self.tab().col().id;
        self.typing == Some(id)
    }

    pub(super) fn set_filter(&mut self, s: String) {
        let l = &self.loader;
        self.layout.group(self.focus).tab().filter(s, l);
    }

    pub(super) fn type_filter(&mut self, t: &str) {
        // En el modo Vim, y con un espacio, hay que haber empezado ya. La barra empieza siempre: en el teclado espanol lleva Mayus.
        let typing = self.typing();
        if !typing && !t.starts_with('/') && (self.cfg.vim || t.trim().is_empty()) {
            return;
        }
        let c = self.tab().col();
        let id = c.id;
        // Escribir despues de moverse por la lista empieza otro filtro.
        let mut s = if typing { c.filter.clone() } else { String::new() };
        // Ningun nombre lleva una barra.
        s.extend(t.chars().filter(|c| !c.is_control() && *c != '/'));
        self.typing = Some(id);
        self.set_filter(s);
    }

    /// Una pulsacion como si llegara del teclado.
    #[cfg(target_os = "linux")]
    pub fn press(&mut self, m: Modifiers, k: Key) {
        self.keys.push(Press::Key(m, k));
    }

    /// Copiar, cortar y pegar dentro de un cuadro de texto.
    pub(super) fn edit_keys(&mut self, raw: &mut egui::RawInput) {
        let mut paste = false;
        for e in &mut raw.events {
            let egui::Event::Key { key, pressed: true, modifiers, .. } = e else { continue };
            if !modifiers.ctrl || modifiers.alt || modifiers.shift {
                continue;
            }
            match key {
                Key::C => *e = egui::Event::Copy,
                Key::X => *e = egui::Event::Cut,
                Key::V => paste = true,
                _ => {}
            }
        }
        if paste {
            self.paste_to = None;
            self.paste_found = self.found_dir();
            if !self.dnd.paste() {
                if let (Some(c @ Clip::Files { cut, .. }), true) = (self.clip.clone(), self.paste_found.is_some()) {
                    self.pasted(dnd::URI, c.data(dnd::URI).into_bytes(), cut);
                }
            }
        }
    }

    /// Lo que ha hecho el usuario, antes de que lo vea egui.
    pub fn hook(&mut self, raw: &mut egui::RawInput) {
        if std::mem::take(&mut self.release_pointer) {
            // El sistema se quedo con el raton: hay que decirle a egui que el boton se solto.
            let pos = raw.events.iter().rev().find_map(|e| if let egui::Event::PointerMoved(p) = e { Some(*p) } else { None }).unwrap_or(pos2(-1.0, -1.0));
            raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
            raw.events.push(egui::Event::PointerGone);
        }
        // Lo que quedo del fotograma anterior va primero.
        if !self.inject.is_empty() {
            let mut e = std::mem::take(&mut self.inject);
            e.append(&mut raw.events);
            raw.events = e;
        }
        // La pregunta al cerrar va antes que cualquier cuadro.
        if self.quitting.is_some() {
            let mut said = None;
            raw.events.retain(|e| match e {
                egui::Event::Key { key, pressed, .. } => {
                    if *pressed && matches!(key, Key::Enter | Key::Escape) && said.is_none() {
                        said = Some(*key == Key::Enter);
                    }
                    false
                }
                egui::Event::Text(_) | egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_) => false,
                _ => true,
            });
            if let Some(yes) = said {
                self.quit(yes);
            }
            return;
        }
        // La ayuda se abre desde cualquier cuadro, y mientras esta, el teclado es suyo.
        if self.tune.is_none() && !self.picking() {
            let mut asked = false;
            let cfg = &self.cfg;
            raw.events.retain(|e| match e {
                egui::Event::Key { key, pressed, modifiers, .. } if cfg.action(*modifiers, *key) == Some(Action::Help) => {
                    asked |= *pressed;
                    false
                }
                _ => true,
            });
            if asked {
                self.toggle_help();
            }
        }
        if self.help.is_some() {
            self.edit_keys(raw);
            return;
        }
        // Escribiendo una ruta, las teclas son del cuadro de texto. Si no, son nuestras y egui no mueve su propio foco con ellas.
        if self.edit.is_some() || self.input.is_some() || self.unpack_to.is_some() || self.pack_box.is_some() || self.add_to.is_some() || self.connect.is_some() || self.bulk.is_some() || self.compare.is_some() || self.acts.show.is_some() || self.dupes.is_some() || self.mark_edit.is_some() || self.fonts.is_some() || self.editor.is_some() || self.about.is_some() || self.bar_edit.is_some() || self.props.is_some() || self.disk_box.is_some() {
            // egui pasa al cuadro siguiente al acabar el fotograma: lo tecleado detras del tabulador espera a que lo haya hecho.
            if let Some(i) = raw.events.iter().position(|e| matches!(e, egui::Event::Key { key: Key::Tab, pressed: true, .. })) {
                let (later, now) = raw.events.split_off(i + 1).into_iter().partition(|e| matches!(e, egui::Event::Text(_) | egui::Event::Key { .. }));
                self.inject = later;
                raw.events.extend::<Vec<_>>(now);
                if !self.inject.is_empty() {
                    self.ctx.request_repaint();
                }
            }
            self.edit_keys(raw);
            return;
        }
        if self.finder.is_none() && self.pick_events(raw) {
            self.edit_keys(raw);
            return;
        }
        if self.finder.is_some() && self.menu.is_none() {
            let mut out = Vec::with_capacity(raw.events.len());
            let mut later = false;
            let (mut list, mut empty) = self.finder.as_ref().map_or((false, true), |f| (f.list, f.text.is_empty()));
            let was = list;
            // La letra que escribe un atajo que ya se ha atendido.
            let mut eat = false;
            for e in std::mem::take(&mut raw.events) {
                if later && matches!(e, egui::Event::Text(_) | egui::Event::Key { .. }) {
                    self.inject.push(e);
                    continue;
                }
                match e {
                    egui::Event::Key { key, pressed, modifiers, .. } if self.finder_wants(modifiers, key, list, empty) => {
                        if pressed {
                            eat = key == Key::Space;
                            // Si vuelve al texto, lo que se escriba detras espera a que lo tenga.
                            let back = list && (key == Key::Tab || key == Key::ArrowUp && self.finder.as_ref().is_some_and(|f| f.sel == 0));
                            // Tambien vale si el espacio llega en este mismo fotograma.
                            list |= matches!(key, Key::ArrowDown | Key::ArrowUp | Key::PageDown | Key::PageUp | Key::Tab);
                            // Estas cierran o cambian el cuadro: lo que venga detras, para el fotograma siguiente.
                            later = back || matches!(key, Key::Enter | Key::Escape) || matches!(self.cfg.action(modifiers, key), Some(Action::Jump | Action::Search | Action::Commands | Action::SearchIn));
                            self.keys.push(Press::Key(modifiers, key));
                        }
                    }
                    egui::Event::Text(_) if std::mem::take(&mut eat) => {}
                    e => {
                        // Escribir o borrar devuelve el teclado al texto.
                        let all = matches!(e, egui::Event::Key { key: Key::A, pressed: true, modifiers, .. } if modifiers.ctrl);
                        if all || matches!(e, egui::Event::Text(_) | egui::Event::Key { key: Key::Backspace, pressed: true, .. }) {
                            empty = false;
                            if std::mem::take(&mut list) {
                                self.ctx.memory_mut(|m| m.request_focus(egui::Id::unique("buscar")));
                            }
                        }
                        out.push(e);
                    }
                }
            }
            raw.events = out;
            if let Some(f) = self.finder.as_mut().filter(|_| was && !list) {
                f.list = false;
            }
            if later {
                self.ctx.request_repaint();
            }
            self.edit_keys(raw);
            return;
        }
        let keys = &mut self.keys;
        raw.events.retain(|e| match e {
            egui::Event::Text(t) => {
                keys.push(Press::Text(t.clone()));
                false
            }
            egui::Event::Key { key, pressed, modifiers, .. } => {
                if *pressed {
                    keys.push(Press::Key(*modifiers, *key));
                }
                *key == Key::Escape
            }
            _ => true,
        });
    }
}

/// Las teclas de la vista previa. Con Ctrl valen siempre; en el visor, tambien solas.
pub fn view_act(m: Modifiers, k: Key, quick: bool) -> Option<Act> {
    let ctrl = m.ctrl || m.command;
    if m.alt || !(ctrl || quick) {
        return None;
    }
    Some(match k {
        Key::Plus | Key::Equals => Act::In,
        Key::Minus => Act::Out,
        Key::Num0 => Act::Fit,
        Key::PageDown => Act::Page(1),
        Key::PageUp => Act::Page(-1),
        Key::Home if quick => Act::Top,
        Key::End if quick => Act::End,
        _ => return None,
    })
}
