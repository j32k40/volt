//! Documents Office : archive quelconque, puis XML quelconque dans une archive
//! saine.
#![no_main]

use libfuzzer_sys::fuzz_target;
use std::io::{Cursor, Write};
use volt_core::extraction::{Kind, MAX_TEXT};
use zip::write::SimpleFileOptions;

fuzz_target!(|data: &[u8]| {
    let (kind, part) = match data.first().map_or(0, |b| b % 3) {
        0 => (Kind::Docx, "word/document.xml"),
        1 => (Kind::Pptx, "ppt/slides/slide1.xml"),
        _ => (Kind::Xlsx, "xl/sharedStrings.xml"),
    };
    volt_extract::extract(kind, data);
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file(part, stored).unwrap();
    zip.write_all(data).unwrap();
    let document = zip.finish().unwrap().into_inner();
    if let Some(text) = volt_extract::extract(kind, &document) {
        assert!(text.len() <= MAX_TEXT);
    }
});
