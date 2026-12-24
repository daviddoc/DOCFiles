//! Arrastrar y soltar en Wayland para una ventana de winit/egui, que no lo trae.
//!
//! Se abre una segunda cola de eventos sobre la MISMA conexion Wayland de la ventana y se piden en ella un `wl_pointer` (para el
//! numero de serie de la pulsacion, que el compositor exige al iniciar un arrastre) y un `wl_data_device` (el arrastre en si).
//! Todo corre en un hilo propio: la interfaz solo recibe eventos por un canal.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_keyboard, wl_pointer, wl_registry, wl_seat,
    wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, event_created_child, Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::xdg::activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1};
use wayland_protocols::xdg::foreign::zv2::client::{zxdg_imported_v2, zxdg_importer_v2};
use wl_data_device_manager::DndAction;

use crate::dnd::{choose, choose_paste, Clip, Ev, GNOME, KDE};

struct Shared {
    /// De la ultima pulsacion del raton: lo pide el arrastre.
    serial: u32,
    /// Del ultimo raton o teclado: lo pide el portapapeles.
    input: u32,
    selection: Option<wl_data_offer::WlDataOffer>,
}

struct State {
    tx: Sender<Ev>,
    wake: Arc<dyn Fn() + Send + Sync>,
    surface: ObjectId,
    seat_ptr: Option<wl_pointer::WlPointer>,
    seat_key: Option<wl_keyboard::WlKeyboard>,
    offer: Option<wl_data_offer::WlDataOffer>,
    mime: Option<String>,
    pos: (f32, f32),
    /// Mayusculas y Control, si el teclado esta en esta ventana.
    keys: (bool, bool),
    shared: Arc<Mutex<Shared>>,
    conn: Connection,
}

impl State {
    fn send(&self, e: Ev) {
        let _ = self.tx.send(e);
        (self.wake)();
    }
}

/// Lo que se sabe de algo ofrecido por otra aplicacion (o por esta).
#[derive(Default)]
struct Offer {
    mimes: Vec<String>,
    actions: Option<DndAction>,
    action: Option<DndAction>,
}
type Offers = Arc<Mutex<Offer>>;

struct Source {
    clip: Clip,
    drag: bool,
}

pub struct Dnd {
    conn: Connection,
    qh: QueueHandle<State>,
    manager: wl_data_device_manager::WlDataDeviceManager,
    device: wl_data_device::WlDataDevice,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    /// Para ponerse delante de la ventana de otro programa.
    importer: Option<zxdg_importer_v2::ZxdgImporterV2>,
    /// Para pasar delante cuando otro programa abre algo aqui.
    activation: Option<xdg_activation_v1::XdgActivationV1>,
    shared: Arc<Mutex<Shared>>,
    tx: Sender<Ev>,
    wake: Arc<dyn Fn() + Send + Sync>,
    pub rx: Receiver<Ev>,
}

impl Dnd {
    /// `Err` explica por que no hay arrastre (por ejemplo, una sesion X11).
    pub fn new(w: &(impl HasDisplayHandle + HasWindowHandle), wake: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let RawDisplayHandle::Wayland(d) = w.display_handle().map_err(|e| e.to_string())?.as_raw() else {
            return Err("la ventana no es de Wayland".into());
        };
        let RawWindowHandle::Wayland(s) = w.window_handle().map_err(|e| e.to_string())?.as_raw() else {
            return Err("la ventana no es de Wayland".into());
        };
        // SAFETY: la pantalla y la superficie son de la ventana de eframe, que vive hasta que el proceso acaba (`on_exit` lo termina).
        let backend = unsafe { Backend::from_foreign_display(d.display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let id = unsafe { ObjectId::from_ptr(wl_surface::WlSurface::interface(), s.surface.as_ptr().cast()) }.map_err(|e| e.to_string())?;
        let surface = wl_surface::WlSurface::from_id(&conn, id.clone()).map_err(|e| e.to_string())?;

        let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=5, ()).map_err(|e| e.to_string())?;
        let manager: wl_data_device_manager::WlDataDeviceManager = globals.bind(&qh, 3..=3, ()).map_err(|e| e.to_string())?;
        let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 1..=4, ()).map_err(|e| e.to_string())?;
        let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
        let device = manager.get_data_device(&seat, &qh, ());
        let importer = globals.bind(&qh, 1..=1, ()).ok();
        let activation = globals.bind(&qh, 1..=1, ()).ok();

        let (tx, rx) = std::sync::mpsc::channel();
        let shared = Arc::new(Mutex::new(Shared { serial: 0, input: 0, selection: None }));
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let mut state = State {
            tx: tx.clone(),
            wake: wake.clone(),
            surface: id,
            seat_ptr: None,
            seat_key: None,
            offer: None,
            mime: None,
            pos: (0.0, 0.0),
            keys: (false, false),
            shared: shared.clone(),
            conn: conn.clone(),
        };
        std::thread::Builder::new()
            .name("wayland-dnd".into())
            .spawn(move || while queue.blocking_dispatch(&mut state).is_ok() {})
            .map_err(|e| e.to_string())?;
        let _ = conn.flush();
        Ok(Self { conn, qh, manager, device, compositor, shm, surface, importer, activation, shared, tx, wake, rx })
    }

    /// Esta ventana es un cuadro de la que se llama asi.
    pub fn parent(&self, name: &str) {
        if let Some(i) = &self.importer {
            i.import_toplevel(name.into(), &self.qh, ()).set_parent_of(&self.surface);
            let _ = self.conn.flush();
        }
    }

    /// Pasa delante con el permiso que traiga quien lo pide. Sin el, el escritorio decide: suele resaltarla en la barra de tareas.
    pub fn raise(&self, token: &str) {
        let Some(a) = &self.activation else { return };
        if token.is_empty() {
            let t = a.get_activation_token(&self.qh, (a.clone(), self.surface.clone()));
            t.set_app_id("docfiles".into());
            t.set_surface(&self.surface);
            t.commit();
        } else {
            a.activate(token.into(), &self.surface);
        }
        let _ = self.conn.flush();
    }

    /// Empieza a arrastrar `paths` desde la ventana. Hay que llamarlo con el boton del raton aun pulsado.
    pub fn start(&self, paths: &[PathBuf]) {
        let serial = self.shared.lock().unwrap().serial;
        let source = self.source(Clip::Files { paths: paths.to_vec(), cut: false }, true);
        // Se ofrece mover ademas de copiar: el gestor de destino hace la operacion. DOCFiles nunca borra el original.
        // «Preguntar» permite saber si el usuario fuerza una cosa u otra con Ctrl o Mayus.
        source.set_actions(DndAction::Copy | DndAction::Move | DndAction::Ask);
        let icon = self.compositor.create_surface(&self.qh, ());
        self.device.start_drag(Some(&source), &self.surface, Some(&icon), serial);
        self.draw_icon(&icon, paths.len());
        let _ = self.conn.flush();
    }

    fn source(&self, clip: Clip, drag: bool) -> wl_data_source::WlDataSource {
        // Al arrastrar solo se ofrece la lista de archivos: con texto, algunos editores pegarian la ruta en vez de abrirlos.
        let mimes = if drag { &clip.mimes()[..1] } else { clip.mimes() };
        let s = self.manager.create_data_source(&self.qh, Arc::new(Source { clip, drag }));
        mimes.iter().for_each(|m| s.offer((*m).into()));
        s
    }

    pub fn copy(&self, c: Option<Clip>) {
        let serial = self.shared.lock().unwrap().input;
        let s = c.map(|c| self.source(c, false));
        self.device.set_selection(s.as_ref(), serial);
        let _ = self.conn.flush();
    }

    pub fn paste(&self) {
        let offer = self.shared.lock().unwrap().selection.clone();
        let (tx, conn, wake) = (self.tx.clone(), self.conn.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let _ = tx.send(read_selection(offer.as_ref(), &conn).unwrap_or(Ev::PasteEmpty));
            wake();
        });
    }

    /// Una hoja (o tres, si son varios archivos) junto al cursor.
    fn draw_icon(&self, icon: &wl_surface::WlSurface, count: usize) {
        const W: i32 = 40;
        const H: i32 = 44;
        let mut px = vec![0u32; (W * H) as usize];
        let sheets = if count > 1 { 3 } else { 1 };
        for s in (0..sheets).rev() {
            let (x0, y0) = (8 + s * 4, 10 - s * 4 + 4);
            for y in y0..y0 + 26 {
                for x in x0..x0 + 20 {
                    let edge = y == y0 || y == y0 + 25 || x == x0 || x == x0 + 19;
                    let line = s == 0 && (y - y0) % 5 == 4 && x > x0 + 3 && x < x0 + 16 && y < y0 + 22;
                    px[(y * W + x) as usize] = if edge || line { 0xff3b82f6 } else { 0xffe4e4e7 };
                }
            }
        }
        let bytes: Vec<u8> = px.iter().flat_map(|p| p.to_ne_bytes()).collect();
        // SAFETY: memfd_create devuelve un descriptor nuevo o -1.
        let fd = unsafe { libc::memfd_create(c"docfiles-icono".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return;
        }
        let mut f = File::from(unsafe { OwnedFd::from_raw_fd(fd) });
        if f.write_all(&bytes).is_err() {
            return;
        }
        let pool = self.shm.create_pool(f.as_fd(), bytes.len() as i32, &self.qh, ());
        let buf = pool.create_buffer(0, W, H, W * 4, wl_shm::Format::Argb8888, &self.qh, ());
        icon.attach(Some(&buf), 0, 0);
        icon.damage(0, 0, W, H);
        icon.commit();
        pool.destroy();
    }
}

/// Pide un formato y lo lee entero.
fn receive(o: &wl_data_offer::WlDataOffer, conn: &Connection, mime: &str) -> Result<Vec<u8>, String> {
    let mut fds = [0i32; 2];
    // SAFETY: `fds` tiene sitio para los dos descriptores.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err("sin descriptores".into());
    }
    let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    o.receive(mime.into(), w.as_fd());
    let _ = conn.flush();
    drop(w);
    read_all(r)
}

fn read_selection(o: Option<&wl_data_offer::WlDataOffer>, conn: &Connection) -> Option<Ev> {
    let o = o?;
    let mimes = o.data::<Offers>()?.lock().unwrap().mimes.clone();
    let mime = choose_paste(&mimes)?;
    let data = receive(o, conn, &mime).ok().filter(|d| !d.is_empty())?;
    let has = |m: &str| mimes.iter().any(|x| x == m).then(|| receive(o, conn, m).ok()).flatten();
    let cut = has(KDE).map(|d| d.first() == Some(&b'1')).or_else(|| has(GNOME).map(|d| d.starts_with(b"cut"))).unwrap_or(false);
    Some(Ev::Paste { mime, data, cut })
}

/// Lee lo que manda la otra aplicacion, sin quedarse esperando para siempre si no manda nada.
fn read_all(fd: OwnedFd) -> Result<Vec<u8>, String> {
    let mut f = File::from(fd);
    let (mut out, mut buf) = (Vec::new(), [0u8; 65536]);
    loop {
        let mut p = libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: un solo pollfd valido.
        if unsafe { libc::poll(&mut p, 1, 5000) } <= 0 {
            return Err("la otra aplicación no envió los datos en 5 s".into());
        }
        match f.read(&mut buf) {
            Ok(0) => return Ok(out),
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) => return Err(e.to_string()),
        }
        if out.len() > 256 << 20 {
            return Err("demasiados datos".into());
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for State {
    fn event(st: &mut Self, _: &wl_data_device::WlDataDevice, ev: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_data_device::Event as E;
        match ev {
            E::Enter { serial, surface, x, y, id } => {
                let Some(offer) = id else { return };
                if surface.id() != st.surface {
                    offer.destroy();
                    return;
                }
                let mimes = offer.data::<Offers>().map(|m| m.lock().unwrap().mimes.clone()).unwrap_or_default();
                st.mime = choose(&mimes);
                offer.accept(serial, st.mime.clone());
                if st.mime.is_some() {
                    offer.set_actions(DndAction::Copy | DndAction::Move | DndAction::Ask, DndAction::Ask);
                }
                st.pos = (x as f32, y as f32);
                st.offer = Some(offer);
                st.send(Ev::Enter { mimes, x: x as f32, y: y as f32 });
            }
            E::Motion { x, y, .. } => {
                st.pos = (x as f32, y as f32);
                st.send(Ev::Motion { x: x as f32, y: y as f32 });
            }
            E::Leave => {
                if let Some(o) = st.offer.take() {
                    o.destroy();
                }
                st.send(Ev::Leave);
            }
            E::Drop => {
                let (Some(offer), Some(mime)) = (st.offer.take(), st.mime.take()) else {
                    st.send(Ev::DropFailed("ningún formato conocido".into()));
                    return;
                };
                let (x, y) = st.pos;
                let (actions, action) = offer.data::<Offers>().map_or((None, None), |o| {
                    let o = o.lock().unwrap();
                    (o.actions, o.action)
                });
                let ask = action == Some(DndAction::Ask);
                // Solo si el origen sabe «preguntar» se distingue una tecla pulsada de su accion normal.
                let mv = actions.filter(|a| a.contains(DndAction::Ask) && !ask).and(action).map(|a| a == DndAction::Move);
                // KWin 5 no aplica las teclas al arrastre, pero si las cuenta a la ventana que tiene el teclado.
                let mv = mv.or(match st.keys {
                    (true, false) => Some(true),
                    (false, true) => Some(false),
                    _ => None,
                });
                // La lectura va aparte: si el arrastre es nuestro, este mismo hilo es el que tiene que mandar los datos.
                let (tx, conn, wake) = (st.tx.clone(), st.conn.clone(), st.wake.clone());
                std::thread::spawn(move || {
                    let got = receive(&offer, &conn, &mime);
                    if got.is_ok() {
                        // La operacion la hace DOCFiles; al origen se le dice siempre «copiado», para que no borre nada.
                        if ask {
                            offer.set_actions(DndAction::Copy, DndAction::Copy);
                        }
                        offer.finish();
                    }
                    offer.destroy();
                    let _ = conn.flush();
                    let _ = tx.send(match got {
                        Ok(data) => Ev::Drop { x, y, mime, data, mv },
                        Err(e) => Ev::DropFailed(e),
                    });
                    wake();
                });
                st.send(Ev::Leave);
            }
            E::Selection { id } => {
                if let Some(o) = std::mem::replace(&mut st.shared.lock().unwrap().selection, id) {
                    o.destroy();
                }
            }
            _ => {}
        }
    }
    event_created_child!(State, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, Offers::default()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, Offers> for State {
    fn event(_: &mut Self, _: &wl_data_offer::WlDataOffer, ev: wl_data_offer::Event, m: &Offers, _: &Connection, _: &QueueHandle<Self>) {
        use wl_data_offer::Event as E;
        let mut m = m.lock().unwrap();
        match ev {
            E::Offer { mime_type } => m.mimes.push(mime_type),
            E::SourceActions { source_actions: WEnum::Value(a) } => m.actions = Some(a),
            E::Action { dnd_action: WEnum::Value(a) } => m.action = Some(a),
            _ => {}
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, Arc<Source>> for State {
    fn event(st: &mut Self, src: &wl_data_source::WlDataSource, ev: wl_data_source::Event, from: &Arc<Source>, _: &Connection, _: &QueueHandle<Self>) {
        use wl_data_source::Event as E;
        match ev {
            E::Send { mime_type, fd } => {
                let from = from.clone();
                std::thread::spawn(move || File::from(fd).write_all(from.clip.data(&mime_type).as_bytes()));
            }
            E::Cancelled | E::DndFinished => {
                src.destroy();
                st.send(if from.drag { Ev::SourceEnd(matches!(ev, E::DndFinished)) } else { Ev::ClipLost });
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(st: &mut Self, seat: &wl_seat::WlSeat, ev: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = ev {
            if c.contains(wl_seat::Capability::Pointer) && st.seat_ptr.is_none() {
                st.seat_ptr = Some(seat.get_pointer(qh, ()));
            }
            if c.contains(wl_seat::Capability::Keyboard) && st.seat_key.is_none() {
                st.seat_key = Some(seat.get_keyboard(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(st: &mut Self, _: &wl_pointer::WlPointer, ev: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_pointer::Event::Button { serial, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } = ev {
            let mut s = st.shared.lock().unwrap();
            (s.serial, s.input) = (serial, serial);
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
    fn event(st: &mut Self, _: &wl_keyboard::WlKeyboard, ev: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_keyboard::Event::Key { serial, .. } | wl_keyboard::Event::Enter { serial, .. } = ev {
            st.shared.lock().unwrap().input = serial;
        }
        match ev {
            wl_keyboard::Event::Modifiers { mods_depressed: m, .. } => st.keys = (m & 1 != 0, m & 4 != 0),
            wl_keyboard::Event::Leave { .. } => st.keys = (false, false),
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, (xdg_activation_v1::XdgActivationV1, wl_surface::WlSurface)> for State {
    fn event(_: &mut Self, t: &xdg_activation_token_v1::XdgActivationTokenV1, ev: xdg_activation_token_v1::Event, to: &(xdg_activation_v1::XdgActivationV1, wl_surface::WlSurface), conn: &Connection, _: &QueueHandle<Self>) {
        if let xdg_activation_token_v1::Event::Done { token } = ev {
            to.0.activate(token, &to.1);
            t.destroy();
            let _ = conn.flush();
        }
    }
}
delegate_noop!(State: ignore xdg_activation_v1::XdgActivationV1);
delegate_noop!(State: ignore zxdg_importer_v2::ZxdgImporterV2);
delegate_noop!(State: ignore zxdg_imported_v2::ZxdgImportedV2);
delegate_noop!(State: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
