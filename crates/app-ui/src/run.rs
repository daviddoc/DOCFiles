//! La ventana en Windows: el bucle de sucesos entre `winit`, egui y el dibujo de `dx.rs`. En Linux lo hace `eframe`, que aqui traeria
//! dos dibujos mas (OpenGL y DirectX 12), y ninguno de los dos vale en todos los equipos.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{ViewportBuilder, ViewportCommand, ViewportEvent, ViewportId, ViewportInfo};
use egui_winit::ActionRequested;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetSystemMetrics, LoadImageW, PeekMessageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED, MSG, PM_QS_POSTMESSAGE, PM_REMOVE, SM_CXICON, SM_CXSMICON, WM_SETICON, WM_TIMER};
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::app::App;
use crate::dx::{self, Painter};

/// Escondida o minimizada, Windows no pide que se dibuje: se atiende de vez en cuando.
const HIDDEN: Duration = Duration::from_millis(100);

type Make = Box<dyn FnOnce(&egui::Context, &Window, String) -> App>;

/// Hay que volver a dibujar en ese momento. El numero: cuantos fotogramas iban cuando se pidio.
struct Wake(Instant, u64);

struct Live {
    app: App,
    win: Arc<Window>,
    state: egui_winit::State,
    info: ViewportInfo,
    /// Falta mientras se cambia por otro.
    paint: Option<Painter>,
    /// Lo que han cambiado las imagenes y aun no se ha podido pasar a la tarjeta.
    deltas: egui::TexturesDelta,
    asked: Vec<ActionRequested>,
    shown: bool,
    /// Se ha cambiado el limite de las imagenes para que egui mande otra vez las letras.
    odd: bool,
}

struct Run {
    ctx: egui::Context,
    proxy: EventLoopProxy<Wake>,
    build: ViewportBuilder,
    make: Option<Make>,
    live: Option<Live>,
    next: Option<Instant>,
    error: Option<String>,
    soft: bool,
    /// En las pruebas: hacer como que se pierde la tarjeta.
    lose: Option<Instant>,
}

/// Abre la ventana y no vuelve hasta que se cierra. `soft`: que dibuje el procesador.
pub fn run(build: ViewportBuilder, soft: bool, make: Make) -> Result<(), String> {
    let events = EventLoop::<Wake>::with_user_event().build().map_err(|e| e.to_string())?;
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    ctx.options_mut(|o| o.max_passes = const { std::num::NonZeroUsize::new(2).unwrap() });
    let mut r = Run { ctx, proxy: events.create_proxy(), build, make: Some(make), live: None, next: None, error: None, soft, lose: std::env::var_os("DOCFILES_PERDER").map(|_| Instant::now() + Duration::from_secs(5)) };
    events.run_app(&mut r).map_err(|e| e.to_string())?;
    r.error.map_or(Ok(()), Err)
}

fn hwnd(w: &Window) -> Result<HWND, String> {
    match w.window_handle().map_err(|e| e.to_string())?.as_raw() {
        RawWindowHandle::Win32(h) => Ok(HWND(h.hwnd.get() as *mut _)),
        _ => Err("la ventana no es de Windows".into()),
    }
}

/// El del ejecutable, en los dos tamaños: el de la ventana y el de la barra de tareas.
fn icon(h: HWND) {
    // SAFETY: el recurso 1 es el icono que pone `build.rs`, y al ser compartido no hay que soltarlo.
    unsafe {
        let Ok(m) = GetModuleHandleW(None) else { return };
        for (which, size) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            let n = GetSystemMetrics(size);
            if let Ok(i) = LoadImageW(Some(m.into()), windows::core::PCWSTR(1 as *const u16), IMAGE_ICON, n, n, LR_SHARED) {
                SendMessageW(h, WM_SETICON, Some(WPARAM(which as usize)), Some(LPARAM(i.0 as isize)));
            }
        }
    }
}

/// La inercia de un panel tactil llega por un reloj que Windows deja para lo ultimo: dibujando sin parar no llegaria nunca.
fn timers() {
    let mut m = MSG::default();
    for _ in 0..16 {
        // SAFETY: el mensaje es de aqui, y este es el hilo de la ventana.
        unsafe {
            if !PeekMessageW(&mut m, None, WM_TIMER, WM_TIMER, PM_REMOVE | PM_QS_POSTMESSAGE).as_bool() {
                return;
            }
            DispatchMessageW(&m);
        }
    }
}

impl Run {
    fn open(&mut self, on: &ActiveEventLoop) -> Result<Live, String> {
        // Escondida hasta que haya algo que enseñar. Sin la pantalla no se sabe cuanto cabe.
        let mut build = self.build.clone().with_visible(false);
        let most = on.available_monitors().map(|m| m.size().to_logical::<f32>(m.scale_factor())).fold(egui::Vec2::ZERO, |a, s| a.max(egui::vec2(s.width, s.height)));
        if let Some(s) = build.inner_size.filter(|_| most.min_elem() > 0.0) {
            build = build.with_inner_size(s.min(most));
        }
        let win = Arc::new(egui_winit::create_window(&self.ctx, on, &build).map_err(|e| e.to_string())?);
        let h = hwnd(&win)?;
        icon(h);
        let mut info = ViewportInfo::default();
        egui_winit::update_viewport_info(&mut info, &self.ctx, &win, true);
        let ppp = egui_winit::pixels_per_point(&self.ctx, &win);
        self.ctx.input_mut(|i| {
            i.raw.viewports.insert(ViewportId::ROOT, info.clone());
            i.pixels_per_point = ppp;
        });
        let s = win.inner_size();
        let paint = Painter::new(h, [s.width, s.height], self.soft).map_err(|e| format!("Windows no puede dibujar con Direct3D 11: {}", e.message()))?;
        let proxy = self.proxy.clone();
        self.ctx.set_request_repaint_callback(move |i| drop(proxy.send_event(Wake(Instant::now() + i.delay, i.current_cumulative_pass_nr))));
        let mut state = egui_winit::State::new(self.ctx.clone(), ViewportId::ROOT, on, Some(win.scale_factor() as f32), on.system_theme(), Some(dx::SIDE));
        // Copiar, cortar y pegar son de archivos: las teclas llegan tal cual y se reparten en `app/keys.rs`.
        state.set_clipboard_shortcuts(false);
        let make = self.make.take().ok_or("la ventana ya se abrió")?;
        let app = make(&self.ctx, &win, format!("{} (Direct3D 11)", paint.name()));
        Ok(Live { app, win, state, info, paint: Some(paint), deltas: Default::default(), asked: Vec::new(), shown: false, odd: false })
    }

    fn fail(&mut self, on: &ActiveEventLoop, e: String) {
        self.error.get_or_insert(e);
        on.exit();
    }

    /// Un fotograma.
    fn frame(&mut self, on: &ActiveEventLoop) {
        let Some(l) = &mut self.live else { return };
        if self.lose.take_if(|t| *t <= Instant::now()).is_some() {
            if let Err(e) = l.again(&self.ctx) {
                return self.fail(on, e);
            }
        }
        match l.frame(&self.ctx, on) {
            Ok(true) => {
                self.ctx.on_exit();
                l.app.leave();
                on.exit();
            }
            Ok(false) => {}
            Err(e) => self.fail(on, e),
        }
    }

    fn hidden(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.win.is_visible() == Some(false) || l.win.is_minimized() == Some(true))
    }

    /// Atiende lo que ya toque y dice hasta cuando se puede dormir.
    fn due(&mut self, on: &ActiveEventLoop) {
        if self.next.is_some_and(|t| t <= Instant::now()) {
            self.next = None;
            if self.hidden() {
                self.frame(on);
                let soon = Instant::now() + HIDDEN;
                self.next = self.next.map(|t| t.max(soon));
            } else if let Some(l) = &self.live {
                l.win.request_redraw();
            }
        }
        on.set_control_flow(self.next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn soon(&mut self, t: Instant) {
        self.next = Some(self.next.map_or(t, |n| n.min(t)));
    }
}

impl Live {
    /// Devuelve si hay que cerrar.
    fn frame(&mut self, ctx: &egui::Context, on: &ActiveEventLoop) -> Result<bool, String> {
        egui_winit::update_viewport_info(&mut self.info, ctx, &self.win, false);
        let mut raw = self.state.take_egui_input(&self.win);
        raw.viewports = std::iter::once((ViewportId::ROOT, self.info.clone())).collect();
        let closing = self.info.close_requested();
        self.app.hook(&mut raw);
        let app = &mut self.app;
        let out = ctx.run_ui(raw, |ui| app.frame(ui));
        self.info.events.clear();
        self.deltas.append(out.textures_delta);
        self.state.handle_platform_output_with_event_loop(&self.win, on, out.platform_output);
        // Minimizada no hay nada que enseñar.
        let size = self.win.inner_size();
        if size.width > 0 && size.height > 0 && self.win.is_minimized() != Some(true) {
            let list = ctx.tessellate(out.shapes, out.pixels_per_point);
            let back = ctx.global_style().visuals.panel_fill.to_normalized_gamma_f32();
            let Some(paint) = &mut self.paint else { return Err("no hay con qué dibujar".into()) };
            let done = paint.resize([size.width, size.height]).and_then(|()| paint.paint(out.pixels_per_point, back, &list, &self.deltas));
            match done {
                Ok(()) => self.deltas.clear(),
                Err(e) if dx::lost(&e) => self.again(ctx)?,
                Err(e) => return Err(format!("Windows ha dejado de dibujar: {}", e.message())),
            }
            if !std::mem::replace(&mut self.shown, true) {
                self.win.set_visible(true);
            }
        }
        let mut kept = false;
        if let Some(v) = out.viewport_output.into_iter().find(|v| v.0 == ViewportId::ROOT) {
            kept = v.1.commands.contains(&ViewportCommand::CancelClose);
            egui_winit::process_viewport_commands(ctx, &mut self.info, v.1.commands, &self.win, &mut self.asked);
        }
        self.asked.clear();
        Ok(closing && !kept)
    }

    /// Otra tarjeta, o la misma tras reiniciarse: hay que volver a darselo todo.
    fn again(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let s = self.win.inner_size();
        let h = hwnd(&self.win)?;
        let mut last = String::new();
        self.paint = None;
        // El controlador puede tardar un momento en volver.
        for _ in 0..20 {
            match Painter::new(h, [s.width, s.height], false) {
                Ok(p) => {
                    self.paint = Some(p);
                    self.deltas.clear();
                    self.odd = !self.odd;
                    self.state.set_max_texture_side(dx::SIDE - usize::from(self.odd));
                    self.app.pictures_lost();
                    ctx.request_repaint();
                    return Ok(());
                }
                Err(e) => last = e.message(),
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Err(format!("Windows ha dejado de dibujar: {last}"))
    }
}

impl ApplicationHandler<Wake> for Run {
    fn resumed(&mut self, on: &ActiveEventLoop) {
        if self.live.is_some() {
            return;
        }
        match self.open(on) {
            Ok(l) => self.live = Some(l),
            Err(e) => return self.fail(on, e),
        }
        self.frame(on);
        self.due(on);
    }
    fn new_events(&mut self, on: &ActiveEventLoop, _: StartCause) {
        self.due(on);
    }
    fn user_event(&mut self, on: &ActiveEventLoop, Wake(when, nr): Wake) {
        // Lo que se pidio antes del ultimo fotograma ya esta hecho.
        let now = self.ctx.cumulative_pass_nr_for(ViewportId::ROOT);
        if now == nr || now == nr + 1 {
            self.soon(if self.hidden() { when.max(Instant::now() + HIDDEN) } else { when });
        }
        self.due(on);
    }
    fn window_event(&mut self, on: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        let Some(l) = &mut self.live else { return };
        match &e {
            WindowEvent::RedrawRequested => {
                timers();
                self.frame(on);
                return self.due(on);
            }
            WindowEvent::CloseRequested => {
                l.info.events.push(ViewportEvent::Close);
                self.ctx.request_repaint();
            }
            WindowEvent::Occluded(o) => l.info.occluded = Some(*o),
            _ => {}
        }
        let again = l.state.on_window_event(&l.win, &e).repaint;
        if again && matches!(e, WindowEvent::Resized(s) if s.width > 0 && s.height > 0) {
            // Al estirar la ventana, el fotograma va dentro del suceso: si no, parpadea.
            self.frame(on);
        } else if again {
            self.soon(Instant::now());
        }
        self.due(on);
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let (Some(l), None) = (&mut self.live, &self.error) {
            // Windows se apaga o cierra la sesion.
            l.app.leave();
        }
    }
}
