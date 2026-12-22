//! ALSA, cargada al vuelo: un equipo sin ella puede usar todo lo demas.

use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

type Pcm = *mut c_void;

struct Lib {
    open: unsafe extern "C" fn(*mut Pcm, *const c_char, c_int, c_int) -> c_int,
    params: unsafe extern "C" fn(Pcm, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int,
    writei: unsafe extern "C" fn(Pcm, *const c_void, c_ulong) -> c_long,
    recover: unsafe extern "C" fn(Pcm, c_int, c_int) -> c_int,
    drop: unsafe extern "C" fn(Pcm) -> c_int,
    prepare: unsafe extern "C" fn(Pcm) -> c_int,
    start: unsafe extern "C" fn(Pcm) -> c_int,
    delay: unsafe extern "C" fn(Pcm, *mut c_long) -> c_int,
    close: unsafe extern "C" fn(Pcm) -> c_int,
}

pub struct Out {
    lib: Lib,
    pcm: Pcm,
    rate: u32,
}

fn load() -> Option<Lib> {
    // SAFETY: los tipos son los de la documentacion de ALSA. La libreria no se cierra nunca.
    unsafe {
        let h = libc::dlopen(c"libasound.so.2".as_ptr(), libc::RTLD_NOW);
        if h.is_null() {
            return None;
        }
        macro_rules! get {
            ($n:literal) => {{
                let p = libc::dlsym(h, $n.as_ptr());
                if p.is_null() {
                    return None;
                }
                std::mem::transmute(p)
            }};
        }
        Some(Lib {
            open: get!(c"snd_pcm_open"), params: get!(c"snd_pcm_set_params"), writei: get!(c"snd_pcm_writei"), recover: get!(c"snd_pcm_recover"), drop: get!(c"snd_pcm_drop"),
            prepare: get!(c"snd_pcm_prepare"), start: get!(c"snd_pcm_start"), delay: get!(c"snd_pcm_delay"), close: get!(c"snd_pcm_close"),
        })
    }
}

impl Out {
    pub fn open(rate: u32) -> Result<Self, String> {
        let lib = load().ok_or("No se encuentra ALSA (libasound2)")?;
        let mut pcm = std::ptr::null_mut();
        // SAFETY: `pcm` solo se usa si se ha abierto bien.
        unsafe {
            if (lib.open)(&mut pcm, c"default".as_ptr(), 0, 0) < 0 {
                return Err("No hay ninguna salida de sonido".into());
            }
            // 16 bits, canales alternos, dos canales; que ALSA adapte la frecuencia; dos decimas de margen.
            if (lib.params)(pcm, 2, 3, 2, rate, 1, 200_000) < 0 {
                (lib.close)(pcm);
                return Err("La salida de sonido no admite este audio".into());
            }
        }
        Ok(Self { lib, pcm, rate })
    }
    pub fn write(&mut self, mut s: &[i16], stop: &AtomicBool) -> Result<(), String> {
        while !s.is_empty() && !stop.load(Relaxed) {
            // SAFETY: `s` tiene tantos fotogramas de dos muestras como se dice.
            let n = unsafe { (self.lib.writei)(self.pcm, s.as_ptr().cast(), (s.len() / 2) as c_ulong) };
            if n < 0 {
                // SAFETY: recupera de un corte o de una suspension.
                if unsafe { (self.lib.recover)(self.pcm, n as c_int, 1) } < 0 {
                    return Err("Se ha perdido la salida de sonido".into());
                }
                continue;
            }
            s = &s[(n as usize * 2).min(s.len())..];
        }
        Ok(())
    }
    /// Fotogramas entregados que aun no se han oido.
    pub fn waiting(&self) -> u64 {
        let mut d = 0;
        // SAFETY: solo consulta.
        if unsafe { (self.lib.delay)(self.pcm, &mut d) } < 0 { 0 } else { d.max(0) as u64 }
    }
    pub fn flush(&mut self) {
        // SAFETY: tira lo pendiente y lo deja listo para seguir.
        unsafe {
            (self.lib.drop)(self.pcm);
            (self.lib.prepare)(self.pcm);
        }
    }
    pub fn drain(&mut self, stop: &AtomicBool) {
        // SAFETY: un audio muy corto puede no haber llegado al minimo para empezar solo.
        unsafe { (self.lib.start)(self.pcm) };
        let mut left = self.waiting() * 1000 / u64::from(self.rate.max(1)) + 50;
        while left > 0 && !stop.load(Relaxed) {
            let n = left.min(20);
            std::thread::sleep(std::time::Duration::from_millis(n));
            left -= n;
        }
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        // SAFETY: se abrio bien y no se usa mas.
        unsafe { (self.lib.close)(self.pcm) };
    }
}
