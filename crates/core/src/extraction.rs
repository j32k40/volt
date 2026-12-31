//! Protocole entre Volt et `volt-extract`, sur les flux standard.
//!
//! Demande : type (1 octet), longueur (u32), document. Réponse : état (1 octet ; 0 :
//! illisible, 1 : lu, 2 : Windows ne sait lire aucune image), longueur (u32), texte UTF-8. Chaque longueur est vérifiée avant allocation.

use std::io::{self, Read, Write};

pub const MAX_DOCUMENT: usize = 64 << 20;
pub const MAX_TEXT: usize = 4 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Pdf = 1,
    Docx = 2,
    Pptx = 3,
    Xlsx = 4,
    Image = 5,
}

impl Kind {
    pub fn from_extension(ext: &str) -> Option<Self> {
        [
            ("pdf", Self::Pdf),
            ("docx", Self::Docx),
            ("pptx", Self::Pptx),
            ("xlsx", Self::Xlsx),
            ("png", Self::Image),
            ("jpg", Self::Image),
            ("jpeg", Self::Image),
            ("bmp", Self::Image),
            ("gif", Self::Image),
            ("tif", Self::Image),
            ("tiff", Self::Image),
            ("webp", Self::Image),
        ]
        .into_iter()
        .find(|(e, _)| ext.eq_ignore_ascii_case(e))
        .map(|(_, k)| k)
    }

    fn from_byte(b: u8) -> Option<Self> {
        [Self::Pdf, Self::Docx, Self::Pptx, Self::Xlsx, Self::Image]
            .into_iter()
            .find(|k| *k as u8 == b)
    }
}

fn refuse(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn write_frame(mut out: impl Write, tag: u8, body: &[u8], max: usize) -> io::Result<()> {
    if body.len() > max {
        return Err(refuse("message trop long"));
    }
    out.write_all(&[tag])?;
    out.write_all(&(body.len() as u32).to_le_bytes())?;
    out.write_all(body)?;
    out.flush()
}

fn read_frame(mut input: impl Read, max: usize) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0; 5];
    input.read_exact(&mut head)?;
    let [tag, a, b, c, d] = head;
    let len = u32::from_le_bytes([a, b, c, d]) as usize;
    if len > max {
        return Err(refuse("message trop long"));
    }
    let mut body = Vec::new();
    input.take(len as u64).read_to_end(&mut body)?;
    if body.len() != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok((tag, body))
}

/// Le document n'a pas pu être lu pour une raison qui ne tient pas à lui : bac à
/// sable indisponible, fichier verrouillé. À réessayer plus tard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unavailable;

/// Texte, ou `None` pour un document illisible.
pub type Extracted = Result<Option<String>, Unavailable>;

pub fn write_request(out: impl Write, kind: Kind, document: &[u8]) -> io::Result<()> {
    write_frame(out, kind as u8, document, MAX_DOCUMENT)
}

pub fn read_request(input: impl Read) -> io::Result<(Kind, Vec<u8>)> {
    let (tag, body) = read_frame(input, MAX_DOCUMENT)?;
    Ok((
        Kind::from_byte(tag).ok_or_else(|| refuse("type inconnu"))?,
        body,
    ))
}

/// `None` signale un document illisible.
pub fn write_response(out: impl Write, text: Option<&str>) -> io::Result<()> {
    write_frame(
        out,
        u8::from(text.is_some()),
        text.unwrap_or("").as_bytes(),
        MAX_TEXT,
    )
}

/// Aucune langue de reconnaissance n'est installée : aucune image ne peut être lue.
pub fn write_no_ocr(out: impl Write) -> io::Result<()> {
    write_frame(out, 2, &[], 0)
}

/// `Unsupported` si aucune image ne peut être lue sur cet ordinateur.
pub fn read_response(input: impl Read) -> io::Result<Option<String>> {
    match read_frame(input, MAX_TEXT)? {
        (0, _) => Ok(None),
        (1, body) => String::from_utf8(body)
            .map(Some)
            .map_err(|_| refuse("texte invalide")),
        (2, _) => Err(io::ErrorKind::Unsupported.into()),
        _ => Err(refuse("état inconnu")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut buf = Vec::new();
        write_request(&mut buf, Kind::Docx, b"abc").unwrap();
        assert_eq!(
            read_request(&buf[..]).unwrap(),
            (Kind::Docx, b"abc".to_vec())
        );
        for text in [Some("été"), Some(""), None] {
            buf.clear();
            write_response(&mut buf, text).unwrap();
            assert_eq!(read_response(&buf[..]).unwrap().as_deref(), text);
        }
    }

    #[test]
    fn missing_ocr_is_not_an_unreadable_image() {
        let mut buf = Vec::new();
        write_no_ocr(&mut buf).unwrap();
        let answer = read_response(&buf[..]).unwrap_err();
        assert_eq!(answer.kind(), io::ErrorKind::Unsupported);
    }

    #[test]
    fn hostile_frames_are_refused() {
        // Longueur énorme annoncée, sans donnée derrière.
        assert!(read_response(&[1, 0xFF, 0xFF, 0xFF, 0xFF][..]).is_err());
        assert!(read_response(&[1, 5, 0, 0, 0, b'a'][..]).is_err());
        assert!(read_response(&[1, 1, 0, 0, 0, 0xFF][..]).is_err());
        assert!(read_response(&[9, 0, 0, 0, 0][..]).is_err());
        assert!(read_request(&[0, 0, 0, 0, 0][..]).is_err());
        assert!(read_request(&[1, 0][..]).is_err());
    }
}
