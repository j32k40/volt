//! Lit un document sur l'entrée standard, écrit son texte sur la sortie standard,
//! puis se termine. Un processus par document : un fichier hostile ne voit jamais
//! le suivant.
#![forbid(unsafe_code)]

use std::io::{stdin, stdout};
use std::process::ExitCode;
use volt_core::extraction::{read_request, write_no_ocr, write_response};

fn main() -> ExitCode {
    // Une panique d'analyseur est un document illisible, pas un message à afficher.
    std::panic::set_hook(Box::new(|_| {}));
    let Ok((kind, document)) = read_request(stdin().lock()) else {
        return ExitCode::from(2);
    };
    let text = std::panic::catch_unwind(|| volt_extract::read(kind, &document));
    let out = stdout().lock();
    let sent = match text.unwrap_or(Ok(None)) {
        Ok(text) => write_response(out, text.as_deref()),
        Err(_) => write_no_ocr(out),
    };
    match sent {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(3),
    }
}
