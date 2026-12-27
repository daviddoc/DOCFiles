//! Lo que se guarda: la sesion, y el informe de `F12`.

use super::*;

impl App {
    pub(super) fn snapshot(&self) -> Session {
        let paneles = self
            .layout
            .groups()
            .iter()
            .map(|g| PaneSession { activa: g.active, pestanas: g.tabs.iter().map(|t| TabSession { raiz: t.cols[0].dir.clone(), carpeta: t.dir().to_path_buf(), fijada: t.pinned, vista: Some(t.mode) }).collect() })
            .collect();
        let v = self.loader.view;
        Session {
            ocultos: v.hidden,
            orden: match v.by {
                SortBy::Name => "nombre",
                SortBy::Size => "tamano",
                SortBy::Date => "fecha",
                SortBy::Type => "tipo",
            }
            .into(),
            descendente: v.desc,
            carpetas_primero: v.dirs_first,
            buscador_carpetas_primero: self.found_dirs_first,
            comprobar_copias: self.queue.verify.load(Relaxed),
            vista_previa: self.last_col,
            ancho_columna: self.col_w,
            proporcion: if let PaneLayout::Split { ratio, .. } = self.layout { ratio } else { self.saved.proporcion },
            foco: self.focus,
            // Hasta que no se hayan puesto los del sistema, siguen apuntados como antes.
            favoritos: if self.marks_set { Vec::new() } else { self.saved.favoritos.clone() },
            lugares: self.marks_set.then(|| self.marks.clone()),
            ajustes: self.prefs.clone(),
            servidores: self.servers.clone(),
            bandeja: self.shelf.clone(),
            bandeja_abierta: self.shelf_open,
            bandeja_sola: self.shelf_auto,
            programas: self.programs.clone(),
            vistas: self.loader.views.seen.iter().map(|(d, m)| FolderView { carpeta: d.clone(), vista: *m }).collect(),
            paneles,
        }
    }

    pub(super) fn save(&mut self, now: bool) {
        if self.picking() {
            return;
        }
        let s = self.snapshot();
        if s == self.saved {
            self.changed_at = None;
            return;
        }
        let since = self.changed_at.get_or_insert_with(Instant::now).elapsed();
        if !now && since < Duration::from_secs(1) {
            self.ctx.request_repaint_after(Duration::from_secs(1) - since);
            return;
        }
        if let Err(e) = self.cfg.save_session(&self.saved, &s, !self.extra) {
            self.note(format!("No se pudo guardar la sesión: {e}"));
        }
        self.saved = s;
        self.changed_at = None;
    }

    pub fn report_text(&self) -> String {
        let env = |k: &str| std::env::var(k).unwrap_or_else(|_| "-".into());
        let mut s = format!(
            "INFORME DOCFILES {}\nSistema: {} {} | escritorio: {} | sesión: {} | GPU: {}\nEscala: {}\nPortable: {}\nArrastre del sistema: {}\nPrimer fotograma: {:.0} ms\nMemoria privada: {}\n",
            platform::update::text(), std::env::consts::OS, std::env::consts::ARCH, env("XDG_CURRENT_DESKTOP"), env("XDG_SESSION_TYPE"), self.gpu,
            self.ctx.pixels_per_point(), if self.cfg.portable { "sí" } else { "no" }, self.dnd.error().map_or("sí".into(), |e| format!("NO ({e})")),
            self.first_ms.unwrap_or(0.0), platform::private_bytes().map_or("?".into(), |m| format!("{:.0} MB", m as f64 / 1048576.0)),
        );
        if let Some((fps, ms, n)) = self.measured {
            s += &format!("Desplazar {}: {fps:.0} FPS, {ms:.2} ms de CPU por fotograma\n", plural(n, "elemento", "elementos"));
        }
        s + "\nRegistro:\n" + &self.log.join("\n") + "\n"
    }

    pub(super) fn report(&mut self) {
        let Some(d) = self.cfg.dir.clone() else { return self.note("No hay dónde guardar el informe") };
        let f = d.join("informe.txt");
        match std::fs::write(&f, self.report_text()) {
            Ok(()) => self.note(format!("Informe guardado en {}", f.display())),
            Err(e) => self.note(format!("No se pudo guardar el informe: {}", core_ops::explain(&e))),
        }
    }
}
