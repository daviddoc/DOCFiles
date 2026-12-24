//! Media Foundation: lo que Windows trae para reproducir. Las ediciones «N» y algunos servidores no lo tienen, asi que se carga al vuelo.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows::core::{s, w, Interface, GUID, HRESULT, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::{fit, Frame, Info, Pictures, Size, Sounds, RATE};

type Raw = *mut std::ffi::c_void;
struct Lib {
    start: unsafe extern "system" fn(u32, u32) -> HRESULT,
    end: unsafe extern "system" fn() -> HRESULT,
    attributes: unsafe extern "system" fn(*mut Raw, u32) -> HRESULT,
    media_type: unsafe extern "system" fn(*mut Raw) -> HRESULT,
    reader: unsafe extern "system" fn(PCWSTR, Raw, *mut Raw) -> HRESULT,
}

fn lib() -> Option<&'static Lib> {
    static L: OnceLock<Option<Lib>> = OnceLock::new();
    L.get_or_init(|| {
        // SAFETY: nombres y firmas de la documentacion de Media Foundation. No se descarga nunca.
        unsafe {
            let (plat, rw) = (LoadLibraryW(w!("mfplat.dll")).ok()?, LoadLibraryW(w!("mfreadwrite.dll")).ok()?);
            let get = |n: PCSTR| GetProcAddress(plat, n);
            Some(Lib {
                start: std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(get(s!("MFStartup"))?),
                end: std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(get(s!("MFShutdown"))?),
                attributes: std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(get(s!("MFCreateAttributes"))?),
                media_type: std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(get(s!("MFCreateMediaType"))?),
                reader: std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(GetProcAddress(rw, s!("MFCreateSourceReaderFromURL"))?),
            })
        }
    })
    .as_ref()
}

/// Media Foundation en marcha. Windows lleva la cuenta: con la ultima se para y devuelve su memoria.
struct On(&'static Lib);

impl On {
    fn new() -> R<Self> {
        let l = lib().ok_or(windows::core::Error::from(windows::Win32::Foundation::E_NOTIMPL))?;
        // SAFETY: cada arranque que va bien tiene su parada.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            (l.start)(MF_VERSION, 1).ok()?;
        }
        Ok(Self(l))
    }
}
impl Drop for On {
    fn drop(&mut self) {
        // SAFETY: como en `new`.
        unsafe { _ = (self.0.end)() };
    }
}

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const ALL: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
const SOURCE: u32 = MF_SOURCE_READER_MEDIASOURCE.0 as u32;
const TICKS: f64 = 1e7;

type R<T> = windows::core::Result<T>;

fn made<T: Interface>(f: impl FnOnce(*mut Raw) -> HRESULT) -> R<T> {
    let mut p = std::ptr::null_mut();
    f(&mut p).ok()?;
    // SAFETY: la llamada ha ido bien y da una referencia nuestra.
    Ok(unsafe { T::from_raw(p) })
}

fn reader(l: &Lib, path: &Path) -> R<IMFSourceReader> {
    // SAFETY: punteros vivos durante cada llamada.
    unsafe {
        let a: IMFAttributes = made(|p| (l.attributes)(p, 2))?;
        // Que convierta los colores y cambie de tamaño, y que use la tarjeta grafica si puede.
        a.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        let p = std::path::absolute(path).unwrap_or_else(|_| path.into());
        made(|out| (l.reader)(PCWSTR(HSTRING::from(p.as_os_str()).as_ptr()), a.as_raw(), out))
    }
}

pub fn info(path: &Path) -> R<Info> {
    // Antes que el lector, para que se pare despues.
    let on = On::new()?;
    let r = reader(on.0, path)?;
    // SAFETY: el lector esta abierto; el valor devuelto se libera solo.
    unsafe {
        let secs = r.GetPresentationAttribute(SOURCE, &MF_PD_DURATION).ok().and_then(|v| u64::try_from(&v).ok()).map(|t| t as f64 / TICKS);
        let i = Info { secs, video: r.GetNativeMediaType(VIDEO, 0).is_ok(), audio: r.GetNativeMediaType(AUDIO, 0).is_ok() };
        // Que se conozca el archivo no quiere decir que se sepa descodificar.
        if i.video {
            Movie::open(path, true, crate::MAX)?;
        }
        Ok(i)
    }
}

/// Las clases van por sus cuatro letras; las de sonido, por numero.
fn letters(g: &GUID) -> String {
    let b = g.data1.to_le_bytes();
    if b.iter().all(|c| c.is_ascii_alphanumeric()) {
        return match &b {
            b"H264" | b"avc1" => "H264".into(),
            b"HEVC" | b"hvc1" => "HEVC".into(),
            _ => String::from_utf8_lossy(&b).to_uppercase(),
        };
    }
    match g.data1 {
        0x1610 | 0x1600 | 0xFF => "AAC".into(),
        0x55 => "MP3".into(),
        0x1 | 0x3 => "PCM".into(),
        0x161..=0x163 => "WMA".into(),
        0xF1AC => "FLAC".into(),
        0x704F => "OPUS".into(),
        n => format!("{n:x}"),
    }
}

pub fn facts(path: &Path) -> R<Vec<(&'static str, String)>> {
    let on = On::new()?;
    let r = reader(on.0, path)?;
    let mut v = Vec::new();
    // SAFETY: como en `info`.
    unsafe {
        if let Ok(t) = r.GetNativeMediaType(VIDEO, 0) {
            if let Ok((w, h)) = t.GetUINT64(&MF_MT_FRAME_SIZE).map(pair) {
                v.push(("Medidas", format!("{w} × {h}")));
            }
            v.extend(t.GetGUID(&MF_MT_SUBTYPE).ok().map(|g| ("Vídeo", letters(&g))));
            if let Ok((a, b)) = t.GetUINT64(&MF_MT_FRAME_RATE).map(pair) {
                if b > 0 {
                    let n = format!("{:.2}", f64::from(a) / f64::from(b));
                    v.push(("Imágenes por segundo", n.trim_end_matches('0').trim_end_matches('.').replace('.', ",")));
                }
            }
        }
        if let Ok(t) = r.GetNativeMediaType(AUDIO, 0) {
            let mut q = vec![t.GetGUID(&MF_MT_SUBTYPE).map(|g| letters(&g)).unwrap_or_default()];
            q.extend(t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).ok().map(|n| format!("{n} Hz")));
            q.extend(t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).ok().map(|n| match n { 1 => "mono".into(), 2 => "estéreo".into(), n => format!("{n} canales") }));
            v.push(("Sonido", q.join("   ")));
        }
    }
    drop(r);
    Ok(v)
}

pub struct Movie {
    r: IMFSourceReader,
    stream: u32,
    size: (u32, u32),
    /// Lo que mide una fila en la memoria; negativo, de abajo arriba.
    stride: i32,
    /// Hasta aqui se salta: los saltos caen en el fotograma clave anterior.
    skip: f64,
    path: PathBuf,
    max: Size,
    /// La ultima: se suelta despues del lector.
    #[expect(dead_code)]
    on: On,
}

fn pair(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, v as u32)
}

impl Movie {
    pub fn open(path: &Path, video: bool, max: Size) -> R<Self> {
        let on = On::new()?;
        let l = on.0;
        let r = reader(l, path)?;
        let stream = if video { VIDEO } else { AUDIO };
        let mut m = Self { r, stream, size: (0, 0), stride: 0, skip: 0.0, path: path.into(), max, on };
        // SAFETY: interfaces vivas.
        unsafe {
            m.r.SetStreamSelection(ALL, false)?;
            m.r.SetStreamSelection(stream, true)?;
            let t: IMFMediaType = made(|p| (l.media_type)(p))?;
            let set = |k: &GUID, v: u32| t.SetUINT32(k, v);
            if video {
                let n = m.r.GetNativeMediaType(stream, 0)?;
                let (w, h) = pair(n.GetUINT64(&MF_MT_FRAME_SIZE)?);
                // Los pixeles de algunos videos no son cuadrados.
                let (px, py) = n.GetUINT64(&MF_MT_PIXEL_ASPECT_RATIO).map(pair).unwrap_or((1, 1));
                let w = if px > 0 && py > 0 { (u64::from(w) * u64::from(px) / u64::from(py)) as u32 } else { w };
                let turned = matches!(n.GetUINT32(&MF_MT_VIDEO_ROTATION), Ok(90 | 270));
                let (w, h) = if turned { fit(h, w, max) } else { fit(w, h, max) };
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, u64::from(w) << 32 | u64::from(h))?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, 1 << 32 | 1)?;
                set(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            } else {
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                set(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                set(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                set(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
                set(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
                set(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
            }
            m.r.SetCurrentMediaType(stream, None, &t)?;
            m.shape()?;
        }
        Ok(m)
    }
    fn shape(&mut self) -> R<()> {
        if self.stream == VIDEO {
            // SAFETY: interfaz viva.
            unsafe {
                let t = self.r.GetCurrentMediaType(self.stream)?;
                self.size = pair(t.GetUINT64(&MF_MT_FRAME_SIZE)?);
                self.stride = t.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(self.size.0 as i32 * 4, |s| s as i32);
            }
        }
        Ok(())
    }
    fn jump(&mut self, at: f64) -> R<()> {
        self.skip = at;
        // SAFETY: el salto se mide en decimas de microsegundo.
        unsafe { self.r.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from((at * TICKS) as i64)) }
    }
    /// Lo siguiente, con su hora. `None`: el final.
    fn read<T>(&mut self, mut f: impl FnMut(&Self, f64, &[u8]) -> Option<T>) -> R<Option<T>> {
        loop {
            let (mut flags, mut time, mut sample) = (0, 0, None);
            // SAFETY: todo lo señalado vive hasta que vuelve; los datos solo se usan con el bloqueo puesto.
            unsafe {
                self.r.ReadSample(self.stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    self.shape()?;
                }
                if let Some(s) = sample {
                    let b = s.ConvertToContiguousBuffer()?;
                    let (mut p, mut n) = (std::ptr::null_mut(), 0);
                    b.Lock(&mut p, None, Some(&mut n))?;
                    let got = f(self, time as f64 / TICKS, if p.is_null() { &[] } else { std::slice::from_raw_parts(p, n as usize) });
                    b.Unlock()?;
                    if got.is_some() {
                        return Ok(got);
                    }
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Ok(None);
                }
            }
        }
    }
}

fn why(e: windows::core::Error) -> String {
    format!("No se puede reproducir: {}", e.message())
}

impl Pictures for Movie {
    fn seek(&mut self, at: f64, max: Size) -> Result<(), String> {
        if max != self.max {
            *self = Self::open(&self.path.clone(), true, max).map_err(why)?;
        }
        self.jump(at).map_err(why)
    }
    fn next(&mut self) -> Result<Option<Frame>, String> {
        self.read(|m, at, b| {
            if at + 0.02 < m.skip {
                return None;
            }
            let (w, h, row) = (m.size.0 as usize, m.size.1 as usize, m.stride.unsigned_abs() as usize);
            if row < w * 4 || b.len() < row * h {
                return None;
            }
            let mut rgba = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                let y = if m.stride < 0 { h - 1 - y } else { y };
                rgba.extend(b[y * row..][..w * 4].as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], 255]));
            }
            Some(Frame { at, size: [w, h], rgba })
        })
        .map_err(why)
    }
}

impl Sounds for Movie {
    fn seek(&mut self, at: f64) -> Result<(), String> {
        self.jump(at).map_err(why)
    }
    fn next(&mut self, out: &mut Vec<i16>) -> Result<(), String> {
        out.clear();
        self.read(|m, at, b| {
            // El salto puede caer un poco antes: se quita lo que sobra para no descuadrarse con la imagen.
            let cut = (((m.skip - at).max(0.0) * f64::from(RATE)) as usize * 4).min(b.len());
            out.extend(b[cut..].as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)));
            (!out.is_empty()).then_some(())
        })
        .map(|_| ())
        .map_err(why)
    }
}

// SAFETY: cada lector lo usa solo el hilo que lo abre; el modelo de hilos es el multiple.
unsafe impl Send for Movie {}
