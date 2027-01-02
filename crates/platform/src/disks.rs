//! Las particiones del equipo, montadas o no. La lista sale de `lsblk`; montarlas y soltarlas se le pide a UDisks2, como hace Dolphin, y es el
//! sistema quien pide la contraseña si hace falta.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use crate::{space, Drive};

/// Lo que no tiene archivos que enseñar.
const NOT_FILES: [&str; 8] = ["swap", "crypto_LUKS", "LVM2_member", "linux_raid_member", "squashfs", "zfs_member", "BitLocker", "erofs"];
/// Arranque, reserva de Windows, recuperacion y demas.
const INNER: [&str; 9] = [
    "c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "e3c9e316-0b5c-4db8-817d-f92df00215ae", "de94bba4-06d1-4d40-a16a-bfd50179d6ac", "21686148-6449-6e6f-744e-656564454649", "bc13c2ff-59e6-4262-a352-b275fd6f7172", "0657fd6d-a4ab-43c4-84e5-0933c84b4f4f",
    "0xef", "0x27", "0x12",
];

fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let o = Command::new(cmd).args(args).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).output().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { format!("falta el programa {cmd}") } else { e.to_string() })?;
    if o.status.success() {
        return Ok(String::from_utf8_lossy(&o.stdout).into_owned());
    }
    Err(String::from_utf8_lossy(&o.stderr).trim().to_string())
}

type Row = Vec<(String, String)>;

/// `CLAVE="valor"`, con los signos raros como `\x20`.
fn pairs(line: &str) -> Row {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some((k, r)) = rest.split_once("=\"") {
        let Some((v, r)) = r.split_once('"') else { break };
        let b = v.as_bytes();
        let (mut raw, mut i) = (Vec::new(), 0);
        while i < b.len() {
            match (b[i], b.get(i + 1), v.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok())) {
                (b'\\', Some(b'x'), Some(c)) => {
                    raw.push(c);
                    i += 4;
                }
                (c, ..) => {
                    raw.push(c);
                    i += 1;
                }
            }
        }
        out.push((k.trim().to_string(), String::from_utf8_lossy(&raw).into_owned()));
        rest = r;
    }
    out
}

fn get<'r>(r: &'r Row, k: &str) -> &'r str {
    r.iter().find(|x| x.0 == k).map_or("", |x| &x.1)
}

/// Donde esta montada, para quien la usa. `None`: es del sistema y no hay nada que ver.
fn place(points: &str) -> Option<PathBuf> {
    let all: Vec<&str> = points.lines().filter(|m| m.starts_with('/')).collect();
    if all.is_empty() {
        return if points.contains("SWAP") { None } else { Some(PathBuf::new()) };
    }
    if all.contains(&"/") {
        return Some("/".into());
    }
    let own = |m: &&&str| !["/boot", "/efi", "/var", "/snap", "/usr", "/opt", "/etc", "/tmp"].iter().any(|p| Path::new(m).starts_with(p));
    all.iter().filter(own).min_by_key(|m| m.len()).map(PathBuf::from)
}

fn round(n: u64) -> String {
    const G: f64 = (1u64 << 30) as f64;
    let g = n as f64 / G;
    if g >= 1000.0 { format!("{:.1} TB", g / 1024.0).replace('.', ",") } else if g >= 1.0 { format!("{g:.0} GB") } else { format!("{:.0} MB", g * 1024.0) }
}

fn parse(text: &str) -> Vec<Drive> {
    let mut out: Vec<Drive> = Vec::new();
    for r in text.lines().map(pairs) {
        let (fs, kind) = (get(&r, "FSTYPE"), get(&r, "TYPE"));
        let device = get(&r, "PATH").to_string();
        let Some(path) = place(if get(&r, "MOUNTPOINTS").is_empty() { get(&r, "MOUNTPOINT") } else { get(&r, "MOUNTPOINTS") }) else { continue };
        let mounted = !path.as_os_str().is_empty();
        let part = get(&r, "PARTTYPE");
        if NOT_FILES.contains(&fs) || !mounted && (fs.is_empty() || kind == "loop" && get(&r, "RM") != "1" || !part.is_empty() && INNER.iter().any(|p| part.starts_with(p))) || out.iter().any(|d| d.device == device) {
            continue;
        }
        let (label, plabel) = (get(&r, "LABEL").trim(), get(&r, "PARTLABEL").trim());
        // Los nombres que ponen solos los programas de particiones no dicen nada.
        let dull = |s: &str| s.is_empty() || ["basic data", "microsoft", "primary", "linux filesystem", "linux", "root", "disk"].iter().any(|d| s.to_lowercase().starts_with(d));
        let name = if path == Path::new("/") {
            "Sistema".into()
        } else if !label.is_empty() {
            label.into()
        } else if mounted && !["/media", "/run/media"].iter().any(|p| path.starts_with(p)) {
            path.file_name().unwrap_or_default().to_string_lossy().into_owned()
        } else if !dull(plabel) {
            plabel.into()
        } else {
            format!("Disco de {}", round(get(&r, "SIZE").parse().unwrap_or(0)))
        };
        let eject = path != Path::new("/") && (get(&r, "RM") == "1" || get(&r, "HOTPLUG") == "1" || kind == "rom");
        out.push(Drive { name, path, free: 0, total: 0, device, eject });
    }
    out
}

fn ask() -> String {
    let cols = |m: &str| format!("PATH,TYPE,FSTYPE,LABEL,PARTLABEL,PARTTYPE,SIZE,RM,HOTPLUG,{m}");
    // Las versiones de antes de 2021 solo dan un sitio.
    run("lsblk", &["-P", "-b", "-o", &cols("MOUNTPOINTS")]).or_else(|_| run("lsblk", &["-P", "-b", "-o", &cols("MOUNTPOINT")])).unwrap_or_default()
}

/// Lo montado donde los escritorios montan discos, este donde este: tambien las carpetas de red.
fn mounts(s: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for m in s.lines().filter_map(|l| l.split(' ').nth(1)) {
        let m = PathBuf::from(m.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\"));
        if ["/media", "/run/media", "/mnt"].iter().any(|p| m.starts_with(p) && m != Path::new(p)) && !out.contains(&m) {
            out.push(m);
        }
    }
    out
}

/// `lsblk` solo se ejecuta cuando algo se ha conectado, montado o soltado, y una vez mas por si aun no se sabia todo.
static LAST: Mutex<(String, Vec<Drive>, u8)> = Mutex::new((String::new(), Vec::new(), 0));

pub fn drives() -> Vec<Drive> {
    let read = |f: &str| std::fs::read_to_string(f).unwrap_or_default();
    let mounted = read("/proc/self/mounts");
    let now = format!("{}{mounted}", read("/proc/partitions"));
    let mut l = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if l.0 != now {
        l.0 = now;
        l.2 = 2;
    }
    if l.2 > 0 {
        l.2 -= 1;
        l.1 = parse(&ask());
    }
    let mut v = l.1.clone();
    drop(l);
    let own = |path: PathBuf, name: String| Drive { name, path, free: 0, total: 0, device: String::new(), eject: false };
    if !v.iter().any(|d| d.path == Path::new("/")) {
        v.insert(0, own("/".into(), "Sistema".into()));
    }
    for m in mounts(&mounted) {
        if !v.iter().any(|d| d.path == m) {
            let n = m.file_name().unwrap_or_default().to_string_lossy().into_owned();
            v.push(own(m, n));
        }
    }
    v.sort_by_key(|d| d.path != Path::new("/"));
    v.iter_mut().filter(|d| !d.path.as_os_str().is_empty()).for_each(|d| (d.free, d.total) = space(&d.path));
    v
}

fn explain(e: String) -> String {
    if e.contains("NotAuthorized") {
        "el sistema no ha dado permiso".into()
    } else if e.contains("DeviceBusy") || e.contains("target is busy") {
        "algo lo está usando: cierra lo que tengas abierto de ahí".into()
    } else {
        // «Error mounting /dev/x: GDBus.Error:org…Failed: lo que ha pasado».
        e.rsplit_once("UDisks2.Error.").and_then(|x| x.1.split_once(": ")).map_or(e.clone(), |x| x.1.to_string())
    }
}

/// Monta esa particion y dice donde. Puede tardar lo que tarde en escribirse la contraseña.
pub fn mount(device: &str) -> Result<PathBuf, String> {
    let r = run("udisksctl", &["mount", "-b", device]);
    let text = ask();
    // Puede que la haya montado otro mientras tanto: lo que cuenta es que lo este.
    match parse(&text).into_iter().find(|d| d.device == device).filter(|d| !d.path.as_os_str().is_empty()) {
        Some(d) => Ok(d.path),
        None => Err(r.map_or_else(explain, |s| s.trim().to_string())),
    }
}

pub fn unmount(device: &str) -> Result<(), String> {
    run("udisksctl", &["unmount", "-b", device]).map(drop).map_err(explain)
}

/// Desmonta todo lo del aparato donde esta esa particion, y lo apaga si se puede.
pub fn eject(device: &str) -> Result<(), String> {
    let one = |col: &str, d: &str| run("lsblk", &["-n", "-d", "-o", col, d]).map(|s| s.trim().to_string()).unwrap_or_default();
    let up = one("PKNAME", device);
    let disk = if up.is_empty() { device.to_string() } else { format!("/dev/{up}") };
    let list = run("lsblk", &["-P", "-o", "PATH,TYPE,MOUNTPOINT", &disk]).map_err(explain)?;
    for r in list.lines().map(pairs).filter(|r| !get(r, "MOUNTPOINT").is_empty()) {
        unmount(get(&r, "PATH"))?;
    }
    if one("TYPE", &disk) == "rom" {
        return run("eject", &[&disk]).map(drop).map_err(explain);
    }
    // Un lector de tarjetas no se apaga, pero ya desmontada se puede sacar.
    let _ = run("udisksctl", &["power-off", "-b", &disk]);
    Ok(())
}

/// Lo que se sabe de un disco, montado o no. Pregunta al sistema: fuera de la interfaz.
pub fn facts(d: &Drive) -> Vec<(&'static str, String)> {
    let one = |dev: &str| run("lsblk", &["-P", "-b", "-d", "-o", "PATH,TYPE,FSTYPE,LABEL,UUID,SIZE,RO,PKNAME,MODEL,TRAN,ROTA,MOUNTPOINT", dev]).ok().and_then(|t| t.lines().next().map(pairs)).unwrap_or_default();
    let part = if d.device.is_empty() { Row::new() } else { one(&d.device) };
    let up = get(&part, "PKNAME");
    let whole = if up.is_empty() { part.clone() } else { one(&format!("/dev/{up}")) };
    about(d, &part, &whole, &std::fs::read_to_string("/proc/self/mounts").unwrap_or_default())
}

fn about(d: &Drive, part: &Row, whole: &Row, mounts: &str) -> Vec<(&'static str, String)> {
    // De donde viene lo montado, como es y si se puede escribir. Con dos en el mismo sitio, vale el ultimo.
    let clear = |t: &str| t.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\");
    let on = mounts.lines().rev().map(|l| l.split(' ').collect::<Vec<_>>()).find(|w| w.len() > 3 && !d.path.as_os_str().is_empty() && Path::new(&clear(w[1])) == d.path);
    let (from, fs, ro) = on.map_or_else(Default::default, |w| (clear(w[0]), w[2].to_string(), w[3].split(',').any(|o| o == "ro")));
    let fs = match (get(part, "FSTYPE"), fs.as_str()) {
        ("", "fuseblk") => "ntfs".to_string(),
        ("", f) => f.to_string(),
        (f, _) => f.to_string(),
    };
    let how = match (get(whole, "TRAN"), get(whole, "TYPE"), get(whole, "ROTA")) {
        (_, "rom", _) => "Lector de CD o DVD",
        ("usb", ..) => "USB",
        ("nvme", ..) => "SSD NVMe",
        ("sata" | "ata", _, "0") => "SSD SATA",
        ("sata" | "ata", ..) => "Disco duro SATA",
        ("mmc", ..) => "Tarjeta de memoria",
        _ => "",
    };
    let size = get(part, "SIZE").parse().map_or(String::new(), round);
    let v = [
        ("Etiqueta", get(part, "LABEL").trim().to_string()),
        ("Montado en", if d.path.as_os_str().is_empty() { "Sin montar".into() } else { d.path.display().to_string() }),
        ("Sistema de archivos", fs),
        ("Dispositivo", if d.device.is_empty() { from } else { d.device.clone() }),
        ("Tamaño de la partición", size),
        ("Solo lectura", if ro || get(part, "RO") == "1" { "Sí".into() } else { String::new() }),
        ("Modelo", get(whole, "MODEL").trim().to_string()),
        ("Conexión", how.into()),
        ("UUID", get(part, "UUID").to_string()),
    ];
    v.into_iter().filter(|x| !x.1.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particiones() {
        let r = |path: &str, kind: &str, fs: &str, label: &str, pl: &str, pt: &str, size: u64, rm: u8, m: &str| format!("PATH=\"{path}\" TYPE=\"{kind}\" FSTYPE=\"{fs}\" LABEL=\"{label}\" PARTLABEL=\"{pl}\" PARTTYPE=\"{pt}\" SIZE=\"{size}\" RM=\"{rm}\" HOTPLUG=\"{rm}\" MOUNTPOINTS=\"{m}\"\n");
        const G: u64 = 1 << 30;
        let basic = "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7";
        let t = [
            r("/dev/nvme0n1", "disk", "", "", "", "", 500 * G, 0, ""),
            r("/dev/nvme0n1p1", "part", "vfat", "", "EFI", "c12a7328-f81f-11d2-ba4b-00a0c93ec93b", G, 0, "/boot/efi"),
            r("/dev/nvme0n1p2", "part", "", "", "Microsoft\\x20reserved", "e3c9e316-0b5c-4db8-817d-f92df00215ae", G, 0, ""),
            r("/dev/nvme0n1p3", "part", "ntfs", "Windows", "Basic\\x20data\\x20partition", basic, 200 * G, 0, ""),
            r("/dev/nvme0n1p4", "part", "ntfs", "", "", "de94bba4-06d1-4d40-a16a-bfd50179d6ac", G, 0, ""),
            r("/dev/nvme0n1p5", "part", "ext4", "", "", "", 90 * G, 0, "/"),
            r("/dev/nvme0n1p6", "part", "btrfs", "", "", "", 90 * G, 0, "/var/log\\x0a/home"),
            r("/dev/nvme0n1p7", "part", "swap", "", "", "", 8 * G, 0, "[SWAP]"),
            r("/dev/sda1", "part", "ntfs", "", "Basic\\x20data\\x20partition", basic, 931 * G, 0, ""),
            r("/dev/sda2", "part", "ext4", "Mis\\x20cosas\\x20\\xc3\\xb1", "", "", 90 * G, 0, "/datos/ñ y m\\xc3\\xa1s"),
            r("/dev/sdb1", "part", "exfat", "PINCHO", "", "0x7", 60 * G, 1, "/run/media/david/PINCHO"),
            r("/dev/loop1", "loop", "squashfs", "", "", "", G, 0, "/snap/x/1"),
            r("/dev/sdc1", "part", "crypto_LUKS", "", "", "", G, 1, ""),
        ]
        .concat();
        let v: Vec<(String, String, String, bool)> = parse(&t).into_iter().map(|d| (d.device, d.name, d.path.display().to_string(), d.eject)).collect();
        let w = |d: &str, n: &str, p: &str, e| (d.to_string(), n.to_string(), p.to_string(), e);
        assert_eq!(
            v,
            [
                w("/dev/nvme0n1p3", "Windows", "", false),
                w("/dev/nvme0n1p5", "Sistema", "/", false),
                w("/dev/nvme0n1p6", "home", "/home", false),
                w("/dev/sda1", "Disco de 931 GB", "", false),
                w("/dev/sda2", "Mis cosas ñ", "/datos/ñ y más", false),
                w("/dev/sdb1", "PINCHO", "/run/media/david/PINCHO", true),
            ]
        );
    }

    #[test]
    fn propiedades() {
        let d = Drive { name: "PINCHO".into(), path: "/run/media/d/MI PINCHO".into(), free: 0, total: 0, device: "/dev/sdb1".into(), eject: true };
        let (part, whole) = (pairs("FSTYPE=\"exfat\" LABEL=\"MI\\x20PINCHO\" UUID=\"12-34\" SIZE=\"64424509440\" RO=\"0\" TYPE=\"part\""), pairs("TYPE=\"disk\" MODEL=\"Ultra\" TRAN=\"usb\" ROTA=\"1\""));
        let v = about(&d, &part, &whole, "/dev/sdb1 /run/media/d/MI\\040PINCHO exfat ro,relatime 0 0\n");
        let at = |k: &str| v.iter().find(|x| x.0 == k).map_or("", |x| x.1.as_str());
        assert_eq!([at("Etiqueta"), at("Sistema de archivos"), at("Tamaño de la partición"), at("Solo lectura"), at("Conexión"), at("Modelo")], ["MI PINCHO", "exfat", "60 GB", "Sí", "USB", "Ultra"]);
        // Una carpeta de red no tiene particion.
        let n = Drive { path: "/mnt/nas".into(), device: String::new(), ..d };
        assert_eq!(about(&n, &Row::new(), &Row::new(), "//nas/x /mnt/nas cifs rw 0 0\n"), [("Montado en", "/mnt/nas".into()), ("Sistema de archivos", "cifs".into()), ("Dispositivo", "//nas/x".into())]);
    }

    #[test]
    fn lo_montado_a_mano() {
        let v = mounts("/dev/a / ext4 rw 0 0\n//nas/x /mnt/nas\\040viejo cifs rw 0 0\ntmpfs /run tmpfs rw 0 0\n/dev/b /run/media/d/USB vfat rw 0 0\n");
        assert_eq!(v, [PathBuf::from("/mnt/nas viejo"), "/run/media/d/USB".into()]);
    }

    #[test]
    fn errores() {
        assert_eq!(explain("Error mounting /dev/sdb1: GDBus.Error:org.freedesktop.UDisks2.Error.NotAuthorizedDismissed: Not authorized".into()), "el sistema no ha dado permiso");
        assert_eq!(explain("Error mounting /dev/sdb1: GDBus.Error:org.freedesktop.UDisks2.Error.Failed: wrong fs type".into()), "wrong fs type");
    }
}
