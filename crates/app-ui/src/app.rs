//! El estado del programa y lo que hace cada orden. El dibujo esta en `view.rs`.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use core_remote::arch::is_arch;
use core_ops::{Choice, Done, Kind, Queue, Step, Task};
use core_search::Frecency;
use core_vfs::{Changed, SortBy, View, Watcher};
use eframe::egui::{self, pos2, Key, Modifiers, Pos2, Rect};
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

/// Lo que llega de los hilos de trabajo.
pub enum Msg {
    /// Un equipo de la red, o que ya no se busca mas.
    Near(u64, Option<core_remote::near::Near>),
    Changed(PathBuf, Changed),
    Done(Done, Vec<Clash>),
    Note(String),
    Places(Vec<Place>),
    Drives(Vec<Drive>),
    Families(Vec<(String, bool)>),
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
    /// Las fechas de unas fotos, y si son las ultimas.
    Photos(u64, Vec<(PathBuf, Option<chrono::NaiveDateTime>)>, bool),
}

/// Lo que piden los elementos de la ventana. Se hace despues de dibujar.
pub enum Cmd {
    Click { side: usize, col: usize, row: usize, toggle: bool, range: bool },
    Column(usize, usize),
    Open(PathBuf),
    Go(usize, PathBuf),
    GoOther(usize, PathBuf),
    NewTab(usize, PathBuf),
    Tab(usize, usize),
    Close(usize, usize),
    Pin(usize, usize),
    Sort(SortBy),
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
    Unshelve(Option<usize>),
    Measure,
    Report,
    /// Abrir algo encontrado o, con `show`, enseñarlo en su carpeta.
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

pub struct Edit {
    pub side: usize,
    pub text: String,
    pub fresh: bool,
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
    pub col_w: f32,
    pub queue: Queue,
    watcher: Watcher,
    pub tx: Sender<Msg>,
    rx: Receiver<Msg>,
    dirty: HashMap<PathBuf, Changed>,
    flushed: Instant,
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
    /// Los pasos de la ultima vez.
    pub bulk_steps: Vec<core_rename::Step>,
    /// Para el fotograma siguiente: lo que se pega en un cuadro de texto, y lo tecleado justo despues de abrirlo o cerrarlo.
    inject: Vec<egui::Event>,
    pub cut: HashSet<PathBuf>,
    /// Lo copiado, para cuando no hay portapapeles del sistema (X11).
    clip: Option<Clip>,
    /// Donde se pidio pegar.
    paste_to: Option<PathBuf>,
    undo: Vec<(String, Vec<Step>)>,
    pub confirm: Option<Vec<PathBuf>>,
    pub clashes: Vec<Clash>,
    pub clash_all: bool,
    pub drop_menu: Option<DropMenu>,
    pub jobs_open: bool,
    /// Una sincronizacion recien empezada: si dura, se enseña lo que lleva.
    pub syncing: Option<Instant>,
    pub shelf: Vec<PathBuf>,
    pub shelf_open: bool,
    pub shelf_rect: Option<Rect>,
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
    closing: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, t0: Instant, begin: crate::start::Begin, #[cfg(target_os = "linux")] pick: Option<platform::portal::Pick>) -> Self {
        let mut cfg = Config::load();
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut s = cfg.session();
        #[cfg(target_os = "linux")]
        let pick = pick.map(|p| crate::pick::Picker::new(p, cfg.dir.as_deref(), &mut s));
        #[cfg(target_os = "linux")]
        let own = pick.is_none();
        #[cfg(not(target_os = "linux"))]
        let own = true;
        crate::view::style(&cc.egui_ctx, cfg.accent);
        let mut prefs = s.ajustes.clone();
        prefs.iconos_lateral = prefs.iconos_lateral.clamp(12, 64);
        prefs.ancho_lateral = prefs.ancho_lateral.clamp(130.0, 500.0);
        cc.egui_ctx.set_zoom_factor(prefs.zoom());
        let ctx = cc.egui_ctx.clone();
        let wake = {
            let c = ctx.clone();
            move || c.request_repaint()
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let by = match s.orden.as_str() {
            "tamano" => SortBy::Size,
            "fecha" => SortBy::Date,
            "tipo" => SortBy::Type,
            _ => SortBy::Name,
        };
        let mut loader = Loader::new(View { by, desc: s.descendente, hidden: s.ocultos, dirs_first: s.carpetas_primero, dirs_az: s.ajustes.carpetas_az }, wake.clone());
        loader.views = Views { normal: prefs.vista, seen: s.vistas.iter().map(|v| (v.carpeta.clone(), v.vista)).collect() };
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
        let extra = begin.extra;
        if own && !extra {
            std::thread::spawn(core_remote::sweep);
        }
        // Una carpeta se abre desde el principio. Lo demas, cuando ya haya ventana.
        let mut later = begin.call;
        let arg = later.open.first().filter(|a| core_remote::is_remote(a) || a.is_dir()).cloned();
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
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Title(p.title()));
        }
        if prefs.abrir_inicio && own && !extra {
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
        let watcher = {
            let (tx, w) = (tx.clone(), wake.clone());
            Watcher::new(move |d, names| {
                let _ = tx.send(Msg::Changed(d, names));
                w();
            })
        };
        {
            // Las unidades se miran cada tres segundos en su hilo: una de red apagada puede tardar mucho en contestar.
            let (tx, w) = (tx.clone(), wake.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Places(platform::places()));
                let mut last = Vec::new();
                loop {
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
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut gpu = cc.gl.as_ref().map_or("?".into(), |gl| {
            use eframe::glow::HasContext;
            // SAFETY: el contexto GL es el de la ventana y esta activo aqui.
            unsafe { gl.get_parameter_string(eframe::glow::RENDERER) }
        });
        #[cfg(windows)]
        if let Some(r) = &cc.wgpu_render_state {
            gpu = format!("{} (DirectX)", r.adapter.get_info().name);
        }
        let tools = Look::dirs(cfg.dir.as_ref());
        let mut a = Self {
            typing: None, compare: None, bulk: None, bulk_steps: Vec::new(), finder: None, found_dirs_first: s.buscador_carpetas_primero, look: Look::new(&ctx, cfg.dir.as_ref()), looks: [Look::new(&ctx, cfg.dir.as_ref()), Look::new(&ctx, cfg.dir.as_ref())], quick: false, last_col: s.vista_previa, clash_look: None, preview: false, paste_found: None, settings: None, frequent: Frecency::load(cfg.dir.as_ref().map(|d| d.join("frecuentes.txt"))), dwell: (PathBuf::new(), Instant::now(), false),
            dnd: Dnd::new(cc, wake.clone()), ctx, t0, first_ms: None, loader, focus: focus.min(layout.count() - 1), layout, marks: s.lugares.clone().unwrap_or_else(|| s.favoritos.iter().cloned().map(Mark::new).collect()), marks_set: s.lugares.is_some(), mark_drag: None, mark_edit: None, icons: Icons::new(&cc.egui_ctx, prefs.iconos_tema.clone()), prefs, minis: crate::views::Minis::new(tools), band: None, wheel: 0.0, fonts: None, tune: None, scripts, editor: None, about: None, help: None, props: None, help_at: None, bar_edit: None, #[cfg(windows)] shell: (0, None), #[cfg(windows)] jump: Default::default(), search_there: false, families: Vec::new(), settings_moved: false, #[cfg(target_os = "linux")] pick, #[cfg(target_os = "linux")] portal: false, #[cfg(target_os = "linux")] manager: false,
            drives: Vec::new(), menu: None, menu_at: None, programs: s.programas.clone(), open_with: HashMap::new(), slots: Vec::new(), mark_rects: Vec::new(), servers: s.servidores.clone(), connect: None, opened: Vec::new(), looked: Instant::now(), speed: HashMap::new(), leaving: None, col_w: s.ancho_columna.clamp(120.0, 900.0), queue, watcher, tx, rx, dirty: HashMap::new(),
            flushed: Instant::now(), keys: Vec::new(), edit: None, input: None, inject: Vec::new(), cut: HashSet::new(), clip: None, paste_to: None, undo: Vec::new(), confirm: None,
            clashes: Vec::new(), clash_all: false, drop_menu: None, jobs_open: false, syncing: None, shelf: s.bandeja.clone(), shelf_open: s.bandeja_abierta, shelf_rect: None, cmds: Vec::new(), targets: Vec::new(), panes: Vec::new(), drag: None, over: None,
            tab_drag: None, release_pointer: false, page: 20, status: String::new(), log: Vec::new(), diagnostics: false, measure: None,
            extra, measured: None, memory: None, gpu, saved: s, changed_at: None, closing: false, cfg,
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
        if !later.open.is_empty() {
            let _ = a.tx.send(Msg::Call(later));
        }
        a.put_fonts();
        #[cfg(target_os = "linux")]
        if let Some(p) = &a.pick {
            a.dnd.parent(&p.p.parent);
            a.frequent.read_only();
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
        self.log.push(format!("{:>7.1} s  {}", self.t0.elapsed().as_secs_f32(), self.status));
        if self.log.len() > 200 {
            self.log.remove(0);
        }
    }

    pub fn tab(&mut self) -> &mut Tab {
        self.layout.group(self.focus).tab()
    }

    pub fn reload_all(&mut self) {
        for t in self.layout.tabs_mut() {
            t.cols.iter_mut().for_each(|c| c.reload(&self.loader));
        }
    }

    fn messages(&mut self) {
        while let Ok(l) = self.loader.rx.try_recv() {
            let mut fail = None;
            let failed = l.result.is_err() && l.sub.is_none();
            let ask = l.result.as_ref().err().and_then(Ask::of);
            let mut r = Some(l.result);
            for t in self.layout.tabs_mut() {
                if t.fill(l.col, l.sub.as_deref(), &mut r, &self.loader) {
                    fail = fail.or(t.fail.take());
                    if let (true, Some(c)) = (failed, t.cols.iter().find(|c| c.id == l.col)) {
                        self.watcher.forget(&c.dir);
                    }
                    break;
                }
            }
            if let Some(e) = fail {
                self.note(format!("No se puede desplegar: {e}"));
            }
            // Se pregunta sin que haya que pedirlo, si es lo que se esta mirando.
            if let (Some(a), Some(c)) = (ask, self.tab().cols.last().filter(|c| c.id == l.col)) {
                let d = c.dir.clone();
                self.asked(d, a, String::new());
            }
        }
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Changed(d, names) => self.touch(d, names),
                Msg::Note(s) => self.note(s),
                Msg::Places(p) => self.system_places(p),
                Msg::Families(v) => self.families = v,
                Msg::Face(list, f) => self.set_font(list, f),
                Msg::Drives(d) => self.drives = d,
                Msg::Go { side, path, file } => {
                    self.arrived(&path);
                    let side = side.min(self.layout.count() - 1);
                    let t = self.layout.group(side).tab();
                    if file {
                        t.go_file(&path, &self.loader);
                    } else {
                        t.go(&path, &path, &self.loader);
                    }
                }
                #[cfg(windows)]
                Msg::Jumped(s) => self.jumped(s),
                Msg::Call(c) => self.called(c),
                Msg::Come(d, f) => self.come(d, f),
                #[cfg(target_os = "linux")]
                Msg::Manager(on, r) => {
                    self.manager = r.is_ok() == on;
                    if self.manager && !self.extra {
                        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                        attend(move |c| {
                            let _ = tx.send(Msg::Call(c));
                            ctx.request_repaint();
                        });
                    }
                    self.note(match r {
                        Err(e) => format!("No se pudo: {e}"),
                        Ok(()) if on => "Hecho: las carpetas se abren con DOCFiles. Si Dolphin está abierto, ciérralo para que «Mostrar en la carpeta» cambie también".into(),
                        Ok(()) => "Hecho: vuelve el gestor de antes".into(),
                    });
                }
                Msg::Open(p) => self.cmds.push(Cmd::Open(p)),
                Msg::Gone(p) => {
                    self.frequent.forget(&p);
                    self.note(format!("Ya no existe {}", p.display()));
                }
                Msg::Done(d, c) => self.finished(d, c),
                Msg::Ask(p, a, w) => self.asked(p, a, w),
                Msg::Near(id, n) => self.near(id, n),
                Msg::Entered(p, r) => self.entered(p, r),
                #[cfg(target_os = "linux")]
                Msg::Played(p, true) => {
                    self.note(format!("Viendo «{}» desde el servidor. No cierres DOCFiles mientras", crate::tab::name_of(&p)));
                    self.frequent.visit(&p, false);
                }
                #[cfg(target_os = "linux")]
                Msg::Played(p, false) => {
                    self.note(format!("Tu reproductor solo abre archivos de este equipo: trayendo «{}»…", crate::tab::name_of(&p)));
                    self.queue.add(Task::Fetch(p));
                }
                Msg::Compared(id, r) => self.compared(id, r),
                Msg::Placed(dirs, at, odd) => self.placed(dirs, at, odd),
                #[cfg(target_os = "linux")]
                Msg::Portal(on, r) => {
                    self.portal = r.is_ok() == on;
                    self.note(match (r, on) {
                        (Err(e), true) => format!("No se pudo: {e}"),
                        (Err(e), false) => format!("No se pudo quitar: {e}"),
                        (Ok(()), true) => "Hecho. Los programas que estén abiertos hay que cerrarlos y volver a abrirlos".into(),
                        (Ok(()), false) => "Hecho: vuelve el cuadro de siempre".into(),
                    });
                }
                Msg::Scripted(name, None, console) => {
                    if !console {
                        self.note(format!("Terminado: «{name}»"));
                    }
                }
                Msg::Scripted(name, Some(e), _) => self.note(format!("«{name}» no ha ido bien: {e}")),
                #[cfg(windows)]
                Msg::Shell(n, r) => {
                    if n == self.shell.0 && self.menu.is_some() {
                        self.shell_came(r);
                    }
                }
                Msg::Mounted(side, r, said) => match r {
                    Err(e) => {
                        self.search_there = false;
                        self.note(format!("No se pudo: {e}"));
                    }
                    Ok(p) => {
                        self.note(said);
                        self.drives = platform::drives();
                        if let (Some(side), Some(p)) = (side, p) {
                            let side = side.min(self.layout.count() - 1);
                            if std::mem::take(&mut self.search_there) {
                                let name = crate::tab::name_of(&p);
                                self.find_in(p, name);
                            } else {
                                self.cmds.push(Cmd::Go(side, p));
                            }
                        }
                    }
                },
                Msg::Bulk(id, l) => self.bulk_loaded(id, l),
                Msg::Photos(id, v, last) => self.bulk_photos(id, v, last),
                Msg::Edited(c) => {
                    self.clashes.retain(|x| x.c != c.c);
                    self.clashes.push(c);
                }
            }
        }
        // Los avisos llegan a rafagas: como mucho una lectura cada 200 ms.
        if !self.dirty.is_empty() {
            let wait = Duration::from_millis(200).saturating_sub(self.flushed.elapsed());
            if wait.is_zero() {
                let dirty = std::mem::take(&mut self.dirty);
                self.flushed = Instant::now();
                if dirty.contains_key(Path::new("")) {
                    self.reload_all();
                }
                for l in std::iter::once(&mut self.look).chain(&mut self.looks) {
                    dirty.iter().for_each(|(d, names)| l.changed(d, names));
                }
                for t in self.layout.tabs_mut() {
                    t.cols.iter_mut().for_each(|c| c.refresh(&dirty, &self.loader));
                }
            } else {
                self.ctx.request_repaint_after(wait);
            }
        }
    }

    fn drops(&mut self) {
        let scale = if self.dnd.pixels() { self.ctx.pixels_per_point() } else { self.ctx.zoom_factor() };
        let at = |x: f32, y: f32| pos2(x / scale, y / scale);
        for e in self.dnd.events() {
            match e {
                Ev::Enter { mimes, x, y } => {
                    self.log.push(format!("{:>7.1} s  entra un arrastre: {}", self.t0.elapsed().as_secs_f32(), mimes.join(" | ")));
                    self.over = Some(at(x, y));
                }
                Ev::Motion { x, y } => self.over = Some(at(x, y)),
                Ev::Leave => self.over = None,
                Ev::DropFailed(e) => self.note(format!("No se pudo soltar: {e}")),
                Ev::SourceEnd(ok) => self.log.push(format!("{:>7.1} s  arrastre {}", self.t0.elapsed().as_secs_f32(), if ok { "aceptado" } else { "cancelado" })),
                Ev::ClipLost => {
                    self.cut.clear();
                    self.clip = None;
                }
                Ev::PasteEmpty => {
                    if self.paste_to.take().is_some() {
                        self.note("No hay nada que pegar");
                    }
                }
                Ev::Paste { mime, data, cut } => self.pasted(&mime, data, cut),
                Ev::Drop { x, y, mime, data, mv } => {
                    let at = at(x, y);
                    if let (Some((_, i)), true) = (self.slot(at), mime == dnd::URI) {
                        let files = dnd::asked(dnd::parse_uris(&data).0);
                        self.over = None;
                        self.place(files, i);
                        continue;
                    }
                    let shelf = self.shelf_rect.is_some_and(|r| r.contains(at));
                    if shelf && mime == dnd::URI {
                        let files = dnd::parse_uris(&data).0;
                        self.to_shelf(files);
                        continue;
                    }
                    let Some(dest) = self.target(at) else {
                        self.note("Suéltalo sobre una carpeta");
                        continue;
                    };
                    let (files, urls) = if mime == dnd::URI { dnd::parse_uris(&data) } else { Default::default() };
                    if !files.is_empty() {
                        self.receive(files, dest, mv, at);
                        continue;
                    }
                    let (name, bytes) = match (dnd::file_name(&mime), mime.strip_prefix("image/")) {
                        (Some(n), _) => (n.to_string(), data),
                        (_, Some(ext)) => (format!("imagen.{}", ext.split([';', '+']).next().unwrap_or("bin")), data),
                        _ if !urls.is_empty() => ("enlace.txt".into(), urls.join("\n").into_bytes()),
                        _ => ("texto.txt".into(), data),
                    };
                    self.queue.add(Task::Save { dir: dest, name, data: bytes });
                }
            }
        }
    }

    /// Un hueco entre dos lugares, si es ahi donde se esta.
    pub fn slot(&self, at: Pos2) -> Option<(Rect, usize)> {
        self.slots.iter().find(|s| s.0.contains(at)).copied()
    }

    /// Pone unas carpetas en la barra lateral. Se mira aparte si lo son: pueden estar en un servidor.
    fn place(&self, files: Vec<PathBuf>, at: usize) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let n = files.len();
            let dirs: Vec<PathBuf> = files.into_iter().filter(|p| core_vfs::up(p).is_none() || core_vfs::stat(p).is_ok_and(|e| e.dir)).collect();
            let odd = dirs.len() < n;
            let _ = tx.send(Msg::Placed(dirs, at, odd));
            ctx.request_repaint();
        });
    }
    fn placed(&mut self, dirs: Vec<PathBuf>, at: usize, odd: bool) {
        if dirs.is_empty() {
            return self.note("En la barra lateral solo se pueden poner carpetas");
        }
        let mut i = at.min(self.marks.len());
        let mut was = false;
        for d in dirs {
            // Si ya estaba, cambia de sitio, con su nombre y su icono.
            let m = match self.marks.iter().position(|m| m.ruta == d) {
                Some(k) => {
                    was = true;
                    i -= usize::from(k < i);
                    self.marks.remove(k)
                }
                None => Mark::new(d),
            };
            self.marks.insert(i, m);
            i += 1;
        }
        self.prefs.plegadas.retain(|s| s != "lugares");
        self.note(if odd { "Añadidas las carpetas; los archivos, no" } else if was { "Ya estaba: se ha cambiado de sitio" } else { "Añadido a la barra lateral" });
    }

    pub fn target(&self, at: Pos2) -> Option<PathBuf> {
        self.targets.iter().rev().find(|(r, _)| r.contains(at)).map(|(_, p)| p.clone())
    }

    /// Algo soltado en `dest`. Si no se ha dicho con una tecla ni en la configuracion, se pregunta si copiar o mover.
    pub fn receive(&mut self, files: Vec<PathBuf>, dest: PathBuf, mv: Option<bool>, at: Pos2) {
        let files = dnd::asked(files);
        // De un comprimido solo se puede copiar: no hay nada que preguntar.
        let mv = if files.iter().any(|f| is_arch(f)) { Some(false) } else { mv };
        // Lo que ya esta en esa carpeta, o es esa carpeta, no se toca: casi siempre es un arrastre sin querer.
        let files: Vec<PathBuf> = files.into_iter().filter(|f| core_vfs::up(f).as_ref() != Some(&dest) && *f != dest).collect();
        if files.is_empty() {
            return self.note("Ya está en esa carpeta");
        }
        match mv.or(self.cfg.on_drop) {
            Some(m) => self.queue.add(Task::Transfer { kind: if m { Kind::Move } else { Kind::Copy }, items: files, dest }),
            None => {
                // Soltado en un lugar, puede que lo que se quisiera fuera ponerlo al lado.
                let slot = self.mark_rects.iter().find(|m| m.0.contains(at)).map(|m| m.1);
                self.drop_menu = Some(DropMenu { at, files, dest, slot });
                // Para poder responder con el teclado, si el escritorio lo permite.
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
    }

    pub fn to_shelf(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return self.note("No hay nada elegido");
        }
        for f in files {
            if !self.shelf.contains(&f) {
                self.shelf.push(f);
            }
        }
        self.shelf_open = true;
    }

    fn pasted(&mut self, mime: &str, data: Vec<u8>, cut: bool) {
        let found = self.paste_found.take();
        // En Windows, lo de un servidor se copia como texto: el portapapeles de archivos solo admite los suyos.
        let ours = match &self.clip {
            Some(Clip::Files { paths, cut }) if mime != dnd::URI && !mime.starts_with("image/") && paths.iter().any(|p| core_remote::is_remote(p)) && String::from_utf8_lossy(&data).trim_matches('\0') == lines(paths) => Some(*cut),
            _ => None,
        };
        if let Some(cut) = ours {
            self.paste_found = found;
            let c = self.clip.clone().unwrap();
            return self.pasted(dnd::URI, c.data(dnd::URI).into_bytes(), cut);
        }
        let Some(dest) = self.paste_to.take().or(found.filter(|_| mime == dnd::URI)) else {
            // Se pego en un cuadro de texto.
            if !mime.starts_with("image/") {
                let s = String::from_utf8_lossy(&data);
                self.inject.push(egui::Event::Paste(s.trim_matches('\0').lines().next().unwrap_or("").to_string()));
            }
            return;
        };
        let (files, _) = if mime == dnd::URI { dnd::parse_uris(&data) } else { Default::default() };
        let files = dnd::asked(files);
        if !files.is_empty() {
            if cut {
                // Solo se puede mover una vez.
                self.dnd.forget();
                self.cut.clear();
                self.clip = None;
            }
            if let Some(f) = &mut self.finder {
                f.said = Some(format!("{} {} en {}", if cut { "Moviendo" } else { "Copiando" }, plural(files.len(), "elemento", "elementos"), dest.display()));
            }
            self.queue.add(Task::Transfer { kind: if cut { Kind::Move } else { Kind::Copy }, items: files, dest });
            return;
        }
        let name = match (dnd::file_name(mime), mime.strip_prefix("image/")) {
            (Some(n), _) => n.to_string(),
            (_, ext) => format!("paste_{}.{}", chrono::Local::now().format("%Y-%m-%d_%H%M%S"), ext.map_or("txt", |e| e.split([';', '+']).next().unwrap_or("bin"))),
        };
        self.queue.add(Task::Save { dir: dest, name, data });
    }

    /// Lo elegido va a desaparecer: el cursor pasa al siguiente, o al anterior si era el ultimo.
    fn leave_selection(&mut self) {
        let l = &self.loader;
        let t = self.layout.group(self.focus).tab();
        let c = t.active;
        let col = &mut t.cols[c];
        let (first, last) = (col.sel.first().copied().unwrap_or(0), col.sel.last().copied().unwrap_or(0));
        // Lo que hay dentro de una carpeta desplegada se va con ella.
        let deep = |i: usize| crate::tab::depth(&col.entries[i].name);
        let next = (last + 1..col.entries.len()).find(|i| deep(*i) <= deep(last)).or(first.checked_sub(1));
        match next {
            Some(i) => t.click(c, i, false, false, l),
            None => {
                col.sel.clear();
                col.cursor = None;
                t.follow(c, l);
            }
        }
    }

    fn named(&mut self, ok: bool) {
        let Some(mut i) = self.input.take() else { return };
        let same = i.from.as_ref().is_some_and(|f| f.to_string_lossy() == i.text);
        if !ok || same || i.text.trim().is_empty() {
            return;
        }
        if is_arch(&i.place) {
            return self.note(core_remote::READ_ONLY);
        }
        let Some(from) = &i.from else {
            return self.queue.add(Task::Create { dir: i.place, text: i.text });
        };
        // Un error que ya se ve venir no cierra el cuadro.
        let taken = self.layout.tabs_mut().flat_map(|t| t.cols.iter()).find(|c| c.id == i.col).is_some_and(|c| c.has(from, &i.text));
        let bad = core_ops::valid_name(&i.text).err().map(String::from).or(taken.then(|| format!("Ya hay algo que se llama «{}»", i.text)));
        if let Some(e) = bad {
            self.note(e);
            i.fresh = true;
            self.input = Some(i);
            return;
        }
        self.queue.add(Task::Rename { from: join(&i.place, from), name: i.text });
    }

    /// Una carpeta que hay que volver a leer, y que ha cambiado en ella.
    fn touch(&mut self, d: PathBuf, names: Changed) {
        let was = self.dirty.remove(&d);
        self.dirty.insert(d, both(was, names));
    }
    fn touch_one(&mut self, p: &Path) {
        if let (Some(d), Some(n)) = (core_vfs::up(p), core_vfs::base(p)) {
            self.touch(d, Some(HashSet::from([n])));
        }
    }

    fn finished(&mut self, d: Done, clashes: Vec<Clash>) {
        if let Some((asked, got)) = d.out {
            if got.is_empty() && self.clip.is_some() {
                self.note("Dentro de DOCFiles puedes pegarlo; para otro programa es mucho, o no se ha podido sacar: sácalo antes a una carpeta");
            }
            let ours = matches!(&self.clip, Some(Clip::Files { paths, .. }) if *paths == asked);
            dnd::given(asked.clone(), got.clone());
            if cfg!(windows) && ours && !got.is_empty() {
                self.dnd.copy(Clip::Files { paths: got.clone(), cut: false });
            }
            if self.leaving.take().is_some_and(|l| l == asked) && !got.is_empty() {
                self.release_pointer = true;
                self.dnd.start(&got);
            }
            return;
        }
        // Donde no hay avisos del sistema (red), se releen las carpetas tocadas.
        d.touched.iter().for_each(|d| self.touch(d.clone(), None));
        if let Some((local, remote)) = d.open.as_ref().filter(|(l, r)| !self.pick_got(l, r)) {
            self.open_copy(local, remote);
        }
        for s in d.steps.iter().take(500) {
            match s {
                Step::Moved { from, to } => [from, to].into_iter().for_each(|p| self.touch_one(p)),
                Step::Created(p) | Step::MadeDir(p) | Step::RemovedDir(p) | Step::Trashed { path: p, .. } | Step::Mode { path: p, .. } => self.touch_one(p),
            }
        }
        let name = d.title.strip_prefix("Deshacer: ").unwrap_or(&d.title);
        let mut s = match (d.cancelled, d.undo, d.ok) {
            (true, ..) => format!("Cancelado: {name}"),
            (_, true, _) => format!("Deshecho: {name}"),
            (_, _, 0) if d.errors.is_empty() && clashes.is_empty() => format!("Sin cambios: {name}"),
            (_, _, 0) => name.to_string(),
            _ => {
                let mut s = format!("Hecho: {name}");
                // Con poco, la velocidad no dice nada.
                if d.bytes >= 5 << 20 && d.checked == 0 && d.secs > 0.0 {
                    s += &format!(" ({} a {}/s)", crate::view::size(d.bytes), crate::view::size((d.bytes as f64 / d.secs) as u64));
                } else if d.checked > 0 {
                    s += &format!(" ({})", plural(d.checked as usize, "copia comprobada", "copias comprobadas"));
                }
                s
            }
        };
        if !clashes.is_empty() {
            s += &format!(". {} por decidir", plural(clashes.len(), "nombre repetido", "nombres repetidos"));
        }
        if let Some(e) = d.errors.first() {
            s += &format!(". {}: {e}", plural(d.errors.len(), "error", "errores"));
        }
        self.note(s);
        for e in d.errors.iter().skip(1).take(50) {
            self.log.push(format!("           {e}"));
        }
        self.clashes.extend(clashes);
        if !d.steps.is_empty() || !d.touched.is_empty() {
            self.search_again();
        }
        // La carpeta que se crea para guardar es para guardar en ella.
        if let Some(p) = d.select.clone().filter(|p| self.picking() && d.ok > 0 && d.title.starts_with("Crear") && p.is_dir()) {
            return self.cmds.push(Cmd::Go(0, p));
        }
        if let Some((dir, name)) = d.select.as_ref().and_then(|p| Some((core_vfs::up(p)?, core_vfs::base(p)?))) {
            let l = &self.loader;
            let t = self.layout.group(self.focus).tab();
            if let Some((c, name)) = t.cols.iter_mut().find_map(|c| c.rel(&dir, &name).map(|n| (c, n))) {
                c.pick(name, l);
            }
        }
        if !d.undo && (d.lasting || !d.steps.is_empty()) {
            // Sin pasos: se dice que no se puede, en vez de deshacer lo anterior sin querer.
            self.undo.push((d.title, if d.lasting { Vec::new() } else { d.steps }));
            if self.undo.len() > 50 {
                self.undo.remove(0);
            }
        }
    }

    fn keyboard(&mut self) {
        let keys = std::mem::take(&mut self.keys);
        // La letra que contesta a una pregunta no es tambien el principio de un filtro.
        let asked = self.drop_menu.is_some() || self.confirm.is_some() || self.settings.is_some();
        let mut used = false;
        let boxed = |a: &Self| a.edit.is_some() || a.input.is_some() || a.finder.is_some() || a.connect.is_some() || a.bulk.is_some() || a.compare.is_some() || a.mark_edit.is_some() || a.fonts.is_some() || a.editor.is_some() || a.about.is_some() || a.bar_edit.is_some() || a.props.is_some();
        let before = boxed(self);
        for p in keys {
            if !before && boxed(self) {
                // Una tecla de este mismo fotograma ha abierto un cuadro: lo demas ya es para el.
                self.inject.push(match p {
                    Press::Text(t) if std::mem::take(&mut used) => {
                        drop(t);
                        continue;
                    }
                    Press::Text(t) => egui::Event::Text(t),
                    Press::Key(modifiers, key) => {
                        used = false;
                        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
                    }
                });
                self.ctx.request_repaint();
                continue;
            }
            let (m, k) = match p {
                Press::Text(t) => {
                    if self.tune.is_some() {
                        if !std::mem::take(&mut used) {
                            self.tune_text(&t);
                        }
                        continue;
                    }
                    if self.menu.is_some() {
                        if !std::mem::take(&mut used) {
                            self.menu_text(&t);
                        }
                        continue;
                    }
                    if !std::mem::take(&mut used) && !asked && self.finder.is_none() {
                        self.type_filter(&t);
                    }
                    continue;
                }
                Press::Key(m, k) => (m, k),
            };
            used = false;
            if self.tune.is_some() {
                used = self.tune_key(m, k);
                continue;
            }
            if self.menu.is_some() {
                self.menu_key(k);
                used = k == Key::Space;
                continue;
            }
            if let Some(f) = &mut self.finder {
                // Se atienden despues del cuadro de texto: un Intro no puede adelantarse a las letras que lleva delante.
                f.keys.push((m, k));
                continue;
            }
            // Con algo por decidir, el teclado es para decidirlo.
            if self.drop_menu.is_some() {
                match k {
                    Key::M => self.run(Cmd::Drop(Some(Kind::Move))),
                    Key::C => self.run(Cmd::Drop(Some(Kind::Copy))),
                    Key::L => self.run(Cmd::Beside),
                    Key::Escape => self.run(Cmd::Drop(None)),
                    _ => {}
                }
                continue;
            }
            if self.settings.is_some() && self.cfg.action(m, k) != Some(Action::Settings) {
                self.settings_key(k);
                // El espacio que abre la lista de letras no es ya parte de lo que se busca en ella.
                used = true;
                continue;
            }
            if self.confirm.is_none() && !self.quick && self.pick_key(m, k) {
                used = true;
                continue;
            }
            if self.confirm.is_some() && matches!(k, Key::Enter | Key::Escape) {
                self.run(Cmd::Confirm(k == Key::Enter));
                continue;
            }
            // Con algo sonando, las flechas con Ctrl lo adelantan o lo atrasan.
            if (m.ctrl || m.command) && !m.alt && !m.shift && self.eye().on() && matches!(k, Key::ArrowLeft | Key::ArrowRight) {
                self.eye().skip(if k == Key::ArrowLeft { -5.0 } else { 5.0 });
                used = true;
                continue;
            }
            if let Some(a) = view_act(m, k, self.quick) {
                // Sin vista previa que ampliar, se amplian los iconos.
                if let (Act::In | Act::Out | Act::Fit, false) = (a, self.looking()) {
                    let (at, _) = self.zoom_at().unwrap_or_default();
                    let icons = self.tab().mode == Show::Icons;
                    self.zoom(match a {
                        Act::In => 1,
                        Act::Out => -1,
                        _ => if icons { 3 - at as i32 } else { 1 - at as i32 },
                    });
                    used = true;
                    continue;
                }
                let place = if self.quick { "visor" } else { "columna" };
                self.eye().act(place, a);
                used = true;
                continue;
            }
            let typing = self.typing();
            // Una letra suelta con un filtro a medias es del filtro, aunque sea un atajo.
            if let Some(a) = self.cfg.action(m, k).filter(|_| !typing || m.ctrl || m.alt || k.name().chars().count() > 1 && !matches!(k, Key::Space | Key::Tab)) {
                self.act(a);
                used = true;
                continue;
            }
            if self.script_key((crate::config::plain(m), k)) {
                used = true;
                continue;
            }
            if typing && !m.ctrl && !m.alt {
                match k {
                    Key::Backspace => {
                        let mut s = self.tab().col().filter.clone();
                        if s.pop().is_none() {
                            self.typing = None;
                        }
                        self.set_filter(s);
                        continue;
                    }
                    Key::Escape => {
                        self.typing = None;
                        self.set_filter(String::new());
                        continue;
                    }
                    Key::Enter => {
                        self.typing = None;
                        // Se entra en la carpeta y el filtro ya ha hecho su trabajo.
                        let t = self.layout.group(self.focus).tab();
                        if t.col().cursor.and_then(|i| t.col().entries.get(i)).is_some_and(|e| e.dir) {
                            self.set_filter(String::new());
                        }
                    }
                    Key::Tab if !core_search::hints(&self.tab().col().filter).is_empty() => {
                        let s = self.tab().col().filter.clone();
                        self.set_filter(core_search::complete(&s, core_search::hints(&s)[0].0));
                        continue;
                    }
                    // Como en el buscador: del texto a la lista.
                    Key::Tab => {
                        self.typing = None;
                        continue;
                    }
                    Key::ArrowDown | Key::ArrowUp | Key::ArrowLeft | Key::ArrowRight | Key::PageDown | Key::PageUp | Key::Home | Key::End => self.typing = None,
                    _ => continue,
                }
            }
            // Lo primero que quita Esc es el texto elegido en la vista previa.
            if k == Key::Escape && self.eye().unpick() {
                continue;
            }
            let k = match k {
                _ if !self.cfg.vim || m.ctrl || m.alt => k,
                Key::H => Key::ArrowLeft,
                Key::J => Key::ArrowDown,
                Key::K => Key::ArrowUp,
                Key::L => Key::ArrowRight,
                _ => k,
            };
            // En el visor, las cuatro flechas pasan de archivo en archivo.
            if self.quick && !m.ctrl && !m.alt {
                if let Some(by) = match k {
                    Key::ArrowDown | Key::ArrowRight => Some(1),
                    Key::ArrowUp | Key::ArrowLeft => Some(-1),
                    _ => None,
                } {
                    self.look_next(by);
                    continue;
                }
            }
            let (page, shift) = (self.page, m.shift);
            let l = &self.loader;
            let t = self.layout.group(self.focus).tab();
            match k {
                Key::ArrowDown => t.arrow(0, 1, shift, l),
                Key::ArrowUp => t.arrow(0, -1, shift, l),
                Key::PageDown => t.step(page, shift, l),
                Key::PageUp => t.step(-page, shift, l),
                Key::Home => t.step(isize::MIN / 2, shift, l),
                Key::End => t.step(isize::MAX / 2, shift, l),
                Key::ArrowRight => t.arrow(1, 0, shift, l),
                Key::ArrowLeft => t.arrow(-1, 0, shift, l),
                Key::Backspace => t.left(l),
                Key::Enter => {
                    let c = t.col();
                    if let Some(i) = c.cursor.filter(|i| c.entries.get(*i).is_some_and(|e| e.dir)) {
                        if t.mode == Show::Columns {
                            t.right(l);
                        } else if let Some(p) = t.col().path(i) {
                            t.go(&p, &p, l);
                        }
                    } else if !t.into(l) {
                        let c = t.col();
                        // Un Intro con cientos de archivos elegidos no debe abrir cientos de ventanas.
                        let files = c.selected();
                        self.cmds.extend(files.into_iter().take(10).map(Cmd::Open));
                    }
                }
                Key::Escape if self.quick => self.quick = false,
                Key::Escape => {
                    if !t.col().filter.is_empty() {
                        t.filter(String::new(), l);
                    }
                    self.tab_drag = None;
                    self.drag = None;
                    self.diagnostics = false;
                }
                _ => {}
            }
        }
    }

    /// Va sacando de los comprimidos lo que quiza pida otro programa.
    fn take_out(&mut self, paths: &[PathBuf]) {
        if paths.iter().any(|p| is_arch(p)) {
            self.queue.add(Task::Out(paths.to_vec()));
        }
    }

    pub fn clip_files(&mut self, paths: Vec<PathBuf>, cut: bool) {
        let cut = cut && !paths.iter().any(|p| is_arch(p));
        self.take_out(&paths);
        let what = if let [p] = &paths[..] { format!("«{}»", crate::tab::name_of(p)) } else { plural(paths.len(), "elemento", "elementos") };
        self.note(format!("{} {what}", if cut { "Para mover:" } else { "Para copiar:" }));
        self.cut = if cut { paths.iter().cloned().collect() } else { HashSet::new() };
        let far = cfg!(windows) && paths.iter().any(|p| core_remote::is_remote(p));
        let c = Clip::Files { paths, cut };
        self.dnd.copy(match &c {
            Clip::Files { paths, .. } if far => Clip::Text(lines(paths)),
            c => c.clone(),
        });
        self.clip = Some(c);
    }

    pub fn clip_paths(&mut self, paths: &[PathBuf]) {
        let s = paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
        self.note(format!("Ruta copiada: {}", s.replace('\n', "  ")));
        self.cut.clear();
        self.clip = Some(Clip::Text(s.clone()));
        self.dnd.copy(Clip::Text(s));
    }

    /// Se esta escribiendo el filtro de la columna activa.
    pub fn typing(&mut self) -> bool {
        let id = self.tab().col().id;
        self.typing == Some(id)
    }

    fn set_filter(&mut self, s: String) {
        let l = &self.loader;
        self.layout.group(self.focus).tab().filter(s, l);
    }

    fn type_filter(&mut self, t: &str) {
        // En el modo Vim, y con un espacio, hay que haber empezado ya. La barra empieza siempre: en el teclado espanol lleva Mayus.
        let typing = self.typing();
        if !typing && !t.starts_with('/') && (self.cfg.vim || t.trim().is_empty()) {
            return;
        }
        let c = self.tab().col();
        let id = c.id;
        // Escribir despues de moverse por la lista empieza otro filtro.
        let mut s = if typing { c.filter.clone() } else { String::new() };
        // Ningun nombre lleva una barra.
        s.extend(t.chars().filter(|c| !c.is_control() && *c != '/'));
        self.typing = Some(id);
        self.set_filter(s);
    }

    /// Lo que enseña el visor rapido: donde esta el cursor.
    fn under_cursor(&mut self) -> Option<PathBuf> {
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
        self.look.want(w, self.loader.view);
        for side in 0..2 {
            let w = (side < self.layout.count()).then(|| {
                let t = self.layout.group(side).tab();
                let beside = if t.mode == Show::Columns { self.last_col } else { self.prefs.vista_previa_lado };
                let c = t.col();
                c.sel.first().filter(|_| beside && c.sel.len() == 1).and_then(|i| c.entries.get(*i)).filter(|e| !e.dir).map(|e| (join(&c.dir, &e.name), false))
            });
            self.looks[side].want(w.flatten(), self.loader.view);
        }
    }

    /// Se esta viendo un archivo en el visor o al lado de la lista.
    fn looking(&mut self) -> bool {
        self.quick || self.tab().mode == Show::Columns || self.looks[self.focus].path().is_some()
    }

    /// La vista previa con la que se trabaja: la que esta encima de todo o la del panel activo.
    pub fn eye(&mut self) -> &mut Look {
        if self.quick { &mut self.look } else { &mut self.looks[self.focus] }
    }

    pub fn open(&mut self, p: &Path) {
        self.quick = false;
        #[cfg(target_os = "linux")]
        if core_remote::is_remote(p) && !is_arch(p) && core_preview::VIDEOS.contains(&core_preview::ext(p).as_str()) {
            return self.watch_there(p.into());
        }
        if core_remote::is_remote(p) {
            self.note(format!("{} «{}»…", if is_arch(p) { "Sacando" } else { "Trayendo del servidor" }, crate::tab::name_of(p)));
            return self.queue.add(Task::Fetch(p.into()));
        }
        #[cfg(target_os = "linux")]
        if let Some(r) = platform::apps::runs(p) {
            // KDE se niega a abrir desde otro programa algo que se ejecuta.
            return if r == platform::apps::Runs::Program(true) { self.launch(p, Launch::Direct) } else { self.ask_run(p, r) };
        }
        match open_plain(p) {
            Ok(()) => {
                self.frequent.visit(p, false);
                if let Some(d) = core_vfs::up(p) {
                    self.frequent.visit(&d, true);
                }
            }
            Err(e) => self.note(format!("No se pudo abrir: {e}")),
        }
    }

    #[cfg(target_os = "linux")]
    fn launch(&mut self, p: &Path, how: Launch) {
        use platform::apps::{allow, read, run};
        let r = match how {
            Launch::Direct => run(p, false),
            Launch::Console => run(p, true),
            Launch::Allow => allow(p).and_then(|()| match platform::apps::runs(p) {
                Some(platform::apps::Runs::Program(true)) => run(p, false),
                _ => Err("este disco no guarda ese permiso".into()),
            }),
            Launch::Read => read(p),
        };
        match r {
            Ok(()) => {
                self.frequent.visit(p, false);
                if how != Launch::Read {
                    self.note(format!("En marcha: «{}»", crate::tab::name_of(p)));
                }
            }
            Err(e) => self.note(format!("No se pudo {}: {e}", if how == Launch::Read { "abrir" } else { "ejecutar" })),
        }
    }

    /// Un video de un servidor se abre sin traerlo: el reproductor va pidiendo lo que enseña. Si el que hay no sabe, se trae como lo demas.
    #[cfg(target_os = "linux")]
    fn watch_there(&mut self, p: PathBuf) {
        self.note(format!("Abriendo «{}»…", crate::tab::name_of(&p)));
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = core_remote::stat(&p).and_then(|i| core_remote::web::share(&p, i.size, true)).map(|u| platform::play(&u, &core_preview::ext(&p)));
            let _ = tx.send(match r {
                Ok(played) => Msg::Played(p, played),
                Err(e) => Msg::Note(format!("No se pudo abrir: {}", core_ops::explain(&e))),
            });
            ctx.request_repaint();
        });
    }

    /// Una carpeta cuenta como visitada al rato de estar en ella; las de paso, no.
    fn count_visit(&mut self) {
        const STAY: Duration = Duration::from_millis(1500);
        #[cfg(windows)]
        self.feed_jumper();
        let t = self.layout.group(self.focus).tab();
        if t.dir() != self.dwell.0 {
            self.dwell = (t.dir().to_path_buf(), Instant::now(), false);
            self.ctx.request_repaint_after(STAY);
        } else if !self.dwell.2 {
            let left = STAY.saturating_sub(self.dwell.1.elapsed());
            if !left.is_zero() {
                self.ctx.request_repaint_after(left);
            } else if t.col().loaded {
                self.dwell.2 = true;
                if t.col().error.is_none() {
                    self.frequent.visit(&self.dwell.0, true);
                }
            }
        }
    }

    fn paste_into(&mut self, dir: PathBuf) {
        self.paste_to = Some(dir);
        if !self.dnd.paste() {
            match self.clip.clone() {
                Some(c @ Clip::Files { cut, .. }) => self.pasted(dnd::URI, c.data(dnd::URI).into_bytes(), cut),
                Some(Clip::Text(s)) => self.pasted("text/plain", s.into_bytes(), false),
                None => self.note("No hay nada que pegar"),
            }
        }
    }

    /// Abre con un programa elegido, o con el que se elija en el cuadro del sistema.
    pub fn open_as(&mut self, with: Option<platform::apps::Program>, files: Vec<PathBuf>) {
        if let Some(p) = files.first().filter(|p| core_remote::is_remote(p)) {
            // Lo de un servidor o un comprimido se trae antes.
            self.note(format!("{} «{}»…", if is_arch(p) { "Sacando" } else { "Trayendo del servidor" }, crate::tab::name_of(p)));
            self.open_with.insert(p.clone(), with);
            return self.queue.add(Task::Fetch(p.clone()));
        }
        for f in files.iter().take(10) {
            self.frequent.visit(f, f.is_dir());
        }
        self.start_with(with, &files);
    }
    pub fn start_with(&mut self, with: Option<platform::apps::Program>, files: &[PathBuf]) {
        const MAX: usize = 200;
        // Con cientos de archivos no se abren cientos de ventanas.
        let files = &files[..files.len().min(10)];
        let r = match &with {
            Some(a) => platform::apps::launch(a, files),
            #[cfg(windows)]
            None => platform::apps::choose(&files[0]),
            #[cfg(not(windows))]
            None => platform::open(&files[0]),
        };
        if let Err(e) = r {
            return self.note(format!("No se pudo abrir: {e}"));
        }
        let Some(a) = with else { return };
        let ext = core_preview::ext(&files[0]);
        let mut u = match self.programs.iter().position(|u| u.programa == a.id && u.tipo == ext) {
            Some(i) => self.programs.remove(i),
            None => Use { programa: a.id, tipo: ext, veces: 0 },
        };
        u.veces += 1;
        self.programs.push(u);
        if self.programs.len() > MAX {
            self.programs.remove(0);
        }
    }

    fn act(&mut self, a: Action) {
        let f = self.focus;
        if self.picking() && crate::pick::blocked(a) {
            return self.note("Aquí no se puede: esta ventana es para elegir un archivo");
        }
        match a {
            Action::NewTab => {
                let d = self.tab().dir().to_path_buf();
                self.run(Cmd::NewTab(f, d));
            }
            Action::NewWindow => self.new_window(),
            Action::CloseTab => {
                let i = self.layout.group(f).active;
                self.run(Cmd::Close(f, i));
            }
            Action::NextTab | Action::PrevTab => {
                let g = self.layout.group(f);
                let n = g.tabs.len();
                let i = (g.active + if a == Action::NextTab { 1 } else { n - 1 }) % n;
                self.run(Cmd::Tab(f, i));
            }
            Action::PinTab => {
                let i = self.layout.group(f).active;
                self.run(Cmd::Pin(f, i));
            }
            Action::Split => {
                if self.layout.is_split() {
                    self.layout.join(f);
                    self.focus = 0;
                } else {
                    let i = self.layout.group(0).active;
                    self.layout.split(i, true, &self.loader);
                    self.focus = 1;
                }
            }
            Action::OtherPane => {
                if self.layout.is_split() {
                    self.focus = 1 - f;
                }
            }
            Action::EditPath => {
                let text = self.tab().dir().display().to_string();
                self.edit = Some(Edit { side: f, text, fresh: true });
            }
            Action::Hidden => {
                self.loader.view.hidden ^= true;
                self.reload_all();
            }
            Action::Reload => self.reload_all(),
            Action::SelectAll if (self.quick || self.eye().picked()) && self.eye().pick_all() => {}
            Action::SelectAll => {
                let l = &self.loader;
                let t = self.layout.group(f).tab();
                let c = t.active;
                t.cols[c].sel = (0..t.cols[c].entries.len()).collect();
                t.follow(c, l);
            }
            Action::Home => {
                let d = self.prefs.inicio.clone().unwrap_or_else(home);
                self.run(Cmd::Go(f, d));
            }
            Action::Back | Action::Forward => {
                let l = &self.loader;
                self.layout.group(f).tab().travel(a == Action::Forward, l);
            }
            Action::Up => {
                let Some(d) = core_vfs::up(self.tab().dir()) else { return };
                let l = &self.loader;
                let t = self.layout.group(f).tab();
                // Desde las columnas se sigue en columnas.
                if t.mode == Show::Columns && !t.cols.iter().any(|c| c.dir == d) {
                    t.go_as(&d, &d, Show::Columns, l);
                } else {
                    self.run(Cmd::Go(f, d));
                }
            }
            Action::Side => self.prefs.barra_lateral ^= true,
            Action::LastCol if self.tab().mode != Show::Columns => self.prefs.vista_previa_lado ^= true,
            Action::LastCol => self.last_col ^= true,
            Action::ViewIcons | Action::ViewList | Action::ViewDetail | Action::ViewColumns => {
                let m = match a {
                    Action::ViewIcons => Show::Icons,
                    Action::ViewList => Show::List,
                    Action::ViewDetail => Show::Detail,
                    _ => Show::Columns,
                };
                let t = self.layout.group(f).tab();
                t.set_mode(m, &self.loader);
                let d = t.dir().to_path_buf();
                self.loader.views.remember(&d, m);
                self.icons.trim();
                self.typing = None;
            }
            Action::Copy if self.eye().copy() => self.note("Texto copiado"),
            Action::Copy | Action::Cut => {
                let paths = self.tab().col().selected();
                if paths.is_empty() {
                    return self.note("No hay nada elegido");
                }
                self.clip_files(paths, a == Action::Cut);
            }
            Action::CopyPath => {
                let mut paths = self.tab().col().selected();
                if paths.is_empty() {
                    paths.push(self.tab().dir().to_path_buf());
                }
                self.clip_paths(&paths);
            }
            Action::Paste | Action::Rename | Action::RenameMany | Action::New | Action::Trash | Action::Delete if is_arch(self.tab().dir()) => self.note(core_remote::READ_ONLY),
            Action::Paste => {
                let d = self.tab().dir().to_path_buf();
                self.paste_into(d);
            }
            Action::Menu => self.open_menu(None),
            Action::Terminal => {
                let d = self.tab().dir().to_path_buf();
                self.run(Cmd::Terminal(d));
            }
            Action::Undo => match self.undo.pop() {
                Some((title, steps)) if steps.is_empty() => self.note(format!("No se puede deshacer lo hecho en un servidor: {title}")),
                Some((title, steps)) => self.queue.add(Task::Undo { title, steps }),
                None => self.note("No hay nada que deshacer"),
            },
            Action::Rename => {
                let c = self.tab().col();
                let Some(e) = c.cursor.and_then(|i| c.entries.get(i)) else { return self.note("No hay nada elegido") };
                let i = Input { col: c.id, place: c.dir.clone(), from: Some(e.name.clone()), dir: e.dir, text: e.label().into_owned(), fresh: true };
                c.reveal = true;
                self.input = Some(i);
            }
            Action::RenameMany => self.rename_many(None),
            Action::Compare => self.compare(),
            Action::New => {
                let c = self.tab().col();
                self.input = Some(Input { col: c.id, place: c.dir.clone(), from: None, dir: false, text: String::new(), fresh: true });
                self.tab().reveal = true;
            }
            Action::Trash | Action::Delete => {
                let v = self.tab().col().selected();
                if v.is_empty() {
                    return self.note("No hay nada elegido");
                }
                if a == Action::Delete || v.iter().any(|p| core_ops::no_trash(p)) {
                    self.confirm = Some(v);
                } else {
                    self.leave_selection();
                    self.queue.add(Task::Trash(v));
                }
            }
            Action::Filter => {
                let id = self.tab().col().id;
                self.typing = Some(id);
            }
            Action::Jump => self.find(Mode::Jump),
            Action::Search => self.find(Mode::Search),
            Action::Commands => self.find(Mode::Commands),
            Action::Look => {
                if self.quick || self.under_cursor().is_some() {
                    self.quick ^= true;
                } else {
                    self.note("No hay nada elegido");
                }
            }
            Action::Play => {
                if !self.eye().play() {
                    self.note("No hay ningún audio ni vídeo en la vista previa");
                }
            }
            Action::Source => self.eye().code(),
            Action::SearchIn => self.find(Mode::Places),
            Action::CloneTab => {
                let d = self.tab().dir().to_path_buf();
                self.run(Cmd::NewTab(f, d));
            }
            Action::InTab | Action::InPane => {
                // Un comprimido tambien es una carpeta. Sin ninguna elegida, en la que se esta.
                let c = self.tab().col();
                let one = c.sel.first().filter(|_| c.sel.len() == 1).and_then(|i| Some((c.path(*i)?, c.entries[*i].dir)));
                let d = one.and_then(|(p, dir)| if dir { Some(p) } else { core_remote::arch::enter(&p) }).unwrap_or_else(|| self.tab().dir().to_path_buf());
                self.run(if a == Action::InTab { Cmd::NewTab(f, d) } else { Cmd::GoOther(f, d) });
            }
            Action::Mark => {
                let c = self.tab().col();
                let one = c.sel.first().filter(|i| c.sel.len() == 1 && c.entries[**i].dir).and_then(|i| c.path(*i));
                let d = one.unwrap_or_else(|| self.tab().dir().to_path_buf());
                self.note(if self.marks.iter().any(|m| m.ruta == d) { format!("«{}» ya está en Lugares", crate::tab::name_of(&d)) } else { format!("En Lugares: «{}»", crate::tab::name_of(&d)) });
                self.run(Cmd::Favorite(d));
            }
            Action::ByName | Action::BySize | Action::ByDate | Action::ByType => self.run(Cmd::Sort(match a {
                Action::ByName => SortBy::Name,
                Action::BySize => SortBy::Size,
                Action::ByDate => SortBy::Date,
                _ => SortBy::Type,
            })),
            Action::ShelfCopy | Action::ShelfMove if self.shelf.is_empty() => self.note("La bandeja está vacía"),
            Action::ShelfCopy => self.run(Cmd::Unload(Kind::Copy)),
            Action::ShelfMove => self.run(Cmd::Unload(Kind::Move)),
            Action::ShelfClear => self.run(Cmd::Unshelve(None)),
            Action::Scripts => self.editor = Some(Default::default()),
            Action::Bar => self.open_bar(),
            Action::Help => self.toggle_help(),
            Action::Props => {
                let v = self.chosen().into_iter().map(|x| x.0).collect();
                self.open_props(v);
            }
            Action::Licences => self.about = Some(crate::about::About::new()),
            Action::Keys => self.tune = Some(crate::tune::Tune::keys()),
            Action::MenuItems => self.tune = Some(crate::tune::Tune::items(self)),
            Action::Forget => self.run(Cmd::Forget),
            #[cfg(target_os = "linux")]
            Action::Dolphin => self.import_places(),
            #[cfg(windows)]
            Action::Dialog => self.note(format!("Se usa en los demás programas: con su cuadro de abrir o guardar delante, pulsa {}", self.cfg.key_text(Action::Dialog))),
            Action::Connect => self.connect = if self.connect.is_some() { None } else { Some(Connect::new()) },
            Action::Settings => self.open_settings(),
            Action::Shelf => self.shelf_open ^= true,
            Action::ToShelf => {
                let v = self.tab().col().selected();
                self.to_shelf(v);
            }
            Action::Diagnostics => {
                self.diagnostics ^= true;
                self.memory = platform::private_bytes();
            }
        }
    }

    fn run(&mut self, c: Cmd) {
        // En el cuadro de otro programa, abrir es elegir, y no hay mas que una pestaña.
        let c = match c {
            Cmd::Open(p) | Cmd::OpenOut(p) if self.picking() => return self.pick_file(p),
            Cmd::NewTab(s, p) | Cmd::GoOther(s, p) if self.picking() => Cmd::Go(s, p),
            c => c,
        };
        let l = &self.loader;
        match c {
            Cmd::Click { side, col, row, toggle, range } => {
                self.focus = side;
                self.typing = None;
                self.layout.group(side).tab().click(col, row, toggle, range, l);
            }
            Cmd::Column(side, col) => {
                self.focus = side;
                let t = self.layout.group(side).tab();
                t.cols[col].sel.clear();
                t.cols[col].cursor = None;
                t.active = col;
                t.follow(col, l);
            }
            Cmd::Unfold(side, i) => {
                self.focus = side;
                self.layout.group(side).tab().col().unfold(i, l);
            }
            Cmd::Band(side, sel) => {
                self.focus = side;
                self.typing = None;
                let c = self.layout.group(side).tab().col();
                c.cursor = sel.last().copied().filter(|i| *i < c.entries.len());
                c.anchor = sel.first().copied().unwrap_or(0);
                c.sel = sel;
            }
            // Un comprimido es una carpeta, venga la orden de donde venga.
            Cmd::Open(p) => {
                let f = self.focus;
                let t = self.layout.group(f).tab();
                if t.col().selected() == [p.clone()] && t.into(l) {
                    return;
                }
                match core_remote::arch::enter(&p) {
                    Some(z) => self.run(Cmd::Go(f, z)),
                    None => self.open(&p),
                }
            }
            Cmd::OpenOut(p) => self.open(&p),
            Cmd::Beside => {
                if let Some(m) = self.drop_menu.take_if(|m| m.slot.is_some()) {
                    self.place(m.files, m.slot.unwrap());
                }
            }
            Cmd::Menu(at) => self.open_menu(at),
            Cmd::OpenWith(a, files) => self.open_as(Some(*a), files),
            #[cfg(windows)]
            Cmd::Choose(p) => self.open_as(None, vec![p]),
            Cmd::Terminal(d) => {
                if core_remote::is_remote(&d) {
                    self.note(if is_arch(&d) { "Dentro de un comprimido no se puede abrir una terminal" } else { "En un servidor no se puede abrir una terminal" });
                } else if let Err(e) = platform::apps::terminal(&d) {
                    self.note(format!("No se pudo abrir la terminal: {e}"));
                }
            }
            #[cfg(target_os = "linux")]
            Cmd::Run(p, how) => self.launch(&p, how),
            #[cfg(target_os = "linux")]
            Cmd::Service(p, files) => {
                if let Err(e) = platform::apps::menus::launch(&p, &files) {
                    self.note(format!("No se pudo hacer «{}»: {e}", p.name));
                }
            }
            Cmd::Script(i, files) => self.run_script(i, files),
            #[cfg(windows)]
            Cmd::ShellDo(id) => {
                if let Some(Ok(a)) = self.shell.1.take() {
                    a.choose(id);
                }
            }
            Cmd::PasteInto(d) => self.paste_into(d),
            Cmd::Found(show) => self.found_open(show),
            Cmd::FoundDo(a) => self.found_do(a),
            Cmd::Disk(what, dev) => {
                let old = self.drives.iter().find(|d| d.device == dev).map(|d| d.path.clone()).unwrap_or_default();
                let mount = what != Disk::Eject && cfg!(target_os = "linux") && old.as_os_str().is_empty();
                if !mount && !old.as_os_str().is_empty() {
                    // Que no seamos nosotros quienes lo tienen abierto.
                    self.quick = false;
                    let home = platform::places().into_iter().next().map_or_else(|| "/".into(), |p| p.path);
                    let l = &self.loader;
                    self.layout.tabs_mut().filter(|t| t.dir().starts_with(&old)).for_each(|t| t.go(&home, &home, l));
                }
                self.note(if mount { "Montando…" } else { "Terminando de escribir y soltando…" });
                let (tx, ctx, side) = (self.tx.clone(), self.ctx.clone(), self.focus);
                std::thread::spawn(move || {
                    #[cfg(target_os = "linux")]
                    use platform::disks;
                    #[cfg(windows)]
                    use platform::shell_menu as disks;
                    let (r, said) = match what {
                        #[cfg(target_os = "linux")]
                        Disk::Mount => (disks::mount(&dev).map(Some), "Montado"),
                        #[cfg(target_os = "linux")]
                        Disk::Unmount => (disks::unmount(&dev).map(|()| None), "Desmontado"),
                        Disk::Eject => (disks::eject(&dev).map(|()| None), "Ya se puede sacar"),
                    };
                    let _ = tx.send(Msg::Mounted(mount.then_some(side), r, said));
                    ctx.request_repaint();
                });
            }
            Cmd::Visit { side, path, dir, show } => {
                let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                // Puede estar en un disco de red apagado: se mira fuera de la interfaz.
                std::thread::spawn(move || {
                    let gone = core_vfs::stat(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
                    let _ = tx.send(match (gone, show, dir) {
                        (true, ..) => Msg::Gone(path),
                        (_, false, false) => Msg::Open(path),
                        // Un disco no tiene carpeta donde enseñarlo.
                        _ => Msg::Go { side, file: show && core_vfs::up(&path).is_some(), path },
                    });
                    ctx.request_repaint();
                });
            }
            Cmd::Login(p) => self.connect = Some(Connect::to(p)),
            Cmd::ForgetServer(p) => self.forget_server(p),
            Cmd::Forget => {
                self.frequent.clear();
                self.note("Olvidadas las carpetas y los archivos frecuentes");
            }
            Cmd::Refilter(side, t) => {
                self.focus = side;
                let id = self.tab().col().id;
                self.typing = Some(id);
                self.set_filter(t);
            }
            Cmd::Unfilter(side, col) => {
                self.typing = None;
                self.focus = side;
                let t = self.layout.group(side).tab();
                t.active = col;
                t.filter(String::new(), l);
            }
            Cmd::Go(side, p) => {
                self.focus = side;
                let t = self.layout.group(side).tab();
                // Si la carpeta ya es una de las columnas, se vuelve a ella sin perder las anteriores.
                if let Some(i) = t.cols.iter().position(|c| c.dir == p) {
                    self.run(Cmd::Column(side, i));
                } else {
                    t.go(&p, &p, l);
                }
            }
            Cmd::GoOther(side, p) => {
                if self.layout.is_split() {
                    self.layout.group(1 - side).insert(usize::MAX, Tab::open(&p, l));
                    self.focus = 1 - side;
                } else {
                    let i = self.layout.group(0).active;
                    let n = self.layout.group(0).tabs.len();
                    self.layout.group(0).insert(usize::MAX, Tab::open(&p, l));
                    self.layout.split(n, true, l);
                    self.layout.group(0).active = i;
                    self.focus = 1;
                }
            }
            Cmd::NewTab(side, p) => {
                self.focus = side;
                self.layout.group(side).insert(usize::MAX, Tab::open(&p, l));
            }
            Cmd::Tab(side, i) => {
                self.focus = side;
                let g = self.layout.group(side);
                if g.active != i {
                    g.active = i;
                    // Las pestanas de detras no se vigilan: se ponen al dia al volver a ellas.
                    g.tab().cols.iter_mut().for_each(|c| c.reload(l));
                }
            }
            Cmd::Close(side, i) => {
                let split = self.layout.is_split();
                let g = self.layout.group(side);
                if g.tabs[i].pinned {
                    self.note("La pestaña está fijada: suéltala antes de cerrarla");
                } else if split || g.tabs.len() > 1 {
                    g.take(i);
                    if self.layout.collapse() {
                        self.focus = 0;
                    }
                }
            }
            Cmd::Pin(side, i) => self.layout.group(side).toggle_pin(i),
            Cmd::Sort(by) => {
                let v = &mut self.loader.view;
                v.desc = if v.by == by { !v.desc } else { matches!(by, SortBy::Size | SortBy::Date) };
                v.by = by;
                self.reload_all();
            }
            Cmd::Do(a) => self.act(a),
            Cmd::Favorite(p) => {
                if !self.marks.iter().any(|m| m.ruta == p) {
                    self.marks.push(Mark::new(p));
                }
            }
            Cmd::Unfavorite(p) => {
                self.marks.retain(|m| m.ruta != p);
                self.mark_edit = None;
            }
            Cmd::Fold(id) => match self.prefs.plegadas.iter().position(|o| *o == id) {
                Some(i) => drop(self.prefs.plegadas.remove(i)),
                None => self.prefs.plegadas.push(id),
            },
            Cmd::OpenTrash => {
                if let Err(e) = platform::trash() {
                    self.note(format!("No se pudo abrir la papelera: {e}"));
                }
            }
            Cmd::Drag(paths) => {
                self.log.push(format!("{:>7.1} s  se arrastra {}", self.t0.elapsed().as_secs_f32(), plural(paths.len(), "elemento", "elementos")));
                if self.dnd.from_the_start() {
                    self.take_out(&paths);
                    self.dnd.start(&paths);
                    self.release_pointer = true;
                } else {
                    self.drag = Some(paths);
                }
            }
            Cmd::Drop(k) => {
                if let (Some(m), Some(kind)) = (self.drop_menu.take(), k) {
                    self.queue.add(Task::Transfer { kind, items: m.files, dest: m.dest });
                }
            }
            Cmd::Resolve(h) => {
                let n = if self.clash_all { self.clashes.len() } else { 1 }.min(self.clashes.len());
                let v: Vec<_> = self.clashes.drain(..n).map(|c| (c.c, h)).collect();
                self.clash_all = false;
                if self.clashes.is_empty() {
                    self.status.clear();
                }
                if h != Choice::Skip && !v.is_empty() {
                    self.queue.add(Task::Resolve(v));
                }
            }
            Cmd::Confirm(yes) => {
                if let (Some(v), true) = (self.confirm.take(), yes) {
                    self.leave_selection();
                    self.queue.add(Task::Delete(v));
                }
            }
            Cmd::Name(ok) => self.named(ok),
            Cmd::RenameShelf => self.rename_many(Some(self.shelf.clone())),
            Cmd::Unload(kind) => {
                let dest = self.tab().dir().to_path_buf();
                let items = if kind == Kind::Move { std::mem::take(&mut self.shelf) } else { self.shelf.clone() };
                self.queue.add(Task::Transfer { kind, items, dest });
            }
            Cmd::Unshelve(i) => match i {
                Some(i) if i < self.shelf.len() => drop(self.shelf.remove(i)),
                _ => self.shelf.clear(),
            },
            Cmd::Measure => {
                self.measured = None;
                self.tab().col().off = 0.0;
                self.measure = Some(Measure { frames: 0, start: Instant::now(), cpu: 0.0 });
            }
            Cmd::Report => self.report(),
        }
    }

    /// Arrastre dentro de la ventana en Windows y X11; al salir de ella pasa a llevarlo el sistema.
    fn inner_drag(&mut self) {
        if self.leaving.is_some() && !self.ctx.input(|i| i.pointer.primary_down()) {
            self.leaving = None;
            self.note("Los archivos aún se estaban sacando del comprimido: prueba otra vez");
        }
        if self.drag.is_none() {
            return;
        }
        let (pos, down) = self.ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let inside = pos.filter(|p| self.ctx.content_rect().contains(*p));
        self.over = inside;
        match inside {
            Some(p) if !down => {
                let files = self.drag.take().unwrap();
                self.over = None;
                if let Some((_, i)) = self.slot(p) {
                    return self.place(files, i);
                }
                match self.target(p) {
                    _ if self.shelf_rect.is_some_and(|r| r.contains(p)) => self.to_shelf(files),
                    Some(d) => {
                        let m = self.ctx.input(|i| i.modifiers);
                        let mv = if m.shift { Some(true) } else if m.ctrl { Some(false) } else { None };
                        self.receive(files, d, mv, p);
                    }
                    None => self.note("Suéltalo sobre una carpeta"),
                }
            }
            Some(_) => {}
            None => {
                let files = self.drag.take().unwrap();
                self.log.push(format!("{:>7.1} s  sale de la ventana ({pos:?})", self.t0.elapsed().as_secs_f32()));
                if files.iter().any(|f| is_arch(f)) {
                    self.take_out(&files);
                    self.leaving = Some(files);
                } else if cfg!(windows) && files.iter().any(|f| core_remote::is_remote(f)) {
                    self.note("Windows no deja arrastrar a otro programa lo que está en un FTP: cópialo antes a una carpeta tuya");
                } else if self.dnd.error().is_none() {
                    self.release_pointer = true;
                    self.dnd.start(&files);
                }
            }
        }
    }

    pub fn go_text(&mut self, side: usize, text: &str) {
        let t = text.trim().trim_matches('"');
        if let Some((p, login)) = core_remote::clean(t) {
            return self.go_server(side, p, login);
        }
        let mut p = match dnd::parse_uris(t.as_bytes()).0.pop() {
            Some(p) => p,
            None => PathBuf::from(t),
        };
        if let Ok(r) = p.strip_prefix("~") {
            p = home().join(r);
        }
        if p.is_relative() {
            p = self.layout.group(side).tab().dir().join(p);
        }
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let p = tidy(&p);
            let _ = tx.send(match core_vfs::stat(&p) {
                Ok(e) => Msg::Go { side, path: p, file: !e.dir },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Msg::Note(format!("No existe {}", p.display())),
                Err(e) => Msg::Note(format!("{}: {}", p.display(), core_ops::explain(&e))),
            });
            ctx.request_repaint();
        });
    }

    fn snapshot(&self) -> Session {
        let paneles = self
            .layout
            .groups()
            .iter()
            .map(|g| PaneSession { activa: g.active, pestanas: g.tabs.iter().map(|t| TabSession { raiz: t.cols[0].dir.clone(), carpeta: t.dir().to_path_buf(), fijada: t.pinned, vista: Some(t.mode) }).collect() })
            .collect();
        let v = self.loader.view;
        Session {
            ocultos: v.hidden,
            orden: match v.by {
                SortBy::Name => "nombre",
                SortBy::Size => "tamano",
                SortBy::Date => "fecha",
                SortBy::Type => "tipo",
            }
            .into(),
            descendente: v.desc,
            carpetas_primero: v.dirs_first,
            buscador_carpetas_primero: self.found_dirs_first,
            comprobar_copias: self.queue.verify.load(Relaxed),
            vista_previa: self.last_col,
            ancho_columna: self.col_w,
            proporcion: if let PaneLayout::Split { ratio, .. } = self.layout { ratio } else { self.saved.proporcion },
            foco: self.focus,
            // Hasta que no se hayan puesto los del sistema, siguen apuntados como antes.
            favoritos: if self.marks_set { Vec::new() } else { self.saved.favoritos.clone() },
            lugares: self.marks_set.then(|| self.marks.clone()),
            ajustes: self.prefs.clone(),
            servidores: self.servers.clone(),
            bandeja: self.shelf.clone(),
            bandeja_abierta: self.shelf_open,
            programas: self.programs.clone(),
            vistas: self.loader.views.seen.iter().map(|(d, m)| FolderView { carpeta: d.clone(), vista: *m }).collect(),
            paneles,
        }
    }

    /// Lo que llega de fuera va a esta ventana, que pasa delante.
    fn called(&mut self, c: platform::one::Call) {
        self.dnd.raise(&c.token);
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        if c.open.is_empty() && c.show.is_empty() {
            return;
        }
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        // Puede estar en un disco apagado: se mira fuera de la interfaz.
        std::thread::spawn(move || {
            for (p, show) in c.open.into_iter().map(|p| (p, false)).chain(c.show.into_iter().map(|p| (p, true))) {
                let file = show || !core_remote::is_remote(&p) && std::fs::metadata(&p).is_ok_and(|m| !m.is_dir());
                let up = core_vfs::up(&p).filter(|_| file);
                let _ = tx.send(match up {
                    Some(d) => Msg::Come(d, Some(p)),
                    None => Msg::Come(p, None),
                });
            }
            ctx.request_repaint();
        });
    }

    /// Una carpeta en su pestaña: la que ya la tuviera, o una nueva.
    fn come(&mut self, dir: PathBuf, file: Option<PathBuf>) {
        (self.quick, self.finder) = (false, None);
        let at = self.layout.groups().iter().enumerate().flat_map(|(s, g)| g.tabs.iter().enumerate().map(move |(i, t)| (s, i, t))).find(|x| x.2.dir() == dir).map(|x| (x.0, x.1));
        match at {
            Some((s, i)) => self.run(Cmd::Tab(s, i)),
            None => self.run(Cmd::NewTab(self.focus, dir)),
        }
        if let Some(f) = file {
            let l = &self.loader;
            self.layout.group(self.focus).tab().go_file(&f, l);
        }
    }

    /// Otra ventana, con la carpeta en la que se esta.
    fn new_window(&mut self) {
        let d = self.tab().dir().to_path_buf();
        let r = std::env::current_exe().and_then(|e| std::process::Command::new(e).arg(crate::start::NEW).arg(d).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn());
        match r {
            Ok(mut c) => drop(std::thread::spawn(move || c.wait())),
            Err(e) => self.note(format!("No se pudo abrir otra ventana: {e}")),
        }
    }

    fn save(&mut self, now: bool) {
        if self.picking() {
            return;
        }
        let s = self.snapshot();
        if s == self.saved {
            self.changed_at = None;
            return;
        }
        let since = self.changed_at.get_or_insert_with(Instant::now).elapsed();
        if !now && since < Duration::from_secs(1) {
            self.ctx.request_repaint_after(Duration::from_secs(1) - since);
            return;
        }
        if let Err(e) = self.cfg.save_session(&self.saved, &s, !self.extra) {
            self.note(format!("No se pudo guardar la sesión: {e}"));
        }
        self.saved = s;
        self.changed_at = None;
    }

    pub fn report_text(&self) -> String {
        let env = |k: &str| std::env::var(k).unwrap_or_else(|_| "-".into());
        let mut s = format!(
            "INFORME DOCFILES {}\nSistema: {} {} | escritorio: {} | sesión: {} | GPU: {}\nEscala: {}\nPortable: {}\nArrastre del sistema: {}\nPrimer fotograma: {:.0} ms\nMemoria privada: {}\n",
            env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH, env("XDG_CURRENT_DESKTOP"), env("XDG_SESSION_TYPE"), self.gpu,
            self.ctx.pixels_per_point(), if self.cfg.portable { "sí" } else { "no" }, self.dnd.error().map_or("sí".into(), |e| format!("NO ({e})")),
            self.first_ms.unwrap_or(0.0), platform::private_bytes().map_or("?".into(), |m| format!("{:.0} MB", m as f64 / 1048576.0)),
        );
        if let Some((fps, ms, n)) = self.measured {
            s += &format!("Desplazar {}: {fps:.0} FPS, {ms:.2} ms de CPU por fotograma\n", plural(n, "elemento", "elementos"));
        }
        s + "\nRegistro:\n" + &self.log.join("\n") + "\n"
    }

    fn report(&mut self) {
        let Some(d) = self.cfg.dir.clone() else { return self.note("No hay dónde guardar el informe") };
        let f = d.join("informe.txt");
        match std::fs::write(&f, self.report_text()) {
            Ok(()) => self.note(format!("Informe guardado en {}", f.display())),
            Err(e) => self.note(format!("No se pudo guardar el informe: {}", core_ops::explain(&e))),
        }
    }
}

/// Atiende el «Mostrar en la carpeta» de los demas programas, si DOCFiles es el gestor del escritorio.
#[cfg(target_os = "linux")]
fn attend(tell: impl FnMut(platform::one::Call) + Send + 'static) {
    std::thread::spawn(move || {
        if platform::manager::Setup::new().is_some_and(|s| s.on()) {
            let _ = platform::manager::serve(None, tell);
        }
    });
}

/// Con el programa del sistema.
fn open_plain(p: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if ["exe", "msi"].contains(&core_preview::ext(p).as_str()) {
        return platform::apps::read(p).map_err(|_| "es un programa de Windows y hace falta Wine".into());
    }
    platform::open(p)
}

/// Las teclas de la vista previa. Con Ctrl valen siempre; en el visor, tambien solas.
pub fn view_act(m: Modifiers, k: Key, quick: bool) -> Option<Act> {
    let ctrl = m.ctrl || m.command;
    if m.alt || !(ctrl || quick) {
        return None;
    }
    Some(match k {
        Key::Plus | Key::Equals => Act::In,
        Key::Minus => Act::Out,
        Key::Num0 => Act::Fit,
        Key::PageDown => Act::Page(1),
        Key::PageUp => Act::Page(-1),
        Key::Home if quick => Act::Top,
        Key::End if quick => Act::End,
        _ => return None,
    })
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

/// Las direcciones, una por linea.
fn lines(p: &[PathBuf]) -> String {
    p.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n")
}

fn home() -> PathBuf {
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

impl App {
    /// Una pulsacion como si llegara del teclado.
    #[cfg(target_os = "linux")]
    pub fn press(&mut self, m: Modifiers, k: Key) {
        self.keys.push(Press::Key(m, k));
    }

    /// Copiar, cortar y pegar dentro de un cuadro de texto.
    fn edit_keys(&mut self, raw: &mut egui::RawInput) {
        let mut paste = false;
        for e in &mut raw.events {
            let egui::Event::Key { key, pressed: true, modifiers, .. } = e else { continue };
            if !modifiers.ctrl || modifiers.alt || modifiers.shift {
                continue;
            }
            match key {
                Key::C => *e = egui::Event::Copy,
                Key::X => *e = egui::Event::Cut,
                Key::V => paste = true,
                _ => {}
            }
        }
        if paste {
            self.paste_to = None;
            self.paste_found = self.found_dir();
            if !self.dnd.paste() {
                if let (Some(c @ Clip::Files { cut, .. }), true) = (self.clip.clone(), self.paste_found.is_some()) {
                    self.pasted(dnd::URI, c.data(dnd::URI).into_bytes(), cut);
                }
            }
        }
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        if std::mem::take(&mut self.release_pointer) {
            // El sistema se quedo con el raton: hay que decirle a egui que el boton se solto.
            let pos = raw.events.iter().rev().find_map(|e| if let egui::Event::PointerMoved(p) = e { Some(*p) } else { None }).unwrap_or(pos2(-1.0, -1.0));
            raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
            raw.events.push(egui::Event::PointerGone);
        }
        // Lo que quedo del fotograma anterior va primero.
        if !self.inject.is_empty() {
            let mut e = std::mem::take(&mut self.inject);
            e.append(&mut raw.events);
            raw.events = e;
        }
        // La ayuda se abre desde cualquier cuadro, y mientras esta, el teclado es suyo.
        if self.tune.is_none() && !self.picking() {
            let mut asked = false;
            let cfg = &self.cfg;
            raw.events.retain(|e| match e {
                egui::Event::Key { key, pressed, modifiers, .. } if cfg.action(*modifiers, *key) == Some(Action::Help) => {
                    asked |= *pressed;
                    false
                }
                _ => true,
            });
            if asked {
                self.toggle_help();
            }
        }
        if self.help.is_some() {
            self.edit_keys(raw);
            return;
        }
        // Escribiendo una ruta, las teclas son del cuadro de texto. Si no, son nuestras y egui no mueve su propio foco con ellas.
        if self.edit.is_some() || self.input.is_some() || self.connect.is_some() || self.bulk.is_some() || self.compare.is_some() || self.mark_edit.is_some() || self.fonts.is_some() || self.editor.is_some() || self.about.is_some() || self.bar_edit.is_some() || self.props.is_some() {
            // egui pasa al cuadro siguiente al acabar el fotograma: lo tecleado detras del tabulador espera a que lo haya hecho.
            if let Some(i) = raw.events.iter().position(|e| matches!(e, egui::Event::Key { key: Key::Tab, pressed: true, .. })) {
                let (later, now) = raw.events.split_off(i + 1).into_iter().partition(|e| matches!(e, egui::Event::Text(_) | egui::Event::Key { .. }));
                self.inject = later;
                raw.events.extend::<Vec<_>>(now);
                if !self.inject.is_empty() {
                    self.ctx.request_repaint();
                }
            }
            self.edit_keys(raw);
            return;
        }
        if self.finder.is_none() && self.pick_events(raw) {
            self.edit_keys(raw);
            return;
        }
        if self.finder.is_some() && self.menu.is_none() {
            let mut out = Vec::with_capacity(raw.events.len());
            let mut later = false;
            let (mut list, mut empty) = self.finder.as_ref().map_or((false, true), |f| (f.list, f.text.is_empty()));
            let was = list;
            // La letra que escribe un atajo que ya se ha atendido.
            let mut eat = false;
            for e in std::mem::take(&mut raw.events) {
                if later && matches!(e, egui::Event::Text(_) | egui::Event::Key { .. }) {
                    self.inject.push(e);
                    continue;
                }
                match e {
                    egui::Event::Key { key, pressed, modifiers, .. } if self.finder_wants(modifiers, key, list, empty) => {
                        if pressed {
                            eat = key == Key::Space;
                            // Tambien vale si el espacio llega en este mismo fotograma.
                            list |= matches!(key, Key::ArrowDown | Key::ArrowUp | Key::PageDown | Key::PageUp | Key::Tab);
                            // Estas cierran o cambian el cuadro: lo que venga detras, para el fotograma siguiente.
                            later = matches!(key, Key::Enter | Key::Escape) || matches!(self.cfg.action(modifiers, key), Some(Action::Jump | Action::Search | Action::Commands | Action::SearchIn));
                            self.keys.push(Press::Key(modifiers, key));
                        }
                    }
                    egui::Event::Text(_) if std::mem::take(&mut eat) => {}
                    e => {
                        // Escribir o borrar devuelve el teclado al texto.
                        let all = matches!(e, egui::Event::Key { key: Key::A, pressed: true, modifiers, .. } if modifiers.ctrl);
                        if all || matches!(e, egui::Event::Text(_) | egui::Event::Key { key: Key::Backspace, pressed: true, .. }) {
                            empty = false;
                            if std::mem::take(&mut list) {
                                self.ctx.memory_mut(|m| m.request_focus(egui::Id::unique("buscar")));
                            }
                        }
                        out.push(e);
                    }
                }
            }
            raw.events = out;
            if let Some(f) = self.finder.as_mut().filter(|_| was && !list) {
                f.list = false;
            }
            if later {
                self.ctx.request_repaint();
            }
            self.edit_keys(raw);
            return;
        }
        let keys = &mut self.keys;
        raw.events.retain(|e| match e {
            egui::Event::Text(t) => {
                keys.push(Press::Text(t.clone()));
                false
            }
            egui::Event::Key { key, pressed, modifiers, .. } => {
                if *pressed {
                    keys.push(Press::Key(*modifiers, *key));
                }
                *key == Key::Escape
            }
            _ => true,
        });
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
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

        self.count_visit();
        // Se vigilan las carpetas a la vista.
        let watch = self.layout.groups().iter().flat_map(|g| g.tabs[g.active].cols.iter()).filter(|c| c.loaded && c.error.is_none()).flat_map(|c| c.dirs()).collect();
        self.watcher.set(watch);
        self.watch_opened();
        self.save(false);

        let busy = !self.queue.jobs().is_empty();
        if busy {
            self.ctx.request_repaint_after(Duration::from_millis(100));
        }
        #[cfg(target_os = "linux")]
        let watched = core_remote::web::watched();
        #[cfg(not(target_os = "linux"))]
        let watched = false;
        if !busy && !watched {
            self.closing = false;
        }
        if ui.input(|i| i.viewport().close_requested()) && (busy || watched) && !self.closing {
            self.closing = true;
            self.ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.note(if busy { "Hay trabajos en curso. Vuelve a cerrar para cancelarlos y salir." } else { "Otro programa está viendo un vídeo del servidor y se cortará. Vuelve a cerrar para salir." });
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

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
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
        platform::quit();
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
