//! Los datos que llevan dentro las fotos y los documentos: verlos, cambiar algunos y quitar los personales.
//!
//! Aqui no se escribe en el disco: se devuelve el archivo nuevo entero, ya comprobado, y quien llama lo pone en su sitio.

mod docs;
pub mod exif;
mod photo;
mod zip;

use std::io::{self, Read};
use std::path::Path;

use chrono::NaiveDateTime;

/// Mas grande que esto no se toca: hay que tenerlo entero en la memoria.
const MAX: u64 = 300 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    /// Cuando se hizo la foto.
    Taken,
    Title,
    Author,
    Subject,
    Keywords,
}

impl Field {
    pub fn name(self) -> &'static str {
        match self {
            Field::Taken => "Fecha de la toma",
            Field::Title => "Título",
            Field::Author => "Autor",
            Field::Subject => "Asunto",
            Field::Keywords => "Palabras clave",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Clean {
    /// Donde se hizo la foto, y nada mas.
    Place,
    /// Todo lo que diga algo de quien lo hizo, cuando o con que.
    All,
}

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Meta {
    pub rows: Vec<(&'static str, String)>,
    /// Lo que se puede cambiar, con lo que vale ahora.
    pub fields: Vec<(Field, String)>,
    pub clean: Vec<Clean>,
    /// Lo personal que lleva.
    pub carries: Vec<&'static str>,
    pub place: Option<(f64, f64)>,
    /// Lo que conviene saber antes de cambiarlo, o por que no se puede.
    pub note: Option<&'static str>,
}

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Change {
    pub fields: Vec<(Field, String)>,
    pub clean: Option<Clean>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.clean.is_none()
    }
}

pub(crate) fn bad(t: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, t.to_string())
}

fn load(p: &Path) -> io::Result<Vec<u8>> {
    let f = std::fs::File::open(p)?;
    if f.metadata()?.len() > MAX {
        return Err(io::Error::other("es demasiado grande"));
    }
    let mut b = Vec::new();
    f.take(MAX).read_to_end(&mut b)?;
    Ok(b)
}

/// Por el principio del archivo, no por su nombre.
fn known(p: &Path) -> io::Result<bool> {
    let mut h = Vec::new();
    std::fs::File::open(p)?.take(16).read_to_end(&mut h)?;
    Ok(photo::kind(&h).is_some() || h.starts_with(b"PK\x03\x04") && docs::EXTS.contains(&ext(p).as_str()))
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// `None`: no es de los que se conocen.
pub fn read(p: &Path) -> io::Result<Option<Meta>> {
    if !known(p)? {
        return Ok(None);
    }
    let b = load(p)?;
    if photo::kind(&b).is_some() { Ok(Some(photo::read(&b))) } else { docs::read(&b).map(Some) }
}

/// El archivo con los cambios. `None`: se quedaria igual.
pub fn change(p: &Path, c: &Change) -> io::Result<Option<Vec<u8>>> {
    if !known(p)? {
        return Err(io::Error::other("los datos de este tipo de archivo no se pueden cambiar"));
    }
    let b = load(p)?;
    let new = if photo::kind(&b).is_some() { photo::change(&b, c)? } else { docs::change(&b, c)? };
    Ok((new != b).then_some(new))
}

/// La fecha, como se escribe en el cuadro.
pub fn show_date(d: NaiveDateTime) -> String {
    d.format("%d/%m/%Y %H:%M:%S").to_string()
}
pub fn read_date(t: &str) -> Option<NaiveDateTime> {
    let t = t.trim();
    ["%d/%m/%Y %H:%M:%S", "%d/%m/%Y %H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M:%S"].iter().find_map(|f| NaiveDateTime::parse_from_str(t, f).ok()).filter(|d| (1..=9999).contains(&chrono::Datelike::year(d)))
}
