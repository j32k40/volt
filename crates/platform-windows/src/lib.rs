//! Appels à Windows, regroupés ici et exposés par des fonctions sûres.
#![cfg(windows)]

pub mod acl;
pub mod apps;
pub mod clipboard;
pub mod com;
pub mod dialog;
pub mod drives;
mod handle;
pub mod hotkey;
pub mod icon;
pub mod input;
pub mod instance;
mod message;
pub mod network;
pub mod ntfs;
pub mod pipe;
pub mod protect;
pub mod sandbox;
pub mod service;
pub mod shell;
pub mod sound;
pub mod system;
pub mod tasks;
#[cfg(feature = "testing")]
pub mod testing;
pub mod typing;
pub mod volumes;
pub mod window;

pub use windows::core::{Error, Result};

/// Chaîne UTF-16 terminée par un zéro. Un zéro interne tronquerait le texte :
/// il est refusé.
pub(crate) fn wide(s: &str) -> Result<Vec<u16>> {
    wide_units(s.encode_utf16().collect())
}

pub(crate) fn wide_units(mut units: Vec<u16>) -> Result<Vec<u16>> {
    if units.contains(&0) {
        return Err(windows::Win32::Foundation::E_INVALIDARG.into());
    }
    units.push(0);
    Ok(units)
}
