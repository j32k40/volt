//! Cœur portable de Volt : aucune dépendance à Windows, aucun accès disque.
#![forbid(unsafe_code)]

pub mod apps;
pub mod bitmap;
pub mod calc;
pub mod commands;
pub mod config;
pub mod extraction;
pub mod files;
pub mod fuzzy;
pub mod history;
pub mod hotkey;
pub mod lang;
pub mod number;
pub mod secret;
pub mod sense;
pub mod snippets;
pub mod text;
pub mod units;
pub mod usage;
pub mod usn;
pub mod volume;
pub mod web;
pub mod wtf8;
