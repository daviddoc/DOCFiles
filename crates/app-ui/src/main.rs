#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! DOCFiles: columnas, pestanas, uno o dos paneles, y operaciones con cola, papelera y marcha atras.

mod about;
mod app;
mod bar;
mod bulk;
mod config;
mod find;
mod help;
mod icons;
#[cfg(windows)]
mod jump;
mod mark;
mod menu;
mod net;
mod panels;
mod paper;
#[cfg(target_os = "linux")]
mod pick;
#[cfg(not(target_os = "linux"))]
#[path = "pick_none.rs"]
mod pick;
mod preview;
mod props;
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
    // El que atiende a los demas programas, sin ventana; y el que enseña la suya para uno.
    #[cfg(target_os = "linux")]
    let mut pick = {
        use platform::portal;
        let first = std::env::args_os().nth(1);
        if first.as_deref() == Some(portal::SERVE.as_ref()) {
            if let Err(e) = portal::serve(std::env::args_os().nth(2)) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return;
        }
        if first.as_deref() == Some(platform::manager::SERVE.as_ref()) {
            if let Err(e) = platform::manager::relay(config::place().0.as_deref()) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return;
        }
        if first.as_deref() == Some(portal::PICK.as_ref()) {
            let Some(p) = portal::Pick::read() else { std::process::exit(2) };
            Some(p)
        } else {
            None
        }
    };
    #[cfg(target_os = "linux")]
    let own = pick.is_none();
    #[cfg(not(target_os = "linux"))]
    let own = true;
    // Si ya hay una ventana, lo que se pida va a ella.
    let Some(begin) = start::begin(own) else { return };
    let draw = start::choose();
    std::panic::set_hook(Box::new(move |p| {
        // Los hilos que abre la biblioteca de los comprimidos tambien tienen quien los recoja.
        let library = p.location().is_some_and(|l| l.file().contains("rarchive"));
        if std::thread::current().name() == Some(core_preview::THREAD) || core_remote::guard::guarded() || library {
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
    if pick.is_some() {
        let size = pick::Picker::size(config::place().0.as_deref());
        opts.viewport = std::mem::take(&mut opts.viewport).with_inner_size(size);
    } else {
        platform::menu_entry(include_str!("../iconos/docfiles.svg"));
        std::thread::spawn(|| {
            if let Some(s) = platform::portal::Setup::new() {
                s.refresh(config::place().0.as_deref());
            }
            if let Some(s) = platform::manager::Setup::new() {
                s.refresh();
            }
        });
    }
    #[cfg(windows)]
    start::options(&mut opts, draw);
    if let Err(e) = eframe::run_native("DOCFiles", opts, Box::new(move |cc| Ok(Box::new(app::App::new(cc, t0, begin, #[cfg(target_os = "linux")] pick.take()))))) {
        start::failed(&e.to_string(), draw);
        std::process::exit(1);
    }
}
