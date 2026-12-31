//! Index du contenu des documents, dans les dossiers choisis par l'utilisateur.
#![forbid(unsafe_code)]

mod excerpt;
mod index;
pub mod meaning;
mod passages;
pub mod rules;
mod sync;
mod vectors;

pub use index::{ContentHit, ContentIndex, Stamp};
pub use sync::{Images, Outcome, Report, Scope, Step, concerns, is_inside, sync};
pub use vectors::{Model, Near, Vectors};
