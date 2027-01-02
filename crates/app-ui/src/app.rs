//! El estado del programa: como empieza y lo que pasa en cada fotograma. Lo demas, por temas, en `app/`; el dibujo, en `view.rs`.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_remote::arch::is_arch;
use core_ops::{Choice, Done, Kind, Queue, Step, Task};
use core_search::Frecency;
use core_vfs::{Changed, SortBy, View, Watcher};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use egui::{self, pos2, Key, Modifiers, Pos2, Rect};
use platform::dnd::{self, Clip, Dnd, Ev};
use platform::{Drive, Place};

use crate::icons::Icons;
#[cfg(target_os = "linux")]
use crate::menu::Launch;
use crate::paper::Face;
use crate::side::Mark;
use crate::config::{Use, FolderView, Prefs, Action, Config, PaneSession, Session, TabSession};
use crate::find::{Finder, Mode};
use crate::preview::{Act, Look};
use crate::panels::{Clash, DropMenu, Meta, Speed};
use crate::net::{Connect, Opened};
use crate::tab::{both, join, Ask, Loader, PaneLayout, Mode as Show, Tab, TabGroup, Views};

mod carry;
mod shelf;
mod keep;
mod keys;
mod launch;
mod news;
mod orders;
pub mod update;

pub use keys::view_act;
#[cfg(target_os = "linux")]
use launch::attend;

/// Lo que llega de los hilos de trabajo.
pub enum Msg {
    /// Un equipo de la red, o que ya no se busca mas.
    Near(u64, Option<core_remote::near::Near>),
    /// Las carpetas de una de la ruta: el panel, donde se pidio, la que se tiene delante y lo que hay.
    Kids(usize, Pos2, PathBuf, Result<Vec<PathBuf>, String>),
    Changed(PathBuf, Changed),
    Done(Done, Vec<Clash>),
    Note(String),
    Places(Vec<Place>),
    Drives(Vec<Drive>),
    Phones(Vec<core_remote::phone::Phone>),
    Families(Vec<(String, bool)>),
    /// Si hay una version nueva, y si lo ha preguntado el usuario.
    Checked(bool, Result<Option<platform::update::New>, String>),
    /// La version nueva esta puesta en lugar de esta.
    Updated(Result<PathBuf, String>),
    /// La letra elegida, con su archivo: la de los paneles o la de la interfaz.
    Face(bool, Option<Face>),
    Go { side: usize, path: PathBuf, file: bool },
    /// Como ha ido lo de llevar a una carpeta el cuadro de otro programa.
    #[cfg(windows)]
    Jumped(platform::dialog::Said),
    /// Lo que pide otro programa, o DOCFiles al abrirlo otra vez.
    Call(platform::one::Call),
    /// Una carpeta para una pestaña, y el archivo que hay que elegir en ella.
    Come(PathBuf, Option<PathBuf>),
    /// Ha aparecido lo que se habia pedido enseñar.
    Appeared(PathBuf, PathBuf),
    /// Un servidor que ha dejado de contestar, o que vuelve a hacerlo.
    Server(crate::units::Spot, bool),
    /// Se ha puesto o quitado como gestor del escritorio.
    #[cfg(target_os = "linux")]
    Manager(bool, Result<(), String>),
    Open(PathBuf),
    /// Algo frecuente que ya no existe.
    Gone(PathBuf),
    /// Un servidor no deja entrar en esa ruta sin algo mas; con la contraseña que se hubiera escrito ya.
    Ask(PathBuf, Ask, String),
    /// Como ha ido la conexion pedida en el cuadro.
    Entered(PathBuf, std::io::Result<()>),
    /// Algo abierto desde un servidor ha cambiado aqui.
    Edited(Clash),
    /// Un video de un servidor: lo ha abierto un reproductor, o hay que traerlo.
    #[cfg(target_os = "linux")]
    Played(PathBuf, bool),
    /// Lo que se va a renombrar en bloque.
    Bulk(u64, crate::bulk::Loaded),
    /// Una particion que se ha pedido montar, soltar o sacar: en que panel abrirla, y donde ha quedado.
    Mounted(Option<usize>, Result<Option<PathBuf>, String>, &'static str),
    /// Lo soltado en la barra lateral: las carpetas, en que puesto y si habia algo mas.
    Placed(Vec<PathBuf>, usize, bool),
    /// Se ha puesto o quitado como cuadro de los demas programas.
    #[cfg(target_os = "linux")]
    Portal(bool, Result<(), String>),
    /// Un script que ha acabado, con lo que ha ido mal, y si iba en una terminal.
    Scripted(String, Option<String>, bool),
    /// Las opciones de otros programas del Explorador, para la pregunta que lleva ese numero.
    #[cfg(windows)]
    Shell(u64, Result<platform::shell_menu::Asked, String>),
    /// Las dos carpetas, comparadas.
    Compared(u64, Result<core_ops::Report, String>),
    Dupes(u64, Result<core_ops::Twins, String>),
    /// Las fechas de unas fotos, y si son las ultimas.
    Photos(u64, Vec<(PathBuf, Option<chrono::NaiveDateTime>)>, bool),
}

/// Lo que piden los elementos de la ventana. Se hace despues de dibujar.
pub enum Cmd {
    UnpackHere(Vec<PathBuf>),
    UnpackDrop(Vec<PathBuf>),
    UnpackSeven(Vec<PathBuf>),
    PackAsk(Vec<PathBuf>),
    PackGo,
    AddAsk(Vec<PathBuf>),
    AddGo,
    UnpackAsk(Vec<PathBuf>),
    /// Lo escrito en el cuadro de «Extraer en…».
    UnpackTo,
    TestArchives(Vec<PathBuf>),
    Click { side: usize, col: usize, row: usize, toggle: bool, range: bool },
    Column(usize, usize),
    Open(PathBuf),
    Go(usize, PathBuf),
    GoOther(usize, PathBuf),
    NewTab(usize, PathBuf),
    Tab(usize, usize),
    Close(usize, usize),
    /// Volver a llamar a un servidor que no contesta, o dejar de esperarlo.
    Retry(usize),
    Leave(usize),
    Pin(usize, usize),
    Sort(SortBy),
    /// Vuelve al orden de las demas carpetas.
    Unsort,
    /// Agrupar por fecha, o dejar de hacerlo si ya esta asi.
    Group(core_vfs::Days),
    /// Agrupar por la fecha de las fotos, o por la del archivo.
    GroupPhoto(bool),
    Do(Action),
    Favorite(PathBuf),
    Unfavorite(PathBuf),
    /// Plegar o desplegar una seccion de la barra lateral.
    Fold(String),
    OpenTrash,
    Drag(Vec<PathBuf>),
    /// Soltar lo que espera en el menu: mover, copiar o nada.
    Drop(Option<Kind>),
    Resolve(Choice),
    Confirm(bool),
    /// Aceptar o dejar el nombre que se esta escribiendo.
    Name(bool),
    Unload(Kind),
    RenameShelf,
    ShelfBin,
    ShelfPack,
    Unshelve(Option<usize>),
    Measure,
    Report,
    /// Abrir algo encontrado o, con `show`, enseñarlo en su carpeta.
    /// Llevar algo a una carpeta ya elegida, o elegirla.
    Send(Kind, Vec<PathBuf>, PathBuf),
    SendAsk(Kind, Vec<PathBuf>),
    /// Accesos directos: en esa carpeta o, sin ella, en el Escritorio.
    Link(Vec<PathBuf>, Option<PathBuf>),
    CopyPaths(Vec<PathBuf>),
    Props(Vec<PathBuf>),
    /// Las propiedades de un disco.
    DiskProps(platform::Drive),
    /// Abrir algo encontrado
    Visit { side: usize, path: PathBuf, dir: bool, show: bool },
    /// Olvidar lo frecuente.
    Forget,
    /// Abrir con otro programa, aunque se pueda entrar.
    OpenOut(PathBuf),
    /// Quitar el filtro de una columna.
    Unfilter(usize, usize),
    /// Cambiar lo escrito en el filtro del panel.
    Refilter(usize, String),
    /// Identificarse en un servidor.
    Login(PathBuf),
    /// Desplegar o plegar una carpeta en la vista detallada.
    Unfold(usize, usize),
    /// El menu de lo elegido. Sin sitio, junto a ello.
    Menu(Option<Pos2>),
    OpenWith(Box<platform::apps::Program>, Vec<PathBuf>),
    /// El cuadro del sistema para elegir programa.
    #[cfg(windows)]
    Choose(PathBuf),
    Terminal(PathBuf),
    #[cfg(target_os = "linux")]
    Run(PathBuf, Launch),
    /// Lo que otro programa ha puesto en el menu.
    #[cfg(target_os = "linux")]
    Service(Box<platform::apps::Program>, Vec<PathBuf>),
    Script(usize, Vec<PathBuf>),
    /// Los ajustes, con uno señalado.
    Setting(crate::settings::Set),
    /// Lo elegido en las opciones del Explorador.
    #[cfg(windows)]
    ShellDo(u32),
    PasteInto(PathBuf),
    /// Abrir lo elegido en el buscador, o enseñarlo en su carpeta.
    Found(bool),
    /// Hacer algo con ello sin cerrarlo.
    FoundDo(Action),
    Disk(Disk, String),
    /// Lo soltado sobre un lugar no va dentro: se pone detras.
    Beside,
    /// Lo que abarca un recuadro.
    Band(usize, std::collections::BTreeSet<usize>),
    /// Quitarlo de la lista, con su contraseña.
    ForgetServer(PathBuf),
}

/// Lo que se le hace a una particion.
#[derive(Clone, Copy, PartialEq)]
pub enum Disk {
    #[cfg(target_os = "linux")]
    Mount,
    #[cfg(target_os = "linux")]
    Unmount,
    Eject,
}

enum Press {
    Key(Modifiers, Key),
    Text(String),
}

#[derive(Default)]
pub struct Edit {
    pub side: usize,
    pub text: String,
    pub fresh: bool,
    /// Se ha escrito algo: desde ahi se proponen carpetas.
    pub touched: bool,
    pub pick: Option<usize>,
    pub inside: crate::send::Inside,
}

/// Un nombre que se esta escribiendo en la lista.
pub struct Input {
    /// La columna donde esta.
    pub col: u64,
    pub place: PathBuf,
    /// Lo que se renombra; `None` si se crea algo.
    pub from: Option<OsString>,
    pub dir: bool,
    pub text: String,
    pub fresh: bool,
}

pub struct Measure {
    pub frames: u32,
    pub start: Instant,
    pub cpu: f64,
}

pub struct App {
    pub ctx: egui::Context,
    t0: Instant,
    pub first_ms: Option<f64>,
    pub cfg: Config,
    pub dnd: Dnd,
    pub loader: Loader,
    pub layout: PaneLayout,
    pub focus: usize,
    /// Los sitios de la barra lateral.
    pub marks: Vec<Mark>,
    marks_set: bool,
    /// El que se arrastra, y el nombre que se escribe.
    pub mark_drag: Option<usize>,
    pub mark_edit: Option<(usize, String, bool)>,
    pub prefs: Prefs,
    pub minis: crate::views::Minis,
    pub band: Option<crate::views::Band>,
    /// Lo girado de la rueda con Ctrl que aun no ha cambiado el tamaño.
    pub wheel: f32,
    pub icons: std::rc::Rc<Icons>,
    pub fonts: Option<crate::settings::Fonts>,
    pub tune: Option<crate::tune::Tune>,
    pub scripts: Vec<crate::scripts::Script>,
    pub editor: Option<crate::scripts::Editor>,
    pub about: Option<crate::about::About>,
    pub help: Option<crate::help::Help>,
    pub props: Option<crate::props::Props>,
    /// El apartado en el que se cerro.
    pub help_at: Option<String>,
    pub bar_edit: Option<crate::bar::Editor>,
    /// La pregunta al Explorador por sus opciones: su numero y, cuando llega, la respuesta.
    #[cfg(windows)]
    pub shell: (u64, Option<Result<platform::shell_menu::Asked, String>>),
    #[cfg(windows)]
    pub jump: crate::jump::Jump,
    /// Al terminar de montar un disco, buscar en el.
    pub search_there: bool,
    /// Las letras del sistema, cuando se han pedido.
    pub families: Vec<(String, bool)>,
    pub settings_moved: bool,
    /// Lo escrito para buscar un ajuste, y si se sigue escribiendo.
    pub settings_q: String,
    pub settings_typing: bool,
    /// Esta ventana es el cuadro de abrir o guardar de otro programa.
    #[cfg(target_os = "linux")]
    pub pick: Option<crate::pick::Picker>,
    /// Los demas programas abren y guardan con DOCFiles.
    #[cfg(target_os = "linux")]
    pub portal: bool,
    /// Las carpetas se abren con DOCFiles en todo el escritorio.
    #[cfg(target_os = "linux")]
    pub manager: bool,
    pub drives: Vec<Drive>,
    pub phones: Vec<core_remote::phone::Phone>,
    /// Los que han salido hace nada, por si vuelven.
    pub unplugged: Vec<(PathBuf, Instant)>,
    /// Los servidores a la vista, y a quien se le dicen para que los vigile.
    pub asking: Vec<crate::units::Spot>,
    /// En el cuadro de abrir, todas las pestañas de la ventana normal.
    pub tabs_all: bool,
    pub net: std::sync::mpsc::Sender<Vec<crate::units::Spot>>,
    /// Cuando se probo por ultima vez con un movil bloqueado.
    phone_try: Instant,
    pub update: update::Update,
    pub menu: Option<crate::menu::Menu>,
    /// Donde esta lo elegido, para abrir ahi el menu.
    pub menu_at: Option<Pos2>,
    pub programs: Vec<Use>,
    /// Lo que se esta trayendo para abrirlo con otro programa. `None`: el que diga el sistema.
    pub open_with: HashMap<PathBuf, Option<platform::apps::Program>>,
    /// Los huecos entre los lugares, y el puesto que da cada uno.
    pub slots: Vec<(Rect, usize)>,
    /// Los lugares, y el puesto que hay detras de cada uno.
    pub mark_rects: Vec<(Rect, usize)>,
    pub servers: Vec<PathBuf>,
    pub connect: Option<Connect>,
    /// Lo que se ha abierto desde un servidor con otro programa.
    pub opened: Vec<Opened>,
    pub looked: Instant,
    /// La velocidad de cada trabajo.
    pub speed: HashMap<u64, Speed>,
    /// Un arrastre que ha salido de la ventana y espera a que se saquen sus archivos de un comprimido.
    leaving: Option<Vec<PathBuf>>,
    /// Los de cada panel, como en `Prefs::anchos`.
    pub widths: [[f32; 4]; 2],
    pub queue: Queue,
    watcher: Watcher,
    pub tx: Sender<Msg>,
    rx: Receiver<Msg>,
    dirty: HashMap<PathBuf, Changed>,
    flushed: Instant,
    /// Lo que cuesta poner al dia la carpeta mas lenta de las ultimas.
    cost: Duration,
    /// Hasta cuando no se va a leer nada, en milisegundos desde el arranque: lo mira el hilo que recibe los avisos.
    quiet: Arc<AtomicU64>,
    keys: Vec<Press>,
    /// La columna en la que se esta escribiendo el filtro.
    pub typing: Option<u64>,
    pub finder: Option<Finder>,
    pub found_dirs_first: bool,
    /// La del visor y la del buscador.
    pub look: Look,
    /// La de cada panel, al lado de su lista.
    pub looks: [Look; 2],
    /// El visor rapido esta abierto.
    pub quick: bool,
    /// Vista previa en la ultima columna.
    pub last_col: bool,
    /// Los dos lados del primer nombre repetido.
    pub clash_look: Option<[Look; 2]>,
    /// Si el buscador enseña lo elegido; se recuerda de una vez a otra.
    pub preview: bool,
    /// Donde caen los archivos que se pegan desde el buscador.
    pub paste_found: Option<PathBuf>,
    /// La linea elegida en los ajustes, si estan abiertos.
    pub settings: Option<usize>,
    pub frequent: Frecency,
    /// La carpeta en la que se esta, desde cuando, y si ya se ha contado como visita.
    dwell: (PathBuf, Instant, bool),
    pub edit: Option<Edit>,
    pub input: Option<Input>,
    pub bulk: Option<crate::bulk::Bulk>,
    pub compare: Option<crate::sync::Compare>,
    pub dupes: Option<crate::dupes::Dupes>,
    /// Hoy, para los grupos por fecha.
    day: chrono::NaiveDate,
    /// La que se ha dejado para ir a ver una carpeta.
    pub dupes_kept: Option<crate::dupes::Dupes>,
    /// Los pasos de la ultima vez.
    pub bulk_steps: Vec<core_rename::Step>,
    /// Para el fotograma siguiente: lo que se pega en un cuadro de texto, y lo tecleado justo despues de abrirlo o cerrarlo.
    inject: Vec<egui::Event>,
    pub cut: HashSet<PathBuf>,
    /// Lo copiado, para cuando no hay portapapeles del sistema (X11).
    clip: Option<Clip>,
    /// Donde se pidio pegar.
    paste_to: Option<PathBuf>,
    pub undo: Vec<(String, Vec<Step>, u64)>,
    pub confirm: Option<Vec<PathBuf>>,
    pub disk_box: Option<crate::send::DiskBox>,
    pub unpack_to: Option<crate::unpack::UnpackTo>,
    pub pack_box: Option<crate::packing::PackBox>,
    pub add_to: Option<crate::adding::AddTo>,
    pub packing: crate::packing::Packing,
    /// El comprimido del que se espera la contraseña, y lo que hay que hacer al tenerla.
    pub locked: Option<(PathBuf, core_ops::Task)>,
    pub clashes: Vec<Clash>,
    pub clash_all: bool,
    pub drop_menu: Option<DropMenu>,
    pub jobs_open: bool,
    /// Lo hecho desde que se abrio, y como va lo que se esta haciendo.
    pub acts: crate::acts::Acts,
    /// El icono de la barra de tareas. El cuadro de abrir y guardar no lo toca.
    pub dock: Option<crate::dock::Dock>,
    pub shelf: Vec<PathBuf>,
    pub shelf_open: bool,
    /// Lo de la bandeja que va en cada trabajo.
    loads: shelf::Loads,
    /// Que no se vacie al acabar, para copiar a varios sitios.
    pub keep_shelf: bool,
    /// Lo que se pregunta antes de quitar es lo de la bandeja.
    pub confirm_shelf: bool,
    /// Nadie la ha abierto a proposito: se cierra al vaciarse.
    pub shelf_auto: bool,
    /// Las pestañas cerradas, la ultima al final: el panel, el sitio, la primera carpeta y la que se veia.
    pub closed: Vec<(usize, usize, PathBuf, PathBuf, Show)>,
    pub facts: crate::tray::Facts,
    pub shelf_rect: Option<Rect>,
    /// Su boton de la barra de abajo.
    pub shelf_tab: Option<Rect>,
    pub cmds: Vec<Cmd>,
    /// Donde se puede soltar en este fotograma; las ultimas mandan.
    pub targets: Vec<(Rect, PathBuf)>,
    pub panes: Vec<Rect>,
    /// Arrastre de archivos dentro de la ventana, donde no lo lleva el sistema.
    pub drag: Option<Vec<PathBuf>>,
    pub over: Option<Pos2>,
    pub tab_drag: Option<(usize, usize)>,
    release_pointer: bool,
    pub page: isize,
    pub status: String,
    pub log: Vec<String>,
    pub diagnostics: bool,
    pub measure: Option<Measure>,
    pub measured: Option<(f64, f64, usize)>,
    pub memory: Option<u64>,
    pub gpu: String,
    saved: Session,
    /// Una ventana de mas: sus pestañas no se recuerdan.
    extra: bool,
    changed_at: Option<Instant>,
    /// Ya ha dicho que se cierre aunque haya trabajos.
    closing: bool,
    /// Se le esta preguntando si cierra: el titulo y la explicacion.
    pub quitting: Option<(String, &'static str)>,
    /// Desde cuando se ve el aviso de la barra de abajo.
    said: Instant,
    /// Cuanto se han corrido las pestañas de cada panel, y cual se veia entonces.
    pub tabs_off: [f32; 2],
    pub tabs_seen: [(u64, u32); 2],
}

impl App {
    pub fn new(ctx: &egui::Context, win: &(impl HasDisplayHandle + HasWindowHandle), gpu: String, t0: Instant, begin: crate::start::Begin, #[cfg(target_os = "linux")] pick: Option<platform::portal::Pick>) -> Self {
        let mut cfg = Config::load();
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut s = cfg.session();
        #[cfg(target_os = "linux")]
        let pick = pick.map(|p| crate::pick::Picker::new(p, cfg.dir.as_deref(), &mut s));
        #[cfg(target_os = "linux")]
        let own = pick.is_none();
        #[cfg(not(target_os = "linux"))]
        let own = true;
        crate::ink::set_light(s.ajustes.tema_claro);
        crate::view::style(ctx, cfg.accent);
        let mut prefs = s.ajustes.clone();
        prefs.iconos_lateral = prefs.iconos_lateral.clamp(12, 64);
        prefs.ancho_lateral = prefs.ancho_lateral.clamp(130.0, 500.0);
        ctx.set_zoom_factor(prefs.zoom());
        let ctx = ctx.clone();
        let wake = {
            let c = ctx.clone();
            move || c.request_repaint()
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let by = crate::config::order_of(&s.orden).map_or(SortBy::Name, |o| o.0);
        let mut loader = Loader::new(View { by, desc: s.descendente, hidden: s.ocultos, dirs_first: s.carpetas_primero, dirs_az: s.ajustes.carpetas_az, days: core_vfs::Days::No }, wake.clone());
        loader.views = Views { normal: prefs.vista, seen: s.vistas.iter().map(Into::into).collect() };
        let mut panes: Vec<TabGroup> = s
            .paneles
            .iter()
            .take(2)
            .filter(|p| !p.pestanas.is_empty())
            .map(|p| TabGroup { tabs: p.pestanas.iter().map(|t| Tab::chain(&t.raiz, &t.carpeta, t.fijada, t.vista, &loader)).collect(), active: p.activa.min(p.pestanas.len() - 1) })
            .collect();
        let mut focus = s.foco;
        core_remote::init(cfg.dir.as_deref());
        let scripts = crate::scripts::load(cfg.dir.as_deref()).unwrap_or_else(|e| {
            cfg.notices.push(e);
            Vec::new()
        });
        let (extra, back) = (begin.extra, begin.back);
        if own && !extra {
            std::thread::spawn(core_remote::sweep);
        }
        // Una carpeta se abre desde el principio. Lo demas, cuando ya haya ventana.
        let mut later = begin.call;
        let arg = later.open.first().filter(|a| if core_remote::phone::is(a) { core_remote::phone::here(a) } else { core_remote::is_remote(a) || a.is_dir() }).cloned();
        if arg.is_some() {
            later.open.remove(0);
        }
        if extra {
            panes.clear();
        }
        let start = prefs.inicio.clone().unwrap_or_else(home);
        #[cfg(target_os = "linux")]
        if let Some(p) = &pick {
            panes = vec![TabGroup::one(crate::pick::tab(p, start.clone(), &mut loader))];
            focus = 0;
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(p.title()));
        }
        // Tras actualizar se vuelve a donde se estaba, diga lo que diga el ajuste.
        if prefs.abrir_inicio && own && !extra && !back {
            // Las pestañas fijadas son para que esten siempre.
            panes.iter_mut().for_each(|p| p.tabs.retain(|t| t.pinned));
            if arg.is_none() || panes.iter().all(|p| p.tabs.is_empty()) {
                panes.truncate(1 + usize::from(prefs.abrir_dos));
                panes.resize_with(1 + usize::from(prefs.abrir_dos), || TabGroup { tabs: Vec::new(), active: 0 });
                for p in &mut panes {
                    p.tabs.push(Tab::open(&start, &loader));
                    p.active = p.tabs.len() - 1;
                }
                focus = 0;
            } else {
                panes.retain(|p| !p.tabs.is_empty());
                panes.iter_mut().for_each(|p| p.active = p.tabs.len() - 1);
            }
        }
        if panes.is_empty() {
            panes.push(TabGroup::one(Tab::open(arg.as_deref().unwrap_or(&start), &loader)));
        } else if let Some(a) = arg {
            focus = focus.min(panes.len() - 1);
            // Si ya estaba en una pestaña, a ella.
            match panes.iter().enumerate().find_map(|(p, g)| Some((p, g.tabs.iter().position(|t| t.dir() == a)?))) {
                Some((p, i)) => (focus, panes[p].active) = (p, i),
                None => panes[focus].insert(usize::MAX, Tab::open(&a, &loader)),
            }
        }
        let layout = match (panes.pop(), panes.pop()) {
            (Some(right), Some(left)) => PaneLayout::Split { left, right, ratio: s.proporcion.clamp(0.15, 0.85) },
            (Some(g), None) => PaneLayout::Single(g),
            _ => unreachable!(),
        };
        let queue = {
            let (tx, w) = (tx.clone(), wake.clone());
            let dir = cfg.dir.clone();
            if let Some(d) = dir.clone().filter(|_| own && !extra) {
                let (tx, w) = (tx.clone(), wake.clone());
                std::thread::spawn(move || {
                    for t in core_ops::orphans(&d) {
                        let _ = tx.send(Msg::Note(format!("La última vez no terminó: {t}. Revisa el destino.")));
                        w();
                    }
                });
            }
            let q = Queue::new(dir, move |mut d| {
                // Las fechas y los tamanos se leen aqui, no en la interfaz.
                let c = std::mem::take(&mut d.conflicts).into_iter().map(|c| Clash { src: Meta::of(&c.src), dst: Meta::of(&c.dst), c }).collect();
                let _ = tx.send(Msg::Done(d, c));
                w();
            });
            q.verify.store(s.comprobar_copias, Relaxed);
            q
        };
        let dock = own.then(|| crate::dock::Dock::new(platform::dock::Dock::new(win), queue.view()));
        let quiet = Arc::new(AtomicU64::new(0));
        let watcher = {
            let (tx, c, quiet) = (tx.clone(), ctx.clone(), quiet.clone());
            Watcher::new(move |d, names| {
                let _ = tx.send(Msg::Changed(d, names));
                // Si aun no toca leer otra vez, dibujar ahora no serviria de nada.
                let wait = quiet.load(Relaxed).saturating_sub(t0.elapsed().as_millis() as u64);
                c.request_repaint_after(Duration::from_millis(wait));
            })
        };
        {
            // Las unidades se miran cada tres segundos en su hilo: una de red apagada puede tardar mucho en contestar.
            let (tx, w) = (tx.clone(), wake.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Places(platform::places()));
                let (mut last, mut had) = (Vec::new(), Vec::new());
                loop {
                    let phones = core_remote::phone::plugged();
                    if phones != had {
                        if tx.send(Msg::Phones(phones.clone())).is_err() {
                            return;
                        }
                        w();
                        had = phones;
                    }
                    let mut now = platform::drives();
                    // Se redondea para no repintar por cada kilobyte.
                    now.iter_mut().for_each(|d| d.free &= !((1 << 26) - 1));
                    if now != last {
                        if tx.send(Msg::Drives(now.clone())).is_err() {
                            return;
                        }
                        w();
                        last = now;
                    }
                    std::thread::sleep(Duration::from_secs(3));
                }
            });
        }
        let net = {
            let (tx, w) = (tx.clone(), wake.clone());
            crate::units::watch(move |s, up| {
                let ok = tx.send(Msg::Server(s, up)).is_ok();
                w();
                ok
            })
        };
        let tools = Look::dirs(cfg.dir.as_ref());
        let mut a = Self {
            typing: None, compare: None, dupes: None, dupes_kept: None, day: core_vfs::today(), bulk: None, bulk_steps: Vec::new(), finder: None, found_dirs_first: s.buscador_carpetas_primero, look: Look::new(&ctx, cfg.dir.as_ref()), looks: [Look::new(&ctx, cfg.dir.as_ref()), Look::new(&ctx, cfg.dir.as_ref())], quick: false, last_col: s.vista_previa, clash_look: None, preview: false, paste_found: None, settings: None, frequent: Frecency::load(cfg.dir.as_ref().map(|d| d.join("frecuentes.txt"))), dwell: (PathBuf::new(), Instant::now(), false),
            dnd: Dnd::new(win, wake.clone()), icons: Icons::new(&ctx, prefs.iconos_tema.clone()), ctx, t0, first_ms: None, loader, focus: focus.min(layout.count() - 1), layout, marks: s.lugares.clone().unwrap_or_else(|| s.favoritos.iter().cloned().map(Mark::new).collect()), marks_set: s.lugares.is_some(), mark_drag: None, mark_edit: None, prefs, minis: crate::views::Minis::new(tools), band: None, wheel: 0.0, fonts: None, tune: None, scripts, editor: None, about: None, help: None, props: None, help_at: None, bar_edit: None, #[cfg(windows)] shell: (0, None), #[cfg(windows)] jump: Default::default(), search_there: false, families: Vec::new(), settings_moved: false, settings_q: String::new(), settings_typing: false, #[cfg(target_os = "linux")] pick, #[cfg(target_os = "linux")] portal: false, #[cfg(target_os = "linux")] manager: false,
            drives: Vec::new(), phones: Vec::new(), unplugged: Vec::new(), asking: Vec::new(), tabs_all: false, net, phone_try: Instant::now(), update: Default::default(), menu: None, menu_at: None, programs: s.programas.clone(), open_with: HashMap::new(), slots: Vec::new(), mark_rects: Vec::new(), servers: s.servidores.clone(), connect: None, opened: Vec::new(), looked: Instant::now(), speed: HashMap::new(), leaving: None, widths: s.ajustes.anchos(s.ancho_columna), queue, watcher, tx, rx, dirty: HashMap::new(),
            flushed: Instant::now(), cost: Duration::ZERO, quiet, keys: Vec::new(), edit: None, input: None, inject: Vec::new(), cut: HashSet::new(), clip: None, paste_to: None, undo: Vec::new(), confirm: None, unpack_to: None, disk_box: None, pack_box: None, add_to: None, packing: s.comprimir.clone(), locked: None,
            clashes: Vec::new(), clash_all: false, drop_menu: None, jobs_open: false, acts: Default::default(), dock, shelf: s.bandeja.clone(), shelf_open: s.bandeja_abierta, loads: Default::default(), keep_shelf: false, confirm_shelf: false, shelf_auto: s.bandeja_sola, closed: Vec::new(), facts: Default::default(), shelf_rect: None, shelf_tab: None, cmds: Vec::new(), targets: Vec::new(), panes: Vec::new(), drag: None, over: None,
            tab_drag: None, release_pointer: false, page: 20, status: String::new(), log: Vec::new(), diagnostics: false, measure: None,
            extra, measured: None, memory: None, gpu, saved: s, changed_at: None, closing: false, quitting: None, said: Instant::now(), tabs_off: [0.0; 2], tabs_seen: [(u64::MAX, 0); 2], cfg,
        };
        let (tx, w) = (a.tx.clone(), wake.clone());
        let tell = move |c| {
            let _ = tx.send(Msg::Call(c));
            w();
        };
        if let Some(e) = begin.ear {
            e.run(tell.clone());
            #[cfg(windows)]
            a.start_jumper();
            // Mientras haya ventana, «Mostrar en la carpeta» lo atiende ella.
            #[cfg(target_os = "linux")]
            attend(tell);
        }
        if !later.open.is_empty() || !later.show.is_empty() {
            let _ = a.tx.send(Msg::Call(later));
        }
        a.put_fonts();
        #[cfg(target_os = "linux")]
        if let Some(p) = &a.pick {
            a.dnd.parent(&p.p.parent);
            a.frequent.read_only();
        }
        if back {
            a.note(format!("DOCFiles se ha actualizado: {}", platform::update::text()));
        }
        for n in std::mem::take(&mut a.cfg.notices) {
            a.note(n);
        }
        a
    }

    /// La primera vez, la barra lateral empieza con las carpetas del sistema y lo que hubiera en Favoritos.
    fn system_places(&mut self, p: Vec<Place>) {
        if self.marks_set {
            return;
        }
        let mut v: Vec<Mark> = p.into_iter().map(|p| Mark { nombre: p.name, ruta: p.path, icono: String::new() }).collect();
        v.push(Mark { nombre: "Papelera".into(), ruta: crate::side::TRASH.into(), icono: String::new() });
        self.marks.retain(|m| !v.iter().any(|x| x.ruta == m.ruta));
        v.append(&mut self.marks);
        (self.marks, self.marks_set) = (v, true);
    }

    pub fn note(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.said = Instant::now();
        self.log.push(format!("{:>7.1} s  {}", self.t0.elapsed().as_secs_f32(), self.status));
        if self.log.len() > 200 {
            self.log.remove(0);
        }
    }

    pub fn tab(&mut self) -> &mut Tab {
        self.layout.group(self.focus).tab()
    }

    /// Lee otra vez esa carpeta alli donde este abierta.
    pub fn reload_dir(&mut self, d: &Path) {
        for c in self.layout.tabs_mut().flat_map(|t| &mut t.cols).filter(|c| c.dir == d) {
            c.reload(&self.loader);
            c.reveal = true;
        }
    }

    pub fn reload_all(&mut self) {
        for t in self.layout.tabs_mut() {
            for c in &mut t.cols {
                c.dirs().for_each(|d| core_remote::phone::stale(&d));
                c.reload(&self.loader);
            }
        }
    }

    /// Lee otra vez lo que haya abierto de un movil. `shut`: solo lo que estaba esperando a que se desbloquee.
    fn reload_phones(&mut self, shut: bool) {
        let locked = core_remote::phone::Locked.to_string();
        for c in self.layout.tabs_mut().flat_map(|t| &mut t.cols).filter(|c| core_remote::phone::is(&c.dir) && (!shut || c.error.as_ref() == Some(&locked))) {
            c.reload(&self.loader);
        }
    }

    /// Mientras haya uno bloqueado a la vista, se prueba cada poco.
    fn wait_phone(&mut self) {
        const EVERY: Duration = Duration::from_secs(3);
        if self.phones.is_empty() {
            return;
        }
        let locked = core_remote::phone::Locked.to_string();
        if !self.layout.groups().iter().flat_map(|g| &g.tabs[g.active].cols).any(|c| c.error.as_ref() == Some(&locked)) {
            return;
        }
        let left = EVERY.saturating_sub(self.phone_try.elapsed());
        if left.is_zero() {
            self.phone_try = Instant::now();
            self.reload_phones(true);
        }
        self.ctx.request_repaint_after(if left.is_zero() { EVERY } else { left });
    }

    /// Lo que enseña el visor rapido: donde esta el cursor.
    pub fn under_cursor(&mut self) -> Option<PathBuf> {
        let c = self.tab().col();
        c.cursor.filter(|i| c.sel.contains(i)).and_then(|i| c.path(i))
    }

    /// El archivo siguiente (o el anterior) de la carpeta, saltando las subcarpetas.
    pub fn look_next(&mut self, by: isize) {
        let l = &self.loader;
        let t = self.layout.group(self.focus).tab();
        let c = t.active;
        let col = &mut t.cols[c];
        let mut i = col.cursor.unwrap_or(0) as isize;
        loop {
            i += by;
            let Some(e) = usize::try_from(i).ok().and_then(|i| col.entries.get(i)) else { return };
            if !e.dir {
                break;
            }
        }
        col.reveal = true;
        t.click(c, i as usize, false, false, l);
    }

    /// Que puesto ocupa lo que enseña el visor entre los archivos de la carpeta, y cuantos son.
    pub fn look_place(&mut self) -> (usize, usize) {
        let c = self.tab().col();
        let at = c.cursor.filter(|i| c.entries.get(*i).is_some_and(|e| !e.dir));
        let files = |v: &[core_vfs::Entry]| v.iter().filter(|e| !e.dir).count();
        (at.map_or(0, |i| files(&c.entries[..=i])), files(&c.entries))
    }

    /// Lo que hay que ir leyendo para enseñarlo en este fotograma.
    fn choose_look(&mut self) {
        let mut w = self.found_look().map(|p| (p, true));
        if w.is_none() && self.quick {
            w = self.under_cursor().map(|p| (p, true));
        }
        if let Some(d) = &self.dupes {
            w = d.preview().map(|p| (p, true));
        }
        self.look.want(w, self.loader.view);
        let common = self.shared_look();
        for side in 0..2 {
            let w = (side < self.layout.count()).then(|| {
                let t = self.layout.group(side).tab();
                // Con una sola vista previa para los dos paneles, es la del que se usa.
                let beside = if common { side == self.focus } else if t.mode == Show::Columns { self.last_col } else { self.prefs.vista_previa_lado };
                let c = t.col();
                c.sel.first().filter(|_| beside && c.sel.len() == 1).and_then(|i| c.entries.get(*i)).filter(|e| !e.dir).map(|e| (join(&c.dir, &e.name), false))
            });
            self.looks[side].want(w.flatten(), self.loader.view);
        }
    }

    /// Con dos paneles, si hay una vista previa comun a la derecha.
    pub fn shared_look(&self) -> bool {
        let columns = self.layout.any_columns();
        self.layout.is_split() && self.prefs.vista_previa_una && (self.prefs.vista_previa_lado || self.last_col && columns)
    }

    /// Enseñar u ocultar la vista previa. Con dos paneles: ninguna, una comun, una en cada uno.
    pub fn cycle_preview(&mut self) {
        let columns = self.tab().mode == Show::Columns;
        if !self.layout.is_split() {
            if columns {
                self.last_col ^= true;
            } else {
                self.prefs.vista_previa_lado ^= true;
            }
            return;
        }
        let any = self.prefs.vista_previa_lado || self.last_col && self.layout.any_columns();
        let one = self.shared_look();
        // De ninguna a una; de una a dos; de dos a ninguna.
        let (on, single) = if one { (true, false) } else if any { (false, true) } else { (true, true) };
        (self.prefs.vista_previa_lado, self.last_col, self.prefs.vista_previa_una) = (on, on, single);
        self.note(match (on, single) { (false, _) => "Sin vista previa", (true, true) => "Una vista previa, la del panel activo", _ => "Dos vistas previas, para comparar" });
    }

    /// Se esta viendo un archivo en el visor o al lado de la lista.
    fn looking(&mut self) -> bool {
        self.quick || self.tab().mode == Show::Columns || self.looks[self.focus].path().is_some()
    }

    /// La vista previa con la que se trabaja: la que esta encima de todo o la del panel activo.
    pub fn eye(&mut self) -> &mut Look {
        if self.quick { &mut self.look } else { &mut self.looks[self.focus] }
    }

}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    let d = n.to_string();
    let mut t = String::new();
    for (i, c) in d.chars().enumerate() {
        // En espanol, el punto de los millares empieza en las cinco cifras.
        if i > 0 && d.len() > 4 && (d.len() - i) % 3 == 0 {
            t.push('.');
        }
        t.push(c);
    }
    format!("{t} {}", if n == 1 { one } else { many })
}

pub fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map_or_else(|| Path::new("/").to_path_buf(), PathBuf::from)
}

/// Ruta completa y sin «..» en medio.
pub fn tidy(p: &Path) -> PathBuf {
    let p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut out = PathBuf::new();
    for c in p.components() {
        if c == std::path::Component::ParentDir {
            out.pop();
        } else {
            out.push(c);
        }
    }
    out
}

/// Lo que le pide la ventana: `eframe` en Linux y `run.rs` en Windows.
impl App {
    /// Un fotograma.
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let t = Instant::now();
        if self.first_ms.is_none() {
            self.first_ms = Some(self.t0.elapsed().as_secs_f64() * 1e3);
            crate::start::STARTED.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.icons.collect(&self.ctx);
        self.minis.collect(&self.ctx);
        self.messages();
        self.drops();
        self.keyboard();
        // Los botones laterales del raton.
        for (b, a) in [(egui::PointerButton::Extra1, Action::Back), (egui::PointerButton::Extra2, Action::Forward)] {
            if ui.input(|i| i.pointer.button_pressed(b)) {
                self.act(a);
            }
        }
        self.choose_look();
        self.draw(ui);
        self.inner_drag();
        // Lo que copia un cuadro de texto va al portapapeles del sistema.
        let texts: Vec<String> = self.ctx.output_mut(|o| o.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(s) = c { Some(s.clone()) } else { None }).collect());
        for s in texts {
            self.cut.clear();
            self.dnd.copy(Clip::Text(s));
        }
        for c in std::mem::take(&mut self.cmds) {
            self.run(c);
            self.ctx.request_repaint();
        }
        self.focus = self.focus.min(self.layout.count() - 1);
        for g in 0..self.layout.count() {
            self.layout.group(g).tab().track();
        }
        // Al pasar de medianoche, lo de hoy ya es de ayer.
        if std::mem::replace(&mut self.day, core_vfs::today()) != self.day {
            let l = &self.loader;
            self.layout.tabs_mut().flat_map(|t| &mut t.cols).filter(|c| c.by_days().on()).for_each(|c| c.reload(l));
        }

        self.count_visit();
        // Se vigilan las carpetas a la vista.
        let watch = self.layout.groups().iter().flat_map(|g| g.tabs[g.active].cols.iter()).filter(|c| c.loaded && c.error.is_none()).flat_map(|c| c.dirs()).collect();
        self.watcher.set(watch);
        self.watch_opened();
        self.wait_phone();
        self.watch_units();
        self.watch_updates();
        self.save(false);

        let busy = !self.queue.jobs().is_empty();
        if let Some(d) = &mut self.dock {
            let focus = self.ctx.input(|i| i.viewport().focused.unwrap_or(true) && i.viewport().minimized != Some(true));
            d.frame(self.prefs.progreso_icono, focus, busy);
        }
        if busy {
            self.ctx.request_repaint_after(Duration::from_millis(100));
        }
        #[cfg(target_os = "linux")]
        let watched = core_remote::web::watched();
        #[cfg(not(target_os = "linux"))]
        let watched = false;
        if !busy && !watched {
            self.closing = false;
            self.quitting = None;
        }
        if !self.status.is_empty() {
            // Lo que dice que algo esta en marcha espera mas; todo queda en el diagnostico.
            let left = Duration::from_secs(if self.status.ends_with('…') { 90 } else { 15 + self.status.len() as u64 / 20 }).saturating_sub(self.said.elapsed());
            if left.is_zero() {
                self.status.clear();
            }
            self.ctx.request_repaint_after(left);
        }
        if ui.input(|i| i.viewport().close_requested()) && (busy || watched) && !self.closing {
            // Cerrar otra vez con la pregunta delante es contestarla.
            if self.quitting.is_none() {
                self.ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.quitting = Some(if busy {
                    let n = self.queue.jobs().len();
                    (if n == 1 { "Hay un trabajo en marcha".into() } else { format!("Hay {n} trabajos en marcha") }, "Si sales ahora se cancela. Lo que ya está hecho se queda, y ningún archivo se queda a medias.")
                } else {
                    ("Otro programa está viendo un vídeo del servidor".into(), "Si sales ahora, el vídeo se corta.")
                });
                // Puede estar minimizada o detras de otra.
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.ctx.request_repaint();
            }
        }
        if let Some(m) = &mut self.measure {
            m.frames += 1;
            m.cpu += t.elapsed().as_secs_f64() * 1e3;
            if m.frames >= 300 {
                let (fps, ms) = (f64::from(m.frames) / m.start.elapsed().as_secs_f64(), m.cpu / f64::from(m.frames));
                self.measure = None;
                let n = self.tab().col().entries.len();
                self.measured = Some((fps, ms, n));
                self.memory = platform::private_bytes();
            }
            self.ctx.request_repaint();
        }
    }

    pub fn quit(&mut self, yes: bool) {
        self.quitting = None;
        if yes {
            self.closing = true;
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.ctx.request_repaint();
    }

    /// Al cerrar. No vuelve.
    pub fn leave(&mut self) {
        self.pick_end();
        self.save(true);
        self.queue.cancel_all();
        let t = Instant::now();
        while !self.queue.jobs().is_empty() && t.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.dnd.close();
        core_remote::leave();
        // El hilo del arrastre usa la conexion de la ventana: el proceso acaba antes de que se cierre.
        platform::quit(0);
    }

    /// Se ha perdido la tarjeta grafica, y con ella todas las imagenes: se piden otra vez.
    #[cfg(windows)]
    pub fn pictures_lost(&mut self) {
        let dir = self.cfg.dir.clone();
        self.icons.lost();
        self.minis = crate::views::Minis::new(Look::dirs(dir.as_ref()));
        for l in std::iter::once(&mut self.look).chain(&mut self.looks) {
            *l = Look::new(&self.ctx, dir.as_ref());
        }
        if let Some(h) = &mut self.help {
            h.pictures_lost();
        }
    }
}

#[cfg(target_os = "linux")]
impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        self.hook(raw);
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.frame(ui);
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.leave();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plurales() {
        assert_eq!(plural(1, "a", "b"), "1 a");
        assert_eq!(plural(1234, "a", "b"), "1234 b");
        assert_eq!(plural(1234567, "a", "b"), "1.234.567 b");
    }
    #[test]
    fn rutas_sin_puntos() {
        assert_eq!(tidy(Path::new("/a/b/../c/./d")), tidy(Path::new("/a/c/d")));
        assert_eq!(tidy(Path::new("/..")), tidy(Path::new("/")));
    }
}
