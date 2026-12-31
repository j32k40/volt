# Décisions

Choix réversibles, tranchés sans demander, avec leur raison.

| N° | Décision | Raison |
| --- | --- | --- |
| 1 | Deux crates de plus que SPEC.md : `extract` et `service`, chacune avec son exécutable. | SPEC.md exige des processus séparés ; un binaire distinct embarque le moins de code possible côté exposé ou privilégié. |
| 2 | Slint avec le moteur de rendu logiciel. | Pas de pilote graphique à charger : démarrage plus rapide et moins de mémoire pour une petite fenêtre. À confirmer par la mesure sur Windows. |
| 3 | tantivy sans `zstd` (compression `lz4`). | Aucune dépendance en C, donc surface d'attaque et compilation plus simples. |
| 4 | Index des noms : textes repliés (minuscules, sans accents) dans un bloc contigu, parcouru en parallèle. | Sur 1 million de noms, un parcours linéaire vectorisé évite la mémoire d'un index inversé. À confirmer par le benchmark. |
| 5 | Outils de compilation installés dans `~/.local/opt` depuis les paquets Debian signés. | Pas de droits administrateur sur la machine de développement. |
| 6 | Plan exécuté directement, sans relecture préalable. | L'utilisateur a demandé d'enchaîner les étapes sans attendre son accord. |
| 7 | Extracteur dans un AppContainer sans capacité, plutôt qu'un jeton restreint. | Plus étroit : coupe aussi le réseau et l'accès aux fichiers de l'utilisateur, avec moins de code. |
| 8 | Un processus d'extraction par document. | Un document piégé ne peut ni lire ni fausser le suivant. Le coût du lancement est acceptable en arrière-plan. |
| 9 | Moteur web par défaut : DuckDuckGo. | Il en faut un ; celui-ci ne suit pas les recherches. Modifiable dans les réglages. |
| 10 | Service copié dans `Program Files` à son installation. | Un service SYSTEM lancé depuis un dossier modifiable par l'utilisateur serait une élévation de privilèges. |
| 11 | L'état du service NTFS est demandé à Windows, pas enregistré dans les réglages. | Une seule source de vérité : le réglage ne peut pas mentir. |
| 12 | Avec le service, `System32` et `SysWOW64` sont aussi parcourus normalement. | NTFS ne donne ici qu'un nom par fichier. Ces dossiers contiennent surtout des liens physiques vers `WinSxS`, dont le bon nom manquerait. |
| 13 | Crate `sandbox-probe`, jamais livrée. | Programme volontairement hostile, pour vérifier que le bac à sable retient bien ce qu'il doit retenir. |
| 14 | Réglages ouverts par `Ctrl+K`. | `Ctrl+,` n'est pas accessible directement sur tous les claviers. |
| 15 | `cargo-xwin` remplacé par `cargo clippy --target x86_64-pc-windows-msvc`. | `cargo-xwin` télécharge le SDK de Microsoft, dont la licence doit être acceptée par l'utilisateur. La vérification de types suffit localement ; l'édition des liens se fait en CI. |
| 16 | Huit avis « non maintenu » acceptés un par un. | Aucune faille connue ni version de remplacement ; quatre ne concernent que Linux. Tout nouvel avis bloque la CI. |
| 17 | Installateur Inno Setup, sans signature de code. | Présent sur les machines de GitHub, installation par utilisateur. Un certificat de signature est payant. |
| 18 | Barre toujours présente, masquée par `DWMWA_CLOAK` quand elle est fermée. | Mesuré sur Windows : créer puis dessiner la fenêtre à chaque ouverture donne un p95 de 95 ms, au-delà des 50 ms demandées. |
| 19 | Le service NTFS donne des numéros de dossiers, jamais les noms du journal. | Le journal garde des noms d'une époque où l'utilisateur n'y avait peut-être pas accès. Relire les dossiers coûte un peu plus, mais ne révèle rien. |
| 20 | Service en démarrage automatique ordinaire, et non différé. | Différé, il arriverait environ deux minutes après l'ouverture de session, trop tard pour éviter une lecture complète. |
| 21 | Bibliothèque C incluse dans les programmes. | Évite de chercher `VCRUNTIME140.dll` à côté d'eux, et d'exiger son installation. |
| 22 | Icône générique pour les raccourcis, `.ico` et dossiers. | La leur peut désigner un serveur : l'afficher s'y connecterait. |
| 23 | Pas de contenu indexé sur un disque sans droits d'accès. | SPEC.md exige un index lisible par l'utilisateur seul. |
| 24 | Huit lectures de dossiers à la fois, en priorité processeur réduite. | Mesuré sur quatre machines Windows au disque froid, 1,49 M de noms : 407 s avec 2 fils, 405 s avec 8, 471 s avec 16, 317 s avec 32. Le disque limite, pas Volt. Le profil, lu en premier, passe de 15,7 s à 4,8 s avec 8. |
| 25 | Une réponse complétée moins de 150 ms après son affichage garde la première ligne choisie. | Sinon, Entrée ouvrirait la recherche web alors qu'un document vient de s'afficher au-dessus. |
| 26 | Première version publiée : 1.0.1. L'étiquette `v1.0.0` reste en place, sans fichiers. | Des défauts graves ont été trouvés avant la mise en ligne. Une étiquette déjà poussée ne se déplace pas. |
| 27 | L'essai du débordement retient le lecteur jusqu'à la fin des écritures. | Il comptait sur une machine rapide : à 2 000 fichiers par seconde, rien ne débordait et il échouait sans défaut dans Volt. La vérification est la même. |
| 28 | La confirmation d'un arrêt ne compte qu'après 600 ms, et jamais sur une touche maintenue. | Un double-clic ou une répétition du clavier ne sont pas une réponse. |
| 29 | Relecture des disques dans l'index en service. Ce qui n'a pas été revu n'est retiré qu'à la fin. | Les noms lus sont trouvés aussitôt, et la mémoire ne contient jamais deux index. Les changements reçus entre-temps sont appliqués de nouveau à la fin. |
| 30 | Au plus 2 000 mots essayés pour un début de mot, par partie de l'index de contenu. | « mot » passait de 3 à plus de 50 ms quand 50 000 mots commencent ainsi. Un document peut manquer jusqu'à la lettre suivante. |
| 31 | Avec le service NTFS, tout est relu une heure après le lancement. | Le journal ne dit pas qu'un dossier est devenu interdit : ses noms resteraient visibles. |
| 32 | Les parties de l'index de contenu sont fusionnées après un retrait. | Sinon, le texte d'un document supprimé reste dans les fichiers de l'index. |
| 33 | Faute de frappe acceptée : une seule, sur un mot d'au moins quatre lettres. Synonymes des commandes : par leur début seulement. | Au-delà, les résultats sans rapport passent devant les bons. |
| 34 | Historique du presse-papiers désactivé au départ. | Il retient des textes privés : c'est à l'utilisateur de le décider. Taper « presse-papiers » dans la barre mène au réglage. |
| 35 | Chiffrement par DPAPI plutôt qu'avec une crate de chiffrement. | Windows garde la clé, liée au compte : rien à stocker ni à inventer. |
| 36 | Tout texte qui ressemble à un secret est écarté, même au risque d'oublier un texte ordinaire. | Oublier une copie est sans gravité ; retenir un mot de passe ne l'est pas. |
| 37 | Frappe suivie par « raw input », et non par un crochet clavier (`WH_KEYBOARD_LL`). | Un crochet passe avant toutes les applis : lent ou bloqué, il ralentirait toute la frappe. Ici, Volt ne reçoit qu'une copie. |
| 38 | Une abréviation est remplacée à l'espace ou au signe qui la termine, jamais après Entrée ou Tab. | Remplacer en plein mot surprendrait ; après Entrée, le message est déjà parti. |
| 39 | Le texte d'une abréviation est saisi au clavier, sans passer par le presse-papiers. | Le presse-papiers de l'utilisateur reste intact. |
| 40 | Un remplacement attend le relâchement de Maj, Ctrl et Alt, et réécrit ce qui a été tapé entre-temps. | Avec AltGr tenue, Retour arrière effacerait un mot entier. Relâcher ces touches à la place de l'utilisateur risquerait d'en laisser une bloquée. |
| 41 | L'historique est écrit sur le fil de travail, à chaque copie. | Un autre fil pourrait perdre un « oublier » demandé juste avant la fermeture. On ne cherche pas dans Volt pendant qu'on copie. |
| 42 | Texte des images lu par le moteur OCR de Windows (`Windows.Media.Ocr`). | Local, déjà installé, langues de l'utilisateur, rien à livrer. Un moteur embarqué ajouterait des dizaines de Mo de modèles. Contrepartie : une langue sans module OCR n'est pas lue. |
| 43 | Images lues après tous les autres documents, par défaut dans les dossiers choisis. | Une image demande environ une seconde. Aucun dossier n'est choisi au départ, et un réglage suffit pour s'en passer. |
| 44 | La commande « ocr » lit l'image copiée plutôt que de capturer l'écran elle-même. | Windows sait déjà capturer une zone (`Windows+Maj+S`) : Volt n'a pas à lire l'écran. |
| 45 | Extensions intégrées à Volt, appelées par un mot-clé, et non un magasin d'extensions. | Chacune est relue, traduite et sans réseau. Un magasin ferait exécuter du code inconnu avec les droits de l'utilisateur. |
| 46 | « > commande » donne à `cmd.exe` ce que l'utilisateur a tapé, et rien d'autre. | C'est la seule ligne de commande libre de Volt. Aucun nom de fichier, favori ou texte copié ne peut y entrer. |
| 47 | Mots de passe tirés du hasard de Windows, et copiés avec les marques qui les écartent des historiques. | Windows, Volt et les autres gestionnaires respectent ces marques. |
| 48 | Une commande au nom long n'est trouvée que par des débuts de mots. | Des lettres éparses se trouvent toujours dans « Turn off the screen », qui passait devant « notes.txt ». |
| 49 | Les favoris des navigateurs sont lus dès une recherche de trois lettres, au plus une fois par minute, et jamais enregistrés par Volt. | L'extension « bookmarks » se désactive dans les réglages. |
| 50 | Recherche par le sens seulement quand l'utilisateur la demande, jamais à chaque frappe. | Le modèle occupe de la mémoire et du processeur : rien n'est chargé tant qu'on ne s'en sert pas. |
| 51 | Une appli ou un fichier qui porte le nom tapé passe avant une recherche web, une adresse ou une extension, sauf si la saisie est un mot-clé seul ou commence par un signe. | La relecture a montré que « docker desktop » ouvrait un site au lieu de l'appli. |
| 52 | Un minuteur montre la barre sans prendre le clavier. | Ce que l'utilisateur tape ailleurs ne doit pas arriver dans Volt. |
