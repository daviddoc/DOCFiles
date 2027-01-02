#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! DOCFiles: columnas, pestanas, uno o dos paneles, y operaciones con cola, papelera y marcha atras.

mod about;
mod acts;
mod adding;
mod app;
mod bar;
mod beside;
mod bulk;
mod config;
#[cfg(windows)]
mod dx;
mod find;
mod help;
mod dock;
mod dupes;
mod icons;
mod ink;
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
mod path;
mod preview;
mod props;
#[cfg(windows)]
mod run;
mod scripts;
mod settings;
mod send;
mod side;
mod start;
mod sync;
mod tab;
mod tray;
mod tune;
mod units;
mod packing;
mod unpack;
mod view;
mod views;


fn main() {
    // El proceso que pregunta al sistema por las opciones de otros programas no abre ventana.
    #[cfg(windows)]
    if platform::shell_menu::serve() {
        return;
    }
    // Recien actualizado: antes de nada, que acabe el de antes.
    platform::update::wait();
    let t0 = std::time::Instant::now();
    start::memory();
    // El que atiende a los demas programas, sin ventana; y el que enseña la suya para uno.
    #[cfg(target_os = "linux")]
    let pick = {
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
    std::panic::set_hook(Box::new(|p| {
        // Los hilos que abre la biblioteca de los comprimidos tambien tienen quien los recoja.
        let library = p.location().is_some_and(|l| l.file().contains("rarchive"));
        if std::thread::current().name() == Some(core_preview::THREAD) || core_remote::guard::guarded() || library {
            return;
        }
        start::failed(&p.to_string());
        std::process::abort();
    }));
    let build = egui::ViewportBuilder::default()
        .with_title("DOCFiles")
        .with_app_id("docfiles")
        .with_inner_size([1180.0, 720.0])
        .with_min_inner_size([640.0, 400.0])
        // En Windows se registra un destino propio, que da la posicion y entiende las imagenes del navegador.
        .with_drag_and_drop(false);
    #[cfg(windows)]
    let end = run::run(build, start::soft(), Box::new(move |ctx, win, gpu| app::App::new(ctx, win, gpu, t0, begin)));
    #[cfg(target_os = "linux")]
    let end = linux(build, t0, begin, pick);
    if let Err(e) = end {
        start::failed(&e);
        platform::quit(1);
    }
}

#[cfg(target_os = "linux")]
fn linux(mut build: egui::ViewportBuilder, t0: std::time::Instant, begin: start::Begin, mut pick: Option<platform::portal::Pick>) -> Result<(), String> {
    if let Some(([w, h], rgba)) = core_preview::png(include_bytes!("../iconos/docfiles.png")) {
        build.icon = Some(std::sync::Arc::new(egui::IconData { rgba, width: w as u32, height: h as u32 }));
    }
    if pick.is_some() {
        build = build.with_inner_size(pick::Picker::size(config::place().0.as_deref()));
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
    // Copiar, cortar y pegar son de archivos: las teclas llegan tal cual y se reparten en `app/keys.rs`.
    let opts = eframe::NativeOptions { viewport: build, clipboard_shortcuts: false, ..Default::default() };
    let make = move |cc: &eframe::CreationContext<'_>| {
        use eframe::glow::HasContext;
        // SAFETY: el contexto GL es el de la ventana y esta activo aqui.
        let gpu = cc.gl.as_ref().map_or("?".into(), |gl| unsafe { gl.get_parameter_string(eframe::glow::RENDERER) });
        Ok(Box::new(app::App::new(&cc.egui_ctx, cc, gpu, t0, begin, pick.take())) as Box<dyn eframe::App>)
    };
    eframe::run_native("DOCFiles", opts, Box::new(make)).map_err(|e| e.to_string())
}
