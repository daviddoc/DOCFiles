//! Las fotos HEIC y AVIF. En Linux las lee libheif, la del sistema, que se carga al hacer falta; en Windows, sus propios codecs.

use std::path::Path;

/// Por el principio del archivo.
pub fn is(head: &[u8]) -> bool {
    head.get(4..8) == Some(b"ftyp") && head.get(8..12).is_some_and(|k| [&b"heic"[..], b"heix", b"heim", b"heis", b"hevc", b"mif1", b"msf1", b"avif", b"avis"].contains(&k))
}

/// RGBA, sus medidas y las de la foto entera.
pub struct Photo {
    pub rgba: Vec<u8>,
    pub size: [usize; 2],
    pub real: (u32, u32),
}

/// Mas pixeles no se abren: enteros ocupan demasiado.
#[cfg(target_os = "linux")]
const PIXELS: u64 = 50_000_000;
/// Un archivo mayor no es una foto.
#[cfg(target_os = "linux")]
const BYTES: u64 = 200 << 20;

/// En Windows lo hace el sistema, con las extensiones de la Tienda.
#[cfg(windows)]
pub fn read(p: &Path, side: u32, _small: bool) -> Result<Photo, String> {
    crate::win::start();
    let (rgba, size) = crate::win::thumb(p, side as i32).map_err(|_| "Para ver las fotos HEIC hacen falta las «Extensiones de imagen HEIF» y las «Extensiones de vídeo HEVC», de Microsoft Store".to_string())?;
    Ok(Photo { rgba, size, real: (size[0] as u32, size[1] as u32) })
}

#[cfg(target_os = "linux")]
mod lib {
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::sync::OnceLock;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Error {
        pub code: c_int,
        pub subcode: c_int,
        pub message: *const c_char,
    }

    pub type Ptr = *mut c_void;

    macro_rules! api {
        ($($name:ident: fn($($a:ty),*) $(-> $r:ty)?,)*) => {
            #[allow(non_snake_case)]
            pub struct Api { $(pub $name: unsafe extern "C" fn($($a),*) $(-> $r)?,)* }
            fn load() -> Option<Api> {
                // SAFETY: la libreria no se suelta nunca, y cada puntero se toma por su nombre con la firma de heif.h.
                unsafe {
                    let h = libc::dlopen(c"libheif.so.1".as_ptr(), libc::RTLD_NOW);
                    if h.is_null() {
                        return None;
                    }
                    Some(Api { $($name: {
                        let s = libc::dlsym(h, concat!(stringify!($name), "\0").as_ptr().cast());
                        if s.is_null() {
                            return None;
                        }
                        std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($a),*) $(-> $r)?>(s)
                    },)* })
                }
            }
        };
    }

    api! {
        heif_context_alloc: fn() -> Ptr,
        heif_context_free: fn(Ptr),
        heif_context_read_from_memory_without_copy: fn(Ptr, *const u8, usize, Ptr) -> Error,
        heif_context_get_primary_image_handle: fn(Ptr, *mut Ptr) -> Error,
        heif_image_handle_get_width: fn(Ptr) -> c_int,
        heif_image_handle_get_height: fn(Ptr) -> c_int,
        heif_image_handle_get_list_of_thumbnail_IDs: fn(Ptr, *mut u32, c_int) -> c_int,
        heif_image_handle_get_thumbnail: fn(Ptr, u32, *mut Ptr) -> Error,
        heif_image_handle_release: fn(Ptr),
        heif_decode_image: fn(Ptr, *mut Ptr, c_int, c_int, Ptr) -> Error,
        heif_image_get_width: fn(Ptr, c_int) -> c_int,
        heif_image_get_height: fn(Ptr, c_int) -> c_int,
        heif_image_get_plane_readonly: fn(Ptr, c_int, *mut c_int) -> *const u8,
        heif_image_release: fn(Ptr),
    }

    pub fn api() -> Option<&'static Api> {
        static API: OnceLock<Option<Api>> = OnceLock::new();
        API.get_or_init(load).as_ref()
    }

    /// Lo que se le dice a quien mira, segun lo que conteste la libreria.
    pub fn why(e: Error) -> String {
        // SAFETY: el mensaje es un texto fijo de la libreria.
        let said = if e.message.is_null() { String::new() } else { unsafe { CStr::from_ptr(e.message) }.to_string_lossy().to_lowercase() };
        if said.contains("unsupported") || said.contains("plugin") {
            "Falta el descodificador de estas fotos: instala libheif-plugin-libde265 (HEIC) o libheif-plugin-aomdec (AVIF)".into()
        } else {
            "La foto está dañada".into()
        }
    }
}

/// `small`: es para una miniatura, y vale la que la foto lleve dentro.
#[cfg(target_os = "linux")]
pub fn read(p: &Path, side: u32, small: bool) -> Result<Photo, String> {
    use std::ptr::null_mut;

    let api = lib::api().ok_or("Para ver las fotos HEIC hace falta libheif (paquete libheif1)")?;
    if std::fs::metadata(p).map_err(|e| e.to_string())?.len() > BYTES {
        return Err("La imagen es demasiado grande para verla aquí".into());
    }
    let data = std::fs::read(p).map_err(|e| e.to_string())?;

    /// Lo pedido a la libreria se suelta al salir, sea como sea.
    struct Held<'a>(lib::Ptr, &'a unsafe extern "C" fn(lib::Ptr));
    impl Drop for Held<'_> {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: es suyo y no se ha soltado.
                unsafe { (self.1)(self.0) }
            }
        }
    }
    let ok = |e: lib::Error| if e.code == 0 { Ok(()) } else { Err(lib::why(e)) };

    // SAFETY: las llamadas siguen heif.h; `data` vive mas que el contexto, que lo lee sin copiarlo, y de cada plano
    // solo se leen las filas y el ancho que la propia libreria dice.
    unsafe {
        let ctx = Held((api.heif_context_alloc)(), &api.heif_context_free);
        ok((api.heif_context_read_from_memory_without_copy)(ctx.0, data.as_ptr(), data.len(), null_mut()))?;
        let mut h = null_mut();
        ok((api.heif_context_get_primary_image_handle)(ctx.0, &mut h))?;
        let main = Held(h, &api.heif_image_handle_release);
        let real = ((api.heif_image_handle_get_width)(main.0).max(0) as u32, (api.heif_image_handle_get_height)(main.0).max(0) as u32);

        let mut little = Held(null_mut(), &api.heif_image_handle_release);
        let mut id = 0;
        if small && (api.heif_image_handle_get_list_of_thumbnail_IDs)(main.0, &mut id, 1) == 1 {
            let mut t = null_mut();
            if (api.heif_image_handle_get_thumbnail)(main.0, id, &mut t).code == 0 {
                little.0 = t;
                // Si es mucho menor de lo que se pide, se veria borrosa.
                let big = (api.heif_image_handle_get_width)(t).max((api.heif_image_handle_get_height)(t)).max(0) as u32;
                if big * 4 < side * 3 {
                    little = Held(null_mut(), &api.heif_image_handle_release);
                    (api.heif_image_handle_release)(t);
                }
            }
        }
        if little.0.is_null() && u64::from(real.0) * u64::from(real.1) > PIXELS {
            return Err("La imagen es demasiado grande para verla aquí. Ábrela con su programa.".into());
        }
        let from = if little.0.is_null() { main.0 } else { little.0 };

        let mut i = null_mut();
        // RGB, con la transparencia intercalada.
        ok((api.heif_decode_image)(from, &mut i, 1, 11, null_mut()))?;
        let img = Held(i, &api.heif_image_release);
        const INTERLEAVED: std::ffi::c_int = 10;
        let (w, hh) = ((api.heif_image_get_width)(img.0, INTERLEAVED), (api.heif_image_get_height)(img.0, INTERLEAVED));
        let mut stride = 0;
        let plane = (api.heif_image_get_plane_readonly)(img.0, INTERLEAVED, &mut stride);
        if plane.is_null() || w <= 0 || hh <= 0 || i64::from(stride) < i64::from(w) * 4 {
            return Err("La foto está dañada".into());
        }
        let (w, hh, stride) = (w as usize, hh as usize, stride as usize);
        let mut rgba = Vec::with_capacity(w * hh * 4);
        for y in 0..hh {
            rgba.extend_from_slice(std::slice::from_raw_parts(plane.add(y * stride), w * 4));
        }
        drop(img);
        let full = image::RgbaImage::from_raw(w as u32, hh as u32, rgba).ok_or("La foto está dañada")?;
        let full = image::DynamicImage::ImageRgba8(full);
        let out = if w.max(hh) > side as usize { full.thumbnail(side, side) } else { full }.into_rgba8();
        let size = [out.width() as usize, out.height() as usize];
        Ok(Photo { rgba: out.into_raw(), size, real })
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn una_foto_heic() {
        let p = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../pruebas/muestras/cuadros.heic"));
        assert!(is(&std::fs::read(p).unwrap()));
        let h = match read(p, 600, false) {
            Ok(h) => h,
            // Sin la libreria o su descodificador no hay nada que probar.
            Err(e) if e.contains("libheif") => return,
            Err(e) => panic!("{e}"),
        };
        assert_eq!((h.size, h.real), ([600, 400], (1200, 800)));
        let at = |x: usize, y: usize| &h.rgba[(y * 600 + x) * 4..][..3];
        assert!(at(100, 100)[0] > 200 && at(100, 100)[1] < 60, "arriba a la izquierda, rojo");
        assert!(at(500, 300)[0] > 200 && at(500, 300)[1] > 200 && at(500, 300)[2] < 60, "abajo a la derecha, amarillo");
        // La miniatura sale de la que lleva dentro.
        assert_eq!(read(p, 256, true).unwrap().size, [256, 170]);
    }
}
