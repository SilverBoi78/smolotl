//! Reads and writes files. Every loader treats its input as untrusted.

mod animation_file;
mod atomic;
mod image_file;
mod palette_file;
mod picture_file;
mod project;
mod sheet_import;

pub use animation_file::{SpriteSheet, export_gif, export_sheet};
pub use atomic::write_atomically;
pub use image_file::{MAX_EXPORT_SIZE, decode_png, document_from_clip, encode_png, export_png};
pub use palette_file::{PALETTE_EXTENSIONS, open_palette, write_palette};
pub use picture_file::{PICTURE_EXTENSIONS, open_picture, shrink_picture};
pub use project::{read_project, write_project};
pub use sheet_import::{Grid, cut_sheet, decode_sheet};

use pixel_core::Document;
use std::path::Path;

pub const APP_NAME: &str = "Smolotl";
/// For folders and the desktop. Package names in `crates/app` and CI match it.
pub const APP_ID: &str = "smolotl";
/// File extension of projects, without the dot.
pub const EXTENSION: &str = "smolotl";

/// Says what went wrong in words that can be shown to a user.
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// The file is damaged or is not what its name says.
    Invalid(String),
    /// Made by a later version of the program.
    TooNew(u32),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Io(e) => e.fmt(f),
            Error::Invalid(why) => write!(f, "The file could not be read: {why}."),
            Error::TooNew(_) => {
                f.write_str("This file was made with a newer version of the program. Update to open it.")
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub(crate) fn invalid(why: impl ToString) -> Error {
    Error::Invalid(why.to_string())
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn save_project(doc: &Document, path: &Path) -> Result<()> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    write_project(doc, &mut bytes)?;
    write_atomically(path, bytes.get_ref())?;
    Ok(())
}

/// Opens a project, or a PNG as a new document. The content decides which.
pub fn open(path: &Path) -> Result<Document> {
    let bytes = std::fs::read(path)?;
    if bytes.starts_with(b"\x89PNG") {
        return document_from_clip(&decode_png(&bytes)?);
    }
    if !bytes.starts_with(b"PK") {
        return Err(invalid("it is neither a project nor a PNG image"));
    }
    read_project(std::io::Cursor::new(bytes))
}
