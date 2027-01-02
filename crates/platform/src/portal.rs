//! El cuadro de abrir y guardar de otros programas. El escritorio lo pide por D-Bus (XDG Desktop Portal) a un proceso sin ventana, que
//! es este mismo programa; ese abre otro con la ventana para cada peticion y contesta con lo que se haya elegido. Si la ventana falla,
//! se le pide el cuadro al de KDE o al de GTK: nadie se puede quedar sin poder guardar.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::bus::{Bus, Message, Sender, Value, CALL, FAIL, REPLY};

/// Con que se arranca el que atiende, y el que enseña la ventana.
pub const SERVE: &str = "--portal";
pub const PICK: &str = "--elegir";
/// La carpeta de la configuracion, para los que no estan en ella.
pub const CONFIG: &str = "DOCFILES_CONFIG";

const NAME: &str = "org.freedesktop.impl.portal.desktop.docfiles";
const CHOOSER: &str = "org.freedesktop.impl.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.impl.portal.Request";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const OTHERS: [&str; 3] = ["org.freedesktop.impl.portal.desktop.kde", "org.freedesktop.impl.portal.desktop.gtk", "org.freedesktop.impl.portal.desktop.gnome"];
/// Delante de la respuesta: lo que escriban otras librerias no cuenta.
const MARK: &[u8] = b"\nDOCFILES-RESPUESTA\n";

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Want {
    #[default]
    Open,
    Save,
    /// Varios archivos con nombre ya puesto: solo se elige la carpeta.
    SaveMany,
}

/// Una pregunta de mas que hace el programa, como la codificacion. Sin opciones, es de si o no.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub options: Vec<(String, String)>,
    pub value: String,
}

/// Un nombre y lo que vale: `false`, por el nombre del archivo; `true`, por su tipo.
pub type Filter = (String, Vec<(bool, String)>);

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Pick {
    pub want: Want,
    /// Que programa lo pide.
    pub app: String,
    /// La ventana que lo pide.
    pub parent: String,
    pub title: String,
    pub accept: String,
    pub many: bool,
    pub dirs: bool,
    pub filters: Vec<Filter>,
    pub filter: usize,
    pub choices: Vec<Choice>,
    pub name: String,
    pub folder: Option<PathBuf>,
    pub files: Vec<OsString>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Picked {
    pub paths: Vec<PathBuf>,
    pub filter: Option<usize>,
    pub choices: Vec<(String, String)>,
}

/// Como pasan de un proceso a otro: cada trozo con su tamaño delante.
#[derive(Default)]
struct Pack(Vec<u8>, usize);

impl Pack {
    fn num(&mut self, n: usize) {
        self.0.extend((n as u32).to_le_bytes());
    }
    fn put(&mut self, b: impl AsRef<[u8]>) {
        self.num(b.as_ref().len());
        self.0.extend(b.as_ref());
    }
    fn n(&mut self) -> Option<usize> {
        let v = self.0.get(self.1..self.1 + 4)?;
        self.1 += 4;
        Some(u32::from_le_bytes(v.try_into().unwrap()) as usize)
    }
    fn bytes(&mut self) -> Option<Vec<u8>> {
        let n = self.n()?;
        let v = self.0.get(self.1..self.1.checked_add(n)?)?.to_vec();
        self.1 += n;
        Some(v)
    }
    fn s(&mut self) -> Option<String> {
        self.bytes().map(|b| String::from_utf8_lossy(&b).into_owned())
    }
    fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        (0..self.n()?).map(|_| f(self)).collect()
    }
}

impl Pick {
    fn pack(&self) -> Vec<u8> {
        let mut p = Pack::default();
        p.num(self.want as usize);
        [&self.app, &self.parent, &self.title, &self.accept, &self.name].iter().for_each(|s| p.put(s));
        p.num(usize::from(self.many) | usize::from(self.dirs) << 1);
        p.num(self.filters.len());
        for (n, v) in &self.filters {
            p.put(n);
            p.num(v.len());
            v.iter().for_each(|(m, s)| {
                p.num((*m).into());
                p.put(s);
            });
        }
        p.num(self.filter);
        p.num(self.choices.len());
        for c in &self.choices {
            [&c.id, &c.label, &c.value].iter().for_each(|s| p.put(s));
            p.num(c.options.len());
            c.options.iter().for_each(|(a, b)| {
                p.put(a);
                p.put(b);
            });
        }
        p.put(self.folder.as_deref().unwrap_or(Path::new("")).as_os_str().as_bytes());
        p.num(self.files.len());
        self.files.iter().for_each(|f| p.put(f.as_bytes()));
        p.0
    }
    fn unpack(b: Vec<u8>) -> Option<Self> {
        let mut p = Pack(b, 0);
        let want = [Want::Open, Want::Save, Want::SaveMany].get(p.n()?).copied()?;
        let (app, parent, title, accept, name) = (p.s()?, p.s()?, p.s()?, p.s()?, p.s()?);
        let bits = p.n()?;
        let filters = p.list(|p| Some((p.s()?, p.list(|p| Some((p.n()? != 0, p.s()?)))?)))?;
        let filter = p.n()?;
        let choices = p.list(|p| Some(Choice { id: p.s()?, label: p.s()?, value: p.s()?, options: p.list(|p| Some((p.s()?, p.s()?)))? }))?;
        let folder = p.bytes()?;
        let files = p.list(|p| p.bytes().map(OsString::from_vec))?;
        Some(Self { want, app, parent, title, accept, many: bits & 1 != 0, dirs: bits & 2 != 0, filters, filter, choices, name, folder: (!folder.is_empty()).then(|| OsString::from_vec(folder).into()), files })
    }
    /// La que le han pasado a este proceso.
    pub fn read() -> Option<Self> {
        let mut b = Vec::new();
        io::stdin().read_to_end(&mut b).ok()?;
        Self::unpack(b)
    }

    /// Lo que pide el portal.
    fn from(m: &Message) -> Option<Self> {
        let want = match m.member.as_str() {
            "OpenFile" => Want::Open,
            "SaveFile" => Want::Save,
            "SaveFiles" => Want::SaveMany,
            _ => return None,
        };
        let [_, app, parent, title, o] = &m.body[..] else { return None };
        let text = |k: &str| o.get(k).and_then(Value::str).unwrap_or_default().to_string();
        let yes = |k: &str| o.get(k).and_then(Value::bool).unwrap_or(false);
        let path = |k: &str| o.get(k).and_then(Value::bytes).filter(|b| b.starts_with(b"/")).map(|b| PathBuf::from(OsString::from_vec(b)));
        let filter = |v: &Value| -> Option<Filter> {
            let [n, l] = v.items() else { return None };
            Some((n.str()?.into(), l.items().iter().filter_map(|x| Some((x.items().first()?.u32()? == 1, x.items().get(1)?.str()?.to_string()))).collect()))
        };
        let mut filters: Vec<Filter> = o.get("filters").map(|f| f.items().iter().filter_map(filter).collect()).unwrap_or_default();
        let now = o.get("current_filter").and_then(filter);
        let at = now.map_or(0, |f| {
            filters.iter().position(|x| *x == f).unwrap_or_else(|| {
                filters.push(f);
                filters.len() - 1
            })
        });
        let pair = |x: &Value| Some((x.items().first()?.str()?.to_string(), x.items().get(1)?.str()?.to_string()));
        let choices = o.get("choices").map(|c| {
            c.items().iter().filter_map(|x| {
                let v = x.items();
                let (id, label) = pair(x)?;
                Some(Choice { id, label, options: v.get(2)?.items().iter().filter_map(pair).collect(), value: v.get(3)?.str()?.into() })
            }).collect()
        });
        let file = path("current_file");
        let mut name = text("current_name");
        if let Some(n) = file.as_ref().and_then(|f| f.file_name()).filter(|_| name.is_empty()) {
            name = n.to_string_lossy().into_owned();
        }
        // Solo el nombre: con una ruta se podria hacer guardar en otro sitio sin que se note.
        name = name.rsplit('/').next().unwrap_or_default().into();
        let files = o.get("files").map(|f| f.items().iter().filter_map(Value::bytes).filter_map(|b| Path::new(&OsString::from_vec(b)).file_name().map(Into::into)).collect()).unwrap_or_default();
        Some(Self {
            want, app: app.str()?.into(), parent: parent.str()?.into(), title: title.str()?.into(), accept: text("accept_label").replace('_', ""),
            many: want == Want::Open && yes("multiple"), dirs: want == Want::Open && yes("directory"),
            filters, filter: at, choices: choices.unwrap_or_default(), name, files,
            folder: file.and_then(|f| f.parent().map(Into::into)).or_else(|| path("current_folder")),
        })
    }

    /// La respuesta para el portal: 0, elegido; 1, cancelado.
    fn answer(&self, r: Option<&Picked>) -> Vec<Value> {
        let Some(r) = r else { return vec![Value::U32(1), Value::dict(Vec::new())] };
        let mut v = vec![("uris", Value::Array("s".into(), r.paths.iter().map(|p| Value::Str(crate::dnd::to_uri(p))).collect()))];
        if let Some((n, l)) = r.filter.and_then(|i| self.filters.get(i)) {
            v.push(("current_filter", Value::Struct(vec![Value::Str(n.clone()), Value::Array("(us)".into(), l.iter().map(|(m, s)| Value::Struct(vec![Value::U32((*m).into()), Value::Str(s.clone())])).collect())])));
        }
        if !self.choices.is_empty() {
            v.push(("choices", Value::Array("(ss)".into(), r.choices.iter().map(|(a, b)| Value::Struct(vec![Value::Str(a.clone()), Value::Str(b.clone())])).collect())));
        }
        if self.want == Want::Open {
            v.push(("writable", Value::Bool(true)));
        }
        vec![Value::U32(0), Value::dict(v)]
    }
}

/// Lo que dice la ventana al cerrarse. `None`: cancelado.
pub fn say(r: Option<&Picked>) {
    let mut p = Pack::default();
    p.0.extend(MARK);
    p.num(r.is_some().into());
    if let Some(r) = r {
        p.num(r.paths.len());
        r.paths.iter().for_each(|x| p.put(x.as_os_str().as_bytes()));
        p.num(r.filter.map_or(0, |n| n + 1));
        p.num(r.choices.len());
        r.choices.iter().for_each(|(a, b)| {
            p.put(a);
            p.put(b);
        });
    }
    let mut o = io::stdout().lock();
    let _ = o.write_all(&p.0).and_then(|()| o.flush());
}

/// `None`: no ha dicho nada, que es que ha fallado.
fn hear(b: &[u8]) -> Option<Option<Picked>> {
    let at = b.windows(MARK.len()).rposition(|w| w == MARK)? + MARK.len();
    let mut p = Pack(b[at..].to_vec(), 0);
    if p.n()? == 0 {
        return Some(None);
    }
    let paths = p.list(|p| p.bytes().map(|b| OsString::from_vec(b).into()))?;
    let filter = p.n()?.checked_sub(1);
    Some(Some(Picked { paths, filter, choices: p.list(|p| Some((p.s()?, p.s()?)))? }))
}

/// Lo que esta abierto: la ventana, o el cuadro de otro al que se le ha pasado.
enum Going {
    /// Y si es quien lo pidio el que la ha cerrado.
    Ours(Arc<Mutex<Child>>, Arc<AtomicBool>),
    Theirs(&'static str),
}
type Open = Arc<Mutex<HashMap<String, Going>>>;

/// Atiende hasta que pasa un rato sin nada que hacer: D-Bus lo vuelve a arrancar cuando haga falta.
pub fn serve(config: Option<OsString>) -> io::Result<()> {
    let mut bus = Bus::session()?;
    let own = |bus: &mut Bus| bus.dbus("RequestName", vec![Value::Str(NAME.into()), Value::U32(4)]).map(|r| matches!(r.first().and_then(Value::u32), Some(1 | 4)));
    if !own(&mut bus)? {
        return Err(io::Error::other("ya hay otro atendiendo"));
    }
    let open: Open = Arc::default();
    // Lo que se ha pasado a otro: su numero, y a quien hay que darle la respuesta.
    let passed: Arc<Mutex<HashMap<u32, (Message, &'static str)>>> = Arc::default();
    let quiet = Duration::from_secs(std::env::var("DOCFILES_ESPERA").ok().and_then(|s| s.parse().ok()).unwrap_or(120));
    loop {
        let Some(m) = bus.next(Some(quiet))? else {
            if open.lock().unwrap().is_empty() {
                // Lo que llegue antes de soltar el nombre aun es para este.
                bus.dbus("ReleaseName", vec![Value::Str(NAME.into())])?;
                let call = loop {
                    match bus.next(Some(Duration::ZERO))? {
                        None => return Ok(()),
                        Some(m) if m.kind == CALL => break m,
                        // Los avisos de haber soltado el nombre.
                        Some(_) => {}
                    }
                };
                own(&mut bus)?;
                got(call, &bus.out, &open, &passed, &config)?;
            }
            continue;
        };
        got(m, &bus.out, &open, &passed, &config)?;
    }
}

type Passed = Arc<Mutex<HashMap<u32, (Message, &'static str)>>>;

fn got(m: Message, out: &Sender, open: &Open, passed: &Passed, config: &Option<OsString>) -> io::Result<()> {
    if m.kind == REPLY || m.kind == FAIL {
        // La respuesta de otro cuadro. Si ese tampoco puede, el siguiente.
        let Some((asked, who)) = passed.lock().unwrap().remove(&m.to) else { return Ok(()) };
        if m.kind == FAIL {
            let next = OTHERS.iter().position(|o| *o == who).map_or(0, |i| i + 1);
            return pass(asked, next, out, open, passed);
        }
        open.lock().unwrap().remove(&handle(&asked));
        return out.send(&asked.reply(m.body)).map(drop);
    }
    if m.kind != CALL {
        return Ok(());
    }
    match (m.iface.as_str(), m.member.as_str()) {
        (CHOOSER, "OpenFile" | "SaveFile" | "SaveFiles") => {
            let Some(p) = Pick::from(&m) else { return pass(m, 0, out, open, passed) };
            show(m, p, out.clone(), open.clone(), passed.clone(), config.clone());
            Ok(())
        }
        (REQUEST, "Close") => {
            // El programa ya no lo quiere.
            match open.lock().unwrap().get(&m.path) {
                Some(Going::Ours(c, shut)) => {
                    shut.store(true, Relaxed);
                    let _ = c.lock().unwrap().kill();
                }
                Some(Going::Theirs(who)) => drop(out.send(&Message { flags: 1, ..Message::call(who, &m.path, REQUEST, "Close", Vec::new()) })),
                None => {}
            }
            out.send(&m.reply(Vec::new())).map(drop)
        }
        ("org.freedesktop.DBus.Peer", "Ping") => out.send(&m.reply(Vec::new())).map(drop),
        ("org.freedesktop.DBus.Properties", "GetAll") => out.send(&m.reply(vec![Value::dict(Vec::new())])).map(drop),
        ("org.freedesktop.DBus.Introspectable", "Introspect") => out.send(&m.reply(vec![Value::Str(format!("<node><interface name=\"{CHOOSER}\"/></node>"))])).map(drop),
        _ if m.flags & 1 != 0 => Ok(()),
        _ => out.send(&m.fail("org.freedesktop.DBus.Error.UnknownMethod", "No existe")).map(drop),
    }
}

fn handle(m: &Message) -> String {
    m.body.first().and_then(Value::str).unwrap_or_default().into()
}

/// Abre la ventana y contesta cuando se cierre.
fn show(m: Message, p: Pick, out: Sender, open: Open, passed: Passed, config: Option<OsString>) {
    let id = handle(&m);
    let start = || -> io::Result<Child> {
        let mut c = Command::new(crate::update::exe()?);
        c.arg(PICK).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        // La de la ventana que este abierta. La que se apunto al ponerlo puede ser ya de otra carpeta.
        let now = Setup::new().and_then(|s| s.current()).map(OsString::from);
        if let Some(d) = now.or(config).filter(|d| Path::new(d).is_dir()) {
            c.env(CONFIG, d);
        }
        let mut c = c.spawn()?;
        let mut i = c.stdin.take().unwrap();
        i.write_all(&p.pack())?;
        Ok(c)
    };
    let Ok(mut c) = start() else {
        let _ = pass(m, 0, &out, &open, &passed);
        return;
    };
    let mut said = c.stdout.take().unwrap();
    let c = Arc::new(Mutex::new(c));
    let shut = Arc::new(AtomicBool::new(false));
    open.lock().unwrap().insert(id.clone(), Going::Ours(c.clone(), shut.clone()));
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = said.read_to_end(&mut b);
        // Ha cerrado la salida: ya esta acabando.
        let _ = c.lock().unwrap().wait();
        match hear(&b) {
            Some(r) => {
                open.lock().unwrap().remove(&id);
                let _ = out.send(&m.reply(p.answer(r.as_ref())));
            }
            // Cerrado por quien lo pidio.
            None if shut.load(Relaxed) => {
                open.lock().unwrap().remove(&id);
                let _ = out.send(&m.reply(vec![Value::U32(2), Value::dict(Vec::new())]));
            }
            None => drop(pass(m, 0, &out, &open, &passed)),
        }
    });
}

/// Le pide el cuadro a otro.
fn pass(m: Message, who: usize, out: &Sender, open: &Open, passed: &Passed) -> io::Result<()> {
    let id = handle(&m);
    let Some(o) = OTHERS.get(who).copied() else {
        open.lock().unwrap().remove(&id);
        return out.send(&m.fail("org.freedesktop.DBus.Error.Failed", "No se ha podido abrir ningún cuadro")).map(drop);
    };
    open.lock().unwrap().insert(id, Going::Theirs(o));
    // Con la lista cogida: la respuesta no puede llegar antes de que este apuntada.
    let mut p = passed.lock().unwrap();
    let n = out.send(&Message::call(o, OBJECT, CHOOSER, &m.member, m.body.clone()))?;
    p.insert(n, (m, o));
    Ok(())
}

/// Si el usuario puede escribir ahi.
pub fn can_write(p: &Path) -> bool {
    // SAFETY: una cadena valida que vive hasta el final de la llamada.
    std::ffi::CString::new(p.as_os_str().as_bytes()).is_ok_and(|c| unsafe { libc::access(c.as_ptr(), libc::W_OK) } == 0)
}

// ---- Ponerlo y quitarlo ----

const KEY: &str = "org.freedesktop.impl.portal.FileChooser";
const OURS: &str = "# Puesto por DOCFiles";

fn base(var: &str, rest: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(rest)))
}

/// Las carpetas en las que se escribe.
pub struct Setup {
    data: PathBuf,
    conf: PathBuf,
    /// Los escritorios, como en los nombres de los archivos.
    desks: Vec<String>,
    /// Donde el sistema tiene los suyos.
    system: Vec<PathBuf>,
}

impl Setup {
    pub fn new() -> Option<Self> {
        let system = std::env::var("XDG_CONFIG_DIRS").unwrap_or("/etc/xdg".into()).split(':').map(PathBuf::from).chain(["/etc".into()]).chain(std::env::var("XDG_DATA_DIRS").unwrap_or("/usr/local/share:/usr/share".into()).split(':').map(PathBuf::from)).chain(["/usr/share".into()]).collect();
        Some(Self { data: base("XDG_DATA_HOME", ".local/share")?, conf: base("XDG_CONFIG_HOME", ".config")?, desks: std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().split(':').filter(|d| !d.is_empty()).map(str::to_lowercase).collect(), system })
    }
    fn copy(&self) -> PathBuf {
        self.data.join("docfiles/docfiles")
    }
    fn service(&self) -> PathBuf {
        self.data.join(format!("dbus-1/services/{NAME}.service"))
    }
    fn portal(&self) -> PathBuf {
        self.data.join("xdg-desktop-portal/portals/docfiles.portal")
    }
    /// Las ventanas normales que se han ido abriendo, la ultima delante: su configuracion y su programa.
    fn windows(&self) -> PathBuf {
        self.data.join("docfiles/ventanas")
    }
    fn seen(&self) -> Vec<(PathBuf, PathBuf)> {
        let b = std::fs::read(self.windows()).unwrap_or_default();
        let v: Vec<PathBuf> = b.split(|c| *c == 0).map(|p| OsString::from_vec(p.to_vec()).into()).collect();
        v.chunks_exact(2).map(|c| (c[0].clone(), c[1].clone())).collect()
    }
    /// Una ventana normal se apunta al abrirse: asi el cuadro tiene sus lugares y sus pestañas, este donde este.
    fn note(&self, config: &Path, exe: &Path) -> io::Result<()> {
        let was = self.seen();
        // Abierta con la copia, sigue valiendo el programa de verdad.
        let old = was.iter().find(|w| w.0 == config).map(|w| w.1.clone());
        let exe = if exe == self.copy() { old.unwrap_or_else(|| exe.into()) } else { exe.into() };
        let mut v = vec![(config.to_path_buf(), exe)];
        v.extend(was.iter().filter(|w| w.0 != config && w.0.is_dir()).take(7).cloned());
        if v == was {
            return Ok(());
        }
        let f = self.windows();
        std::fs::create_dir_all(f.parent().unwrap())?;
        let tmp = f.with_extension("tmp-docfiles");
        std::fs::write(&tmp, v.iter().flat_map(|(a, b)| [a.as_os_str().as_bytes(), b"\0", b.as_os_str().as_bytes(), b"\0"].concat()).collect::<Vec<u8>>())?;
        std::fs::rename(&tmp, f)
    }
    /// La configuracion de la que esta abierta o, si no hay ninguna, la de la ultima.
    fn current(&self) -> Option<PathBuf> {
        let v = self.seen();
        v.iter().find(|w| crate::one::alive(Some(&w.0))).or_else(|| v.iter().find(|w| w.0.is_dir())).map(|w| w.0.clone())
    }

    /// El primero que leera el portal en esa carpeta, si hay alguno.
    fn first(&self, d: &Path) -> Option<PathBuf> {
        self.desks.iter().map(|k| format!("{k}-portals.conf")).chain(["portals.conf".into()]).map(|n| d.join("xdg-desktop-portal").join(n)).find(|f| f.is_file())
    }
    pub fn on(&self) -> bool {
        self.service().is_file() && self.portal().is_file() && self.first(&self.conf).and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|t| preferred(&t).is_some_and(|v| v.split(';').next() == Some("docfiles")))
    }

    /// Lo deja puesto. Una copia del programa va a la carpeta personal: si el usuario mueve o borra la suya, los demas programas siguen pudiendo guardar.
    pub fn put(&self, config: Option<&Path>) -> io::Result<()> {
        self.copy_program()?;
        if let Some(c) = config {
            self.note(c, &crate::update::exe()?)?;
        }
        let q = |p: &Path| p.to_str().filter(|s| !s.contains(['\n', '\r'])).map(|s| format!("'{}'", s.replace('\'', "'\\''"))).ok_or_else(|| io::Error::other("la ruta del programa tiene signos que no se pueden escribir"));
        let conf = config.map(q).transpose()?.map(|c| format!(" {c}")).unwrap_or_default();
        write(&self.service(), &format!("[D-BUS Service]\nName={NAME}\nExec={} {SERVE}{conf}\n", q(&self.copy())?))?;
        write(&self.portal(), &format!("[portal]\nDBusName={NAME}\nInterfaces={KEY};\n"))?;
        let mine = self.first(&self.conf);
        let (f, old) = match mine {
            Some(f) => (f.clone(), std::fs::read_to_string(f)?),
            None => {
                // El de la carpeta personal tapa al del sistema entero: se parte de lo que dijera ese.
                let sys = self.system.iter().find_map(|d| self.first(d)).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_else(|| "[preferred]\ndefault=*\n".into());
                let n = self.desks.first().map_or("portals.conf".into(), |d| format!("{d}-portals.conf"));
                (self.conf.join("xdg-desktop-portal").join(n), format!("{OURS} (archivo)\n{sys}"))
            }
        };
        write(&f, &prefer(&old))
    }
    /// La version y el numero de compilacion: con las actualizaciones, la primera puede no cambiar.
    fn edition() -> String {
        format!("{}.{}", env!("CARGO_PKG_VERSION"), crate::update::build().unwrap_or(0))
    }
    fn copy_program(&self) -> io::Result<()> {
        let (from, to) = (crate::update::exe()?, self.copy());
        if from == to {
            return Ok(());
        }
        std::fs::create_dir_all(to.parent().unwrap())?;
        let tmp = to.with_extension("nuevo");
        std::fs::copy(&from, &tmp)?;
        std::fs::rename(&tmp, &to)?;
        std::fs::write(to.with_file_name("version"), Self::edition())
    }
    /// Al arrancar una ventana normal: se apunta y, si es de una version mas nueva, la copia se pone al dia.
    pub fn refresh(&self, config: Option<&Path>) {
        if !self.service().is_file() {
            return;
        }
        if let (Some(c), Ok(exe)) = (config, crate::update::exe()) {
            let _ = self.note(c, &exe);
        }
        let was = std::fs::read_to_string(self.copy().with_file_name("version")).unwrap_or_default();
        let n = |v: &str| v.trim().split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
        if self.service().is_file() && self.portal().is_file() && n(&Self::edition()) > n(&was) {
            let _ = self.put(config);
        }
    }
    pub fn take(&self) -> io::Result<()> {
        if let Some(f) = self.first(&self.conf) {
            let t = std::fs::read_to_string(&f)?;
            match restore(&t) {
                Some(t) => write(&f, &t)?,
                None => std::fs::remove_file(&f)?,
            }
        }
        for f in [self.service(), self.portal(), self.copy(), self.copy().with_file_name("version"), self.windows()] {
            if let Err(e) = std::fs::remove_file(f) {
                if e.kind() != io::ErrorKind::NotFound {
                    return Err(e);
                }
            }
        }
        let _ = std::fs::remove_dir(self.data.join("docfiles"));
        Ok(())
    }
}

fn write(f: &Path, t: &str) -> io::Result<()> {
    std::fs::create_dir_all(f.parent().unwrap())?;
    let tmp = f.with_extension("tmp-docfiles");
    std::fs::write(&tmp, t)?;
    std::fs::rename(&tmp, f)
}

/// Lo que dice ahora del cuadro de archivos.
fn preferred(t: &str) -> Option<&str> {
    let mut on = false;
    t.lines().map(str::trim).find_map(|l| {
        if l.starts_with('[') {
            on = l == "[preferred]";
        }
        l.split_once('=').filter(|(k, _)| on && k.trim() == KEY).map(|x| x.1.trim())
    })
}

/// Pone DOCFiles delante de lo que hubiera, que queda apuntado para poder volver.
fn prefer(t: &str) -> String {
    let old = preferred(t);
    if old.is_some_and(|o| o.split(';').next() == Some("docfiles")) {
        return t.into();
    }
    // Solo el nuestro: hay versiones del portal que, con varios, no respetan el orden. Si faltara, vale el que haya para todo.
    let mut out = String::new();
    let mut put = false;
    let mine = format!("{KEY}=docfiles");
    let mut on = false;
    for l in t.lines() {
        let s = l.trim();
        if s.starts_with('[') {
            on = s == "[preferred]";
        }
        if on && old.is_some() && s.split_once('=').is_some_and(|(k, _)| k.trim() == KEY) {
            out += &format!("{OURS}; antes: {s}\n{mine}\n");
            put = true;
            continue;
        }
        out += l;
        out.push('\n');
        if on && s == "[preferred]" && old.is_none() && !put {
            out += &format!("{OURS}\n{mine}\n");
            put = true;
        }
    }
    if !put {
        out += &format!("[preferred]\n{OURS}\n{mine}\n");
    }
    out
}

/// Lo deja como estaba. `None`: el archivo entero era nuestro.
fn restore(t: &str) -> Option<String> {
    if t.starts_with(&format!("{OURS} (archivo)")) {
        return None;
    }
    let mut out = String::new();
    let mut skip = false;
    for l in t.lines() {
        if std::mem::take(&mut skip) {
            continue;
        }
        if let Some(r) = l.strip_prefix(OURS) {
            skip = true;
            if let Some(old) = r.strip_prefix("; antes: ") {
                out += old;
                out.push('\n');
            }
            continue;
        }
        out += l;
        out.push('\n');
    }
    Some(out)
}

/// La version del portal instalado: hasta la 1.20.1 no mira en la carpeta personal.
fn version() -> Option<Vec<u32>> {
    ["/usr/libexec/xdg-desktop-portal", "/usr/lib/xdg-desktop-portal"].iter().find_map(|p| Command::new(p).arg("--version").stdin(Stdio::null()).output().ok()).and_then(|o| {
        let t = String::from_utf8_lossy(&o.stdout).into_owned();
        let v = t.split_whitespace().find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
        Some(v.split('.').map(|p| p.parse().unwrap_or(0)).collect())
    })
}

/// El programa de la ventana normal con esa configuracion, si sigue en su sitio. El del cuadro es una copia.
pub fn program(config: Option<&Path>) -> Option<PathBuf> {
    let s = Setup::new()?;
    s.seen().into_iter().find(|w| Some(w.0.as_path()) == config).map(|w| w.1).filter(|e| *e != s.copy() && e.is_file())
}

/// Lo pone o lo quita, y hace que el portal vuelva a leer su configuracion.
pub fn switch(on: bool, config: Option<&Path>) -> Result<(), String> {
    let s = Setup::new().ok_or("no se sabe cuál es la carpeta personal")?;
    if on {
        match version() {
            None => return Err("falta el programa xdg-desktop-portal".into()),
            Some(v) if v < vec![1, 20, 1] && std::env::var_os("XDG_DESKTOP_PORTAL_DIR").is_none() => return Err(format!("hace falta xdg-desktop-portal 1.20.1 o posterior, y este sistema tiene la {}", v.iter().map(u32::to_string).collect::<Vec<_>>().join("."))),
            _ => {}
        }
        s.put(config).map_err(|e| {
            let _ = s.take();
            e.to_string()
        })?;
    } else {
        s.take().map_err(|e| e.to_string())?;
    }
    if let Ok(mut b) = Bus::session() {
        let _ = b.dbus("ReloadConfig", Vec::new());
    }
    let _ = Command::new("systemctl").args(["--user", "try-restart", "xdg-desktop-portal.service"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn de_un_proceso_a_otro() {
        let p = Pick {
            want: Want::Save, app: "org.x".into(), parent: "wayland:abc".into(), title: "Guardar ñ".into(), accept: "Vale".into(), many: true, dirs: true, name: "a.png".into(), filter: 1,
            filters: vec![("Todo".into(), vec![(false, "*".into())]), ("Fotos".into(), vec![(false, "*.png".into()), (true, "image/jpeg".into())])],
            choices: vec![Choice { id: "enc".into(), label: "Codificación".into(), options: vec![("u".into(), "UTF-8".into())], value: "u".into() }],
            folder: Some("/tmp/x".into()), files: vec![OsString::from_vec(vec![b'a', 0xff])],
        };
        let b = p.pack();
        assert_eq!(Pick::unpack(b.clone()), Some(p));
        (0..b.len()).for_each(|n| assert_eq!(Pick::unpack(b[..n].to_vec()), None));
        assert!(hear(b"nada").is_none());
    }

    #[test]
    fn lo_que_pide_el_portal() {
        let s = |s: &str| Value::Str(s.into());
        let bytes = |b: &[u8]| Value::Array("y".into(), b.iter().map(|b| Value::Byte(*b)).collect());
        let f = Value::Struct(vec![s("PNG"), Value::Array("(us)".into(), vec![Value::Struct(vec![Value::U32(0), s("*.png")])])]);
        let o = Value::dict(vec![("current_name", s("../../etc/foto.png")), ("current_folder", bytes(b"/home/x\0")), ("filters", Value::Array("(sa(us))".into(), vec![])), ("current_filter", f), ("accept_label", s("_Guardar"))]);
        let m = Message::call("a", OBJECT, CHOOSER, "SaveFile", vec![Value::Path("/r/1".into()), s("app"), s("x11:5"), s("T"), o]);
        let p = Pick::from(&m).unwrap();
        assert_eq!((p.want, p.name.as_str(), p.folder.as_deref(), p.filters.len(), p.accept.as_str()), (Want::Save, "foto.png", Some(Path::new("/home/x")), 1, "Guardar"));
        let a = p.answer(Some(&Picked { paths: vec!["/home/x/a b.png".into()], filter: Some(0), choices: vec![] }));
        assert_eq!(a[1].get("uris").unwrap().items(), [s("file:///home/x/a%20b.png")]);
        assert_eq!(p.answer(None)[0], Value::U32(1));
    }

    #[test]
    fn la_configuracion_del_portal() {
        let kde = "[preferred]\ndefault=kde\norg.freedesktop.impl.portal.Settings=kde;gtk;\n";
        let on = prefer(kde);
        assert_eq!(preferred(&on), Some("docfiles"));
        assert!(on.contains("Settings=kde;gtk;"));
        assert_eq!(prefer(&on), on);
        assert_eq!(restore(&on).as_deref(), Some(kde));
        // Con uno elegido a mano, vuelve el que era.
        let own = "# mio\n[preferred]\ndefault=gtk\norg.freedesktop.impl.portal.FileChooser=kde\n";
        assert_eq!(preferred(&prefer(own)), Some("docfiles"));
        assert_eq!(restore(&prefer(own)).as_deref(), Some(own));
        assert_eq!(preferred(&prefer("")), Some("docfiles"));
    }

    #[test]
    fn ponerlo_y_quitarlo() {
        let d = std::env::temp_dir().join(format!("portal-{}", std::process::id()));
        let sys = d.join("sys/xdg-desktop-portal");
        std::fs::create_dir_all(&sys).unwrap();
        std::fs::write(sys.join("kde-portals.conf"), "[preferred]\ndefault=kde\n").unwrap();
        let s = Setup { data: d.join("data"), conf: d.join("conf"), desks: vec!["kde".into()], system: vec![d.join("nada"), d.join("sys")] };
        assert!(!s.on());
        s.put(Some(Path::new("/la mia/d'x"))).unwrap();
        assert!(s.on() && s.copy().is_file());
        assert!(std::fs::read_to_string(s.service()).unwrap().contains("--portal '/la mia/d'\\''x'\n"));
        // La ultima abierta manda; la que ya no esta, no. Con la copia no se pierde cual era el programa.
        let (a, b) = (d.join("a"), d.join("b"));
        [&a, &b].iter().for_each(|x| std::fs::create_dir_all(x).unwrap());
        s.note(&a, Path::new("/x/uno")).unwrap();
        s.note(&b, Path::new("/x/dos")).unwrap();
        assert_eq!(s.current(), Some(b.clone()));
        s.note(&a, &s.copy()).unwrap();
        assert_eq!((s.current(), s.seen()), (Some(a.clone()), vec![(a.clone(), "/x/uno".into()), (b.clone(), "/x/dos".into())]));
        std::fs::remove_dir(&a).unwrap();
        assert_eq!(s.current(), Some(b));
        s.take().unwrap();
        let left: Vec<_> = ["data/docfiles", "data/dbus-1/services/org.freedesktop.impl.portal.desktop.docfiles.service", "conf/xdg-desktop-portal/kde-portals.conf"].iter().filter(|f| d.join(f).exists()).collect();
        assert!(!s.on() && left.is_empty(), "{left:?}");
        s.take().unwrap();
        std::fs::remove_dir_all(d).unwrap();
    }
}
