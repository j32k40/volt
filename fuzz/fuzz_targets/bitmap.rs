//! Images du presse-papiers, dont l'en-tête vient d'une autre appli.
#![no_main]

use libfuzzer_sys::fuzz_target;
use volt_core::bitmap::to_bmp;

fuzz_target!(|data: &[u8]| {
    if let Some(file) = to_bmp(data) {
        assert_eq!(&file[14..], data);
        let pixels = u32::from_le_bytes(file[10..14].try_into().unwrap());
        assert!(pixels as usize <= file.len());
    }
});
