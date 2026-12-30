//! Texte des PDF et des fichiers Office. Conçu pour tourner dans un processus
//! sans droits : le document peut être hostile.
#![forbid(unsafe_code)]

mod office;

use volt_core::extraction::{Kind, MAX_TEXT};

/// `None` si le document est illisible ou dépasse une limite.
pub fn extract(kind: Kind, document: &[u8]) -> Option<String> {
    let mut text = match kind {
        Kind::Pdf => pdf_extract::extract_text_from_mem(document).ok()?,
        Kind::Docx | Kind::Pptx | Kind::Xlsx => office::extract(kind, document)?,
    };
    text.truncate(text.floor_char_boundary(MAX_TEXT));
    Some(text)
}
