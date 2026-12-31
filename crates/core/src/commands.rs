//! Commandes système reconnues dans la barre.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemCommand {
    Lock,
    Sleep,
    Hibernate,
    SignOut,
    Restart,
    ShutDown,
    ScreenOff,
    EmptyTrash,
    OpenTrash,
    Mute,
    VolumeUp,
    VolumeDown,
    PlayPause,
    NextTrack,
    PreviousTrack,
    DarkMode,
}

/// Identifiant stable, noms français et anglais, puis autres noms.
type Names = (&'static str, [&'static str; 2], &'static [&'static str]);

impl SystemCommand {
    pub const ALL: [Self; 16] = [
        Self::Lock,
        Self::Sleep,
        Self::Hibernate,
        Self::SignOut,
        Self::Restart,
        Self::ShutDown,
        Self::ScreenOff,
        Self::EmptyTrash,
        Self::OpenTrash,
        Self::Mute,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::PlayPause,
        Self::NextTrack,
        Self::PreviousTrack,
        Self::DarkMode,
    ];

    fn describe(self) -> Names {
        match self {
            Self::Lock => ("command:lock", ["Verrouiller", "Lock"], &[]),
            Self::Sleep => (
                "command:sleep",
                ["Mettre en veille", "Sleep"],
                &["Veille", "Suspend"],
            ),
            Self::Hibernate => (
                "command:hibernate",
                ["Mettre en veille prolongée", "Hibernate"],
                &["Veille prolongée"],
            ),
            Self::SignOut => (
                "command:sign-out",
                ["Se déconnecter", "Sign out"],
                &["Fermer la session", "Log out", "Log off"],
            ),
            Self::Restart => ("command:restart", ["Redémarrer", "Restart"], &["Reboot"]),
            Self::ShutDown => (
                "command:shut-down",
                ["Arrêter", "Shut down"],
                &["Éteindre", "Power off"],
            ),
            Self::ScreenOff => (
                "command:screen-off",
                ["Couper l’écran", "Screen off"],
                &["Éteindre l’écran", "Écran noir", "Turn off the screen"],
            ),
            Self::EmptyTrash => (
                "command:empty-trash",
                ["Vider la corbeille", "Empty the recycle bin"],
                &["Empty trash"],
            ),
            Self::OpenTrash => (
                "command:open-trash",
                ["Ouvrir la corbeille", "Open the recycle bin"],
                &["Corbeille", "Recycle bin", "Trash"],
            ),
            Self::Mute => (
                "command:mute",
                ["Couper ou remettre le son", "Mute or unmute"],
                &["Muet", "Son", "Mute", "Unmute"],
            ),
            Self::VolumeUp => (
                "command:volume-up",
                ["Monter le son", "Volume up"],
                &["Plus fort", "Louder"],
            ),
            Self::VolumeDown => (
                "command:volume-down",
                ["Baisser le son", "Volume down"],
                &["Moins fort", "Quieter"],
            ),
            Self::PlayPause => (
                "command:play-pause",
                ["Lecture ou pause", "Play or pause"],
                &["Pause", "Play", "Musique", "Music"],
            ),
            Self::NextTrack => (
                "command:next-track",
                ["Morceau suivant", "Next track"],
                &["Suivant", "Next"],
            ),
            Self::PreviousTrack => (
                "command:previous-track",
                ["Morceau précédent", "Previous track"],
                &["Précédent", "Previous"],
            ),
            Self::DarkMode => (
                "command:dark-mode",
                ["Mode sombre ou clair", "Dark or light mode"],
                &["Mode clair", "Light mode", "Thème"],
            ),
        }
    }

    /// Identifiant stable, pour le classement par usage.
    pub fn id(self) -> &'static str {
        self.describe().0
    }

    /// Noms cherchés dans les deux langues, quelle que soit celle de l'interface.
    pub fn names(self) -> [&'static str; 2] {
        self.describe().1
    }

    /// Autres noms, reconnus seulement par leur début : en recherche approchée, ils
    /// s'inviteraient dans trop de résultats.
    pub fn synonyms(self) -> &'static [&'static str] {
        self.describe().2
    }

    /// Ces commandes ferment la session, ou effacent des fichiers pour de bon.
    pub fn needs_confirmation(self) -> bool {
        matches!(
            self,
            Self::SignOut | Self::Restart | Self::ShutDown | Self::EmptyTrash
        )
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
                SystemCommand::ShutDown,
                SystemCommand::EmptyTrash
            ]
        );
    }
}
