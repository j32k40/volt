//! Commandes système reconnues dans la barre.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemCommand {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}

impl SystemCommand {
    pub const ALL: [Self; 5] = [
        Self::Lock,
        Self::Sleep,
        Self::SignOut,
        Self::Restart,
        Self::ShutDown,
    ];

    /// Identifiant stable, pour le classement par usage.
    pub fn id(self) -> &'static str {
        match self {
            Self::Lock => "command:lock",
            Self::Sleep => "command:sleep",
            Self::SignOut => "command:sign-out",
            Self::Restart => "command:restart",
            Self::ShutDown => "command:shut-down",
        }
    }

    /// Noms cherchés dans les deux langues, quelle que soit celle de l'interface.
    pub fn names(self) -> [&'static str; 2] {
        match self {
            Self::Lock => ["Verrouiller", "Lock"],
            Self::Sleep => ["Mettre en veille", "Sleep"],
            Self::SignOut => ["Se déconnecter", "Sign out"],
            Self::Restart => ["Redémarrer", "Restart"],
            Self::ShutDown => ["Arrêter", "Shut down"],
        }
    }

    /// Autres noms, reconnus seulement par leur début : en recherche approchée, ils
    /// s'inviteraient dans trop de résultats.
    pub fn synonyms(self) -> &'static [&'static str] {
        match self {
            Self::Lock => &[],
            Self::Sleep => &["Veille", "Suspend"],
            Self::SignOut => &["Fermer la session", "Log out", "Log off"],
            Self::Restart => &["Reboot"],
            Self::ShutDown => &["Éteindre", "Power off"],
        }
    }

    /// Ces commandes ferment la session : un travail non enregistré peut être perdu.
    pub fn needs_confirmation(self) -> bool {
        matches!(self, Self::SignOut | Self::Restart | Self::ShutDown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_commands_ask_first() {
        let asks: Vec<_> = SystemCommand::ALL
            .into_iter()
            .filter(|c| c.needs_confirmation())
            .collect();
        assert_eq!(
            asks,
            [
                SystemCommand::SignOut,
                SystemCommand::Restart,
                SystemCommand::ShutDown
            ]
        );
    }
}
