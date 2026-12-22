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
    wl_buffer, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_pointer, wl_registry, wl_seat,
    wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, event_created_child, Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wl_data_device_manager::DndAction;

pub const URI: &str = "text/uri-list";

/// Lo que cuenta el arrastre a la interfaz. Las posiciones son puntos logicos de la ventana, los mismos que usa egui.
pub enum Ev {
    Enter { mimes: Vec<String>, x: f32, y: f32 },
    Motion { x: f32, y: f32 },
    Leave,
    /// Se solto algo: en que formato llego y sus bytes.
    Drop { x: f32, y: f32, mime: String, data: Vec<u8>, own: bool },
    DropFailed(String),
    /// Nuestro arrastre termino; `true` si alguien lo acepto.
    SourceEnd(bool),
}

struct Shared {
    serial: u32,
    own_drag: bool,
}

struct State {
    tx: Sender<Ev>,
    wake: Box<dyn Fn() + Send>,
    surface: ObjectId,
    seat_ptr: Option<wl_pointer::WlPointer>,
    offer: Option<wl_data_offer::WlDataOffer>,
    mime: Option<String>,
    pos: (f32, f32),
    shared: Arc<Mutex<Shared>>,
    conn: Connection,
}

impl State {
    fn send(&self, e: Ev) {
        let _ = self.tx.send(e);
        (self.wake)();
    }
}

type Mimes = Arc<Mutex<Vec<String>>>;

pub struct Dnd {
    conn: Connection,
    qh: QueueHandle<State>,
    manager: wl_data_device_manager::WlDataDeviceManager,
    device: wl_data_device::WlDataDevice,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    shared: Arc<Mutex<Shared>>,
    pub rx: Receiver<Ev>,
}

impl Dnd {
    /// `Err` explica por que no hay arrastre (por ejemplo, una sesion X11).
    pub fn new(w: &(impl HasDisplayHandle + HasWindowHandle), wake: impl Fn() + Send + 'static) -> Result<Self, String> {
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

        let (tx, rx) = std::sync::mpsc::channel();
        let shared = Arc::new(Mutex::new(Shared { serial: 0, own_drag: false }));
        let mut state = State {
            tx,
            wake: Box::new(wake),
            surface: id,
            seat_ptr: None,
            offer: None,
            mime: None,
            pos: (0.0, 0.0),
            shared: shared.clone(),
            conn: conn.clone(),
        };
        std::thread::Builder::new()
            .name("wayland-dnd".into())
            .spawn(move || while queue.blocking_dispatch(&mut state).is_ok() {})
            .map_err(|e| e.to_string())?;
        let _ = conn.flush();
        Ok(Self { conn, qh, manager, device, compositor, shm, surface, shared, rx })
    }

    /// Empieza a arrastrar `paths` desde la ventana. Hay que llamarlo con el boton del raton aun pulsado.
    pub fn start(&self, paths: Vec<PathBuf>) {
        let serial = {
            let mut s = self.shared.lock().unwrap();
            s.own_drag = true;
            s.serial
        };
        let list: String = paths.iter().map(|p| format!("{}\r\n", to_uri(p))).collect();
        let source = self.manager.create_data_source(&self.qh, Arc::new(list));
        source.offer(URI.into());
        // Se ofrece mover ademas de copiar: el gestor de destino hace la operacion. Aqui nunca se borra el original.
        source.set_actions(DndAction::Copy | DndAction::Move);
        let icon = self.compositor.create_surface(&self.qh, ());
        self.device.start_drag(Some(&source), &self.surface, Some(&icon), serial);
        self.draw_icon(&icon, paths.len());
        let _ = self.conn.flush();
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

fn to_uri(p: &std::path::Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    for &b in p.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// Las rutas locales de una lista de URI, y las direcciones que no son archivos (las de un navegador).
pub fn parse_uris(data: &[u8]) -> (Vec<PathBuf>, Vec<String>) {
    use std::os::unix::ffi::OsStringExt;
    let (mut files, mut other) = (Vec::new(), Vec::new());
    for l in String::from_utf8_lossy(data).lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let Some(rest) = l.strip_prefix("file://") else {
            other.push(l.to_string());
            continue;
        };
        let raw = rest.find('/').map_or("", |i| &rest[i..]).as_bytes();
        let mut out = Vec::with_capacity(raw.len());
        let mut i = 0;
        while i < raw.len() {
            let hex = (raw[i] == b'%').then(|| raw.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
            match hex {
                Some(b) => {
                    out.push(b);
                    i += 3;
                }
                None => {
                    out.push(raw[i]);
                    i += 1;
                }
            }
        }
        files.push(PathBuf::from(std::ffi::OsString::from_vec(out)));
    }
    (files, other)
}

/// El formato que se pide de entre los que ofrece quien arrastra: archivos, luego una imagen, luego texto.
fn choose(m: &[String]) -> Option<String> {
    let has = |w: &str| m.iter().find(|x| x.as_str() == w).cloned();
    has(URI)
        // Chromium (Vivaldi, Chrome) manda asi el archivo de la imagen arrastrada, con su nombre.
        .or_else(|| m.iter().find(|x| file_name(x).is_some()).cloned())
        .or_else(|| has("image/png"))
        .or_else(|| m.iter().find(|x| x.starts_with("image/")).cloned())
        .or_else(|| has("text/plain;charset=utf-8"))
        .or_else(|| has("text/plain"))
}

/// El nombre de `application/octet-stream;name="foto.png"`, sin nada que pueda sacarlo de la carpeta.
pub fn file_name(mime: &str) -> Option<String> {
    let n = mime.strip_prefix("application/octet-stream;name=")?.trim_matches('"');
    let n: String = n.rsplit(['/', '\\']).next()?.chars().filter(|c| !c.is_control()).take(120).collect();
    (!n.is_empty() && n != "." && n != "..").then_some(n)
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
                let mimes = offer.data::<Mimes>().map(|m| m.lock().unwrap().clone()).unwrap_or_default();
                st.mime = choose(&mimes);
                offer.accept(serial, st.mime.clone());
                if st.mime.is_some() {
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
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
                let mut fds = [0i32; 2];
                // SAFETY: `fds` tiene sitio para los dos descriptores.
                if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
                    st.send(Ev::DropFailed("sin descriptores".into()));
                    return;
                }
                let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
                offer.receive(mime.clone(), w.as_fd());
                let _ = st.conn.flush();
                drop(w);
                let ((x, y), own) = (st.pos, st.shared.lock().unwrap().own_drag);
                // La lectura va aparte: si el arrastre es nuestro, este mismo hilo es el que tiene que mandar los datos.
                let (tx, conn) = (st.tx.clone(), st.conn.clone());
                std::thread::spawn(move || {
                    let got = read_all(r);
                    if got.is_ok() {
                        offer.finish();
                    }
                    offer.destroy();
                    let _ = conn.flush();
                    let _ = tx.send(match got {
                        Ok(data) => Ev::Drop { x, y, mime, data, own },
                        Err(e) => Ev::DropFailed(e),
                    });
                });
                st.send(Ev::Leave);
            }
            E::Selection { id: Some(o) } => o.destroy(),
            _ => {}
        }
    }
    event_created_child!(State, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, Mimes::default()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, Mimes> for State {
    fn event(_: &mut Self, _: &wl_data_offer::WlDataOffer, ev: wl_data_offer::Event, m: &Mimes, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_data_offer::Event::Offer { mime_type } = ev {
            m.lock().unwrap().push(mime_type);
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, Arc<String>> for State {
    fn event(st: &mut Self, src: &wl_data_source::WlDataSource, ev: wl_data_source::Event, list: &Arc<String>, _: &Connection, _: &QueueHandle<Self>) {
        use wl_data_source::Event as E;
        match ev {
            E::Send { fd, .. } => {
                let list = list.clone();
                std::thread::spawn(move || File::from(fd).write_all(list.as_bytes()));
            }
            E::Cancelled | E::DndFinished => {
                st.shared.lock().unwrap().own_drag = false;
                src.destroy();
                st.send(Ev::SourceEnd(matches!(ev, E::DndFinished)));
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
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(st: &mut Self, _: &wl_pointer::WlPointer, ev: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_pointer::Event::Button { serial, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } = ev {
            st.shared.lock().unwrap().serial = serial;
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(State: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rutas_con_acentos_espacios_y_almohadillas_van_y_vuelven() {
        let p = PathBuf::from("/tmp/Año 2026/#-ABIERT·cur 100%.md");
        let (f, o) = parse_uris(format!("# nota\r\n{}\r\nhttps://ejemplo.es/a.png\r\n", to_uri(&p)).as_bytes());
        assert_eq!(f, vec![p]);
        assert_eq!(o, vec!["https://ejemplo.es/a.png".to_string()]);
    }
    #[test]
    fn el_nombre_del_navegador_no_sale_de_la_carpeta() {
        assert_eq!(file_name("application/octet-stream;name=\"web.png\"").as_deref(), Some("web.png"));
        assert_eq!(file_name("application/octet-stream;name=\"../../x.sh\"").as_deref(), Some("x.sh"));
        assert_eq!(file_name("application/octet-stream;name=\"..\""), None);
        assert_eq!(file_name("text/plain"), None);
    }
    #[test]
    fn se_prefieren_los_archivos() {
        let m: Vec<String> = ["text/plain", "image/jpeg", URI].iter().map(|s| s.to_string()).collect();
        assert_eq!(choose(&m).as_deref(), Some(URI));
    }
}
