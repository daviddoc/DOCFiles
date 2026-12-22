//! Que OpenGL hay en este Windows. Sin controlador grafico solo esta el 1.1 de Microsoft, y egui necesita el 2.0.

use windows::core::w;
use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
use windows::Win32::Graphics::OpenGL::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// La version, por ejemplo «4.6.0 - Build 31.0.101», o `None` si no hay ninguna.
pub fn version() -> Option<String> {
    // SAFETY: una ventana oculta propia, que se deshace entera antes de salir.
    unsafe {
        let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WS_OVERLAPPED, 0, 0, 8, 8, None, None, None, None).ok()?;
        let dc = GetDC(Some(h));
        let pfd = PIXELFORMATDESCRIPTOR {
            nSize: size_of::<PIXELFORMATDESCRIPTOR>() as u16,
            nVersion: 1,
            dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
            iPixelType: PFD_TYPE_RGBA,
            cColorBits: 32,
            ..Default::default()
        };
        let mut out = None;
        let f = ChoosePixelFormat(dc, &pfd);
        if f != 0 && SetPixelFormat(dc, f, &pfd).is_ok() {
            if let Ok(rc) = wglCreateContext(dc) {
                if wglMakeCurrent(dc, rc).is_ok() {
                    let s = glGetString(GL_VERSION);
                    if !s.is_null() {
                        out = Some(std::ffi::CStr::from_ptr(s.cast()).to_string_lossy().into_owned());
                    }
                    let _ = wglMakeCurrent(Default::default(), Default::default());
                }
                let _ = wglDeleteContext(rc);
            }
        }
        ReleaseDC(Some(h), dc);
        let _ = DestroyWindow(h);
        out
    }
}
