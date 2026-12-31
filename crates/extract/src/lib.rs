//! Texte des PDF, des fichiers Office et des images. Conçu pour tourner dans un processus
//! sans droits : le document peut être hostile.
#![forbid(unsafe_code)]

mod image;
mod office;

use volt_core::extraction::{Extracted, Kind, MAX_TEXT};

/// `Unavailable` si cet ordinateur ne sait lire aucune image.
pub fn read(kind: Kind, document: &[u8]) -> Extracted {
    match kind {
        Kind::Image => image::read(document),
        _ => Ok(extract(kind, document)),
    }
}

/// `None` si le document est illisible ou dépasse une limite.
pub fn extract(kind: Kind, document: &[u8]) -> Option<String> {
    let mut text = match kind {
        Kind::Pdf => pdf_extract::extract_text_from_mem(document).ok()?,
        Kind::Docx | Kind::Pptx | Kind::Xlsx => office::extract(kind, document)?,
        Kind::Image => return None,
    };
    text.truncate(text.floor_char_boundary(MAX_TEXT));
    Some(text)
}
