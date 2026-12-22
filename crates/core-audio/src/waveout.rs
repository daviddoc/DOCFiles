//! La salida de sonido clasica de Windows: admite cualquier frecuencia y no hay que elegir dispositivo.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader, waveOutWrite, CALLBACK_EVENT, HWAVEOUT, WAVEFORMATEX, WAVEHDR, WAVE_FORMAT_PCM, WAVE_MAPPER,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

const BUFFERS: usize = 6;
const DONE: u32 = 1;

struct Buf {
    hdr: Box<WAVEHDR>,
    // Lo que se esta oyendo: no se puede mover ni soltar hasta que acabe.
    data: Vec<i16>,
    busy: bool,
}

pub struct Out {
    h: HWAVEOUT,
    ev: HANDLE,
    bufs: Vec<Buf>,
    /// Lo que se junta hasta llenar un bloque.
    next: Vec<i16>,
    size: usize,
}

impl Out {
    pub fn open(rate: u32) -> Result<Self, String> {
        let f = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 2, nSamplesPerSec: rate, nAvgBytesPerSec: rate * 4, nBlockAlign: 4, wBitsPerSample: 16, cbSize: 0 };
        let mut h = HWAVEOUT::default();
        // SAFETY: `f` vive durante la llamada y el aviso se cierra al final.
        unsafe {
            let ev = CreateEventW(None, false, false, None).map_err(|e| e.message())?;
            if waveOutOpen(Some(&mut h), WAVE_MAPPER, &f, Some(ev.0 as usize), None, CALLBACK_EVENT) != 0 {
                let _ = CloseHandle(ev);
                return Err("No hay ninguna salida de sonido".into());
            }
            let bufs = (0..BUFFERS).map(|_| Buf { hdr: Box::default(), data: Vec::new(), busy: false }).collect();
            Ok(Self { h, ev, bufs, next: Vec::new(), size: (rate as usize / 25) * 2 })
        }
    }
    fn free(&mut self) -> Option<usize> {
        for b in &mut self.bufs {
            // SAFETY: Windows escribe en `dwFlags` desde otro hilo.
            if b.busy && unsafe { std::ptr::read_volatile(&raw const b.hdr.dwFlags) } & DONE != 0 {
                // SAFETY: ya no lo usa.
                unsafe { waveOutUnprepareHeader(self.h, &mut *b.hdr, size_of::<WAVEHDR>() as u32) };
                b.busy = false;
            }
        }
        self.bufs.iter().position(|b| !b.busy)
    }
    fn send(&mut self, stop: &AtomicBool) -> Result<(), String> {
        let i = loop {
            if stop.load(Relaxed) {
                return Ok(());
            }
            match self.free() {
                Some(i) => break i,
                // SAFETY: espera a que acabe algun bloque.
                None => drop(unsafe { WaitForSingleObject(self.ev, 100) }),
            }
        };
        let b = &mut self.bufs[i];
        b.data = std::mem::take(&mut self.next);
        *b.hdr = WAVEHDR { lpData: windows::core::PSTR(b.data.as_mut_ptr().cast()), dwBufferLength: (b.data.len() * 2) as u32, ..Default::default() };
        // SAFETY: `hdr` y `data` no se mueven mientras `busy`.
        let ok = unsafe { waveOutPrepareHeader(self.h, &mut *b.hdr, size_of::<WAVEHDR>() as u32) == 0 && waveOutWrite(self.h, &mut *b.hdr, size_of::<WAVEHDR>() as u32) == 0 };
        b.busy = ok;
        if ok { Ok(()) } else { Err("Se ha perdido la salida de sonido".into()) }
    }
    pub fn write(&mut self, s: &[i16], stop: &AtomicBool) -> Result<(), String> {
        self.next.extend_from_slice(s);
        if self.next.len() >= self.size {
            self.send(stop)?;
        }
        Ok(())
    }
    /// Fotogramas entregados que aun no se han oido, contando enteros los bloques a medias.
    pub fn waiting(&self) -> u64 {
        // SAFETY: como en `free`.
        let n: usize = self.bufs.iter().filter(|b| b.busy && unsafe { std::ptr::read_volatile(&raw const b.hdr.dwFlags) } & DONE == 0).map(|b| b.data.len()).sum();
        ((n + self.next.len()) / 2) as u64
    }
    pub fn flush(&mut self) {
        self.next.clear();
        // SAFETY: da por acabados todos los bloques.
        unsafe { waveOutReset(self.h) };
        self.free();
    }
    pub fn drain(&mut self, stop: &AtomicBool) {
        if !self.next.is_empty() {
            let _ = self.send(stop);
        }
        while self.waiting() > 0 && !stop.load(Relaxed) {
            // SAFETY: espera al siguiente bloque.
            unsafe { WaitForSingleObject(self.ev, 50) };
        }
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        self.flush();
        // SAFETY: no queda ningun bloque en uso.
        unsafe {
            waveOutClose(self.h);
            let _ = CloseHandle(self.ev);
        }
    }
}
