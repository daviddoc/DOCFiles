//! Los iconos que Windows enseña en el Explorador.

use std::path::Path;

use windows::core::HSTRING;
use windows::Win32::Graphics::Gdi::{DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHGetImageList, SHGetStockIconInfo, SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHGSI_SYSICONINDEX, SHIL_EXTRALARGE, SHIL_JUMBO, SHIL_LARGE, SHIL_SMALL, SHSTOCKICONINFO, SIID_RECYCLER};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

pub enum Of<'a> {
    /// Un archivo cualquiera con esa extension; no hace falta que exista.
    Ext(&'a str),
    Folder,
    /// Algo concreto: un disco, o una carpeta con su propio icono.
    Path(&'a Path),
    Trash,
}

/// Se llama siempre desde el mismo hilo, que no es el de la ventana.
pub fn icon(of: Of, px: u32) -> Option<([usize; 2], Vec<u8>)> {
    // SAFETY: estructuras propias del tamaño que se dice, y cada icono se destruye.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let index = if let Of::Trash = of {
            let mut s = SHSTOCKICONINFO { cbSize: size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
            SHGetStockIconInfo(SIID_RECYCLER, SHGSI_SYSICONINDEX, &mut s).ok()?;
            s.iSysImageIndex
        } else {
            let (name, attr, flags) = match of {
                Of::Ext(e) => (HSTRING::from(format!("x.{e}")), FILE_ATTRIBUTE_NORMAL, SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES),
                Of::Folder => (HSTRING::from("carpeta"), FILE_ATTRIBUTE_DIRECTORY, SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES),
                Of::Path(p) => (HSTRING::from(p), FILE_ATTRIBUTE_NORMAL, SHGFI_SYSICONINDEX),
                Of::Trash => return None,
            };
            let mut i = SHFILEINFOW::default();
            if SHGetFileInfoW(&name, attr, Some(&mut i), size_of::<SHFILEINFOW>() as u32, flags) == 0 {
                return None;
            }
            i.iIcon
        };
        let list: IImageList = SHGetImageList(match px {
            0..=16 => SHIL_SMALL,
            17..=32 => SHIL_LARGE,
            33..=48 => SHIL_EXTRALARGE,
            _ => SHIL_JUMBO,
        } as i32)
        .ok()?;
        let h = list.GetIcon(index, ILD_TRANSPARENT.0).ok()?;
        let r = pixels(h).map(tight);
        let _ = DestroyIcon(h);
        r
    }
}

/// A 256 puntos, los iconos que no llegan a tanto vienen pequeños en una esquina: se quita lo que sobra.
fn tight((size, b): ([usize; 2], Vec<u8>)) -> ([usize; 2], Vec<u8>) {
    let [w, h] = size;
    let used = b.chunks_exact(4).enumerate().filter(|(_, p)| p[3] > 0).map(|(i, _)| (i % w).max(i / w) + 1).max().unwrap_or(0);
    if w < 256 || h < 256 || used == 0 || used > 64 {
        return (size, b);
    }
    let n = if used <= 48 { 48 } else { 64 };
    ([n, n], (0..n).flat_map(|y| b[y * w * 4..(y * w + n) * 4].iter().copied()).collect())
}

unsafe fn pixels(h: HICON) -> Option<([usize; 2], Vec<u8>)> {
    let mut i = ICONINFO::default();
    GetIconInfo(h, &mut i).ok()?;
    let read = |b: HBITMAP| {
        let mut m = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some((&raw mut m).cast())) == 0 {
            return None;
        }
        let (w, h) = (m.bmWidth, m.bmHeight);
        let mut out = vec![0u8; (w * h * 4) as usize];
        // Alto negativo: de arriba abajo.
        let mut head = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(out.as_mut_ptr().cast()), &mut head, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (n == h).then_some(([w as usize, h as usize], out))
    };
    let color = read(i.hbmColor);
    let mask = read(i.hbmMask);
    let _ = DeleteObject(i.hbmColor.into());
    let _ = DeleteObject(i.hbmMask.into());
    let (size, mut b) = color?;
    // Los iconos antiguos no llevan transparencia propia: la dice la mascara.
    let plain = b.chunks_exact(4).all(|p| p[3] == 0);
    for (n, p) in b.chunks_exact_mut(4).enumerate() {
        p.swap(0, 2);
        if plain {
            p[3] = if mask.as_ref().is_some_and(|m| m.1.get(n * 4).is_some_and(|v| *v != 0)) { 0 } else { 255 };
        }
    }
    Some((size, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn iconos() {
        for (of, px) in [(Of::Folder, 16), (Of::Folder, 48), (Of::Ext("txt"), 32), (Of::Path(Path::new("C:\\")), 32), (Of::Trash, 16), (Of::Folder, 128), (Of::Ext("txt"), 96)] {
            let (s, b) = icon(of, px).expect("sin icono");
            assert!(s[0] >= 16 && b.len() == s[0] * s[1] * 4 && b.chunks_exact(4).any(|p| p[3] > 0));
        }
    }
}
