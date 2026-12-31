//! Enregistrements du journal USN et noms Windows quelconques.
#![no_main]

use libfuzzer_sys::fuzz_target;
use volt_core::{text, usn, wtf8};

fuzz_target!(|data: &[u8]| {
    for record in usn::records(data) {
        let name = wtf8::from_wide(&record.name);
        assert_eq!(wtf8::to_wide(&name).as_deref(), Some(&record.name[..]));
    }
    if let Some(wide) = wtf8::to_wide(data) {
        assert_eq!(wtf8::from_wide(&wide), data);
    }
    let shown = text::display_safe(&String::from_utf8_lossy(data));
    assert!(!shown.chars().any(char::is_control));
});
