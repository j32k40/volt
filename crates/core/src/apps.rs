//! Description d'une appli installée, fournie par la couche système.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub name: String,
    /// Identifiant dans le dossier « Applications » de Windows.
    pub id: String,
}
