//! Messages du service NTFS et de l'extracteur : tout message accepté doit se
//! réécrire et se relire à l'identique.
#![no_main]

use libfuzzer_sys::fuzz_target;
use volt_core::extraction::{read_request, read_response, write_request, write_response};
use volt_core::volume::{Reply, Request};

fuzz_target!(|data: &[u8]| {
    if let Ok(request) = Request::read(&mut &data[..]) {
        let mut b = Vec::new();
        request.write(&mut b).unwrap();
        assert_eq!(Request::read(&mut &b[..]).unwrap(), request);
    }
    if let Ok(reply) = Reply::read(&mut &data[..]) {
        let mut b = Vec::new();
        reply.write(&mut b).unwrap();
        assert_eq!(Reply::read(&mut &b[..]).unwrap(), reply);
        let mut index = volt_index_names::NameIndex::new();
        let _ = volt_index_names::volume::list(&mut index, b'C', &mut &data[..]);
    }
    if let Ok((kind, document)) = read_request(data) {
        let mut b = Vec::new();
        write_request(&mut b, kind, &document).unwrap();
        assert_eq!(read_request(&b[..]).unwrap(), (kind, document));
    }
    if let Ok(text) = read_response(data) {
        let mut b = Vec::new();
        write_response(&mut b, text.as_deref()).unwrap();
        assert_eq!(read_response(&b[..]).unwrap(), text);
    }
});
