// Copiado de rustyfiles (https://github.com/gelenmedya/rustyfiles), commit c8f38642, `crates/rf-convert/src/doc.rs`.
// Copyright (c) 2026 Özer Güzel (gelenmedya). Licencia MIT: el texto esta en `LICENSE-rustyfiles`.
// Cambios en DOCFiles: solo el modelo de documento.

/// A picture inside a document: PNG or JPEG bytes (anything else was turned into PNG when it was read).
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub data: Vec<u8>,
    /// `"png"` or `"jpg"`.
    pub ext: &'static str,
    pub width: u32,
    pub height: u32,
    pub alt: String,
}

/// A run of text with one look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: Option<String>,
}

impl Span {
    pub fn plain(text: impl Into<String>) -> Span {
        Span { text: text.into(), ..Span::default() }
    }

    /// A hard line break inside a paragraph.
    pub fn line_break() -> Span {
        Span::plain("\n")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Span>),
    Para(Vec<Span>),
    List { ordered: bool, start: u32, items: Vec<Vec<Block>> },
    Code(String),
    Quote(Vec<Block>),
    /// Rows of cells of text; the first row is a header when `header`.
    Table { rows: Vec<Vec<Vec<Span>>>, header: bool },
    Rule,
    Image(Image),
}

/// What a source was read into.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub title: String,
    pub blocks: Vec<Block>,
    /// The source page was wider than it was tall (a landscape Word or OpenDocument page): a PDF made from it
    /// is set on landscape A4 pages instead of portrait ones (issue 4060).
    pub landscape: bool,
    /// What the reader could not keep (said once each, with counts).
    pub notes: Vec<String>,
}
