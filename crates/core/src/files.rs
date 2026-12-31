//! Changements de fichiers, transmis de la couche système à l'index.

use std::path::PathBuf;

/// Changement signalé par le système, avec des chemins complets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Contenu modifié. Signalé seulement à qui surveille les contenus.
    Modified(PathBuf),
    Added(PathBuf),
    Removed(PathBuf),
    Renamed(PathBuf, PathBuf),
}
