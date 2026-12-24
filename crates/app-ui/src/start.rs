//! El arranque: con que se dibuja y que hacer si no se puede. Un programa sin consola que falla en silencio no hay quien lo arregle.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use platform::one::{Call, Ear, First};

/// Ya se ha dibujado algo: desde aqui, un fallo no es del arranque.
pub static STARTED: AtomicBool = AtomicBool::new(false);

/// `gl` o `dx`, para elegir a mano.
#[cfg(windows)]
const VAR: &str = "DOCFILES_DIBUJO";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Draw {
    Gl,
    #[cfg_attr(not(windows), allow(dead_code))]
    Dx,
}

/// La libreria de C de Linux se queda con la memoria de los bloques grandes ya soltados, y las fotos lo son. Asi la devuelve al momento.
pub fn memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn mallopt(what: i32, value: i32) -> i32;
        }
        const TRIM: i32 = -1;
        const MMAP: i32 = -3;
        const ARENAS: i32 = -8;
        // SAFETY: se llama antes de crear ningun hilo.
        unsafe {
            mallopt(MMAP, 1 << 20);
            mallopt(TRIM, 4 << 20);
            mallopt(ARENAS, 2);
        }
    }
}

/// Con esto se abre otra ventana aunque ya haya una.
pub const NEW: &str = "--nueva";

/// Lo que se ha pedido al arrancar.
#[derive(Default)]
pub struct Begin {
    pub call: Call,
    /// Por donde llega lo que se abra despues.
    pub ear: Option<Ear>,
    /// Una ventana de mas: empieza con una sola pestaña, y las suyas no se recuerdan.
    pub extra: bool,
}

/// `None`: ya lo enseña la ventana que habia.
pub fn begin(own: bool) -> Option<Begin> {
    if !own {
        return Some(Begin::default());
    }
    let mut args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let extra = args.first().is_some_and(|a| a == NEW);
    if extra {
        args.remove(0);
    }
    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    let odd = args.len();
    let open: Vec<PathBuf> = args.iter().filter_map(|a| place(a)).collect();
    // Solo se pedia algo que no es nuestro, y ya lo ha abierto otro.
    if odd > 0 && open.is_empty() {
        return None;
    }
    let call = Call { open, show: Vec::new(), token };
    if extra {
        return Some(Begin { call, ear: None, extra });
    }
    match platform::one::first(crate::config::place().0.as_deref(), &call) {
        First::Sent => None,
        First::Alone(ear) => Some(Begin { call, ear, extra }),
    }
}

/// Una ruta o una direccion, como la escriba una persona o el escritorio.
fn place(a: &std::ffi::OsStr) -> Option<PathBuf> {
    if let Some(s) = a.to_str() {
        if let Some((c, _)) = core_remote::clean(s) {
            return Some(c);
        }
        if s.starts_with("file://") {
            return platform::dnd::parse_uris(s.as_bytes()).0.pop();
        }
        #[cfg(target_os = "linux")]
        if s.split_once(":/").is_some_and(|(k, _)| k.len() > 1 && k.chars().all(|c| c.is_ascii_alphanumeric())) && !Path::new(s).exists() && platform::manager::elsewhere(Path::new(s)) {
            return None;
        }
    }
    Some(crate::app::tidy(Path::new(a)))
}

pub fn choose() -> Draw {
    #[cfg(windows)]
    {
        return match std::env::var(VAR).as_deref() {
            Ok("gl") => Draw::Gl,
            Ok("dx") => Draw::Dx,
            _ if enough(platform::gl::version().as_deref()) => Draw::Gl,
            _ => Draw::Dx,
        };
    }
    #[cfg(not(windows))]
    Draw::Gl
}

/// egui necesita OpenGL 2.0.
#[cfg_attr(not(windows), allow(dead_code))]
fn enough(v: Option<&str>) -> bool {
    v.and_then(|v| v.split('.').next()?.trim().parse::<u32>().ok()).is_some_and(|m| m >= 2)
}

/// Pone el dibujo con DirectX 12. Vale tambien el que Windows hace por software cuando no hay tarjeta.
#[cfg(windows)]
pub fn options(o: &mut eframe::NativeOptions, d: Draw) {
    use eframe::egui_wgpu::WgpuSetup;
    use eframe::wgpu;
    use std::sync::Arc;
    o.renderer = eframe::Renderer::Glow;
    if d == Draw::Gl {
        return;
    }
    o.renderer = eframe::Renderer::Wgpu;
    let WgpuSetup::CreateNew(s) = &mut o.wgpu_options.wgpu_setup else { return };
    s.instance_descriptor.backends = wgpu::Backends::DX12;
    s.native_adapter_selector = Some(Arc::new(|all, surface| {
        let mut ok: Vec<_> = all.iter().filter(|a| surface.is_none_or(|s| a.is_surface_supported(s))).collect();
        ok.sort_by_key(|a| a.get_info().device_type == wgpu::DeviceType::Cpu);
        ok.first().map(|a| (*a).clone()).ok_or_else(|| "Windows no ofrece ningún dispositivo DirectX 12".into())
    }));
    let base = s.device_descriptor.clone();
    s.device_descriptor = Arc::new(move |a| wgpu::DeviceDescriptor { memory_hints: wgpu::MemoryHints::MemoryUsage, ..base(a) });
}

/// Anota el fallo y, si aun no se veia nada, prueba con DirectX o avisa.
pub fn failed(what: &str, d: Draw) {
    let f = crate::config::place().0.unwrap_or_else(std::env::temp_dir).join("error.txt");
    let _ = std::fs::write(&f, format!("DOCFiles {} ({}, {d:?})\n{what}\n", env!("CARGO_PKG_VERSION"), std::env::consts::OS));
    eprintln!("{what}");
    #[cfg(windows)]
    if !STARTED.load(std::sync::atomic::Ordering::Relaxed) && std::env::var_os(VAR).is_none() {
        if d == Draw::Gl {
            if let Ok(e) = std::env::current_exe() {
                if std::process::Command::new(e).args(std::env::args_os().skip(1)).env(VAR, "dx").spawn().is_ok() {
                    return;
                }
            }
        }
        platform::alert(&format!("DOCFiles no ha podido abrirse.\n\n{what}\n\nEl detalle está en {}", f.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_de_opengl() {
        assert!(!enough(Some("1.1.0")));
        assert!(!enough(None));
        assert!(enough(Some("4.6.0 - Build 31.0.101.4502")));
        assert!(enough(Some("2.1 Mesa")));
    }
}
