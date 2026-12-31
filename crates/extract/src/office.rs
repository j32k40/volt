//! docx, pptx et xlsx : des fichiers XML dans une archive zip.

use quick_xml::Reader;
use quick_xml::events::Event;
use std::io::{BufReader, Cursor, Read};
use volt_core::extraction::{Kind, MAX_TEXT};
use zip::ZipArchive;

/// Total décompressé pour un document, toutes parties réunies.
const MAX_UNPACKED: u64 = 256 << 20;
const MAX_PARTS: usize = 10_000;

pub fn extract(kind: Kind, document: &[u8]) -> Option<String> {
    let mut archive = ZipArchive::new(Cursor::new(document)).ok()?;
    if archive.len() > MAX_PARTS {
        return None;
    }
    let mut parts: Vec<String> = archive
        .file_names()
        // Un nom illisible n'est jamais celui d'une partie attendue.
        .filter_map(|name| name.ok())
        .filter(|name| is_text_part(kind, name))
        .map(|name| name.into_owned())
        .collect();
    // « slide2 » avant « slide10 ».
    parts.sort_by_key(|name| (name.len(), name.clone()));
    if parts.is_empty() {
        return None;
    }
    let mut text = String::new();
    let mut budget = MAX_UNPACKED;
    for part in parts {
        let mut file = archive.by_name(&part).ok()?;
        // La taille annoncée par l'archive peut mentir : c'est la lecture réelle
        // qui est limitée.
        let mut limited = (&mut file).take(budget);
        read_xml(kind, BufReader::new(&mut limited), &mut text)?;
        budget = limited.limit();
        if budget == 0 {
            return None;
        }
        if text.len() >= MAX_TEXT {
            break;
        }
    }
    Some(text)
}

fn is_text_part(kind: Kind, name: &str) -> bool {
    let numbered = |prefix: &str| {
        name.strip_prefix(prefix)
            .and_then(|n| n.strip_suffix(".xml"))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    match kind {
        Kind::Docx => {
            matches!(
                name,
                "word/document.xml" | "word/footnotes.xml" | "word/endnotes.xml"
            ) || numbered("word/header")
                || numbered("word/footer")
        }
        Kind::Pptx => numbered("ppt/slides/slide") || numbered("ppt/notesSlides/notesSlide"),
        Kind::Xlsx => name == "xl/sharedStrings.xml" || numbered("xl/worksheets/sheet"),
        Kind::Pdf | Kind::Image => false,
    }
}

/// Ajoute à `text` le contenu des éléments de texte. Les entités déclarées par le
/// document ne sont jamais développées ; aucune ressource externe n'est lue.
fn read_xml(kind: Kind, input: BufReader<impl Read>, text: &mut String) -> Option<()> {
    let mut reader = Reader::from_reader(input);
    let mut buf = Vec::new();
    let mut inside = false;
    // Cellule d'un tableur contenant un numéro de texte partagé, pas du texte.
    let mut reference = false;
    while text.len() < MAX_TEXT {
        buf.clear();
        match reader.read_event_into(&mut buf).ok()? {
            Event::Eof => break,
            Event::Start(e) => match e.local_name().as_ref() {
                "t" => inside = true,
                "v" if kind == Kind::Xlsx => inside = !reference,
                "c" if kind == Kind::Xlsx => {
                    reference = e
                        .try_get_attribute("t")
                        .ok()?
                        .is_some_and(|a| a.value.as_ref() == "s");
                }
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                "tab" => text.push('\t'),
                "br" | "cr" => text.push('\n'),
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                "t" | "v" => inside = false,
                // Fin de paragraphe, de cellule ou de texte partagé.
                "p" | "c" | "si" => text.push('\n'),
                _ => {}
            },
            Event::Text(e) if inside => text.push_str(&e),
            Event::CData(e) if inside => text.push_str(&e),
            Event::GeneralRef(e) if inside => {
                if let Some(c) = e.resolve_char_ref().ok().flatten() {
                    text.push(c);
                } else {
                    text.push_str(match &*e {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        _ => " ",
                    });
                }
            }
            _ => {}
        }
    }
    Some(())
}
