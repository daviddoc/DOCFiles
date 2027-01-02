//! Marcar es apuntar en la bandeja. Lo que sale de ella se quita cuando el trabajo acaba bien, no al empezar.

use std::path::{Path, PathBuf};

use core_ops::{Done, Fate, Kind, Task};
use core_remote::arch;

use crate::app::App;

#[derive(Default)]
pub struct Loads {
    /// Lo de la bandeja que lleva cada trabajo en marcha.
    going: Vec<(u64, Vec<PathBuf>)>,
    /// Lo que espera a que se decida sobre un nombre repetido.
    waiting: Vec<PathBuf>,
}

impl Loads {
    /// Lo de la bandeja que no va ya en otro trabajo.
    fn free(&self, shelf: &[PathBuf]) -> Vec<PathBuf> {
        shelf.iter().filter(|f| !self.going.iter().any(|g| g.1.contains(f))).cloned().collect()
    }
}

/// Lo que se ha quedado por hacer de cada uno: si algo de dentro ha fallado, se ha dejado o espera, sigue en la bandeja.
fn left(items: &[PathBuf], d: &Done) -> Vec<PathBuf> {
    let t = d.progress.track.look();
    let bad: Vec<&Path> = t.lines.iter().filter(|l| matches!(l.fate, Fate::Failed | Fate::Skipped)).map(|l| l.path.as_path()).collect();
    // Con un fallo que no se sabe de quien es, se quedan todos.
    let unsure = d.cancelled || d.locked.is_some() || !d.errors.is_empty() && !bad.iter().any(|b| items.iter().any(|i| b.starts_with(i)));
    items.iter().filter(|i| unsure || bad.iter().any(|b| b.starts_with(i)) || d.conflicts.iter().any(|c| c.src.starts_with(i))).cloned().collect()
}

/// Ya no esta donde estaba. De un disco quitado o de un servidor no se puede saber.
fn gone(f: &Path) -> bool {
    !core_remote::is_remote(f) && !arch::is_arch(f) && f.parent().is_some_and(Path::is_dir) && std::fs::symlink_metadata(f).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

impl App {
    /// Marca lo que no lo estaba; si lo estaba todo, le quita la marca.
    pub fn toggle_mark(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        if files.iter().all(|f| self.shelf.contains(f)) {
            self.shelf.retain(|f| !files.contains(f));
        } else {
            self.to_shelf(files);
        }
    }

    /// La tecla de marcar: el que tiene el cursor, o lo elegido si son varios. El cursor no se mueve.
    pub fn mark(&mut self) {
        // En el cuadro de abrir y guardar no hay bandeja: el espacio sigue enseñando.
        if self.picking() {
            self.quick = !self.quick && self.under_cursor().is_some();
            return;
        }
        if self.quick {
            if let Some(f) = self.under_cursor() {
                self.toggle_mark(vec![f]);
            }
            return;
        }
        let c = self.tab().col();
        let sel = c.selected();
        if sel.len() > 1 {
            return self.toggle_mark(sel);
        }
        let Some(f) = c.cursor.and_then(|i| c.path(i)).or_else(|| sel.first().cloned()) else { return self.note("No hay nada elegido") };
        self.toggle_mark(vec![f]);
    }

    fn send_load(&mut self, task: Task, items: Vec<PathBuf>) {
        let id = self.queue.send(task);
        self.loads.going.push((id, items));
    }

    /// «Copiar aqui» y «Mover aqui».
    pub(super) fn unload(&mut self, kind: Kind) {
        let items = self.loads.free(&self.shelf);
        if items.is_empty() {
            return;
        }
        let dest = self.tab().dir().to_path_buf();
        self.send_load(Task::Transfer { kind, items: items.clone(), dest }, items);
    }

    /// Antes de quitar nada se enseña todo: puede haber cosas de carpetas que no se estan viendo.
    pub(super) fn shelf_ask_bin(&mut self) {
        let items: Vec<PathBuf> = self.loads.free(&self.shelf).into_iter().filter(|f| !arch::is_arch(f)).collect();
        if items.is_empty() {
            return self.note("No hay nada que llevar a la papelera: lo de dentro de un comprimido no se puede");
        }
        (self.confirm, self.confirm_shelf) = (Some(items), true);
    }

    pub(super) fn shelf_bin(&mut self, items: Vec<PathBuf>) {
        self.leave_selection();
        let (ever, bin): (Vec<_>, Vec<_>) = items.into_iter().partition(|p| core_ops::no_trash(p));
        if !bin.is_empty() {
            self.send_load(Task::Trash(bin.clone()), bin);
        }
        if !ever.is_empty() {
            self.send_load(Task::Delete(ever.clone()), ever);
        }
    }

    /// Al mandar comprimir: si lo que se comprime es lo de la bandeja, se apunta.
    pub fn queue_pack(&mut self, task: Task, items: Vec<PathBuf>, shelf: bool) {
        if shelf {
            self.send_load(task, items);
        } else {
            self.queue.add(task);
        }
    }

    /// Otra vez lo que no salio. Si seguia en la bandeja, sale de ella cuando acabe bien.
    pub fn queue_again(&mut self, task: Task) -> u64 {
        let items = match &task {
            Task::Transfer { items, .. } | Task::Trash(items) | Task::Delete(items) => items.iter().filter(|i| self.shelf.contains(i)).cloned().collect(),
            _ => Vec::new(),
        };
        let id = self.queue.send(task);
        if !items.is_empty() {
            self.loads.going.push((id, items));
        }
        id
    }

    /// Lo decidido sobre los repetidos: lo que venia de la bandeja sigue pendiente de como acabe.
    pub(super) fn resolve_load(&mut self, task: Task, from: &[PathBuf]) {
        let items: Vec<PathBuf> = self.loads.waiting.iter().filter(|i| from.iter().any(|f| f.starts_with(i))).cloned().collect();
        self.loads.waiting.retain(|i| !items.contains(i));
        if items.is_empty() {
            self.queue.add(task);
        } else {
            self.send_load(task, items);
        }
    }

    /// Ha acabado un trabajo.
    pub(super) fn loaded(&mut self, d: &Done) {
        if let Some(i) = self.loads.going.iter().position(|g| g.0 == d.id) {
            let (_, items) = self.loads.going.remove(i);
            let stay = left(&items, d);
            self.loads.waiting.extend(stay.iter().filter(|i| d.conflicts.iter().any(|c| c.src.starts_with(i))).cloned());
            if !self.keep_shelf {
                self.shelf.retain(|f| !items.contains(f) || stay.contains(f));
            }
        }
        // Lo que ya no existe no se puede seguir teniendo marcado, se haya ido como se haya ido.
        self.shelf.retain(|f| !gone(f));
    }

    /// Comprimir lo de la bandeja, en la carpeta en la que se esta.
    pub(super) fn shelf_pack(&mut self) {
        let items = self.loads.free(&self.shelf);
        let dir = self.tab().dir().to_path_buf();
        self.pack_shelf(items, dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lo_que_no_sale_bien_sigue_marcado() {
        let items = vec![PathBuf::from("/a/uno"), PathBuf::from("/b/dos")];
        let mut d = Done::default();
        assert!(left(&items, &d).is_empty());
        d.cancelled = true;
        assert_eq!(left(&items, &d), items);
        d.cancelled = false;
        // Un fallo sin saber de quien: no se quita ninguno.
        d.errors.push("algo".into());
        assert_eq!(left(&items, &d), items);
        d.errors.clear();
        d.conflicts.push(core_ops::Conflict { kind: Kind::Copy, src: "/b/dos/dentro".into(), dst: "/c/dentro".into() });
        assert_eq!(left(&items, &d), vec![PathBuf::from("/b/dos")]);
    }
}
