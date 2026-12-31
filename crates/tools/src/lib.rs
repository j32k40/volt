//! Extensions de Volt : petits outils appelés par un mot-clé, comme « heure tokyo ».
//!
//! Chacun ne fait que calculer : ni réseau, ni fichier, ni appel à Windows.
#![forbid(unsafe_code)]

pub mod bookmarks;
mod chance;
mod color;
mod dates;
mod developer;
mod emoji;
pub mod settings;
mod texts;

use jiff::Zoned;
use volt_core::lang::Lang;
use volt_core::text::fold;

/// Une ligne de résultat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub title: String,
    pub subtitle: String,
    pub act: Act,
    /// Couleur à montrer devant la ligne, en 0xRRVVBB.
    pub swatch: Option<u32>,
    pub emoji: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Copy(String),
    /// Colle dans l'appli précédente.
    Paste(String),
    /// Mot de passe : à copier sans qu'aucun historique ne le retienne.
    CopySecret(String),
    /// Écrit ce texte dans la barre.
    Fill(String),
    /// Prévient après ce nombre de secondes.
    Timer(u32, String),
}

impl Line {
    fn copy(title: impl Into<String>, subtitle: impl Into<String>) -> Self {
        let title = title.into();
        Self {
            act: Act::Copy(title.clone()),
            title,
            subtitle: subtitle.into(),
            swatch: None,
            emoji: None,
        }
    }
}

/// Ce dont dépendent les réponses. Les mêmes valeurs donnent toujours les mêmes lignes :
/// compléter les résultats d'une saisie ne change donc pas un mot de passe déjà affiché.
pub struct Context {
    pub lang: Lang,
    pub now: Zoned,
    /// Tirée au sort à chaque saisie.
    pub seed: [u8; 32],
}

impl Context {
    fn say(&self, fr: &'static str, en: &'static str) -> &'static str {
        match self.lang {
            Lang::Fr => fr,
            Lang::En => en,
        }
    }
}

pub struct Tool {
    /// Nom stable, pour la désactiver dans les réglages.
    pub id: &'static str,
    /// Mots qui l'appellent, sans accent. Le premier est français, le deuxième anglais.
    pub keywords: &'static [&'static str],
    pub title: [&'static str; 2],
    /// Suite de la saisie, en exemple.
    pub example: [&'static str; 2],
    /// Absent si Volt fait lui-même le travail, avec l'aide de Windows.
    run: Option<fn(&str, &Context) -> Vec<Line>>,
}

macro_rules! tools {
    ($($id:literal [$($key:literal)*] $fr:literal, $en:literal; $exf:literal, $exe:literal; $run:expr;)*) => {
        &[$(Tool {
            id: $id,
            keywords: &[$($key),*],
            title: [$fr, $en],
            example: [$exf, $exe],
            run: $run,
        },)*]
    };
}

/// Toutes les extensions, dans l'ordre de l'aide.
pub const TOOLS: &[Tool] = tools! {
    "windows" ["fen" "win"] "Aller à une fenêtre ouverte", "Switch to an open window"; "chrome", "chrome"; None;
    "kill" ["tuer" "kill"] "Arrêter un programme bloqué", "Stop a frozen program"; "bloc-notes", "notepad"; None;
    "bookmarks" ["fav" "bm"] "Favoris du navigateur", "Browser bookmarks"; "recettes", "recipes"; None;
    "games" ["jeu" "game"] "Jeux Steam installés", "Installed Steam games"; "portal", "portal"; None;
    "settings" ["param" "set"] "Paramètres de Windows", "Windows settings"; "bluetooth", "bluetooth"; None;
    "meaning" ["sens" "meaning"] "Trouver un document par son idée", "Find a document by its idea"; "facture du garage", "car repair bill"; None;
    "timer" ["minuteur" "timer"] "Minuteur", "Timer"; "10 min thé", "10 min tea"; Some(dates::timer);
    "volume" ["volume" "vol"] "Volume du son", "Sound volume"; "40", "40"; None;
    "shell" [">"] "Exécuter une commande", "Run a command"; "ipconfig", "ipconfig"; None;
    "ssh" ["ssh"] "Connexion SSH enregistrée", "Saved SSH connection"; "serveur", "server"; None;
    "ip" ["ip"] "Adresses IP de cet ordinateur", "IP addresses of this computer"; "", ""; None;
    "emoji" ["emoji" ":"] "Trouver un emoji", "Find an emoji"; "fusée", "rocket"; Some(emoji::search);
    "time" ["heure" "time"] "Heure dans une ville", "Time in a city"; "tokyo", "tokyo"; Some(dates::time);
    "date" ["date" "day"] "Calculs de dates", "Date math"; "+45", "+45"; Some(dates::date);
    "epoch" ["epoch" "timestamp"] "Horodatage Unix", "Unix timestamp"; "1700000000", "1700000000"; Some(dates::epoch);
    "color" ["couleur" "color"] "Convertir une couleur", "Convert a color"; "#ff8800", "#ff8800"; Some(color::convert);
    "password" ["mdp" "password" "pwd"] "Mot de passe au hasard", "Random password"; "20", "20"; Some(chance::password);
    "uuid" ["uuid" "guid"] "Identifiant unique (UUID)", "Unique identifier (UUID)"; "", ""; Some(chance::uuid);
    "random" ["hasard" "random" "dice" "roll"] "Dé, nombre ou choix au hasard", "Dice, number or choice"; "2d6", "2d6"; Some(chance::random);
    "case" ["casse" "textcase"] "Changer les majuscules", "Change letter case"; "Mon texte", "My text"; Some(texts::case);
    "count" ["compter" "wordcount"] "Compter les mots et les lettres", "Count words and letters"; "un deux trois", "one two three"; Some(texts::count);
    "lorem" ["lorem"] "Faux texte", "Placeholder text"; "2", "2"; Some(texts::lorem);
    "char" ["unicode"] "Code d’un caractère", "Character code"; "é", "é"; Some(texts::character);
    "roman" ["romain" "roman"] "Chiffres romains", "Roman numerals"; "2026", "2026"; Some(texts::roman);
    "kaomoji" ["kaomoji"] "Visages en texte", "Text faces"; "", ""; Some(texts::kaomoji);
    "base" ["base" "hex" "bin"] "Binaire, octal, hexadécimal", "Binary, octal, hexadecimal"; "255", "255"; Some(developer::base);
    "base64" ["b64" "base64"] "Base64", "Base64"; "bonjour", "hello"; Some(developer::base64);
    "url" ["url"] "Encoder ou décoder une adresse", "Encode or decode a URL"; "été 2026", "summer 2026"; Some(developer::url);
    "hash" ["hash" "sha256" "sha1" "md5"] "Empreinte d’un texte", "Hash of a text"; "bonjour", "hello"; Some(developer::hash);
    "json" ["json"] "Mettre en forme du JSON", "Format JSON"; "{\"a\":1}", "{\"a\":1}"; Some(developer::json);
    "jwt" ["jwt"] "Lire un jeton JWT", "Read a JWT token"; "", ""; Some(developer::jwt);
    "http" ["http"] "Codes de réponse HTTP", "HTTP status codes"; "404", "404"; Some(developer::http);
};

impl Tool {
    /// Vrai si le mot-clé commence aussi des noms ordinaires, et que l'extension répond à
    /// n'importe quelle suite.
    pub fn is_common_word(&self) -> bool {
        ["case", "count", "url", "hash", "base64"].contains(&self.id)
    }

    /// Vrai si ce qui suit le mot-clé ne doit pas être proposé à un moteur de recherche.
    pub fn is_private(&self) -> bool {
        let private = [
            "shell", "ssh", "kill", "password", "hash", "base64", "jwt", "json",
        ];
        private.contains(&self.id)
    }

    pub fn title(&self, lang: Lang) -> &'static str {
        self.title[lang as usize]
    }

    /// Ce que l'utilisateur peut taper pour l'essayer.
    pub fn sample(&self, lang: Lang) -> String {
        format!("{} {}", self.keyword(lang), self.example[lang as usize])
    }

    pub fn keyword(&self, lang: Lang) -> &'static str {
        self.keywords
            .get(lang as usize)
            .copied()
            .unwrap_or(self.keywords[0])
    }

    pub fn run(&self, argument: &str, context: &Context) -> Vec<Line> {
        self.run.map_or_else(Vec::new, |run| run(argument, context))
    }
}

/// Extension appelée par cette saisie, et ce qui suit son mot-clé.
pub fn called<'q>(query: &'q str, disabled: &[String]) -> Option<(&'static Tool, &'q str)> {
    let query = query.trim();
    let mut enabled = TOOLS
        .iter()
        .filter(|t| !disabled.iter().any(|id| id.eq_ignore_ascii_case(t.id)));
    // Un signe n'a pas besoin d'espace : « :coeur », « >ipconfig ».
    let sign = |k: &&&str| !k.starts_with(char::is_alphanumeric) && query.starts_with(**k);
    if let Some(found) = enabled
        .clone()
        .find_map(|t| t.keywords.iter().find(sign).map(|k| (t, &query[k.len()..])))
    {
        return Some((found.0, found.1.trim()));
    }
    let (word, rest) = query.split_once(char::is_whitespace).unwrap_or((query, ""));
    let word = fold(word);
    enabled
        .find(|t| t.keywords.contains(&word.as_str()))
        .map(|t| (t, rest.trim()))
}

/// Réponses reconnues sans mot-clé : une couleur ou un nombre écrit en hexadécimal.
pub fn recognized(query: &str, context: &Context, disabled: &[String]) -> Vec<Line> {
    let on = |id: &str| !disabled.iter().any(|d| d.eq_ignore_ascii_case(id));
    let query = query.trim();
    if on("color") && (query.starts_with('#') || query.contains('(')) {
        let found = color::convert(query, context);
        if !found.is_empty() {
            return found;
        }
    }
    let prefixed = ["0x", "0b", "0o"].iter().any(|p| query.starts_with(p));
    if on("base") && prefixed {
        return developer::base(query, context);
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn context() -> Context {
        Context {
            lang: Lang::Fr,
            now: "2026-12-31T14:30:00+01:00[Europe/Paris]".parse().unwrap(),
            seed: [7; 32],
        }
    }

    /// Titres des lignes de cette saisie.
    pub(crate) fn ask(query: &str) -> Vec<String> {
        let context = context();
        let lines = match called(query, &[]) {
            Some((tool, rest)) => tool.run(rest, &context),
            None => recognized(query, &context, &[]),
        };
        lines.into_iter().map(|l| l.title).collect()
    }

    #[test]
    fn keywords_are_unique_and_folded() {
        let mut all: Vec<_> = TOOLS.iter().flat_map(|t| t.keywords).collect();
        assert!(all.iter().all(|k| fold(k) == ***k));
        all.sort();
        let count = all.len();
        all.dedup();
        assert_eq!(all.len(), count);
    }

    #[test]
    fn every_example_answers() {
        for lang in [Lang::Fr, Lang::En] {
            let context = Context { lang, ..context() };
            for tool in TOOLS.iter().filter(|t| t.run.is_some() && t.id != "jwt") {
                let sample = tool.sample(lang);
                let (found, rest) = called(&sample, &[]).unwrap();
                assert_eq!(found.id, tool.id);
                assert!(!tool.run(rest, &context).is_empty(), "{sample}");
            }
        }
    }

    #[test]
    fn signs_need_no_space_and_words_do() {
        assert_eq!(called(":coeur", &[]).unwrap().1, "coeur");
        assert_eq!(called("> dir /b", &[]).unwrap().1, "dir /b");
        assert_eq!(called("HEURE  tokyo", &[]).unwrap().1, "tokyo");
        assert!(called("heureux", &[]).is_none());
        assert!(called("heure tokyo", &["time".into()]).is_none());
    }

    #[test]
    fn odd_input_never_panics() {
        let odd = [
            "",
            " ",
            "é",
            "🚀",
            "-",
            "+",
            "0",
            "-1",
            "99999999999999999999",
            "d",
            "0d0",
            "9d9",
            "1/1/1",
            "32/13/2026",
            "a,b",
            ",",
            "{",
            "a.b.c",
            "%",
            "%é",
            "%4",
            "#",
            "()",
            "\u{0}",
            "+99999999999",
            "-99999999999",
            "9999999 min",
            "0 min",
            "0x",
            "0xG",
        ];
        for tool in TOOLS {
            for text in odd {
                tool.run(text, &context());
                recognized(text, &context(), &[]);
            }
        }
    }
}
