use std::io::{Cursor, Write};
use std::process::{Command, Stdio};
use volt_core::extraction::{Kind, read_response, write_request};
use volt_extract::extract;
use zip::write::SimpleFileOptions;

fn zip(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in parts {
        out.start_file(*name, SimpleFileOptions::default()).unwrap();
        out.write_all(body).unwrap();
    }
    out.finish().unwrap().into_inner()
}

/// PDF minimal d'une page, avec une table xref exacte.
fn pdf(text: &str) -> Vec<u8> {
    let stream = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_owned(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str("xref\n0 6\n0000000000 65535 f \n");
    for o in offsets {
        out.push_str(&format!("{o:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
    ));
    out.into_bytes()
}

#[test]
fn docx_paragraphs_and_entities() {
    let xml = br#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>R&amp;D : </w:t></w:r><w:r><w:t>&#233;t&#xE9;</w:t></w:r></w:p><w:p><w:r><w:t>suite</w:t></w:r></w:p><w:instrText>cach</w:instrText></w:body></w:document>"#;
    let doc = zip(&[
        ("word/document.xml", xml),
        ("word/media/a.xml", b"<t>non</t>"),
    ]);
    assert_eq!(extract(Kind::Docx, &doc).unwrap(), "R&D : été\nsuite\n");
}

#[test]
fn pptx_slides_in_order() {
    let slide = |t: &str| format!("<p:sld><a:p><a:t>{t}</a:t></a:p></p:sld>").into_bytes();
    let doc = zip(&[
        ("ppt/slides/slide10.xml", &slide("dix")),
        ("ppt/slides/slide2.xml", &slide("deux")),
    ]);
    assert_eq!(extract(Kind::Pptx, &doc).unwrap(), "deux\ndix\n");
}

#[test]
fn xlsx_text_and_numbers_without_references() {
    let doc = zip(&[
        ("xl/sharedStrings.xml", b"<sst><si><t>Budget</t></si></sst>"),
        (
            "xl/worksheets/sheet1.xml",
            br#"<c t="s"><v>0</v></c><c><v>1234</v></c><c t="inlineStr"><is><t>note</t></is></c>"#,
        ),
    ]);
    assert_eq!(extract(Kind::Xlsx, &doc).unwrap(), "Budget\n\n1234\nnote\n");
}

#[test]
fn pdf_text() {
    assert!(
        extract(Kind::Pdf, &pdf("Contrat annuel"))
            .unwrap()
            .contains("Contrat annuel")
    );
}

#[test]
fn zip_bomb_is_stopped() {
    let bomb = zip(&[("word/document.xml", &vec![b' '; 300 << 20])]);
    assert!(bomb.len() < 1 << 20);
    assert_eq!(extract(Kind::Docx, &bomb), None);
}

#[test]
fn declared_entities_are_not_expanded() {
    let xml = br#"<!DOCTYPE x [<!ENTITY a SYSTEM "file:///etc/passwd"><!ENTITY b "bbbb">]><w:p><w:t>[&a;&b;]</w:t></w:p>"#;
    let doc = zip(&[("word/document.xml", xml)]);
    assert_eq!(extract(Kind::Docx, &doc).unwrap(), "[  ]\n");
}

#[test]
fn process_answers_for_good_and_bad_documents() {
    let ask = |kind, doc: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_volt-extract"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        write_request(child.stdin.take().unwrap(), kind, doc).unwrap();
        let answer = read_response(child.stdout.take().unwrap()).unwrap();
        assert!(child.wait().unwrap().success());
        answer
    };
    assert!(ask(Kind::Pdf, &pdf("Bonjour")).unwrap().contains("Bonjour"));
    assert_eq!(ask(Kind::Pdf, b"%PDF-1.4 n'importe quoi"), None);
    assert_eq!(ask(Kind::Xlsx, &pdf("x")), None);
    assert_eq!(ask(Kind::Docx, b""), None);
}
