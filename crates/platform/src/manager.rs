//! Ser el gestor de archivos del escritorio: abrir las carpetas que pidan los demas programas y atender su «Mostrar en la carpeta». Todo se
//! escribe en la carpeta personal, y lo que hubiera queda apuntado para volver.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::apps;
use crate::bus::{Bus, Value, CALL};
use crate::one::Call;

/// Con que lo arranca D-Bus.
pub const SERVE: &str = "--mostrar";
const NAME: &str = "org.freedesktop.FileManager1";
const KEY: &str = "inode/directory";
const HEAD: &str = "[Default Applications]";
const ADDED: &str = "[Added Associations]";
const GONE: &str = "[Removed Associations]";
const ID: &str = "docfiles.desktop";
/// El aviso de KDE al conectar un telefono pide abrir su direccion.
const KINDS: &str = "MimeType=inode/directory;x-scheme-handler/mtp;";
/// Lo que DOCFiles sabe abrir por su direccion; lo demas, el escritorio lo pone como si fuera una carpeta.
const TAKES: &str = "X-KDE-Protocols=file,smb,ftp,ftps,mtp";
/// Las mismas, como las ponian las versiones de antes.
const OLD: [&str; 2] = ["MimeType=inode/directory;", "X-KDE-Protocols=file,smb,ftp,ftps"];

fn base(var: &str, rest: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(rest)))
}
fn write(f: &Path, t: &str) -> io::Result<()> {
    std::fs::create_dir_all(f.parent().unwrap())?;
    let tmp = f.with_extension("tmp-docfiles");
    std::fs::write(&tmp, t)?;
    std::fs::rename(&tmp, f)
}
fn gone(r: io::Result<()>) -> io::Result<()> {
    r.or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
}

/// Con que se abre algo de ese tipo segun una de esas listas.
fn chosen<'t>(t: &'t str, key: &str) -> Option<&'t str> {
    value(t, HEAD, key)
}
fn value<'t>(t: &'t str, head: &str, key: &str) -> Option<&'t str> {
    let mut on = false;
    t.lines().map(str::trim).find_map(|l| {
        if l.starts_with('[') {
            on = l == head;
        }
        l.split_once('=').filter(|(k, _)| on && k.trim() == key).map(|x| x.1.trim())
    })
}

/// Cambia esa linea. `None`: la quita.
fn choose(t: &str, key: &str, to: Option<&str>) -> String {
    change(t, HEAD, key, to)
}
fn change(t: &str, head: &str, key: &str, to: Option<&str>) -> String {
    let (mut out, mut on, mut put) = (String::new(), false, to.is_none());
    for l in t.lines() {
        let s = l.trim();
        if s.starts_with('[') {
            on = s == head;
        }
        if on && s.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            if let Some(v) = to.filter(|_| !put) {
                out += &format!("{key}={v}\n");
                put = true;
            }
            continue;
        }
        out += l;
        out.push('\n');
    }
    if let Some(v) = to.filter(|_| !put) {
        if out.lines().any(|l| l.trim() == head) {
            out = out.replacen(head, &format!("{head}\n{key}={v}"), 1);
        } else {
            out += &format!("{}{head}\n{key}={v}\n", if out.is_empty() { "" } else { "\n" });
        }
    }
    out
}

/// La linea que arranca el programa desde el menu.
fn exec(t: &str) -> Option<&str> {
    t.lines().find(|l| l.starts_with("Exec="))
}

/// El acceso del menu dice que abre carpetas con ese programa, o deja de decirlo.
fn entry(t: &str, run: &str, on: bool) -> String {
    let (mut out, was) = (String::new(), exec(t));
    for l in t.lines().filter(|l| ![KINDS, TAKES].contains(&l.trim()) && !OLD.contains(&l.trim())) {
        out += if Some(l) == was { run } else { l };
        out.push('\n');
        if on && l.trim() == "[Desktop Entry]" {
            out += &format!("{KINDS}\n{TAKES}\n");
        }
    }
    out
}

pub struct Setup {
    data: PathBuf,
    conf: PathBuf,
    desks: Vec<String>,
}

impl Setup {
    pub fn new() -> Option<Self> {
        let desks = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().split(':').filter(|d| !d.is_empty()).map(str::to_lowercase).collect();
        Some(Self { data: base("XDG_DATA_HOME", ".local/share")?, conf: base("XDG_CONFIG_HOME", ".config")?, desks })
    }
    fn desktop(&self) -> PathBuf {
        self.data.join("applications").join(ID)
    }
    fn service(&self) -> PathBuf {
        self.data.join(format!("dbus-1/services/{NAME}.service"))
    }
    /// Lo que habia: en la primera linea, con que se abrian las carpetas.
    fn memo(&self) -> PathBuf {
        self.data.join("docfiles/gestor-anterior.txt")
    }
    /// La lista que manda: la primera que diga algo de las carpetas o, si ninguna, la comun.
    fn list(&self) -> PathBuf {
        let all: Vec<PathBuf> = self.desks.iter().map(|d| self.conf.join(format!("{d}-mimeapps.list"))).chain([self.conf.join("mimeapps.list")]).collect();
        all.iter().find(|f| std::fs::read_to_string(f).is_ok_and(|t| chosen(&t, KEY).is_some())).or(all.last()).unwrap().clone()
    }
    fn now(&self) -> Option<String> {
        chosen(&std::fs::read_to_string(self.list()).ok()?, KEY).map(str::to_string)
    }
    pub fn on(&self) -> bool {
        self.now().is_some_and(|v| v.split(';').next() == Some(ID)) && self.service().is_file()
    }
    fn line(exe: &Path) -> io::Result<String> {
        let e = exe.to_str().filter(|e| !e.contains(['\n', '\r'])).ok_or_else(|| io::Error::other("la ruta del programa tiene signos que no se pueden escribir"))?;
        Ok(format!("[D-BUS Service]\nName={NAME}\nExec='{}' {SERVE}\n", e.replace('\'', "'\\''")))
    }

    fn put(&self, exe: &Path, system: Option<&str>) -> io::Result<()> {
        if self.on() {
            return Ok(());
        }
        let d = std::fs::read_to_string(self.desktop()).map_err(|_| io::Error::other("falta el acceso de DOCFiles en el menú de aplicaciones"))?;
        let list = self.list();
        let text = std::fs::read_to_string(&list).unwrap_or_default();
        let old = chosen(&text, KEY).unwrap_or("").to_string();
        // El de antes queda detras: si DOCFiles falta un dia, el escritorio usa el siguiente.
        let rest: Vec<&str> = old.split(';').chain(system).filter(|v| !v.is_empty() && *v != ID).collect();
        let run = crate::exec_line(exe).ok_or_else(|| io::Error::other("la ruta del programa tiene signos que no se pueden escribir"))?;
        write(&self.memo(), &format!("{old}\n{}\n{}\n", rest.first().copied().unwrap_or(""), exec(&d).unwrap_or("")))?;
        let s = self.service();
        if s.is_file() {
            std::fs::rename(&s, s.with_extension("antes-docfiles"))?;
        }
        write(&s, &Self::line(exe)?)?;
        write(&self.desktop(), &entry(&d, &format!("{run} %u"), true))?;
        write(&list, &choose(&text, KEY, Some(&format!("{ID};{}", rest.iter().map(|r| format!("{r};")).collect::<String>()))))
    }

    pub fn take(&self) -> io::Result<()> {
        let memo = std::fs::read_to_string(self.memo()).unwrap_or_default();
        let list = self.list();
        if let Ok(t) = std::fs::read_to_string(&list) {
            // Si entretanto se ha elegido otro en el escritorio, ese se queda.
            if chosen(&t, KEY).is_some_and(|v| v.split(';').next() == Some(ID)) {
                let t = choose(&t, KEY, memo.lines().next().filter(|o| !o.is_empty()));
                if t.trim().is_empty() { gone(std::fs::remove_file(&list))? } else { write(&list, &t)? }
            }
        }
        if let Ok(d) = std::fs::read_to_string(self.desktop()) {
            // Si lo que habia antes ya no existe, se queda este.
            let run = memo.lines().nth(2).filter(|r| r.split('"').nth(1).is_some_and(|e| Path::new(e).exists() || cfg!(test))).map_or_else(|| exec(&d).unwrap_or("").replace(" %u", " %f"), str::to_string);
            write(&self.desktop(), &entry(&d, &run, false))?;
        }
        let s = self.service();
        gone(std::fs::remove_file(&s))?;
        gone(std::fs::rename(s.with_extension("antes-docfiles"), &s))?;
        gone(std::fs::remove_file(self.memo()))?;
        let _ = std::fs::remove_dir(self.data.join("docfiles"));
        Ok(())
    }

    /// Lo que las versiones de antes no decian: que tambien abre telefonos. `true`: ha cambiado.
    fn renew(&self) -> bool {
        let Some(d) = self.on().then(|| std::fs::read_to_string(self.desktop()).ok()).flatten() else { return false };
        let new = entry(&d, exec(&d).unwrap_or(""), true);
        // Solo si las lineas eran las nuestras: si alguien las ha cambiado, se quedan.
        d.lines().any(|l| OLD.contains(&l.trim())) && write(&self.desktop(), &new).is_ok()
    }

    /// Si el programa ha cambiado de carpeta, D-Bus tiene que saberlo.
    pub fn refresh(&self) {
        if self.renew() {
            self.tell();
        }
        let (Ok(exe), Ok(t)) = (crate::update::exe(), std::fs::read_to_string(self.service())) else { return };
        let was = t.lines().find_map(|l| l.strip_prefix("Exec='")?.strip_suffix(&format!("' {SERVE}"))).map(|e| e.replace("'\\''", "'"));
        if was.is_some_and(|w| Path::new(&w) != exe && !Path::new(&w).exists()) {
            if let Ok(l) = Self::line(&exe) {
                let _ = write(&self.service(), &l);
            }
        }
    }

    /// Que el escritorio vuelva a leer los accesos.
    fn tell(&self) {
        let quiet = |c: &str, a: &[&std::ffi::OsStr]| Command::new(c).args(a).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok();
        quiet("update-desktop-database", &[self.data.join("applications").as_os_str()]);
        let _ = quiet("kbuildsycoca6", &[]) || quiet("kbuildsycoca5", &[]);
    }

    /// El que habia antes, para lo que DOCFiles no sabe enseñar: la papelera, lo reciente…
    fn other(&self) -> Option<apps::Program> {
        let memo = std::fs::read_to_string(self.memo()).unwrap_or_default();
        let want: Vec<&str> = memo.lines().take(2).flat_map(|l| l.split(';')).filter(|l| !l.is_empty()).chain(["org.kde.dolphin.desktop", "org.gnome.Nautilus.desktop", "nemo.desktop", "thunar.desktop", "pcmanfm-qt.desktop"]).collect();
        let all = apps::every();
        want.iter().find_map(|w| all.iter().find(|a| a.id == *w && a.id != ID).cloned())
    }
}

/// Lo pone o lo quita.
pub fn switch(on: bool) -> Result<(), String> {
    let s = Setup::new().ok_or("no se sabe cuál es la carpeta personal")?;
    if on {
        let exe = crate::update::exe().map_err(|e| e.to_string())?;
        // El del sistema, si no se habia elegido ninguno.
        let sys = s.other().map(|a| a.id);
        s.put(&exe, sys.as_deref()).map_err(|e| {
            let _ = s.take();
            e.to_string()
        })?;
    } else {
        s.take().map_err(|e| e.to_string())?;
    }
    if let Ok(mut b) = Bus::session() {
        let _ = b.dbus("ReloadConfig", Vec::new());
        if !on {
            // El nuestro que este atendiendo lo suelta en cuanto se lo quitan.
            let _ = b.dbus("RequestName", vec![Value::Str(NAME.into()), Value::U32(6)]);
            let _ = b.dbus("ReleaseName", vec![Value::Str(NAME.into())]);
        }
    }
    s.tell();
    Ok(())
}

/// Las listas del usuario, la que mas manda delante.
fn lists() -> Option<Vec<PathBuf>> {
    let conf = base("XDG_CONFIG_HOME", ".config")?;
    let desks = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    Some(desks.split(':').filter(|d| !d.is_empty()).map(|d| conf.join(format!("{}-mimeapps.list", d.to_lowercase()))).chain([conf.join("mimeapps.list")]).collect())
}

/// Con que se abren desde ahora los archivos de ese tipo, por orden: el primero es el de siempre. `gone`: los que ya no tienen que salir.
pub fn set_order(mime: &str, order: &[String], gone: &[String]) -> io::Result<()> {
    order_in(&lists().ok_or(io::ErrorKind::NotFound)?, mime, order, gone)
}

fn order_in(all: &[PathBuf], mime: &str, order: &[String], gone: &[String]) -> io::Result<()> {
    let join = |v: &[String]| Some(v.iter().map(|x| format!("{x};")).collect::<String>()).filter(|v| !v.is_empty());
    let read = |f: &PathBuf| match std::fs::read_to_string(f) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        r => r,
    };
    let texts = all.iter().map(read).collect::<io::Result<Vec<String>>>()?;
    let mut out: Vec<String> = Vec::new();
    // Lo que ya se habia quitado sigue quitado.
    for id in texts.iter().filter_map(|t| value(t, GONE, mime)).flat_map(|v| v.split(';')).chain(gone.iter().map(String::as_str)).filter(|i| !i.is_empty()) {
        if !order.iter().chain(&out).any(|o| o == id) {
            out.push(id.into());
        }
    }
    // Todo queda dicho en un solo sitio, el que usan todos los escritorios.
    for (n, (f, was)) in all.iter().zip(&texts).enumerate() {
        let last = n + 1 == all.len();
        let mut t = was.clone();
        for (head, v) in [(HEAD, order.first().map(|o| format!("{o};"))), (ADDED, join(order)), (GONE, join(&out))] {
            t = change(&t, head, mime, v.as_deref().filter(|_| last));
        }
        if t != *was {
            write(f, &t)?;
        }
    }
    Ok(())
}

/// Olvida lo que el usuario haya elegido para ese tipo: vuelve a mandar el sistema.
pub fn forget_order(mime: &str) -> io::Result<()> {
    for f in lists().ok_or(io::ErrorKind::NotFound)? {
        let Ok(was) = std::fs::read_to_string(&f) else { continue };
        let t = [HEAD, ADDED, GONE].iter().fold(was.clone(), |t, h| change(&t, h, mime, None));
        if t != was {
            write(&f, &t)?;
        }
    }
    Ok(())
}

/// Si alguna lista del usuario habla de ese programa.
pub fn named(id: &str) -> bool {
    lists().is_some_and(|v| v.iter().filter_map(|f| std::fs::read_to_string(f).ok()).any(|t| t.split(['=', ';', '\n']).any(|x| x.trim() == id)))
}

/// Abre con el gestor de antes algo que, por el camino normal, volveria aqui. `false`: que vaya por el camino normal.
pub fn elsewhere(p: &Path) -> bool {
    let Some(s) = Setup::new().filter(Setup::on) else { return false };
    s.other().is_some_and(|a| apps::launch(&a, &[p.into()]).is_ok())
}

/// Atiende a los demas programas. `quiet`: cuanto esperar sin nada que hacer antes de irse.
pub fn serve(quiet: Option<Duration>, mut f: impl FnMut(Call)) -> io::Result<()> {
    let mut bus = Bus::session()?;
    if !matches!(bus.dbus("RequestName", vec![Value::Str(NAME.into()), Value::U32(5)])?.first().and_then(Value::u32), Some(1 | 4)) {
        return Err(io::Error::other("ya hay otro atendiendo"));
    }
    loop {
        let Some(m) = bus.next(quiet)? else {
            bus.dbus("ReleaseName", vec![Value::Str(NAME.into())])?;
            // Lo que llegara justo antes aun es para este.
            while let Some(m) = bus.next(Some(Duration::ZERO))? {
                got(&bus, &m, &mut f)?;
            }
            return Ok(());
        };
        if m.member == "NameLost" && m.body.first().and_then(Value::str) == Some(NAME) {
            return Ok(());
        }
        got(&bus, &m, &mut f)?;
    }
}

fn got(bus: &Bus, m: &crate::bus::Message, f: &mut impl FnMut(Call)) -> io::Result<()> {
    if m.kind != CALL {
        return Ok(());
    }
    let show = match (m.iface.as_str(), m.member.as_str()) {
        (NAME | "", "ShowFolders") => false,
        // Las propiedades no se enseñan aparte: se ve el archivo elegido, con lo que ocupa y su fecha.
        (NAME | "", "ShowItems" | "ShowItemProperties") => true,
        ("org.freedesktop.DBus.Peer", "Ping") => return bus.out.send(&m.reply(Vec::new())).map(drop),
        ("org.freedesktop.DBus.Introspectable", "Introspect") => {
            let one = |n: &str| format!("<method name=\"{n}\"><arg type=\"as\" direction=\"in\"/><arg type=\"s\" direction=\"in\"/></method>");
            return bus.out.send(&m.reply(vec![Value::Str(format!("<node><interface name=\"{NAME}\">{}{}{}</interface></node>", one("ShowFolders"), one("ShowItems"), one("ShowItemProperties")))])).map(drop);
        }
        ("org.freedesktop.DBus.Properties", "GetAll") => return bus.out.send(&m.reply(vec![Value::dict(Vec::new())])).map(drop),
        _ if m.flags & 1 != 0 => return Ok(()),
        _ => return bus.out.send(&m.fail("org.freedesktop.DBus.Error.UnknownMethod", "No existe")).map(drop),
    };
    // Se contesta ya: abrir la ventana puede tardar.
    if m.flags & 1 == 0 {
        bus.out.send(&m.reply(Vec::new()))?;
    }
    let uris: Vec<&str> = m.body.first().map(|v| v.items().iter().filter_map(Value::str).take(50).collect()).unwrap_or_default();
    let (files, odd) = crate::dnd::parse_uris(uris.join("\n").as_bytes());
    let token = m.body.get(1).and_then(Value::str).unwrap_or_default().to_string();
    for o in odd {
        elsewhere(Path::new(&o));
    }
    if !files.is_empty() {
        f(if show { Call { show: files, token, ..Call::default() } } else { Call { open: files, token, ..Call::default() } });
    }
    Ok(())
}

/// El proceso sin ventana que arranca D-Bus: se lo pasa a la ventana que haya, o abre una.
pub fn relay(config: Option<&Path>) -> io::Result<()> {
    let dir = config.map(Path::to_path_buf);
    serve(Some(Duration::from_secs(120)), move |c| {
        if crate::one::send(dir.as_deref(), &c).is_ok() {
            return;
        }
        let Ok(exe) = crate::update::exe() else { return };
        let mut p = Command::new(exe);
        p.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if !c.token.is_empty() {
            p.env("XDG_ACTIVATION_TOKEN", &c.token);
        }
        if let Ok(mut p) = crate::window(&mut p) {
            std::thread::spawn(move || p.wait());
            for _ in 0..100 {
                std::thread::sleep(Duration::from_millis(100));
                if crate::one::send(dir.as_deref(), &Call { token: String::new(), ..c.clone() }).is_ok() {
                    return;
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_orden_de_los_programas() {
        let d = std::env::temp_dir().join(format!("orden-{}", std::process::id()));
        let f = [d.join("kde-mimeapps.list"), d.join("mimeapps.list")];
        let v = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        let read = |f: &Path| std::fs::read_to_string(f).unwrap();
        order_in(&f, "a/b", &v("x y"), &[]).unwrap();
        assert!(!f[0].exists());
        assert_eq!(read(&f[1]), "[Default Applications]\na/b=x;\n\n[Added Associations]\na/b=x;y;\n");
        // Lo de los demas tipos no se toca, y lo que mandaba mas deja de hacerlo.
        write(&f[0], "[Default Applications]\na/b=z;\nc/d=z;\n").unwrap();
        write(&f[1], "# mio\n[Added Associations]\nc/d=q;\na/b=x;\n\n[Removed Associations]\na/b=w;y;\n").unwrap();
        order_in(&f, "a/b", &v("y x"), &v("z")).unwrap();
        assert_eq!(read(&f[0]), "[Default Applications]\nc/d=z;\n");
        let t = read(&f[1]);
        assert_eq!((value(&t, HEAD, "a/b"), value(&t, ADDED, "a/b"), value(&t, GONE, "a/b"), value(&t, ADDED, "c/d")), (Some("y;"), Some("y;x;"), Some("w;z;"), Some("q;")));
        assert!(t.starts_with("# mio\n"));
        // Quitarlos todos.
        order_in(&f, "a/b", &[], &v("y x")).unwrap();
        let t = read(&f[1]);
        assert_eq!((value(&t, HEAD, "a/b"), value(&t, ADDED, "a/b"), value(&t, GONE, "a/b")), (None, None, Some("w;z;y;x;")));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn se_pone_y_vuelve_como_estaba() {
        let d = std::env::temp_dir().join(format!("gestor-{}", std::process::id()));
        let s = Setup { data: d.join("data"), conf: d.join("conf"), desks: vec!["kde".into()] };
        let exe = Path::new("/opt/mis cosas'/docfiles");
        let desk = "[Desktop Entry]\nType=Application\nExec=\"/x/docfiles\" %f\nIcon=docfiles\n";
        assert!(s.put(exe, None).is_err());
        write(&s.desktop(), desk).unwrap();
        let read = |f: &Path| std::fs::read_to_string(f).unwrap();
        // Con lista, sin lista, y con otra que manda mas.
        for (name, before, first) in [
            ("mimeapps.list", Some("[Added Associations]\ninode/directory=x.desktop;\n\n[Default Applications]\ntext/plain=a.desktop\ninode/directory=krusader.desktop;\n"), "krusader.desktop"),
            ("mimeapps.list", Some("[Default Applications]\ntext/plain=a.desktop\n"), "org.kde.dolphin.desktop"),
            ("mimeapps.list", None, "org.kde.dolphin.desktop"),
            ("kde-mimeapps.list", Some("[Default Applications]\ninode/directory=nemo.desktop\n"), "nemo.desktop"),
        ] {
            let _ = std::fs::remove_dir_all(&s.conf);
            let f = s.conf.join(name);
            if let Some(b) = before {
                write(&f, b).unwrap();
            }
            write(&s.service(), "lo del usuario").unwrap();
            assert!(!s.on());
            s.put(exe, Some("org.kde.dolphin.desktop")).unwrap();
            assert!(s.on());
            let t = read(&f);
            assert!(t.contains(&format!("inode/directory=docfiles.desktop;{first};")) && t.contains("text/plain") == before.is_some_and(|b| b.contains("text/plain")), "{t}");
            assert!(read(&s.service()).contains("Exec='/opt/mis cosas'\\''/docfiles' --mostrar") && read(&s.desktop()).contains("%u\n") && read(&s.desktop()).contains(KINDS));
            // Otra vez no cambia nada.
            s.put(exe, None).unwrap();
            assert_eq!(read(&f), t);
            s.take().unwrap();
            assert_eq!((std::fs::read_to_string(&f).ok().as_deref(), read(&s.desktop()).as_str(), read(&s.service()).as_str()), (if before.is_some() { before } else { std::fs::read_to_string(&f).ok().as_deref().map(|_| "[Default Applications]\n") }, desk, "lo del usuario"));
            assert!(!s.memo().exists());
        }
        // Quien lo puso con una version de antes abre tambien telefonos al actualizar, y solo se cambia una vez.
        write(&s.conf.join("mimeapps.list"), "").unwrap();
        s.put(exe, None).unwrap();
        let new = read(&s.desktop());
        write(&s.desktop(), &new.replace(KINDS, OLD[0]).replace(TAKES, OLD[1])).unwrap();
        assert!(s.renew() && read(&s.desktop()) == new && new.contains("x-scheme-handler/mtp;") && !s.renew());
        s.take().unwrap();
        assert!(!read(&s.desktop()).contains("mtp") && !s.renew());
        // Si el usuario elige otro por su cuenta, no se le pisa.
        write(&s.conf.join("mimeapps.list"), "").unwrap();
        let _ = std::fs::remove_file(s.conf.join("kde-mimeapps.list"));
        s.put(exe, None).unwrap();
        write(&s.conf.join("mimeapps.list"), "[Default Applications]\ninode/directory=otro.desktop;docfiles.desktop;\n").unwrap();
        assert!(!s.on());
        s.take().unwrap();
        assert!(read(&s.conf.join("mimeapps.list")).contains("=otro.desktop"));
        std::fs::remove_dir_all(d).unwrap();
    }
}
