# Volt

Lanceur open source pour Windows 10 et 11 (x64), écrit en Rust. Une barre unique
pour ouvrir des applis, trouver des fichiers et chercher sur le web.

![La barre de Volt](docs/images/barre.png)

- **Applis** du menu Démarrer et du Store, même avec une faute de frappe.
- **Fichiers** par leur nom, sur tous les disques locaux, à jour en temps réel.
- **Contenu** des textes, du code, des PDF, docx, pptx et xlsx, et texte des images et captures d'écran, dans les dossiers
  que vous choisissez.
- **Texte d'une capture** : `Windows+Maj+S`, puis `ocr` dans la barre copie le texte de
  l'image. Tout se passe sur votre ordinateur.
- **Web** : votre moteur, et des raccourcis comme `yt chat` pour YouTube.
- **Presse-papiers** : ce que vous avez copié, chiffré, si vous activez l'historique.
- **Raccourcis de texte** : `cdt` devient « Cordialement » dans toutes les applis.
- **Calculs, unités et commandes** : `12*7,5`, `10 km en miles`, `verrouiller`.
- **Une trentaine d'extensions** : fenêtres ouvertes, favoris, emojis, couleurs, dates,
  minuteurs, réglages de Windows… Tapez `?` pour les voir toutes.
- **Recherche par le sens**, en option : `sens facture du garage` trouve un document qui parle
  de réparation automobile. Tout se passe sur votre ordinateur.

Aucune télémétrie, aucune connexion réseau par l'appli. Interface en français et en
anglais.

## Installer

Depuis la [dernière version](https://github.com/j32k40/volt/releases/latest) :

- **`volt-…-setup.exe`** installe Volt pour votre compte, sans droits
  d'administrateur ;
- **`volt-…-portable.zip`** se décompresse où vous voulez et garde ses données dans
  son dossier.

Les programmes ne sont pas signés : Windows peut afficher un avertissement.
Vérifiez l'empreinte SHA-256 publiée avec la version.

## Utiliser

`Alt+Espace` ouvre la barre. Si une autre appli utilise déjà ce raccourci, Volt le
signale et vous pouvez en choisir un autre.

| Touche | Effet |
| --- | --- |
| `Entrée` | ouvrir |
| `Ctrl+Entrée` | afficher dans l'Explorateur |
| `Ctrl+Maj+C` | copier le chemin, ou le texte de l'historique |
| `Ctrl+Suppr` | retirer un texte de l'historique, ou fermer une fenêtre trouvée |
| `Ctrl+Maj+Entrée` | ouvrir en administrateur |
| `↑`, barre vide | rappeler la dernière saisie |
| `Ctrl+K` | réglages |
| `Échap` | fermer |

L'arrêt, le redémarrage et la fermeture de session demandent une confirmation.

### Presse-papiers et raccourcis de texte

Tous deux se règlent par `Ctrl+K` et sont désactivés au départ.

- **Historique** : tapez `pp`, puis un mot du texte cherché. `Entrée` le colle dans
  l'appli précédente. Ce qui ressemble à un mot de passe n'est pas retenu.
- **Raccourcis** : une ligne par abréviation, comme `cdt, Cordialement,\nZoé`. Elle est
  remplacée dès l'espace ou le signe qui la suit.

### Recherche par le sens

1. Installez Volt, puis `volt-…-sense-setup.exe`. Pour la version portable, décompressez
   `volt-…-sense-portable.zip` à côté de `volt.exe`.
2. Dans les réglages, choisissez des dossiers et cochez la recherche par le sens. Volt prépare
   les documents en arrière-plan, sur secteur, ce qui peut prendre des heures.
3. Tapez `sens` suivi d'une idée.

### Indexation rapide NTFS

Par défaut, Volt parcourt vos disques sans droits particuliers. Une option des
réglages installe un petit service Windows, en lecture seule, qui lit directement la
liste des fichiers du disque. Volt ne montre jamais un nom auquel votre compte n'a
pas accès.

## Désinstaller

Par les réglages de Windows. L'index, les réglages et le service sont supprimés.

Version portable : lancez `volt.exe --uninstall`, puis supprimez le dossier.

## En savoir plus

- [Sécurité](SECURITY.md) et [modèle de menace](docs/THREAT_MODEL.md)
- [Architecture](docs/ARCHITECTURE.md) et [compilation](docs/BUILD.md)
- [Mesures et état du projet](docs/PROGRESS.md), [feuille de route](docs/ROADMAP.md)

## Licence

[GPL-3.0](LICENSE). Les licences des composants tiers sont livrées avec le programme.
