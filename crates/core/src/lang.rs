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
        pub struct Texts { pub lang: Lang, $(pub $name: &'static str,)* }
        static FR: Texts = Texts { lang: Lang::Fr, $($name: $fr,)* };
        static EN: Texts = Texts { lang: Lang::En, $($name: $en,)* };
    };
}

texts! {
    placeholder: "Applis, fichiers, calculs, web…   ? pour l’aide", "Apps, files, math, web…   ? for help";
    tag_app: "Appli", "App";
    tag_file: "Fichier", "File";
    tag_program: "Programme", "Program";
    tag_content: "Contenu", "Content";
    tag_copy: "Copier", "Copy";
    tag_web: "Web", "Web";
    tag_command: "Système", "System";
    confirm: "Entrée pour confirmer", "Press Enter to confirm";
    confirm_hint: "Le travail non enregistré sera perdu", "Unsaved work will be lost";
    search_web: "Chercher sur le web", "Search the web";
    hotkey_taken: "Raccourci déjà utilisé par une autre appli :", "Shortcut already used by another app:";
    failed: "Échec :", "Failed:";
    hints: "Entrée : ouvrir    Ctrl+Entrée : afficher dans l’Explorateur    Ctrl+Maj+C : copier le chemin", "Enter: open    Ctrl+Enter: show in Explorer    Ctrl+Shift+C: copy path";
    hints_clip: "Entrée : coller    Ctrl+Maj+C : copier    Ctrl+Suppr : oublier", "Enter: paste    Ctrl+Shift+C: copy    Ctrl+Delete: forget";
    hints_text: "Entrée : coller    Ctrl+Maj+C : copier", "Enter: paste    Ctrl+Shift+C: copy";
    clipboard: "Historique du presse-papiers", "Clipboard history";
    clipboard_off: "Désactivé. Entrée pour l’activer dans les réglages", "Off. Press Enter to turn it on in the settings";
    clipboard_empty: "Rien n’a encore été copié", "Nothing has been copied yet";
    clipboard_none: "Aucun texte copié ne correspond", "No copied text matches";
    clipboard_clear: "Vider l’historique du presse-papiers", "Clear clipboard history";
    clear_hint: "Les textes retenus seront effacés", "The saved texts will be deleted";
    read_image: "Texte de l’image copiée", "Text of the copied image";
    image_read: "Le texte de l’image est dans le presse-papiers.", "The text of the image is in the clipboard.";
    image_missing: "Copiez d’abord une image, par exemple avec Windows+Maj+S.", "Copy an image first, for example with Windows+Shift+S.";
    image_empty: "Aucun texte lisible dans cette image.", "No readable text in this image.";
    image_too_big: "Cette image est trop grande. Capturez une zone plus petite.", "This image is too large. Capture a smaller area.";
    image_slow: "La lecture de cette image a pris trop de temps.", "Reading this image took too long.";
    image_no_ocr: "Windows n’a aucune langue de reconnaissance de texte. Ajoutez-en une dans Paramètres > Heure et langue.", "Windows has no text recognition language. Add one in Settings > Time & language.";
    meaning: "Recherche par le sens", "Search by meaning";
    meaning_off: "Désactivée. Entrée pour l’activer dans les réglages", "Off. Press Enter to turn it on in the settings";
    meaning_wait: "Recherche par le sens…", "Searching by meaning…";
    meaning_none: "Aucun document assez proche", "No document is close enough";
    meaning_empty: "Aucun document n’est encore préparé", "No document has been prepared yet";
    meaning_ready: "Documents préparés :", "Documents prepared:";
    meaning_failed: "Le module de recherche par le sens ne répond pas. Réinstallez-le.", "The search by meaning module is not responding. Reinstall it.";
    search_meaning: "Chercher par le sens", "Search by meaning";
    set_meaning: "Permettre la recherche par le sens (« sens facture du garage »)", "Allow search by meaning (“meaning car repair bill”)";
    set_meaning_help: "Dans les dossiers ci-dessus. Volt prépare les documents en arrière-plan, sur secteur seulement ; cela peut prendre des heures la première fois. Tout reste sur cet ordinateur. Demande le module séparé « volt-sense ».", "In the folders above. Volt prepares the documents in the background, only on mains power; this can take hours the first time. Everything stays on this computer. Needs the separate “volt-sense” module.";
    set_meaning_missing: "Le module « volt-sense » n’est pas installé. Téléchargez-le sur la page des versions de Volt.", "The “volt-sense” module is not installed. Download it from the Volt releases page.";
    one_moment: "Un instant…", "One moment…";
    nothing_found: "Aucun résultat", "No results";
    all_tools: "Toutes les extensions de Volt", "All Volt extensions";
    timer_open: "tant que Volt est ouvert", "as long as Volt is open";
    meaning_not_ready: "L’index des documents n’est pas encore prêt", "The document index is not ready yet";
    meaning_kept: "Les données de la recherche par le sens n’ont pas pu être effacées. Détail :", "The search by meaning data could not be deleted. Details:";
    tag_window: "Fenêtre", "Window";
    tag_bookmark: "Favori", "Bookmark";
    tag_game: "Jeu", "Game";
    tag_setting: "Réglage", "Setting";
    tag_run: "Exécuter", "Run";
    tag_timer: "Minuteur", "Timer";
    tag_tool: "Extension", "Extension";
    open_address: "Ouvrir", "Open";
    trash_hint: "Les fichiers seront supprimés définitivement", "The files will be permanently deleted";
    stop_program: "Arrêter", "Stop";
    running: "en cours", "running";
    cancel_timer: "Annuler le minuteur", "Cancel the timer";
    timer_left: "Reste", "Time left";
    timer_done: "Minuteur :", "Timer:";
    run_command: "Exécuter dans une invite de commandes", "Run in a command prompt";
    connect_to: "Se connecter à", "Connect to";
    set_volume: "Régler le son à", "Set the volume to";
    volume_now: "Son actuel", "Current volume";
    web_shortcut: "Recherche web", "Web search";
    hints_app: "Entrée : ouvrir    Ctrl+Maj+Entrée : ouvrir en administrateur", "Enter: open    Ctrl+Shift+Enter: open as administrator";
    hints_window: "Entrée : y aller    Ctrl+Suppr : fermer la fenêtre", "Enter: switch to it    Ctrl+Delete: close the window";
    set_tools: "Extensions désactivées", "Disabled extensions";
    set_tools_help: "Identifiants séparés par des virgules, comme « emoji, kill ». Tapez « ? » dans la barre pour voir toutes les extensions.", "Identifiers separated by commas, such as “emoji, kill”. Type “?” in the bar to see all extensions.";
    set_tools_bad: "Extension inconnue :", "Unknown extension:";
    set_quiet: "Ignorer le raccourci quand une appli est en plein écran", "Ignore the shortcut while an app is full screen";
    tag_paste: "Coller", "Paste";
    just_now: "À l’instant", "Just now";
    minutes: "min", "min";
    hours: "h", "h";
    days: "j", "d";
    settings: "Réglages", "Settings";
    open_bar: "Ouvrir Volt", "Open Volt";
    quit: "Quitter", "Quit";
    set_hotkey: "Raccourci clavier", "Keyboard shortcut";
    set_hotkey_help: "Exemples : Alt+Space, Ctrl+Shift+K, Win+F2", "Examples: Alt+Space, Ctrl+Shift+K, Win+F2";
    set_hotkey_bad: "Raccourci non reconnu. Il faut Ctrl, Alt ou Win, plus une touche.", "Shortcut not recognized. Use Ctrl, Alt or Win plus one key.";
    set_theme: "Thème", "Theme";
    set_language: "Langue", "Language";
    choice_system: "Comme Windows", "Same as Windows";
    theme_light: "Clair", "Light";
    theme_dark: "Sombre", "Dark";
    set_startup: "Lancer Volt à l’ouverture de session", "Start Volt when I sign in";
    set_fast: "Indexation rapide NTFS (tous les utilisateurs de ce PC)", "Fast NTFS indexing (all users of this PC)";
    set_fast_help: "Installe un petit service Windows qui lit la liste des fichiers du disque. Windows demandera votre accord. Volt n’affiche que les noms auxquels vous avez accès.", "Installs a small Windows service that reads the list of files on the disk. Windows will ask for your approval. Volt only shows names you have access to.";
    set_engine: "Moteur de recherche web", "Web search engine";
    set_engine_help: "Adresse contenant {q} à la place de la recherche", "Address with {q} in place of the search";
    set_engine_bad: "L’adresse doit commencer par https:// et contenir {q} après le nom du site.", "The address must start with https:// and contain {q} after the site name.";
    set_shortcuts: "Raccourcis web", "Web shortcuts";
    set_shortcuts_help: "Un par ligne : mot-clé, nom, adresse avec {q}", "One per line: keyword, name, address with {q}";
    set_shortcuts_bad: "Raccourci web incorrect, ligne", "Invalid web shortcut, line";
    set_texts: "Raccourcis de texte", "Text shortcuts";
    set_texts_help: "Un par ligne : abréviation, texte. \\n va à la ligne, \\\\ écrit une barre. L’abréviation est remplacée dans toutes les applis, dès l’espace ou le signe qui la suit. Dans ce but, Volt lit les touches pressées, sans les enregistrer. N’y mettez pas de mot de passe : ces textes ne sont pas chiffrés.", "One per line: abbreviation, text. \\n starts a new line, \\\\ writes a backslash. The abbreviation is replaced in every app, as soon as a space or punctuation follows it. To do so, Volt reads the keys you press, without saving them. Do not put passwords here: these texts are not encrypted.";
    set_texts_bad: "Raccourci de texte incorrect, ligne", "Invalid text shortcut, line";
    set_clipboard: "Garder un historique du presse-papiers", "Keep a clipboard history";
    set_clipboard_help: "Textes seulement, 30 jours au plus, chiffrés pour votre compte Windows. Tapez « pp » dans la barre pour les retrouver. Ce qui ressemble à un mot de passe n’est pas retenu, mais un mot de passe fait de mots ordinaires, ou au milieu d’un long texte, peut l’être. Désactiver efface tout.", "Text only, 30 days at most, encrypted for your Windows account. Type “cb” in the bar to find it. Anything that looks like a password is not kept, but a password made of ordinary words, or inside a long text, may be. Turning this off deletes everything.";
    set_images: "Lire aussi le texte des images et captures d’écran", "Also read text in images and screenshots";
    set_images_help: "Dans les dossiers ci-dessus. Tout se passe sur cet ordinateur, après les autres documents. Un mot de passe visible sur une capture sera indexé.", "In the folders above. Everything happens on this computer, after the other documents. A password visible in a screenshot will be indexed.";
    set_folders: "Dossiers dont le contenu est indexé", "Folders whose contents are indexed";
    set_folders_help: "Les clés, fichiers .env, coffres de mots de passe et profils de navigateur sont exclus. Un mot de passe écrit dans un document ordinaire sera indexé.", "Keys, .env files, password vaults and browser profiles are excluded. A password written in an ordinary document will be indexed.";
    unprotected: "Contenu non indexé : ce disque ne permet pas de réserver l’index à votre compte. Placez Volt sur un disque NTFS.", "Contents not indexed: this disk cannot keep the index private to your account. Put Volt on an NTFS disk.";
    settings_dropped: "Certains réglages étaient illisibles et ont repris leur valeur d’origine. L’ancien fichier est gardé : settings.invalid.toml", "Some settings could not be read and were reset. The old file is kept: settings.invalid.toml";
    service_outdated: "Le service d’indexation NTFS date d’une autre version de Volt. Pour le mettre à jour, ouvrez les réglages et enregistrez.", "The NTFS indexing service comes from another version of Volt. To update it, open the settings and save.";
    still_running: "Volt est toujours ouvert. Quittez-le depuis son icône près de l’horloge.", "Volt is still open. Quit it from its icon near the clock.";
    service_kept: "Le service d’indexation NTFS n’a pas été retiré. Relancez la désinstallation et acceptez la demande de Windows. Détail :", "The NTFS indexing service was not removed. Uninstall again and accept the Windows prompt. Details:";
    add_folder: "Ajouter un dossier…", "Add folder…";
    remove_folder: "Retirer", "Remove";
    save: "Enregistrer", "Save";
    cancel: "Annuler", "Cancel";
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
