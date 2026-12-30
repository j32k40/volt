//! Textes de l'interface, en français et en anglais.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Fr,
    En,
}

macro_rules! texts {
    ($($name:ident: $fr:literal, $en:literal;)*) => {
        /// Un champ par texte : une traduction manquante ne compile pas.
        #[derive(Debug)]
        pub struct Texts { $(pub $name: &'static str,)* }
        static FR: Texts = Texts { $($name: $fr,)* };
        static EN: Texts = Texts { $($name: $en,)* };
    };
}

texts! {
    placeholder: "Applis, calculs, web…", "Apps, math, web…";
    tag_app: "Appli", "App";
    tag_copy: "Copier", "Copy";
    tag_web: "Web", "Web";
    tag_command: "Système", "System";
    confirm: "Entrée pour confirmer", "Press Enter to confirm";
    confirm_hint: "Le travail non enregistré sera perdu", "Unsaved work will be lost";
    search_web: "Chercher sur le web", "Search the web";
    hotkey_taken: "Raccourci déjà utilisé par une autre appli :", "Shortcut already used by another app:";
    failed: "Échec :", "Failed:";
}

impl Lang {
    /// À partir d'un nom de paramètres régionaux comme « fr-CA ».
    pub fn from_locale(locale: &str) -> Self {
        if locale
            .split(['-', '_'])
            .next()
            .is_some_and(|l| l.eq_ignore_ascii_case("fr"))
        {
            Self::Fr
        } else {
            Self::En
        }
    }

    pub fn texts(self) -> &'static Texts {
        match self {
            Self::Fr => &FR,
            Self::En => &EN,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_selects_language() {
        assert_eq!(Lang::from_locale("fr-CA"), Lang::Fr);
        assert_eq!(Lang::from_locale("FR"), Lang::Fr);
        assert_eq!(Lang::from_locale("fro"), Lang::En);
        assert_eq!(Lang::from_locale(""), Lang::En);
    }
}
