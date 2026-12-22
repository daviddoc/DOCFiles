//! Documentos de Word, LibreOffice y PowerPoint, y libros EPUB, leidos sin ningun programa externo. El modelo y los lectores de `doc.rs`,
//! `read.rs` y `text.rs` son de rustyfiles (Özer Güzel, licencia MIT): ver `LICENSE-rustyfiles`.

mod doc;
// Se conserva entero, para poder traer cambios del original.
#[allow(dead_code)]
mod read;
mod slides;
mod text;
pub mod zip;

pub use doc::{Block, Document, Image, Span};
pub use text::decode_text;

/// `None`: esta extension no es de un documento.
pub fn read(ext: &str, bytes: &[u8]) -> Option<anyhow::Result<Document>> {
    Some(match ext {
        "docx" | "docm" | "dotx" => read::docx(bytes),
        "odt" | "ott" | "odp" => read::odt(bytes),
        "epub" => read::epub(bytes),
        "pptx" | "pptm" | "ppsx" => slides::pptx(bytes),
        _ => return None,
    })
}
