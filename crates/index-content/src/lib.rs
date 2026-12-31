//! Index du contenu des documents, dans les dossiers choisis par l'utilisateur.
#![forbid(unsafe_code)]

mod excerpt;
mod index;
pub mod rules;
mod sync;

pub use index::{ContentHit, ContentIndex, Stamp};
pub use sync::{Images, Outcome, Report, Scope, Step, concerns, is_inside, sync};
