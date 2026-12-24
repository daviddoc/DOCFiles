//! Renombrar en bloque: de una lista de archivos y unos pasos salen los nombres nuevos, y lo que impediria ponerlos. No toca el disco.


use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Datelike, Local, NaiveDateTime, Timelike};
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};

pub use core_meta::exif::taken;

#[derive(Clone, Debug)]
pub struct File {
    pub path: PathBuf,
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// Cuando se hizo la foto. `None`: aun no se ha mirado; `Some(None)`: no lo dice.
    pub photo: Option<Option<NaiveDateTime>>,
    /// Se cuenta con el; los demas se quedan como estan y no gastan numero.
    pub on: bool,
    /// El nombre escrito a mano: manda sobre los pasos.
    pub hand: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    #[default]
    Nombre,
    Extension,
    Todo,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Principio,
    Final,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Delante,
    #[default]
    Detras,
    /// En lugar del nombre.
    Sustituye,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    #[default]
    Hoy,
    Modificado,
    Foto,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Case {
    #[default]
    Minusculas,
    Mayusculas,
    Titulo,
    Frase,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Count {
    pub inicio: i64,
    pub salto: i64,
    pub cifras: usize,
    pub por_carpeta: bool,
}

impl Default for Count {
    fn default() -> Self {
        Self { inicio: 1, salto: 1, cifras: 2, por_carpeta: false }
    }
}

/// Asi se guardan tambien en `renombrar.toml`: los nombres de los campos son los que lee el usuario.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "hacer", rename_all = "snake_case")]
pub enum What {
    Reemplazar { buscar: String, poner: String, regex: bool, distinguir: bool },
    Insertar { texto: String, posicion: usize, desde: Side },
    Quitar { posicion: usize, cuantos: usize, desde: Side },
    Numerar {
        #[serde(flatten)]
        cuenta: Count,
        lugar: Place,
        separador: String,
    },
    Fecha { cual: When, formato: String, lugar: Place, separador: String },
    Letras { como: Case },
    Plantilla {
        texto: String,
        #[serde(flatten)]
        cuenta: Count,
    },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Step {
    pub activo: bool,
    pub en: Part,
    #[serde(flatten)]
    pub what: What,
}

/// Un formato de fecha para empezar.
pub const FORMAT: &str = "AAAA-MM-DD";

impl What {
    /// Uno de cada, con valores para empezar.
    pub fn all() -> [Self; 7] {
        [
            Self::Reemplazar { buscar: String::new(), poner: String::new(), regex: false, distinguir: false },
            Self::Insertar { texto: String::new(), posicion: 0, desde: Side::Principio },
            Self::Quitar { posicion: 0, cuantos: 1, desde: Side::Principio },
            Self::Numerar { cuenta: Count::default(), lugar: Place::Detras, separador: " ".into() },
            Self::Fecha { cual: When::Hoy, formato: FORMAT.into(), lugar: Place::Delante, separador: " ".into() },
            Self::Letras { como: Case::Minusculas },
            Self::Plantilla { texto: "{nombre} {n}".into(), cuenta: Count::default() },
        ]
    }
    pub fn title(&self) -> &'static str {
        match self {
            Self::Reemplazar { .. } => "Buscar y reemplazar",
            Self::Insertar { .. } => "Insertar texto",
            Self::Quitar { .. } => "Quitar texto",
            Self::Numerar { .. } => "Numerar",
            Self::Fecha { .. } => "Poner la fecha",
            Self::Letras { .. } => "Mayúsculas y minúsculas",
            Self::Plantilla { .. } => "Plantilla",
        }
    }
}

impl Step {
    pub fn new(what: What) -> Self {
        Self { activo: true, en: Part::Nombre, what }
    }
    /// Necesita la fecha de las fotos.
    pub fn photo(&self) -> bool {
        self.activo
            && match &self.what {
                What::Fecha { cual, .. } => *cual == When::Foto,
                What::Plantilla { texto, .. } => tokens(texto).iter().flatten().any(|t| matches!(t, Token::Date(When::Foto, _))),
                _ => false,
            }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Row {
    /// Se queda como esta, y por que, si no es lo que cabia esperar.
    Same(Option<&'static str>),
    New(String),
    /// No se puede, y con esto no se hace nada.
    Bad(String, String),
}

/// Donde acaba el nombre y empieza la extension, con su punto.
pub fn stem(name: &str, dir: bool) -> usize {
    if dir {
        return name.len();
    }
    let Some(i) = name.rfind('.').filter(|i| *i > 0) else { return name.len() };
    // «copia.tar.gz» tiene una extension, no media.
    match name[..i].strip_suffix(".tar") {
        Some(s) if !s.is_empty() => s.len(),
        _ => i,
    }
}

enum Token {
    Text(String),
    Name,
    Ext,
    Folder,
    /// Cuantas cifras, si se dice aqui.
    Number(Option<usize>),
    Date(When, String),
}

/// `{nombre}`, `{ext}`, `{carpeta}`, `{n}`, `{n:03}`, `{fecha}`, `{modificado:AAAA}`, `{foto}`.
fn tokens(s: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(a) = rest.find('{') {
        if a > 0 {
            out.push(Token::Text(rest[..a].into()));
        }
        let z = rest[a..].find('}').ok_or("Falta cerrar una llave: }")? + a;
        let word = &rest[a + 1..z];
        let (k, arg) = word.split_once(':').map_or((word, None), |(k, a)| (k, Some(a)));
        let date = |w| Token::Date(w, arg.filter(|a| !a.is_empty()).unwrap_or(FORMAT).into());
        out.push(match (k.trim().to_lowercase().as_str(), arg) {
            ("nombre", None) => Token::Name,
            ("ext" | "extension" | "extensión", None) => Token::Ext,
            ("carpeta", None) => Token::Folder,
            ("n", None) => Token::Number(None),
            ("n", Some(a)) => Token::Number(Some(a.trim().parse::<usize>().ok().filter(|n| *n <= 20).ok_or_else(|| format!("No entiendo {{{word}}}. Por ejemplo: {{n:03}}"))?)),
            ("fecha" | "hoy", _) => date(When::Hoy),
            ("modificado", _) => date(When::Modificado),
            ("foto", _) => date(When::Foto),
            _ => return Err(format!("No existe {{{word}}}. Valen {{nombre}}, {{n:03}}, {{fecha}}, {{modificado}}, {{foto}}, {{carpeta}} y {{ext}}")),
        });
        rest = &rest[z + 1..];
    }
    if !rest.is_empty() {
        out.push(Token::Text(rest.into()));
    }
    Ok(out)
}

const MONTHS: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
const DAYS: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];

/// En mayusculas, la fecha: AAAA, AA, MMMM (diciembre), MMM (dic), MM, M, DDDD (lunes), DDD (lun), DD, D. En minusculas, la hora: hh, mm, ss.
pub fn date(t: &NaiveDateTime, format: &str) -> String {
    let c: Vec<char> = format.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let short = |s: &str| s.chars().take(3).collect::<String>();
    while i < c.len() {
        let n = c[i..].iter().take_while(|x| **x == c[i]).count();
        let (month, day) = (MONTHS[t.month0() as usize], DAYS[t.weekday().num_days_from_monday() as usize]);
        let done = match (c[i], n) {
            ('A', 4) => format!("{:04}", t.year()),
            ('A', 2) => format!("{:02}", t.year().rem_euclid(100)),
            ('M', 4) => month.into(),
            ('M', 3) => short(month),
            ('M', 2) => format!("{:02}", t.month()),
            ('M', 1) => t.month().to_string(),
            ('D', 4) => day.into(),
            ('D', 3) => short(day),
            ('D', 2) => format!("{:02}", t.day()),
            ('D', 1) => t.day().to_string(),
            ('h', 2) => format!("{:02}", t.hour()),
            ('m', 2) => format!("{:02}", t.minute()),
            ('s', 2) => format!("{:02}", t.second()),
            (x, n) => std::iter::repeat_n(x, n).collect(),
        };
        out += &done;
        i += n;
    }
    out
}

fn local(t: SystemTime) -> NaiveDateTime {
    DateTime::<Local>::from(t).naive_local()
}

/// Lo que distingue a este archivo de los demas.
struct Of<'a> {
    file: &'a File,
    /// Su puesto en la lista y en su carpeta.
    n: (i64, i64),
    now: NaiveDateTime,
}

/// Falta un dato del archivo: no se toca.
type Missing = &'static str;

impl Of<'_> {
    fn count(&self, c: &Count, digits: usize) -> String {
        let n = if c.por_carpeta { self.n.1 } else { self.n.0 };
        let v = c.inicio.saturating_add(n.saturating_mul(c.salto));
        let s = format!("{:0digits$}", v.unsigned_abs());
        if v < 0 { format!("-{s}") } else { s }
    }
    fn when(&self, w: When) -> Result<NaiveDateTime, Missing> {
        match w {
            When::Hoy => Ok(self.now),
            When::Modificado => self.file.modified.map(local).ok_or("no se sabe cuándo se modificó"),
            When::Foto => match self.file.photo {
                None => Err("mirando la fecha de la foto…"),
                Some(d) => d.ok_or("no lleva fecha de la foto"),
            },
        }
    }
}

enum Ready {
    Replace(regex::Regex, String, bool),
    Template(Vec<Token>, Count),
    Plain,
}

fn ready(w: &What) -> Result<Ready, String> {
    Ok(match w {
        What::Reemplazar { buscar, poner, regex, distinguir } if !buscar.is_empty() => {
            let p = if *regex { buscar.clone() } else { regex::escape(buscar) };
            let r = RegexBuilder::new(&p).case_insensitive(!distinguir).size_limit(4 << 20).build().map_err(|_| "La expresión regular no está bien escrita")?;
            Ready::Replace(r, poner.clone(), *regex)
        }
        What::Plantilla { texto, cuenta } => Ready::Template(tokens(texto)?, *cuenta),
        _ => Ready::Plain,
    })
}

/// Lo que hay mal en cada paso, si hay algo.
pub fn check(steps: &[Step]) -> Vec<Option<String>> {
    steps.iter().map(|s| if s.activo { ready(&s.what).err() } else { None }).collect()
}

/// Desde donde y hasta donde, en letras y no en bytes, contando desde un lado.
fn span(s: &str, at: usize, n: usize, from: Side) -> (usize, usize) {
    let ends: Vec<usize> = s.char_indices().map(|c| c.0).chain([s.len()]).collect();
    let len = ends.len() - 1;
    let a = at.min(len);
    let b = a.saturating_add(n).min(len);
    if from == Side::Principio { (ends[a], ends[b]) } else { (ends[len - b], ends[len - a]) }
}

fn joined(text: &str, add: String, sep: &str, place: Place) -> String {
    match place {
        Place::Sustituye => add,
        Place::Delante => format!("{add}{sep}{text}"),
        Place::Detras => format!("{text}{sep}{add}"),
    }
}

fn letters(s: &str, c: Case) -> String {
    match c {
        Case::Minusculas => s.to_lowercase(),
        Case::Mayusculas => s.to_uppercase(),
        Case::Titulo | Case::Frase => {
            let mut out = String::with_capacity(s.len());
            let (mut start, mut any) = (true, false);
            for ch in s.chars() {
                if !ch.is_alphanumeric() {
                    // El apostrofo no empieza palabra.
                    start |= !matches!(ch, '\'' | '’');
                    out.push(ch);
                } else {
                    if start && !(c == Case::Frase && any) { out.extend(ch.to_uppercase()) } else { out.extend(ch.to_lowercase()) }
                    (start, any) = (false, true);
                }
            }
            out
        }
    }
}

fn apply(w: &What, r: &Ready, text: &str, whole: &str, of: &Of) -> Result<String, Missing> {
    Ok(match w {
        What::Reemplazar { .. } => match r {
            Ready::Replace(r, with, true) => r.replace_all(text, with.as_str()).into_owned(),
            Ready::Replace(r, with, false) => r.replace_all(text, regex::NoExpand(with)).into_owned(),
            _ => text.into(),
        },
        What::Insertar { texto, posicion, desde } => {
            let (a, b) = span(text, *posicion, 0, *desde);
            format!("{}{texto}{}", &text[..a], &text[b..])
        }
        What::Quitar { posicion, cuantos, desde } => {
            let (a, b) = span(text, *posicion, *cuantos, *desde);
            format!("{}{}", &text[..a], &text[b..])
        }
        What::Numerar { cuenta, lugar, separador } => joined(text, of.count(cuenta, cuenta.cifras), separador, *lugar),
        What::Fecha { cual, formato, lugar, separador } => joined(text, date(&of.when(*cual)?, formato), separador, *lugar),
        What::Letras { como } => letters(text, *como),
        What::Plantilla { .. } => {
            let Ready::Template(t, c) = r else { return Ok(text.into()) };
            let mut out = String::new();
            for t in t {
                match t {
                    Token::Text(s) => out += s,
                    Token::Name => out += text,
                    Token::Ext => out += whole[stem(whole, of.file.dir)..].trim_start_matches('.'),
                    Token::Folder => out += &of.file.path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy(),
                    Token::Number(d) => out += &of.count(c, d.unwrap_or(c.cifras)),
                    Token::Date(w, f) => out += &date(&of.when(*w)?, f),
                }
            }
            out
        }
    })
}

/// El nombre tras todos los pasos.
fn walk(steps: &[(&Step, Ready)], of: &Of) -> Result<String, Missing> {
    let mut name = of.file.name.clone();
    for (s, r) in steps {
        let cut = match s.en {
            Part::Todo => name.len(),
            _ => stem(&name, of.file.dir),
        };
        name = if s.en == Part::Extension {
            // Sin extension no hay donde tocar. El punto no es parte de ella.
            let Some(ext) = name[cut..].strip_prefix('.') else { continue };
            let new = apply(&s.what, r, ext, &name, of)?;
            format!("{}{}{new}", &name[..cut], if new.is_empty() { "" } else { "." })
        } else {
            format!("{}{}", apply(&s.what, r, &name[..cut], &name, of)?, &name[cut..])
        };
    }
    Ok(name)
}

/// `there`: lo que hay en cada carpeta. `folds`: en esa carpeta, «A» y «a» son el mismo nombre. `valid`: si el disco admite un nombre.
pub fn plan(files: &[File], steps: &[Step], there: &HashMap<PathBuf, HashSet<String>>, folds: impl Fn(&Path) -> bool, valid: impl Fn(&str) -> Result<(), &'static str>, now: SystemTime) -> Vec<Row> {
    let ready: Vec<(&Step, Ready)> = steps.iter().filter(|s| s.activo).filter_map(|s| Some((s, ready(&s.what).ok()?))).collect();
    let now = local(now);
    let mut seen: HashMap<&Path, i64> = HashMap::new();
    let mut n = 0;
    let mut rows: Vec<Row> = files
        .iter()
        .map(|f| {
            if !f.on {
                return Row::Same(None);
            }
            let own = seen.entry(f.path.parent().unwrap_or(Path::new(""))).or_default();
            let of = Of { file: f, n: (n, *own), now };
            n += 1;
            *own += 1;
            let new = match (&f.hand, walk(&ready, &of)) {
                (Some(h), _) => h.clone(),
                (_, Ok(s)) => s,
                (_, Err(why)) => return Row::Same(Some(why)),
            };
            if new == f.name {
                return Row::Same(None);
            }
            match valid(&new) {
                Err(e) => Row::Bad(new, e.into()),
                Ok(()) if new.len() > 255 => Row::Bad(new, "Es demasiado largo".into()),
                Ok(()) => Row::New(new),
            }
        })
        .collect();

    // Los nombres que quedaran en cada carpeta: lo que no se toca y lo nuevo.
    let mut fold: HashMap<PathBuf, bool> = HashMap::new();
    files.iter().for_each(|f| {
        let d = f.path.parent().unwrap_or(Path::new(""));
        if !fold.contains_key(d) {
            fold.insert(d.into(), folds(d));
        }
    });
    let low = |d: &Path, s: &str| if fold[d] { s.to_lowercase() } else { s.to_string() };
    let key = |f: &File, s: &str| {
        let d = f.path.parent().unwrap_or(Path::new(""));
        (d.to_path_buf(), low(d, s))
    };
    let there: HashSet<(PathBuf, String)> = there.iter().filter(|(d, _)| fold.contains_key(*d)).flat_map(|(d, v)| v.iter().map(|s| (d.clone(), low(d, s)))).collect();
    let mut leaving = HashSet::new();
    let mut coming: HashMap<(PathBuf, String), usize> = HashMap::new();
    for (f, r) in files.iter().zip(&rows) {
        if let Row::New(s) = r {
            leaving.insert(key(f, &f.name));
            *coming.entry(key(f, s)).or_default() += 1;
        } else {
            // Se queda: su nombre esta cogido.
            *coming.entry(key(f, &f.name)).or_default() += 1;
        }
    }
    let ours: HashSet<_> = files.iter().map(|f| key(f, &f.name)).collect();
    for (f, r) in files.iter().zip(&mut rows) {
        let Row::New(s) = r else { continue };
        let k = key(f, s);
        let why = if coming.get(&k).is_some_and(|n| *n > 1) {
            "Repetido"
        } else if !leaving.contains(&k) && !ours.contains(&k) && there.contains(&k) {
            "Ya hay algo con ese nombre"
        } else {
            continue;
        };
        *r = Row::Bad(std::mem::take(s), why.into());
    }
    rows
}

/// Lo que cambia entre dos nombres: donde empieza y donde acaba en el segundo.
pub fn changed(old: &str, new: &str) -> (usize, usize) {
    let a = old.chars().zip(new.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum::<usize>();
    let z = old[a..].chars().rev().zip(new[a..].chars().rev()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum::<usize>();
    (a, new.len() - z)
}

#[cfg(test)]
mod tests;
