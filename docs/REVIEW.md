# Relecture indépendante de la v1.0

Trois agents qui n'ont pas écrit le code l'ont lu (commit 7ae901c). Un constat n'est
corrigé qu'après vérification dans le code. États : à vérifier, corrigé, écarté
(avec la raison), reporté (avec la version).

## Sécurité : aucun constat critique ou haut

| N° | Gravité | Constat | Correction proposée | État |
| --- | --- | --- | --- | --- |
| S1 | moyenne | `pipe.rs` `connect` : sans `SECURITY_CONTEXT_TRACKING`, un faux serveur ayant SeImpersonate obtient l'identité du client dès l'ouverture, avant le contrôle du PID | ajouter ce drapeau ; ne pas ouvrir le tube si `running_pid()` est vide ; test avec un faux serveur | corrigé, essai avec un faux serveur |
| S2 | moyenne | `service.rs` `install` : l'exe élevé vient d'un dossier modifiable. DLL plantée (`VCRUNTIME140.dll`), et échange du fichier après l'accord UAC | CRT statique et `/DEPENDENTLOADFLAG:0x800` ; ouvrir sa propre image sans partage d'écriture dès le départ et copier depuis cet identifiant ; corriger T3 | corrigé ; l'échange du fichier avant l'accord reste une limite acceptée (T3) |
| S3 | moyenne | `answer.rs` `changes` : le journal donne des noms passés, filtrés avec les droits actuels, depuis une position choisie par le client | ne renvoyer que les dossiers à relire ; le client les relit avec ses droits | corrigé |
| S4 | moyenne | `icon.rs` : l'icône propre d'un `.lnk`, `.url` ou dossier peut pointer vers `\\serveur` et provoquer une connexion SMB sans action de l'utilisateur | icône générique par extension (`SHGFI_USEFILEATTRIBUTES`) pour ces types | corrigé |
| S5 | basse | `is_listable` ouvre `C:` sous l'identité du client, qui peut redéfinir cette lettre | vérifier les dossiers parents par numéro de fichier | corrigé |
| S6 | basse | service : MFT entière en mémoire par client, délai par opération et non par connexion, journal lu en entier avant `MAX_CHANGES` | une énumération à la fois, plafonds, délai total | corrigé |
| S7 | basse | refuser l'UAC à la désinstallation laisse le service orphelin | `--uninstall` dans `InitializeUninstall`, et arrêt si le code n'est pas 0 | corrigé, refus non essayé en CI |
| S8 | basse | installation du service interrompue : service sans restrictions | créer désactivé, activer en dernier, supprimer sur erreur, reconfigurer s'il existe | corrigé |
| S9 | basse | `rules.rs` : `wg0.conf`, exports de mots de passe `.csv` et `.json`, clés SSH2 et PuTTY indexés | reconnaître ces formes et ces noms | corrigé |
| S10 | basse | `storage.rs` : échec de `make_private` ignoré (clé FAT) | pas de contenu indexé sans protection ; corriger SECURITY.md | corrigé |
| S11 | basse | publication depuis un cache CI modifiable | pas de cache sur une étiquette | corrigé |
| S12 | info | `sandbox.rs` dit « aucun dossier » : l'AppContainer a le sien, inscriptible | corriger le texte | corrigé |
| S13 | info | `drives.rs` : si la création du fil échoue, le tampon est libéré pendant une lecture | annuler la lecture d'abord | corrigé |

## Performance

| N° | Gravité | Constat | Correction proposée | État |
| --- | --- | --- | --- | --- |
| P1 | haute | barre montrée avant d'être dessinée | la garder affichée mais masquée par DWM (`DWMWA_CLOAK`), dessinée vide | corrigé : p95 de 49 ms, contre 95 ms avant |
| P2 | haute | `worker.rs` : `apps::list()` bloque la première frappe si la liste a plus de 60 s | fil séparé | corrigé |
| P3 | haute | `lib.rs` `shrink`, `load` : le premier ajout double la capacité des `Vec` | croissance par huitièmes | corrigé |
| P4 | haute | e2e : latence mesurée pendant l'indexation ; rang 38 sur 40 pris pour le p95 | deux mesures, pendant et après l'indexation | corrigé |
| P5 | haute | toute écriture dans un dossier choisi relance une synchronisation complète ; boucle si les données de Volt s'y trouvent ; `settle` sans borne | filtrer les chemins, exclure Volt, ne valider que les changements, borner | corrigé |
| P6 | haute | relecture après débordement : deux index en mémoire, relectures en chaîne | vider la file avant de relire, tampon plus grand | corrigé |
| P7 | moyenne | tantivy se réveille toutes les 500 ms | `ReloadPolicy::Manual`, petit cache | corrigé |
| P8 | moyenne | un seul fil pour noms, contenu et icônes ; icônes en cache renvoyées | second fil, envoyer les seules icônes absentes | corrigé |
| P9 | moyenne | préfixe de deux lettres (« rapport mo ») ; extrait lent sur un long texte | préfixe à partir de trois lettres, repli sans allocation | corrigé |
| P10 | moyenne | dossier supprimé : enfants gardés en mémoire ; `$RECYCLE.BIN` réindexé par les ajouts | compter les entrées mortes, filtrer les dossiers système | corrigé |
| P11 | moyenne | service : trois copies de la liste, 300 à 450 Mo estimés | un seul tampon, envoi par lots | corrigé |
| P12 | moyenne | bancs : `NameIndex::search` seul ; `measure.ps1` compte 2,4 M de noms et n'ouvre pas la barre | mesurer de la frappe à l'affichage, viser 1 M | corrigé |

## Concurrence et fuites

| N° | Gravité | Constat | Correction proposée | État |
| --- | --- | --- | --- | --- |
| C1 | haute | `names.rs`, `content.rs` : disques et surveillants créés une seule fois ; après `Lost`, ou pour un disque branché ensuite, plus aucun suivi | suivre l'arrivée et le départ des volumes ; après `Lost`, retenter avant d'effacer | corrigé, essai avec un disque virtuel |
| C2 | haute | `content.rs` : un changement reçu pendant `sync` est rangé dans `news`, puis `settle` attend un autre message | relancer `sync` si `news` contient `Changed` | corrigé |
| C3 | haute | `scan.rs` : renommer un dossier perd les fichiers pas encore indexés | pour un dossier, retirer puis relire la branche | corrigé |
| C4 | haute | `names.rs` : chaque débordement en file provoque sa relecture complète (rejoint P6) | vider la file avant de relire, garder les `Lost` | corrigé |
| C5 | moyenne | `bar.rs` : Entrée agit sur une liste périmée ; la sélection glisse quand les passages arrivent ; confirmation effacée mais toujours active | lier les lignes à leur requête, différer Entrée, retrouver la ligne par son action | corrigé |
| C6 | moyenne | `worker.rs` : un appel lent au shell bloque les recherches (rejoint P2, P8) | second fil, mémoriser les échecs d'icône | corrigé |
| C7 | moyenne | service en démarrage différé, Volt n'attend pas ; activer l'option n'agit qu'au lancement suivant | attendre le service avec une limite ; relire après l'installation | corrigé |
| C8 | moyenne | dossier de profil choisi : indexation sans fin ou bloquée (rejoint P5) | voir P5 | corrigé |
| C9 | moyenne | `drives.rs` : un disque externe ne peut plus être éjecté | fermer la surveillance sur `DBT_DEVICEQUERYREMOVE` | corrigé, éjection à essayer à la main |
| C10 | moyenne | fichiers mis à la corbeille à nouveau trouvables (rejoint P10) | filtrer les dossiers système dans `prepare` | corrigé |
| C11 | moyenne | `sandbox.rs` : délai dépassé sur une machine chargée, document classé illisible pour de bon | limiter le temps processeur ; délai réel : à réessayer | corrigé |
| C12 | basse | `bar.rs` : cycle `Rc` avec l'icône de notification, qui reste après la fermeture | `Rc::downgrade` | corrigé |
| C13 | basse | deux demandes UAC possibles ; bloc mémoire perdu si le presse-papiers est occupé ; second lancement perdu pendant la fermeture | corriger chaque cas | corrigé, sauf le second lancement pendant la fermeture : fenêtre de quelques millisecondes, il suffit de relancer |

## Trouvés ensuite par les essais sous Windows

| Constat | État |
| --- | --- |
| Le service donnait le numéro d'un dossier ouvert à tous mais rangé dans un dossier interdit | corrigé : toute la chaîne des parents est vérifiée |
| Un document trouvé juste après la première réponse laissait la recherche web choisie | corrigé |
| Un disque retiré sans éjection laissait sa surveillance bloquée | corrigé |
| Un dossier choisi sous `AppData` n'était pas suivi en direct | corrigé |

# Seconde relecture, sur la v1.0.0

Trois relecteurs indépendants, qui n'ont pas écrit le code. Aucune élévation de
privilèges, évasion du bac à sable ni interblocage trouvés.

| N° | Gravité | Constat | État |
| --- | --- | --- | --- |
| F1 | haute | touche Entrée maintenue ou double-clic : l'arrêt est confirmé sans réponse | corrigé (1.0.1) |
| F2 | haute | après un défilement, la première ligne est choisie mais hors de l'écran | corrigé (1.0.1) |
| F3 | haute | disque retiré pendant l'indexation : ses documents sont effacés de l'index | corrigé (1.0.1) |
| F4 | haute | « gb », « mb » lus comme des bits | corrigé (1.0.1) |
| F5 | moyenne | relectures complètes en boucle si une perte survient pendant une relecture | corrigé (1.1) |
| F6 | moyenne | l'arrivée de la liste d'applis efface les passages affichés | corrigé (1.1) |
| F7 | moyenne | un clic dans la marge de la barre rend le clavier muet ; Maj+Tab descend | corrigé (1.1) |
| F8 | moyenne | `D:\Notes` couvre `D:\Notes2` | corrigé (1.0.1) |
| F9 | moyenne | `volumes.rs` : numéro Windows réutilisé, éjection de nouveau refusée | corrigé (1.1) |
| F10 | moyenne | Volt figé pendant le choix d'un dossier | corrigé (1.1) |
| F11 | moyenne | disque plein : la barre revient devant l'appli lancée | corrigé (1.1) |
| F12 | basse | calculatrice : `1,000`, `1 000`, dates, restes infimes | corrigé (1.1) |
| F13 | basse | à forte échelle, le bas de la barre sort de l'écran | corrigé (1.1) |
| F14 | basse | réglages abîmés perdus en silence ; démarrage automatique mal affiché ; double UAC | corrigé (1.1) |
| F15 | basse | fautes de frappe : seule une lettre oubliée est acceptée ; synonymes des commandes | corrigé (1.1) |
| T1 | moyenne | `rules.rs` : `Mots de passe.docx`, `mdp.txt`, `client_secret.json`… indexés | corrigé (1.1) |
| T2 | moyenne | service resté à une ancienne version si l'UAC est refusé, ou en portable | corrigé (1.1) |
| T3 | basse | noms et contenus encore visibles après un retrait d'accès | corrigé (1.1) |
| T4 | basse | nom à rallonge d'espaces : un `.exe` peut passer pour un PDF | corrigé (1.1) |
| T5 | basse | texte d'un fichier supprimé encore présent dans les fichiers de l'index | corrigé (1.1) |
| T6 | basse | service : le nom du canal est libre un instant si les quatre instances se ferment | corrigé (1.1) |
| T7 | basse | installation du service : le fichier rouvert peut différer de celui autorisé | accepté : un échange avant l'accord est déjà possible ; modèle de menace précisé |
| T8 | basse | icône d'un raccourci sur un serveur, ou d'un `.exe` OneDrive en ligne seulement | corrigé pour OneDrive ; menu Démarrer : comme Windows, modèle de menace précisé |
| T9 | info | `LoadLibrary` sans chemin non couvert par `/DEPENDENTLOADFLAG` | corrigé (1.1) |
| T10 | info | limite de 256 Mo décompressés : Office seulement, pas PDF | modèle de menace précisé |
| T11 | info | empreintes publiées au même endroit que les fichiers | accepté : une attestation publierait l'identité du dépôt dans un registre permanent |

# Relecture des performances, sur la v1.0.0

Un relecteur indépendant, avec prototypes et mesures sous Linux. « Avant → après » : mesuré
de nouveau ici, sur le code retenu.

| N° | Constat | État |
| --- | --- | --- |
| P1 | relire les disques remplit un second index, invisible jusqu'à la fin | corrigé (1.1) : relecture dans l'index en service |
| P2 | contenu : un début commun à des milliers de mots (« mot ») | corrigé (1.1) : p95 61 à 64 → 4 à 6 ms |
| P3 | première lettre tapée, cachée par la moyenne du banc | corrigé (1.1) : p95 10 à 13 → 6 à 8 ms ; mesurée à part |
| P4 | contenu enregistré tous les 200 documents | corrigé (1.1) : après 1 s, puis de plus en plus rarement |
| P5 | 72 octets par nom, dont 30 évitables | reporté : objectif tenu, et le format du fichier changerait |
| P6 | lire l'écran pour mesurer peut ajouter une image à la mesure | confirmé (1.1) : une lecture prend 15 ms, écran immobile. Mesure d'origine gardée pour comparer les versions, autres mesures ajoutées à part |
| P7 | un seul fichier créé agrandit l'index d'un huitième | corrigé (1.1) : 7,7 → 1,9 Mo pour un million de noms |
| P8 | effacer une arborescence parcourt l'index une fois par dossier | corrigé (1.1) : une fois par lot |
| P9 | contenu : chaque fichier est ouvert pour lire sa date | écarté : la date du listage peut être en retard, un document modifié serait manqué |
| P10 | lignes de résultats recréées à chaque réponse | écarté : environ 1 ms, pour plus de code |
| P11 | position redonnée à chaque ouverture | corrigé (1.1) |

## Relecture finale de la v1.1

Un autre relecteur indépendant, sur tout ce qui change depuis la 1.0.1. Aucun constat
critique. Tous les constats sont corrigés.

| N° | Gravité | Constat | Correction |
| --- | --- | --- | --- |
| F1 | haute | avec le service NTFS, des changements perdus n'étaient rattrapés qu'au bout d'une heure | la relecture de contrôle et celle après une perte ont chacune leur heure |
| F2 | moyenne | « paie » donnait Paint avant `paie.pdf` | une faute de frappe passe après un fichier qui contient bien le mot |
| F3 | moyenne | texte supprimé parfois encore sur le disque, si tantivy regroupait ses fichiers au même moment | l'effacement attend la fin de ces regroupements, et est retenté après un échec ; essai ajouté |
| F4 | basse | calculatrice : `1234567890123456 - 1234567890123455` donnait 0 | corrigé |
| F5 | basse | calculatrice : `1500/10/2` pris pour une date | seules les dates plausibles sont écartées |
| F6 | basse | noms fantômes si un dossier est remplacé pendant une relecture | l'état du disque aux deux endroits est relu ; essai ajouté |
| F7 | basse | un disque dont le suivi s'arrête pendant une relecture était oublié | ses noms sont gardés, et il est relu au lancement suivant |
| F8 | basse | installer le service pendant la première lecture retardait son usage | corrigé |
| F9 | basse | un client local pouvait occuper le service au-delà de la limite de temps | limite revue à chaque lecture |
| F10 | basse | démarrage avec Windows affiché actif alors que Windows l'avait désactivé | corrigé, essai ajouté |

F1, F7, F8 et F9 sont corrigés par relecture du code, sans essai dédié.

# Relecture de la v1.2, avant tout essai sous Windows

Un relecteur indépendant. Aucun constat critique.

| N° | Gravité | Constat | État |
| --- | --- | --- | --- |
| V1 | haute | historique : secrets courants retenus (`soleil2024`, clé BitLocker, « mot de passe » suivi d'un saut de ligne…) | corrigé : règles réécrites, exemples du relecteur ajoutés aux essais |
| V2 | haute | après un clic dans un autre champ, l'abréviation est manquée ou coupée | corrigé, essai avec un clic |
| V3 | moyenne | remplacement pendant que Maj ou AltGr est tenue : un mot entier peut être effacé | corrigé : attend le relâchement |
| V4 | moyenne | lettres tapées juste après l'abréviation effacées | corrigé : réécrites après le texte ; reste un instant très court, noté dans le modèle de menace |
| V5 | moyenne | Ctrl+Suppr maintenu efface plusieurs textes | corrigé |
| V6 | moyenne | échec de « oublier » passé sous silence | corrigé |
| V7 | moyenne | copie temporaire de l'historique jamais effacée | corrigé |
| V8 | moyenne | réglages abîmés : historique effacé | corrigé |
| V9 | moyenne | chemins Windows abîmés dans les raccourcis | `\t` n'est plus interprété ; l'aide dit d'écrire `\\` pour une barre. Deviner les chemins s'est révélé ambigu (trouvé par le fuzzing) |
| V10 | basse | limite de 30 jours non tenue sans nouvelle copie | corrigé : vérifiée à chaque ouverture |
| V11 | basse | « Beekeeper » pris pour un gestionnaire de mots de passe | corrigé |
| V12 | basse | `c++` impossible si `c+` existe ; accents composés jamais reconnus | corrigé |
| V13 | basse | historique écrit sur le fil de recherche | recherche accélérée ; écriture gardée (décision 41) |
| V14 | moyenne | pavé numérique peut-être lu comme des flèches | paré par la position des touches |
| V15 | moyenne | AltGr et verrouillage des majuscules en suivi de frappe | à vérifier sous Windows |
| V16 | basse | une appli bloquée fige la recherche quand on désactive l'historique | corrigé |

## Contrôle des corrections de la v1.2

Un autre relecteur indépendant. V1 et V8 étaient incomplets, V4 avait un effet de bord.

| N° | Gravité | Constat | État |
| --- | --- | --- | --- |
| W1 | haute | secrets annoncés encore retenus (« le mot de passe est Soleil2024 », `clientSecret`, colonne « Mot de passe »…) | corrigé, tous ses exemples sont dans les essais |
| W2 | basse | abréviation remplacée au milieu d'un mot, après une frappe très rapide | corrigé : Volt ignore ses propres frappes |
| W3 | basse | une longue ligne d'annonces fige la recherche 0,6 s | corrigé : seuls les caractères proches sont lus |
| W4 | basse | « oublier » demandé juste avant la fermeture peut être perdu | corrigé : la fermeture attend, 3 s au plus |
| W5 | basse | réglages abîmés : l'enregistrement suivant efface l'historique | corrigé : l'historique existant reste activé |
| W6 | basse | texte envoyé par un programme lu comme des chiffres | corrigé |

# Relecture de la v1.3, avant tout essai sous Windows

Le même relecteur que pour le contrôle de la v1.2. Aucun constat critique.

| N° | Gravité | Constat | État |
| --- | --- | --- | --- |
| X1 | moyenne | des milliers d'images bloquent l'indexation des documents pendant des heures | corrigé : elles laissent passer un document modifié après 30 s ; essai ajouté |
| X2 | moyenne | « ocr » peut remplacer une copie plus récente, et parle d'image sans texte quand le délai est dépassé | corrigé : rien n'est écrit si le presse-papiers a changé ; priorité normale, 20 s au plus |
| X3 | basse | sans langue de reconnaissance, toutes les images sont relues à chaque mise à jour | corrigé : nouvel essai au plus une fois par heure |
| X4 | basse | images désactivées : une image modifiée relance un parcours | corrigé |
| X5 | basse | « texte » propose d'abord la commande OCR | corrigé |
| X6 | basse | le texte d'une image marquée « ne pas retenir » pouvait entrer dans l'historique | corrigé : la marque est reportée |
| X7 | basse | image trop grande annoncée comme absente | corrigé : message propre |
| X8 | basse | en-tête d'image lu sans fuzzing | corrigé : cible `bitmap` |

# Relecture de la v1.4

Un relecteur indépendant. Aucun constat critique : ni injection exploitable, ni élévation, ni
fuite de mot de passe. L'essai Windows était vert avant cette relecture.

| N° | Gravité | Constat | État |
| --- | --- | --- | --- |
| Y1 | haute | « docker desktop », « paint.net », « documents »… ouvraient un site ou un réglage au lieu de l'appli ou du dossier | corrigé (décision 51), exemples du relecteur dans les essais |
| Y2 | moyenne | Entrée trop rapide après « ssh serveur » ou un chemin l'envoyait à un moteur de recherche | corrigé : ligne d'attente, et jamais de recherche web dans ces cas |
| Y3 | moyenne | recherche par le sens en retard de 0,3 s par lettre tapée | corrigé : seule la dernière saisie est traitée |
| Y4 | moyenne | désactiver la recherche par le sens pouvait ne rien effacer, sur batterie | corrigé : effacement immédiat, échec signalé |
| Y5 | moyenne | modèle gardé en mémoire pendant l'attente sur batterie | corrigé |
| Y6 | moyenne | un module compromis pouvait bloquer Volt ou remplir sa mémoire | corrigé : un fil à part, une réponse par question |
| Y7 | moyenne | vecteurs perdus si Windows refuse de renommer le fichier | corrigé : l'ancien reste en service ; refus non reproduit |
| Y8 | basse | favoris lus plus souvent qu'annoncé ; Steam impossible à désactiver | texte corrigé, extension `games` ajoutée |
| Y9 | basse | guillemets perdus dans « > commande » | corrigé |
| Y10 | basse | « Réinstallez le module » affiché à tort | corrigé |
| Y11 | basse | « Recherche par le sens… » sans fin sous trois lettres | corrigé |
| Y12 | basse | un minuteur prenait le clavier | corrigé (décision 52) |
| Y13 | basse | enregistrer les réglages pouvait attendre la fin d'une recherche | corrigé |
| Y14 | basse | un document qui fait échouer le module arrêtait la préparation | corrigé : trois essais, puis ignoré |
| Y15 | basse | documents écartés qui prenaient la place des bons | corrigé |
| Y16 | basse | `json` changeait les grands nombres | corrigé : recopiés tels quels |
| Y17 | basse | accès au disque sur le fil d'interface | corrigé |
| Y18 | basse | identifiants d'extension sensibles aux majuscules | corrigé |
| Y19 | basse | minuteur en retard après une mise en veille ; perdu à la fermeture | veille corrigée, non vérifiée ; la fermeture est annoncée |
| Y20 | basse | conception périmée | corrigé |

## Contrôle des corrections de la v1.4

Le même relecteur. Y1 et Y7 étaient incomplets ; ses autres constats viennent des corrections.

| N° | Gravité | Constat | État |
| --- | --- | --- | --- |
| Z1 | moyenne | « Aucun résultat » passait devant l'appli trouvée (« win rar ») | corrigé, exemples dans les essais |
| Z2 | moyenne | un minuteur pouvait passer inaperçu | corrigé : gardé jusqu'à ce que l'utilisateur ouvre la barre |
| Z3 | moyenne | une panne générale du module marquait tous les documents comme préparés | corrigé : le module est mis à l'épreuve avant d'accuser un document |
| Z4 | basse | « volume 1 », « réseau »… encore devant le fichier de ce nom | corrigé |
| Z5 | basse | fichier de vecteurs inutilisable si Windows refuse aussi de le rouvrir | corrigé : rouvert à la demande suivante |
| Z6 | basse | un JSON très imbriqué remplissait la mémoire | corrigé : 128 niveaux au plus |
| Z7 | basse | un minuteur annulé réveillait encore Volt | corrigé |
| Z8 | basse | barre vide sans explication, et saisie effacée par la flèche du haut | corrigé |
| Z9 | basse | affirmation trop large du modèle de menace | corrigée |
| Z10 | basse | « Recherche par le sens… » sans fin sur une clé en FAT | corrigé |
