//! SMB en Windows: lo hace el sistema. Aqui solo se enseñan las carpetas compartidas de un equipo y se le da la cuenta.

use std::io;
use std::path::{Component, Path, Prefix};

use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_MORE_DATA, WIN32_ERROR};
use windows::Win32::NetworkManagement::NetManagement::NetApiBufferFree;
use windows::Win32::NetworkManagement::WNet::*;
use windows::Win32::Security::Credentials::*;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, NetShareEnum, SHARE_INFO_1};

use crate::{need, secret, Item};

/// El equipo de `\\equipo\...`.
fn host(p: &Path) -> Option<&str> {
    p.to_str()?.strip_prefix(r"\\")?.split('\\').next().filter(|h| !h.is_empty())
}

/// El equipo, si la ruta no baja a ninguna de sus carpetas compartidas.
pub fn bare(p: &Path) -> Option<&str> {
    let s = p.to_str()?.strip_prefix(r"\\")?.trim_end_matches('\\');
    (!s.is_empty() && !s.contains('\\')).then_some(s)
}

/// Una letra de unidad que lleva a otro equipo.
pub fn mapped(p: &Path) -> bool {
    let Some(Component::Prefix(x)) = p.components().next() else { return false };
    let (Prefix::Disk(l) | Prefix::VerbatimDisk(l)) = x.kind() else { return false };
    const REMOTE: u32 = 4;
    // SAFETY: solo lee.
    unsafe { GetDriveTypeW(&HSTRING::from(format!("{}:\\", l as char))) == REMOTE }
}

/// El equipo en el que esta, sea `\\equipo\carpeta` o una letra que lleva a ella.
pub fn server(p: &Path) -> Option<String> {
    if crate::is_unc(p) {
        return host(p).map(str::to_string);
    }
    if !mapped(p) {
        return None;
    }
    let letter = p.to_str()?.trim_start_matches(r"\\?\").get(..2)?;
    let mut to = [0u16; 512];
    let mut n = to.len() as u32;
    // SAFETY: escribe como mucho lo que se le dice que cabe.
    let r = unsafe { WNetGetConnectionW(&HSTRING::from(letter), Some(PWSTR(to.as_mut_ptr())), &mut n) };
    let to = String::from_utf16_lossy(&to[..to.iter().position(|c| *c == 0).unwrap_or(0)]);
    (r.0 == 0).then(|| host(Path::new(&to)).map(str::to_string)).flatten()
}

/// Las carpetas compartidas, sin las de administracion.
pub fn shares(h: &str) -> io::Result<Vec<Item>> {
    let name = HSTRING::from(format!(r"\\{h}"));
    let mut out = Vec::new();
    let mut resume = 0;
    loop {
        let (mut buf, mut n, mut total) = (std::ptr::null_mut(), 0, 0);
        // SAFETY: el sistema reserva la lista, que se copia y se libera.
        let r = unsafe { NetShareEnum(&name, 1, &mut buf, u32::MAX, &mut n, &mut total, Some(&mut resume)) };
        if r != 0 && r != ERROR_MORE_DATA.0 {
            return Err(hint(io::Error::from_raw_os_error(r as i32), true));
        }
        unsafe {
            for s in (0..n as usize).map(|i| &*buf.cast::<SHARE_INFO_1>().add(i)) {
                // Solo carpetas; las demas son impresoras y canales.
                if s.shi1_type.0 & 0xFF == 0 {
                    let name = s.shi1_netname.to_string().unwrap_or_default();
                    out.push(Item { hidden: name.ends_with('$'), name, dir: true, link: false, size: 0, modified: None });
                }
            }
            NetApiBufferFree(Some(buf.cast()));
        }
        if r == 0 {
            return Ok(out);
        }
    }
}

/// Si lo que pasa es que falta la cuenta, lo dice asi. `top`: es el equipo o una de sus carpetas compartidas, no algo de dentro.
pub fn hint(e: io::Error, top: bool) -> io::Error {
    match e.raw_os_error() {
        // Cuenta o contraseña malas, cuenta sin contraseña, bloqueada o caducada.
        Some(86 | 1326 | 1327 | 1330 | 1331 | 1909 | 2202) => need(true),
        Some(5) if top => need(false),
        // Windows no deja entrar como invitado.
        Some(1272) => need(false),
        Some(53 | 67 | 1231 | 1203) => io::Error::new(io::ErrorKind::HostUnreachable, "el equipo no contesta o no tiene esa carpeta compartida"),
        Some(1219) => io::Error::other("Windows ya está conectado a ese equipo con otro usuario"),
        _ => e,
    }
}

fn add(h: &str, user: &str, pass: &str) -> WIN32_ERROR {
    let mut name: Vec<u16> = format!("\\\\{h}\\IPC$\0").encode_utf16().collect();
    let r = NETRESOURCEW { dwType: RESOURCETYPE_ANY, lpRemoteName: PWSTR(name.as_mut_ptr()), ..Default::default() };
    // SAFETY: cadenas vivas mientras dura.
    unsafe { WNetAddConnection2W(&r, &HSTRING::from(pass), &HSTRING::from(user), CONNECT_TEMPORARY) }
}

pub fn login(p: &Path, user: &str, pass: &str) -> io::Result<()> {
    let h = host(p).ok_or(io::ErrorKind::InvalidInput)?;
    let mut r = add(h, user, pass);
    if r.0 == 1219 {
        cut(p);
        r = add(h, user, pass);
    }
    if r.0 != 0 {
        return Err(hint(io::Error::from_raw_os_error(r.0 as i32), true));
    }
    Ok(())
}

pub fn keep(p: &Path, user: &str, pass: &str) -> bool {
    let Some(h) = host(p) else { return false };
    // Como lo guardaria el propio Windows: vale tambien para el Explorador, y desde el arranque siguiente entra solo.
    let who = if user.contains(['\\', '@']) { user.to_string() } else { format!("{h}\\{user}") };
    let blob: Vec<u8> = pass.encode_utf16().flat_map(u16::to_le_bytes).collect();
    secret::write(HSTRING::from(h), CRED_TYPE_DOMAIN_PASSWORD, &who, &blob)
}

/// Corta las conexiones con ese equipo.
fn cut(p: &Path) {
    let Some(h) = host(p) else { return };
    let mut names = vec![format!(r"\\{h}\IPC$")];
    names.extend(shares(h).unwrap_or_default().into_iter().map(|s| format!(r"\\{h}\{}", s.name)));
    for n in names {
        // SAFETY: cadena viva. Sin forzar: lo que otro programa tenga abierto no se toca.
        let _ = unsafe { WNetCancelConnection2W(&HSTRING::from(n), Default::default(), false) };
    }
}

pub fn forget(p: &Path) {
    cut(p);
    if let Some(h) = host(p) {
        let _ = unsafe { CredDeleteW(PCWSTR(HSTRING::from(h).as_ptr()), CRED_TYPE_DOMAIN_PASSWORD, None) };
    }
}
