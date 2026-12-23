//! Que disco es cada ruta y si es de los que giran.

use std::path::Path;

/// Un numero por servidor.
pub fn server(p: &Path) -> Option<u64> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let a = core_remote::Addr::parse(p)?;
    let mut h = DefaultHasher::new();
    a.key.hash(&mut h);
    Some(h.finish())
}

/// Un numero por disco. Dos trabajos con algun disco en comun van uno detras de otro.
#[cfg(unix)]
pub fn id(p: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    p.ancestors().find_map(|a| std::fs::metadata(a).ok()).map_or(0, |m| m.dev())
}
#[cfg(windows)]
pub fn id(p: &Path) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    p.components().next().map(|c| c.as_os_str().to_ascii_lowercase()).hash(&mut h);
    h.finish()
}

/// Cuantos archivos copiar a la vez: varios si los dos discos son SSD; de uno en uno si alguno gira, es de red o no se sabe.
pub fn threads(a: &Path, b: &Path) -> usize {
    if spins(a) == Some(false) && spins(b) == Some(false) { 4 } else { 1 }
}

#[cfg(target_os = "linux")]
fn spins(p: &Path) -> Option<bool> {
    let d = id(p);
    let (mut major, mut minor) = (libc::major(d), libc::minor(d));
    if major == 0 {
        // Btrfs y otros dan un numero inventado: el disco de verdad esta en la tabla de montajes.
        use std::os::unix::fs::MetadataExt;
        let key = format!("{major}:{minor}");
        let t = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
        let line = t.lines().find(|l| l.split(' ').nth(2) == Some(&key))?;
        let dev = line.split(" - ").nth(1)?.split(' ').nth(1)?;
        let r = std::fs::metadata(dev).ok()?.rdev();
        (major, minor) = (libc::major(r), libc::minor(r));
    }
    let dir = std::fs::canonicalize(format!("/sys/dev/block/{major}:{minor}")).ok()?;
    // Una particion no lo dice; lo dice su disco, que es la carpeta de encima.
    let s = [dir.as_path(), dir.parent()?].iter().find_map(|d| std::fs::read_to_string(d.join("queue/rotational")).ok())?;
    Some(s.trim() == "1")
}

#[cfg(windows)]
fn spins(p: &Path) -> Option<bool> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Ioctl::*;
    use windows::Win32::System::IO::DeviceIoControl;
    let std::path::Component::Prefix(x) = p.components().next()? else { return None };
    let (std::path::Prefix::Disk(l) | std::path::Prefix::VerbatimDisk(l)) = x.kind() else { return None };
    // SAFETY: estructuras con su tamano; sin pedir acceso, solo se consulta.
    unsafe {
        let h = CreateFileW(&HSTRING::from(format!("\\\\.\\{}:", l as char)), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None).ok()?;
        let q = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty, QueryType: PropertyStandardQuery, ..Default::default() };
        let mut d = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
        let mut n = 0;
        let r = DeviceIoControl(
            h, IOCTL_STORAGE_QUERY_PROPERTY, Some((&q as *const STORAGE_PROPERTY_QUERY).cast()), size_of_val(&q) as u32,
            Some((&mut d as *mut DEVICE_SEEK_PENALTY_DESCRIPTOR).cast()), size_of_val(&d) as u32, Some(&mut n), None,
        );
        let _ = CloseHandle(h);
        r.ok()?;
        Some(d.IncursSeekPenalty)
    }
}
