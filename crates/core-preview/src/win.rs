//! Lo que Windows ya sabe dibujar: los PDF, y las miniaturas que usa el Explorador para videos y documentos.

use std::path::Path;

use windows::core::{Result, HSTRING};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Storage::StorageFile;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY};

/// Una vez por hilo.
pub fn start() {
    // SAFETY: no necesita nada; que ya estuviera hecho no es un error.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

/// Estas funciones solo entienden rutas completas, con barras invertidas y sin «..».
fn whole(p: &Path) -> HSTRING {
    HSTRING::from(std::path::absolute(p).unwrap_or_else(|_| p.into()).as_os_str())
}

/// Un PDF abierto, para ir pidiendo paginas.
pub struct Pdf(PdfDocument);

impl Pdf {
    pub fn open(p: &Path) -> Result<Self> {
        let f = StorageFile::GetFileFromPathAsync(&whole(p))?.join()?;
        Ok(Self(PdfDocument::LoadFromFileAsync(&f)?.join()?))
    }
    pub fn sizes(&self) -> Result<Vec<(f32, f32)>> {
        (0..self.0.PageCount()?).map(|i| self.0.GetPage(i)?.Size().map(|s| (s.Width, s.Height))).collect()
    }
    /// En PNG. Con una sola medida, la otra sale en proporcion.
    pub fn page(&self, i: u32, width: u32) -> Result<Vec<u8>> {
        let page = self.0.GetPage(i)?;
        let o = PdfPageRenderOptions::new()?;
        o.SetDestinationWidth(width)?;
        let m = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&m, &o)?.join()?;
        let n = m.Size()? as u32;
        let r = DataReader::CreateDataReader(&m.GetInputStreamAt(0)?)?;
        r.LoadAsync(n)?.join()?;
        let mut b = vec![0; n as usize];
        r.ReadBytes(&mut b)?;
        Ok(b)
    }
}

/// La miniatura del Explorador, si hay algo instalado que la haga. RGBA y medidas.
pub fn thumb(p: &Path, side: i32) -> Result<(Vec<u8>, [usize; 2])> {
    // SAFETY: llamadas normales de COM y GDI; todo lo que se pide se suelta al final.
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&whole(p), None)?;
        let h = f.GetImage(SIZE { cx: side, cy: side }, SIIGBF_THUMBNAILONLY)?;
        let mut b = BITMAP::default();
        GetObjectW(HGDIOBJ(h.0), size_of::<BITMAP>() as i32, Some((&raw mut b).cast()));
        let (w, hh) = (b.bmWidth, b.bmHeight.abs());
        let mut i = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -hh, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut px = vec![0u8; (w.max(0) * hh * 4) as usize];
        let dc = GetDC(None);
        let got = GetDIBits(dc, h, 0, hh as u32, Some(px.as_mut_ptr().cast()), &mut i, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(HGDIOBJ(h.0));
        if got == 0 || px.is_empty() {
            return Err(windows::core::Error::from_thread());
        }
        // Sin transparencia, el cuarto byte viene a cero en todas partes.
        let solid = px.chunks_exact(4).all(|c| c[3] == 0);
        for c in px.chunks_exact_mut(4) {
            c.swap(0, 2);
            if solid {
                c[3] = 255;
            }
        }
        Ok((px, [w as usize, hh as usize]))
    }
}
