#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! DOCFiles 0.1: columnas, pestanas, uno o dos paneles y arrastre con el sistema. Copia; todavia no mueve ni borra.

mod app;
mod config;
mod tab;
mod view;

use eframe::egui;

fn main() -> eframe::Result {
    let t0 = std::time::Instant::now();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("docfiles")
            .with_inner_size([1180.0, 720.0])
            .with_min_inner_size([640.0, 400.0])
            // En Windows se registra un destino propio, que da la posicion y entiende las imagenes del navegador.
            .with_drag_and_drop(false),
        ..Default::default()
    };
    eframe::run_native("DOCFiles", opts, Box::new(move |cc| Ok(Box::new(app::App::new(cc, t0)))))
}
