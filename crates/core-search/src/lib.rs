//! Encontrar cosas: el filtro de una lista, la busqueda en subcarpetas y las carpetas y archivos frecuentes.

mod facts;
mod frecency;
mod text;
mod walk;

pub use facts::{complete, hints, Facts};
pub use frecency::{Frecency, Visit};
pub use text::{folders, fuzzy, Filter};
pub use walk::{give_back, Hit, Results, Search};
