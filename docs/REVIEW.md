# Relecture indépendante de la v1.0

Trois agents qui n'ont pas écrit le code l'ont lu (commit 7ae901c). Un constat n'est
corrigé qu'après vérification dans le code. États : à vérifier, corrigé, écarté
(avec la raison), reporté (avec la version).

## Sécurité : aucun constat critique ou haut

| N° | Gravité | Constat | Correction proposée | État |
| --- | --- | --- | --- | --- |
| S1 | moyenne | `pipe.rs` `connect` : sans `SECURITY_CONTEXT_TRACKING`, un faux serveur ayant SeImpersonate obtient l'identité du client dès l'ouverture, avant le contrôle du PID | ajouter ce drapeau ; ne pas ouvrir le tube si `running_pid()` est vide ; test avec un faux serveur | à vérifier |
| S2 | moyenne | `service.rs` `install` : l'exe élevé vient d'un dossier modifiable. DLL plantée (`VCRUNTIME140.dll`), et échange du fichier après l'accord UAC | CRT statique et `/DEPENDENTLOADFLAG:0x800` ; ouvrir sa propre image sans partage d'écriture dès le départ et copier depuis cet identifiant ; corriger T3 | à vérifier |
| S3 | moyenne | `answer.rs` `changes` : le journal donne des noms passés, filtrés avec les droits actuels, depuis une position choisie par le client | ne renvoyer que les dossiers à relire ; le client les relit avec ses droits | à vérifier |
| S4 | moyenne | `icon.rs` : l'icône propre d'un `.lnk`, `.url` ou dossier peut pointer vers `\\serveur` et provoquer une connexion SMB sans action de l'utilisateur | icône générique par extension (`SHGFI_USEFILEATTRIBUTES`) pour ces types | à vérifier |
| S5 | basse | `is_listable` ouvre `C:` sous l'identité du client, qui peut redéfinir cette lettre | vérifier les dossiers parents par numéro de fichier | à vérifier |
| S6 | basse | service : MFT entière en mémoire par client, délai par opération et non par connexion, journal lu en entier avant `MAX_CHANGES` | une énumération à la fois, plafonds, délai total | à vérifier |
| S7 | basse | refuser l'UAC à la désinstallation laisse le service orphelin | `--uninstall` dans `InitializeUninstall`, et arrêt si le code n'est pas 0 | à vérifier |
| S8 | basse | installation du service interrompue : service sans restrictions | créer désactivé, activer en dernier, supprimer sur erreur, reconfigurer s'il existe | à vérifier |
| S9 | basse | `rules.rs` : `wg0.conf`, exports de mots de passe `.csv` et `.json`, clés SSH2 et PuTTY indexés | reconnaître ces formes et ces noms | à vérifier |
| S10 | basse | `storage.rs` : échec de `make_private` ignoré (clé FAT) | pas de contenu indexé sans protection ; corriger SECURITY.md | à vérifier |
| S11 | basse | publication depuis un cache CI modifiable | pas de cache sur une étiquette | à vérifier |
| S12 | info | `sandbox.rs` dit « aucun dossier » : l'AppContainer a le sien, inscriptible | corriger le texte | à vérifier |
| S13 | info | `drives.rs` : si la création du fil échoue, le tampon est libéré pendant une lecture | annuler la lecture d'abord | à vérifier |

## Performance

| N° | Gravité | Constat | Correction proposée | État |
| --- | --- | --- | --- | --- |
| P1 | haute | barre montrée avant d'être dessinée | la garder affichée mais masquée par DWM (`DWMWA_CLOAK`), dessinée vide | à mesurer d'abord |
| P2 | haute | `worker.rs` : `apps::list()` bloque la première frappe si la liste a plus de 60 s | fil séparé | à vérifier |
| P3 | haute | `lib.rs` `shrink`, `load` : le premier ajout double la capacité des `Vec` | croissance par huitièmes | à vérifier |
| P4 | haute | e2e : latence mesurée pendant l'indexation ; rang 38 sur 40 pris pour le p95 | deux mesures, pendant et après l'indexation | à vérifier |
| P5 | haute | toute écriture dans un dossier choisi relance une synchronisation complète ; boucle si les données de Volt s'y trouvent ; `settle` sans borne | filtrer les chemins, exclure Volt, ne valider que les changements, borner | à vérifier |
| P6 | haute | relecture après débordement : deux index en mémoire, relectures en chaîne | vider la file avant de relire, tampon plus grand | à vérifier |
| P7 | moyenne | tantivy se réveille toutes les 500 ms | `ReloadPolicy::Manual`, petit cache | à vérifier |
| P8 | moyenne | un seul fil pour noms, contenu et icônes ; icônes en cache renvoyées | second fil, envoyer les seules icônes absentes | à vérifier |
| P9 | moyenne | préfixe de deux lettres (« rapport mo ») ; extrait lent sur un long texte | préfixe à partir de trois lettres, repli sans allocation | à vérifier |
| P10 | moyenne | dossier supprimé : enfants gardés en mémoire ; `$RECYCLE.BIN` réindexé par les ajouts | compter les entrées mortes, filtrer les dossiers système | à vérifier |
| P11 | moyenne | service : trois copies de la liste, 300 à 450 Mo estimés | un seul tampon, envoi par lots | à vérifier |
| P12 | moyenne | bancs : `NameIndex::search` seul ; `measure.ps1` compte 2,4 M de noms et n'ouvre pas la barre | mesurer de la frappe à l'affichage, viser 1 M | à vérifier |

## Concurrence et fuites

| N° | Gravité | Constat | Correction proposée | État |
| --- | --- | --- | --- | --- |
| C1 | haute | `names.rs`, `content.rs` : disques et surveillants créés une seule fois ; après `Lost`, ou pour un disque branché ensuite, plus aucun suivi | suivre l'arrivée et le départ des volumes ; après `Lost`, retenter avant d'effacer | à vérifier |
| C2 | haute | `content.rs` : un changement reçu pendant `sync` est rangé dans `news`, puis `settle` attend un autre message | relancer `sync` si `news` contient `Changed` | à vérifier |
| C3 | haute | `scan.rs` : renommer un dossier perd les fichiers pas encore indexés | pour un dossier, retirer puis relire la branche | à vérifier |
| C4 | haute | `names.rs` : chaque débordement en file provoque sa relecture complète (rejoint P6) | vider la file avant de relire, garder les `Lost` | à vérifier |
| C5 | moyenne | `bar.rs` : Entrée agit sur une liste périmée ; la sélection glisse quand les passages arrivent ; confirmation effacée mais toujours active | lier les lignes à leur requête, différer Entrée, retrouver la ligne par son action | à vérifier |
| C6 | moyenne | `worker.rs` : un appel lent au shell bloque les recherches (rejoint P2, P8) | second fil, mémoriser les échecs d'icône | à vérifier |
| C7 | moyenne | service en démarrage différé, Volt n'attend pas ; activer l'option n'agit qu'au lancement suivant | attendre le service avec une limite ; relire après l'installation | à vérifier |
| C8 | moyenne | dossier de profil choisi : indexation sans fin ou bloquée (rejoint P5) | voir P5 | à vérifier |
| C9 | moyenne | `drives.rs` : un disque externe ne peut plus être éjecté | fermer la surveillance sur `DBT_DEVICEQUERYREMOVE` | à vérifier |
| C10 | moyenne | fichiers mis à la corbeille à nouveau trouvables (rejoint P10) | filtrer les dossiers système dans `prepare` | à vérifier |
| C11 | moyenne | `sandbox.rs` : délai dépassé sur une machine chargée, document classé illisible pour de bon | limiter le temps processeur ; délai réel : à réessayer | à vérifier |
| C12 | basse | `bar.rs` : cycle `Rc` avec l'icône de notification, qui reste après la fermeture | `Rc::downgrade` | à vérifier |
| C13 | basse | deux demandes UAC possibles ; bloc mémoire perdu si le presse-papiers est occupé ; second lancement perdu pendant la fermeture | corriger chaque cas | à vérifier |
