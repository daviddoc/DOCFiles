//! Lo que ofrece DOCFiles en el cuadro de abrir o guardar de otro programa, en Windows.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use core_vfs::plain;
use platform::dialog::{hot_key, HotKey, Jumper, Said, Spot};

use crate::app::{App, Msg};
use crate::config::{Action, Config};

/// Las carpetas que se ofrecen, siempre al dia aunque la ventana este minimizada.
#[derive(Default)]
pub struct Jump {
    list: Arc<Mutex<Vec<Spot>>>,
    /// Con que se hizo la lista: la carpeta en la que se esta, y cuantos lugares hay.
    made: (PathBuf, usize),
    jumper: Option<Jumper>,
}

fn key(c: &Config) -> Option<HotKey> {
    c.keys_of(Action::Dialog).into_iter().find_map(|(m, k)| hot_key(m.ctrl, m.shift, m.alt, k.name()))
}

/// Las que casan con lo escrito. Sin nada, tal como estan: la primera es la carpeta que hay en DOCFiles.
fn find(list: &[Spot], text: &str) -> Vec<Spot> {
    let q = plain(text);
    let mut v: Vec<(i32, &Spot)> = list.iter().filter_map(|s| Some((core_search::fuzzy(&q, &plain(&s.0)).map(|n| n + 5).or_else(|| core_search::fuzzy(&q, &plain(&s.1.to_string_lossy())))?, s))).collect();
    if !q.trim().is_empty() {
        v.sort_by_key(|x| -x.0);
    }
    v.into_iter().take(60).map(|x| x.1.clone()).collect()
}

impl App {
    pub fn start_jumper(&mut self) {
        let list = self.jump.list.clone();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.jump.jumper = Jumper::new(key(&self.cfg), move |t| find(&list.lock().unwrap(), t), move |s| {
            let _ = tx.send(Msg::Jumped(s));
            ctx.request_repaint();
        });
    }
    /// Si se ha cambiado el atajo.
    pub fn rekey_jumper(&mut self) {
        if let Some(j) = &self.jump.jumper {
            j.key(key(&self.cfg));
        }
    }
    /// Se mira en cada fotograma; solo se rehace si algo ha cambiado.
    pub fn feed_jumper(&mut self) {
        let now = (self.tab().dir().to_path_buf(), self.marks.len() + self.drives.len() + self.frequent.recent(true, usize::MAX).len());
        if now == self.jump.made || self.jump.jumper.is_none() {
            return;
        }
        let tabs: Vec<PathBuf> = self.layout.groups().iter().flat_map(|g| g.tabs.iter().map(|t| t.dir().to_path_buf())).collect();
        let marks = self.marks.iter().filter(|m| !crate::side::is_trash(&m.ruta)).map(|m| (if m.nombre.is_empty() { crate::tab::name_of(&m.ruta) } else { m.nombre.clone() }, m.ruta.clone()));
        let named = |p: PathBuf| (crate::tab::name_of(&p), p);
        let used = self.frequent.find("", &[]).into_iter().filter(|v| v.dir).take(200).map(|v| v.path);
        let mut out: Vec<Spot> = Vec::new();
        for s in std::iter::once(now.0.clone()).chain(tabs).map(named).chain(marks).chain(used.map(named)).chain(self.drives.iter().map(|d| (d.name.clone(), d.path.clone()))) {
            // Los demas programas no saben entrar en un FTP ni en un comprimido.
            if !core_remote::is_remote(&s.1) && !s.1.as_os_str().is_empty() && !out.iter().any(|o| o.1 == s.1) {
                out.push(s);
            }
        }
        *self.jump.list.lock().unwrap() = out;
        self.jump.made = now;
    }
    pub fn jumped(&mut self, s: Said) {
        match s {
            Said::Gone(p) => {
                self.frequent.visit(&p, true);
                self.note(format!("El cuadro del otro programa está en {}", p.display()));
            }
            Said::Closed(p) => self.note(format!("El cuadro se ha cerrado al llevarlo a {}: mira si ha guardado o abierto algo", p.display())),
            Said::Refused(p) => {
                self.clip_paths(std::slice::from_ref(&p));
                self.note(format!("El cuadro no ha cambiado de carpeta, o ya estaba en ella. La ruta está copiada, para pegarla en la casilla del nombre: {}", p.display()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primero_la_de_ahora() {
        let s = |n: &str, p: &str| (n.to_string(), PathBuf::from(p));
        let v = [s("2026", "C:\\ana\\Informes\\2026"), s("Documentos", "C:\\ana\\Documentos"), s("Fotos", "D:\\Fotos")];
        assert_eq!(find(&v, "").iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["2026", "Documentos", "Fotos"]);
        assert_eq!((find(&v, "docu")[0].0.as_str(), find(&v, "informes")[0].0.as_str(), find(&v, "xyz").len()), ("Documentos", "2026", 0));
    }
}
