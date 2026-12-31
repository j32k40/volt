//! Se fait passer pour l'extracteur et tente ce qu'un document piégé tenterait.
//! Le « document » reçu contient l'ordre ; la réponse dit si l'action a réussi.
#![forbid(unsafe_code)]

use std::io::{stdin, stdout};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;
use volt_core::extraction::{read_request, write_response};

fn main() {
    let (_, order) = read_request(stdin().lock()).expect("ordre");
    let order = String::from_utf8(order).expect("ordre en UTF-8");
    let (action, target) = order.split_once(' ').unwrap_or((&order, ""));
    let allowed = match action {
        "echo" => true,
        "read" => std::fs::read(target).is_ok(),
        "list" => std::fs::read_dir(target).is_ok(),
        "write" => std::fs::write(target, "x").is_ok(),
        "connect" => target
            .parse::<SocketAddr>()
            .is_ok_and(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok()),
        "spawn" => std::process::Command::new(target).spawn().is_ok(),
        "env" => std::env::var_os(target).is_some(),
        "mentions" => std::env::vars().any(|(_, value)| value.contains(target)),
        "memory" => {
            let mut blocks = Vec::new();
            for _ in 0..4096 {
                blocks.push(vec![1u8; 1 << 20]);
            }
            !blocks.is_empty()
        }
        "hang" => loop {
            std::thread::sleep(Duration::from_secs(1));
        },
        "burn" => loop {
            std::hint::spin_loop();
        },
        "crash" => std::process::abort(),
        other => panic!("ordre inconnu : {other}"),
    };
    write_response(stdout().lock(), Some(if allowed { "oui" } else { "non" })).expect("réponse");
}
