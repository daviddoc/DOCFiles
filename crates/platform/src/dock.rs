//! El icono de la barra de tareas: cuanto lleva lo que se esta haciendo, y un aviso al acabar.

/// Lo que se enseña en el icono.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Show {
    /// Hay algo que enseñar.
    pub on: bool,
    /// De 0 a 1. Nada: aun no se sabe cuanto falta.
    pub part: Option<f32>,
    pub paused: bool,
    pub bad: bool,
    /// Que llame la atencion.
    pub call: bool,
}

pub use sys::Dock;

/// En el escritorio, por D-Bus, como lo definio Unity: lo entienden KDE y las barras Dash to Dock y Plank.
#[cfg(target_os = "linux")]
mod sys {
    use core_remote::bus::{Bus, Message, Value};
    use raw_window_handle::HasWindowHandle;

    use super::Show;

    pub struct Dock {
        /// Solo mientras hay algo: al cerrarlo, la barra olvida lo que se le hubiera dicho.
        bus: Option<Bus>,
    }

    pub(super) fn message(s: Show) -> Message {
        // Al acabar, solo el aviso: la barra llena debajo ensucia su color. El porcentaje, en centesimas: mas fino no se ve.
        let part = s.part.filter(|_| s.on && !s.call).map(|p| (f64::from(p) * 100.0).round() / 100.0);
        let body = vec![Value::Str("application://docfiles.desktop".into()), Value::dict(vec![("progress", Value::F64(part.unwrap_or(0.0))), ("progress-visible", Value::Bool(part.is_some())), ("urgent", Value::Bool(s.call))])];
        Message { kind: core_remote::bus::SIGNAL, flags: 1, ..Message::call("", "/com/canonical/unity/launcherentry/docfiles", "com.canonical.Unity.LauncherEntry", "Update", body) }
    }

    impl Dock {
        pub fn new(_: &impl HasWindowHandle) -> Self {
            Self { bus: None }
        }
        pub fn show(&mut self, s: Show) {
            let idle = !s.on && !s.call;
            if idle && self.bus.is_none() {
                return;
            }
            if self.bus.is_none() {
                self.bus = Bus::session().ok();
            }
            // Sin escritorio que escuche, no pasa nada.
            let ok = self.bus.as_mut().is_some_and(|b| {
                b.drop_late();
                b.tell(&message(s)).is_ok()
            });
            if idle || !ok {
                self.bus = None;
            }
        }
        /// Si se tiene delante. Aqui no hay forma de saberlo sin la ventana.
        pub fn front(&self) -> Option<bool> {
            None
        }
    }
}

#[cfg(windows)]
mod sys {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED};
    use windows::Win32::UI::WindowsAndMessaging::{FlashWindowEx, GetForegroundWindow, FLASHWINFO, FLASHW_TRAY};

    use super::Show;

    pub struct Dock {
        /// El numero de la ventana: el puntero no se deja pasar a otro hilo.
        win: Option<isize>,
        list: Option<ITaskbarList3>,
        call: bool,
    }
    // SAFETY: `list` se crea en el hilo que la usa, y al pasar a el todavia no esta.
    unsafe impl Send for Dock {}

    impl Dock {
        pub fn new(w: &impl HasWindowHandle) -> Self {
            let win = w.window_handle().ok().and_then(|h| if let RawWindowHandle::Win32(h) = h.as_raw() { Some(h.hwnd.get()) } else { None });
            Self { win, list: None, call: false }
        }
        pub fn show(&mut self, s: Show) {
            let Some(h) = self.win.map(|h| HWND(h as *mut _)) else { return };
            // SAFETY: llamadas normales a la barra; si la ventana ya no esta, contestan que no.
            unsafe {
                if self.list.is_none() {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    self.list = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok().filter(|l| l.HrInit().is_ok());
                }
                if let Some(l) = &self.list {
                    let state = match s {
                        Show { on: false, .. } => TBPF_NOPROGRESS,
                        Show { bad: true, .. } => TBPF_ERROR,
                        Show { paused: true, .. } => TBPF_PAUSED,
                        Show { part: None, .. } => TBPF_INDETERMINATE,
                        _ => TBPF_NORMAL,
                    };
                    if state != TBPF_NOPROGRESS && state != TBPF_INDETERMINATE {
                        // Rojo o amarillo sin nada relleno no se veria.
                        let _ = l.SetProgressValue(h, (s.part.unwrap_or(1.0) * 1000.0) as u64, 1000);
                    }
                    let _ = l.SetProgressState(h, state);
                }
                if !std::mem::replace(&mut self.call, s.call) && s.call {
                    // Parpadea tres veces y se queda marcado. Al volver a la ventana lo quita Windows: pidiendo que pare, lo pone otra vez al minimizar.
                    let i = FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd: h, dwFlags: FLASHW_TRAY, uCount: 3, dwTimeout: 0 };
                    let _ = FlashWindowEx(&i);
                }
            }
        }
        pub fn front(&self) -> Option<bool> {
            // SAFETY: solo pregunta.
            self.win.map(|h| unsafe { GetForegroundWindow() }.0 as isize == h)
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn lo_que_se_le_dice_a_la_barra() {
        let says = |s| {
            let m = sys::message(s);
            assert_eq!((m.kind, m.body[0].str(), m.dest.as_str()), (4, Some("application://docfiles.desktop"), ""));
            let d = &m.body[1];
            (format!("{:?}", d.get("progress").unwrap()), d.get("progress-visible").unwrap().bool().unwrap(), d.get("urgent").unwrap().bool().unwrap())
        };
        assert_eq!(says(Show { on: true, part: Some(0.423), ..Show::default() }), ("Any(F64(0.42))".into(), true, false));
        // Sin saber cuanto falta, ni con el trabajo ya acabado, no hay barra.
        assert_eq!(says(Show { on: true, ..Show::default() }), ("Any(F64(0.0))".into(), false, false));
        assert_eq!(says(Show { on: true, bad: true, part: Some(1.0), call: true, ..Show::default() }), ("Any(F64(0.0))".into(), false, true));
    }
}
