#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! DOCFiles: columnas, pestanas, uno o dos paneles, y operaciones con cola, papelera y marcha atras.

mod about;
mod app;
mod bulk;
mod config;
mod find;
mod icons;
mod menu;
mod net;
mod panels;
mod paper;
mod preview;
mod scripts;
mod settings;
mod side;
mod start;
mod sync;
mod tab;
mod tune;
mod view;
mod views;

use eframe::egui;

fn main() {
    // El proceso que pregunta al sistema por las opciones de otros programas no abre ventana.
    #[cfg(windows)]
    if platform::shell_menu::serve() {
        return;
    }
    let t0 = std::time::Instant::now();
    start::memory();
    let draw = start::choose();
    std::panic::set_hook(Box::new(move |p| {
        if std::thread::current().name() == Some(core_preview::THREAD) {
            return;
        }
        start::failed(&p.to_string(), draw);
        std::process::abort();
    }));
    let mut opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("docfiles")
            .with_inner_size([1180.0, 720.0])
            .with_min_inner_size([640.0, 400.0])
            // En Windows se registra un destino propio, que da la posicion y entiende las imagenes del navegador.
            .with_drag_and_drop(false),
        // Copiar, cortar y pegar son de archivos: las teclas llegan tal cual y se reparten en `app.rs`.
        clipboard_shortcuts: false,
        ..Default::default()
    };
    if let Some(([w, h], rgba)) = core_preview::png(include_bytes!("../iconos/docfiles.png")) {
        opts.viewport.icon = Some(std::sync::Arc::new(egui::IconData { rgba, width: w as u32, height: h as u32 }));
    }
    #[cfg(target_os = "linux")]
    platform::menu_entry(include_str!("../iconos/docfiles.svg"));
    #[cfg(windows)]
    start::options(&mut opts, draw);
    if let Err(e) = eframe::run_native("DOCFiles", opts, Box::new(move |cc| Ok(Box::new(app::App::new(cc, t0))))) {
        start::failed(&e.to_string(), draw);
        std::process::exit(1);
    }
}
