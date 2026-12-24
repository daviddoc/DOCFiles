//! Lo que el sistema sabe de un archivo y no dice la biblioteca de Rust: su dueño, lo que ocupa de verdad y en que disco esta.

use std::path::{Path, PathBuf};

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Stat {
    pub owner: String,
    pub group: String,
    /// Si se le pueden cambiar los permisos.
    pub mine: bool,
    /// Lo que ocupa en el disco.
    pub disk: Option<u64>,
    /// Con cuantos nombres esta el mismo archivo.
    pub links: u64,
    pub volume: Option<Volume>,
    /// En Windows: quien tiene acceso, y a que.
    pub access: Vec<(String, String)>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Volume {
    pub root: PathBuf,
    /// ext4, NTFS…
    pub kind: String,
    pub free: u64,
    pub total: u64,
    /// Si guarda los permisos de Linux.
    pub modes: bool,
}

#[cfg(target_os = "linux")]
pub fn stat(p: &Path) -> Stat {
    use std::os::unix::fs::MetadataExt;
    let Ok(m) = std::fs::symlink_metadata(p) else { return Stat::default() };
    // SAFETY: solo pregunta quien somos.
    let me = unsafe { libc::geteuid() };
    let mine = me == 0 || me == m.uid();
    Stat { owner: name("/etc/passwd", m.uid()), group: name("/etc/group", m.gid()), mine, disk: Some(m.blocks() * 512), links: if m.is_dir() { 1 } else { m.nlink() }, volume: volume(p), access: Vec::new() }
}

/// Los de la casa estan en esos archivos; a los de una red se les pregunta al sistema.
#[cfg(target_os = "linux")]
fn name(file: &str, id: u32) -> String {
    let own = std::fs::read_to_string(file).ok().and_then(|t| t.lines().find_map(|l| { let mut v = l.split(':'); let n = v.next()?; (v.nth(1)? == id.to_string()).then(|| n.to_string()) }));
    let ask = || {
        let o = std::process::Command::new("getent").args([if file.ends_with("group") { "group" } else { "passwd" }, &id.to_string()]).output().ok()?;
        String::from_utf8_lossy(&o.stdout).split(':').next().map(str::to_string).filter(|n| !n.is_empty())
    };
    own.or_else(ask).unwrap_or_else(|| id.to_string())
}

#[cfg(target_os = "linux")]
fn volume(p: &Path) -> Option<Volume> {
    use std::os::unix::ffi::OsStrExt;
    // Un enlace se guarda donde esta el, no a donde lleva.
    let real = p.parent().and_then(|d| Some(d.canonicalize().ok()?.join(p.file_name()?))).filter(|_| !p.is_dir()).or_else(|| p.canonicalize().ok())?;
    let (root, kind) = mount(&std::fs::read_to_string("/proc/self/mounts").ok()?, &real)?;
    let c = std::ffi::CString::new(root.as_os_str().as_bytes()).ok()?;
    // SAFETY: estructura a cero, que rellena la llamada, y cadena acabada en cero.
    let s = unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(c.as_ptr(), &mut s) == 0).then_some(s)
    }?;
    let one = s.f_frsize as u64;
    let modes = !["vfat", "msdos", "exfat", "ntfs", "ntfs3", "fuseblk", "cifs", "smb3", "iso9660", "udf"].contains(&kind.as_str());
    Some(Volume { root, kind: if kind == "fuseblk" { "ntfs".into() } else { kind }, free: s.f_bavail as u64 * one, total: s.f_blocks as u64 * one, modes })
}

/// El montaje mas cercano. Los signos raros van como `\040`.
#[cfg(target_os = "linux")]
fn mount(list: &str, p: &Path) -> Option<(PathBuf, String)> {
    let clear = |t: &str| {
        let mut out = String::new();
        let mut rest = t;
        while let Some((a, b)) = rest.split_once('\\') {
            out += a;
            match b.get(..3).and_then(|n| u8::from_str_radix(n, 8).ok()) {
                Some(c) => {
                    out.push(char::from(c));
                    rest = &b[3..];
                }
                None => {
                    out.push('\\');
                    rest = b;
                }
            }
        }
        out + rest
    };
    // Con dos en el mismo sitio, vale el ultimo.
    list.lines().filter_map(|l| { let mut w = l.split(' '); Some((PathBuf::from(clear(w.nth(1)?)), w.next()?.to_string())) }).filter(|m| p.starts_with(&m.0)).max_by_key(|m| m.0.as_os_str().len())
}

#[cfg(windows)]
pub use win::{dialog, stat};

#[cfg(windows)]
mod win {
    use super::*;
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::Foundation::{GetLastError, LocalFree, HLOCAL, NO_ERROR};
    use windows::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows::Win32::Security::{GetAce, LookupAccountSidW, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SID_NAME_USE};
    use windows::Win32::Storage::FileSystem::{GetCompressedFileSizeW, GetDiskFreeSpaceExW, GetVolumeInformationW, GetVolumePathNameW, INVALID_FILE_SIZE};

    fn who(s: PSID) -> String {
        let (mut n, mut d, mut a, mut b, mut k) = ([0u16; 256], [0u16; 256], 256, 256, SID_NAME_USE::default());
        // SAFETY: huecos del tamaño que se dice; el SID vive mientras vive su descriptor.
        match unsafe { LookupAccountSidW(None, s, Some(PWSTR(n.as_mut_ptr())), &mut a, Some(PWSTR(d.as_mut_ptr())), &mut b, &mut k) } {
            Ok(()) => String::from_utf16_lossy(&n[..a as usize]),
            Err(_) => "Una cuenta que ya no existe".into(),
        }
    }

    fn can(mask: u32) -> &'static str {
        const FULL: u32 = 0x1F_01FF;
        // Los que se heredan sin concretar van en los bits altos.
        if mask & FULL == FULL || mask & 0x1000_0000 != 0 {
            "Control total"
        } else if mask & 0x1_0116 == 0x1_0116 {
            "Leer, escribir y borrar"
        } else if mask & 0x116 == 0x116 || mask & 0x4000_0000 != 0 {
            "Leer y escribir"
        } else if mask & 0x1 != 0 || mask & 0x8000_0000 != 0 {
            "Leer"
        } else {
            "Permisos especiales"
        }
    }

    pub fn stat(p: &Path) -> Stat {
        let h = HSTRING::from(p);
        let mut s = Stat { links: 1, mine: true, ..Default::default() };
        // SAFETY: punteros vivos durante cada llamada; el descriptor se suelta al final, con todo lo suyo ya leido.
        unsafe {
            let mut high = 0;
            if p.is_file() {
                let low = GetCompressedFileSizeW(&h, Some(&mut high));
                if low != INVALID_FILE_SIZE || GetLastError() == NO_ERROR {
                    s.disk = Some(u64::from(high) << 32 | u64::from(low));
                }
            }
            let (mut owner, mut acl, mut sd) = (PSID::default(), std::ptr::null_mut::<ACL>(), PSECURITY_DESCRIPTOR::default());
            if GetNamedSecurityInfoW(&h, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, Some(&mut owner), None, Some(&mut acl), None, &mut sd) == NO_ERROR {
                if !owner.is_invalid() {
                    s.owner = who(owner);
                }
                for i in 0..if acl.is_null() { 0 } else { u32::from((*acl).AceCount) } {
                    let mut ace = std::ptr::null_mut();
                    if GetAce(acl, i, &mut ace).is_err() {
                        break;
                    }
                    let kind = (*ace.cast::<ACE_HEADER>()).AceType;
                    if kind > 1 {
                        continue;
                    }
                    let a = ace.cast::<ACCESS_ALLOWED_ACE>();
                    let name = who(PSID((&raw mut (*a).SidStart).cast()));
                    let what = if kind == 1 { format!("Prohibido: {}", can((*a).Mask).to_lowercase()) } else { can((*a).Mask).to_string() };
                    if !s.access.contains(&(name.clone(), what.clone())) {
                        s.access.push((name, what));
                    }
                }
                LocalFree(Some(HLOCAL(sd.0)));
            }
            let mut root = [0u16; 300];
            if GetVolumePathNameW(&h, &mut root).is_ok() {
                let n = root.iter().position(|c| *c == 0).unwrap_or(0);
                let r = HSTRING::from_wide(&root[..n]);
                let (mut free, mut total, mut kind) = (0, 0, [0u16; 32]);
                if GetDiskFreeSpaceExW(&r, Some(&mut free), Some(&mut total), None).is_ok() {
                    let _ = GetVolumeInformationW(&r, None, None, None, None, Some(&mut kind));
                    let k = kind.iter().position(|c| *c == 0).unwrap_or(0);
                    s.volume = Some(Volume { root: PathBuf::from(r.to_string_lossy()), kind: String::from_utf16_lossy(&kind[..k]), free, total, modes: false });
                }
            }
        }
        s
    }

    /// Las propiedades de Windows, con su seguridad y sus versiones anteriores.
    pub fn dialog(p: &Path) -> Result<(), String> {
        use windows::Win32::UI::Shell::{SHObjectProperties, SHOP_FILEPATH};
        // SAFETY: cadena acabada en cero.
        if unsafe { SHObjectProperties(None, SHOP_FILEPATH, &HSTRING::from(p), None) }.as_bool() { Ok(()) } else { Err("Windows no ha podido abrir sus propiedades".into()) }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn de_quien_es_y_en_que_disco() {
        let l = "/dev/a / ext4 rw 0 0\n/dev/b /media/ana/Mi\\040disco ntfs3 rw 0 0\n/dev/c /media ext4 rw 0 0\n";
        let at = |p: &str| mount(l, Path::new(p)).unwrap();
        assert_eq!(at("/media/ana/Mi disco/x"), ("/media/ana/Mi disco".into(), "ntfs3".into()));
        assert_eq!((at("/media/ana/x").0, at("/mediana").0), ("/media".into(), "/".into()));
        let s = stat(Path::new("/etc/passwd"));
        assert_eq!((s.owner.as_str(), s.group.as_str(), s.links), ("root", "root", 1));
        assert!(s.volume.is_some_and(|v| v.total > 0));
    }
}
