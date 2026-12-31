//! Lit une vraie capture de la barre. Demande une langue de reconnaissance dans Windows.
#![cfg(windows)]

use std::path::Path;
use volt_core::extraction::Kind;
use volt_platform_windows::sandbox::{Extractor, Limits};

const PICTURE: &[u8] = include_bytes!("../../../docs/images/barre.png");

#[test]
fn reads_a_screenshot_inside_the_sandbox() {
    let exe = Path::new(env!("CARGO_BIN_EXE_volt-extract"));
    let extractor = Extractor::new(exe, Limits::default()).unwrap();
    let text = extractor.extract(Kind::Image, PICTURE).unwrap().unwrap();
    assert!(text.to_lowercase().contains("quetzalcoatlus"), "{text}");
}
