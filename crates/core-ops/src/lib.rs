//! Copiar, mover, renombrar, crear, borrar y deshacer. Las reglas, por este orden:
//!
//! 1. Nada se sobrescribe sin que el usuario lo haya decidido, y lo sobrescrito va a la papelera si la hay.
//! 2. Un archivo solo recibe su nombre cuando esta completo; mientras, es un temporal oculto.
//! 3. Al mover a otro disco, el original se borra al final, solo si todo lo suyo se copio bien y no ha cambiado entretanto.

mod disk;
mod check;
mod compare;
mod insert;
mod journal;
mod link;
mod mirror;
mod net;
mod pack;
mod props;
mod queue;
mod rename;
mod sys;
mod track;
mod transfer;
mod twins;
mod undo;
mod unpack;

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

pub use compare::{compare, Act, Diff, Report, Side, State};
pub use journal::orphans;
#[cfg(windows)]
pub use link::folder as linked_folder;
pub use mirror::Op;
pub use props::{sums, Bits, Set, Sums};
pub use queue::{Info, Queue};
pub use track::{Deed, Fate, Line, Track, MOST};
pub use transfer::clean_name;
pub use twins::{twins, Hunt, Spare, Twin, Twins, Watch};
pub use undo::Step;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Copy,
    Move,
}

/// Dos cosas con el mismo nombre. Se aparta y se pregunta al final.
#[derive(Clone, PartialEq, Debug)]
pub struct Conflict {
    pub kind: Kind,
    pub src: PathBuf,
    pub dst: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    KeepBoth,
    Replace,
    /// Sobrescribir solo si lo que llega es mas nuevo.
    Newer,
    Skip,
}

pub enum Task {
    Transfer { kind: Kind, items: Vec<PathBuf>, dest: PathBuf },
    Resolve(Vec<(Conflict, Choice)>),
    Trash(Vec<PathBuf>),
    /// Definitivo.
    Delete(Vec<PathBuf>),
    Rename { from: PathBuf, name: String },
    /// Muchos de una vez, cada uno con su nombre nuevo. Se pueden intercambiar los nombres entre ellos.
    RenameAll(Vec<(PathBuf, String)>),
    /// `a/b/c.txt` crea las carpetas que falten y el archivo; si acaba en `/`, solo carpetas.
    Create { dir: PathBuf, text: String },
    /// Un acceso directo en `dir` a cada cosa.
    Link { items: Vec<PathBuf>, dir: PathBuf },
    Save { dir: PathBuf, name: String, data: Vec<u8> },
    /// Traer un archivo de un servidor para abrirlo con otro programa.
    Fetch(PathBuf),
    /// Sacar cosas de un archivo comprimido a una carpeta de paso, para darselas a otro programa.
    Out(Vec<PathBuf>),
    /// Lo elegido al comparar dos carpetas. `to`: la que cambia.
    Sync { from: PathBuf, to: PathBuf, ops: Vec<Op> },
    /// Las copias que sobran de unos archivos repetidos.
    Spare(Vec<Spare>),
    /// Permisos, datos y nombre, desde el cuadro de propiedades.
    Props { items: Vec<PathBuf>, set: Set },
    Undo { title: String, steps: Vec<Step> },
    /// Comprimidos enteros a `dest`, cada uno en su carpeta.
    Extract { archives: Vec<PathBuf>, dest: PathBuf },
    /// Como `Extract`, y cada comprimido que salga entero va a la papelera.
    ExtractDrop { archives: Vec<PathBuf>, dest: PathBuf },
    /// `items` en un comprimido nuevo de `dir`, llamado `name` y la extension que toque. `check`: leerlo entero al acabar.
    Pack { items: Vec<PathBuf>, dir: PathBuf, name: String, how: core_remote::pack::How, check: bool },
    /// Leer comprimidos enteros sin escribir nada, para ver si estan bien.
    Test(Vec<PathBuf>),
}

#[derive(Default, Debug)]
pub struct Progress {
    pub total: AtomicU64,
    pub done: AtomicU64,
    pub cancel: AtomicBool,
    pub pause: AtomicBool,
    /// Leer cada copia de vuelta y compararla.
    pub verify: AtomicBool,
    /// Las copias comprobadas.
    pub checked: AtomicU64,
    /// Al acabar habra que preguntar por algo.
    pub asks: AtomicBool,
    /// Cada cosa, y como va.
    pub track: Track,
}

impl Progress {
    /// Espera si esta en pausa; `Interrupted` si se ha cancelado.
    fn check(&self) -> io::Result<()> {
        while self.pause.load(Relaxed) && !self.cancel.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        if self.cancel.load(Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(())
    }
}

/// De que va un trabajo, para saber como contarlo.
#[derive(Clone, Default, PartialEq, Debug)]
pub enum What {
    #[default]
    Other,
    Copy,
    Sync { from: PathBuf, to: PathBuf },
    Spare,
    /// Borrar o llevar a la papelera.
    Delete,
}

/// Lo que se ha quedado sin hacer, listo para probar otra vez.
#[derive(Clone, PartialEq, Debug)]
pub enum Again {
    Sync { from: PathBuf, to: PathBuf, ops: Vec<Op> },
    Spare(Vec<Spare>),
    /// Lo que no se ha copiado o movido, con la carpeta a la que iba.
    Send(Kind, Vec<(Vec<PathBuf>, PathBuf)>),
    /// Lo que no se ha podido llevar a la papelera o, con `true`, borrar.
    Drop(Vec<PathBuf>, bool),
}

impl Again {
    pub fn len(&self) -> usize {
        match self {
            Self::Sync { ops, .. } => ops.len(),
            Self::Spare(v) => v.iter().map(|g| g.1.len()).sum(),
            Self::Send(_, v) => v.iter().map(|g| g.0.len()).sum(),
            Self::Drop(v, _) => v.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn tasks(self) -> Vec<Task> {
        match self {
            Self::Sync { from, to, ops } => vec![Task::Sync { from, to, ops }],
            Self::Spare(v) => vec![Task::Spare(v)],
            Self::Send(kind, v) => v.into_iter().map(|(items, dest)| Task::Transfer { kind, items, dest }).collect(),
            Self::Drop(v, true) => vec![Task::Delete(v)],
            Self::Drop(v, false) => vec![Task::Trash(v)],
        }
    }
}

/// Como ha acabado un trabajo.
#[derive(Default, Debug)]
pub struct Done {
    pub id: u64,
    pub what: What,
    pub progress: std::sync::Arc<Progress>,
    pub again: Option<Again>,
    pub title: String,
    /// Elementos de los pedidos que han salido bien.
    pub ok: usize,
    pub errors: Vec<String>,
    pub conflicts: Vec<Conflict>,
    pub cancelled: bool,
    /// Lo hecho, en orden, para poder deshacerlo.
    pub steps: Vec<Step>,
    /// Lo que conviene dejar elegido en la lista.
    pub select: Option<PathBuf>,
    pub undo: bool,
    /// Ha cambiado algo en un servidor, donde no hay vuelta atras.
    pub lasting: bool,
    /// Carpetas de servidores en las que ha cambiado algo: nadie mas avisara.
    pub touched: Vec<PathBuf>,
    /// La copia local de lo que se queria abrir, y de donde es.
    pub open: Option<(PathBuf, PathBuf)>,
    /// Lo pedido con `Out`, y donde ha quedado.
    pub out: Option<(Vec<PathBuf>, Vec<PathBuf>)>,
    /// En cuantos volumenes ha quedado lo comprimido.
    pub volumes: usize,
    /// Donde se estaba extrayendo.
    pub dest: Option<std::path::PathBuf>,
    /// Los comprimidos que salgan enteros se llevan a la papelera.
    pub drop: bool,
    /// Un comprimido con contraseña, y lo que quedaba por hacer contando con el.
    pub locked: Option<(std::path::PathBuf, Vec<std::path::PathBuf>)>,
    /// Lo copiado y lo que ha tardado, para decir la velocidad.
    pub bytes: u64,
    pub secs: f64,
    /// Copias comprobadas.
    pub checked: u64,
}

/// Donde lo borrado no va a ninguna papelera.
pub fn no_trash(p: &std::path::Path) -> bool {
    core_remote::on_net(p)
}

/// El mensaje del sistema, en espanol para los casos corrientes.
pub fn explain(e: &io::Error) -> String {
    #[cfg(windows)]
    if let Some(32 | 33) = e.raw_os_error() {
        return "lo está usando otro programa".into();
    }
    // Quien le ha puesto un mensaje sabe mas que nosotros.
    if e.get_ref().is_some() {
        return e.to_string();
    }
    match e.kind() {
        io::ErrorKind::NotFound => "ya no existe".into(),
        io::ErrorKind::PermissionDenied => "sin permiso".into(),
        io::ErrorKind::StorageFull => "no queda espacio en el disco".into(),
        io::ErrorKind::ReadOnlyFilesystem => "el disco es de solo lectura".into(),
        io::ErrorKind::AlreadyExists => "ya existe".into(),
        io::ErrorKind::DirectoryNotEmpty => "la carpeta no está vacía".into(),
        io::ErrorKind::InvalidFilename => "el nombre no es válido en ese disco".into(),
        io::ErrorKind::FileTooLarge => "es demasiado grande para ese disco".into(),
        io::ErrorKind::ResourceBusy => "está en uso".into(),
        _ => e.to_string(),
    }
}

/// Un nombre que se puede escribir a mano.
pub fn valid_name(n: &str) -> Result<(), &'static str> {
    if n.trim().is_empty() {
        return Err("Falta el nombre");
    }
    if n == "." || n == ".." || n.contains(['/', '\0']) {
        return Err("Ese nombre no vale");
    }
    if cfg!(windows) {
        if n.chars().any(|c| c.is_control() || "<>:\"\\|?*".contains(c)) {
            return Err("Windows no admite < > : \" \\ | ? * en los nombres");
        }
        if n.ends_with(['.', ' ']) {
            return Err("En Windows un nombre no puede acabar en punto ni en espacio");
        }
        let stem = n.split('.').next().unwrap_or("").to_ascii_uppercase();
        let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|r| r.len() == 1 && r != "0" && r.as_bytes()[0].is_ascii_digit());
        if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
            return Err("Windows reserva ese nombre");
        }
    }
    Ok(())
}

pub(crate) fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

#[cfg(test)]
mod tests;
