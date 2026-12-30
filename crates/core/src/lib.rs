//! Cœur portable de Volt : aucune dépendance à Windows, aucun accès disque.
#![forbid(unsafe_code)]

pub mod calc;
pub mod commands;
pub mod config;
pub mod fuzzy;
pub mod hotkey;
pub mod text;
pub mod units;
pub mod usage;
pub mod web;
pub mod wtf8;
