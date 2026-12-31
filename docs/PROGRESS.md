# Avancement

Reprendre ici après une interruption. Plan : [PLAN.md](PLAN.md), versions :
[ROADMAP.md](ROADMAP.md), choix : [DECISIONS.md](DECISIONS.md).

## État

| Version | État |
| --- | --- |
| [1.0.1](https://github.com/j32k40/volt/releases/tag/v1.0.1) | publiée le 31 décembre 2026 |
| [1.1.0](https://github.com/j32k40/volt/releases/tag/v1.1.0) | publiée le 31 décembre 2026 |
| [1.2.0](https://github.com/j32k40/volt/releases/tag/v1.2.0) | publiée le 31 décembre 2026 |
| [1.3.0](https://github.com/j32k40/volt/releases/tag/v1.3.0) | publiée le 31 décembre 2026 |
| [1.4.0](https://github.com/j32k40/volt/releases/tag/v1.4.0) | publiée le 31 décembre 2026 |

L'étiquette `v1.0.0` existe, sans fichiers (décision 26 dans [DECISIONS.md](DECISIONS.md)).

| Partie | Sous Windows (GitHub Actions) |
| --- | --- |
| Compilation, clippy, `cargo audit`, `cargo deny` | réussis |
| Raccourci global, saisie accentuée, confirmation avant redémarrage | réussis |
| Applis du menu Démarrer et icônes | réussis (175 applis) |
| Fichier créé ou renommé, trouvé dans la barre | réussi, en 1 s environ |
| Texte et docx trouvés par leur contenu | réussi, docx lu dans le bac à sable |
| Bac à sable : fichiers, réseau, processus, limites | réussi |
| Service NTFS : liste, journal, aucune fuite de nom, désinstallation | réussi |
| Disque branché puis retiré | réussi, avec un disque virtuel |
| Installateur, mise à jour, désinstallation, version portable | réussi |

## Risque connu : machines Windows figées

Pendant les essais d'installation, 7 machines de GitHub sur environ 300 se sont figées
entièrement : aucun redémarrage constaté, réseau jamais revenu. **Cause inconnue.** Le
31 décembre 2026, l'utilisateur a choisi de publier la 1.1, la 1.2 et la 1.3 malgré tout,
avec un avertissement sur chaque page.

| Essai (premier passage sur une machine neuve) | Machines figées |
| --- | --- |
| CI, étape d'installation | 2 sur environ 15 |
| Même parcours, en boucle ou répété | 4 sur 91 |
| Même parcours, la moitié sans service NTFS, étapes localisées | 1 sur 96, **sans service** |
| Même parcours, avec un court délai avant chaque étape | 0 sur 100 |
| Même lecture du disque par un autre programme, Volt fermé | 0 sur 80 |
| Même parcours, processeur noté avant l'essai | 0 sur 94, dont 15 EPYC 9V45 |

- Le gel le mieux localisé survient moins de 2 secondes environ après le début de la mise à
  jour, quand l'installateur demande à Volt de se fermer.
- D'autres projets perdent des machines entières de la même façon. GitHub a
  [reproduit un gel](https://github.com/actions/runner-images/issues/14938) sur une famille
  de matériel Azure ; Microsoft l'a relié au processeur
  [EPYC 9V45](https://github.com/microsoft/aspire/pull/23601), quand WSL démarre.
- Rien ne prouve que nos gels aient cette cause : le processeur des machines figées n'a pas
  été noté, et Volt ne lance pas WSL.
- Pistes restantes : arrêter dans l'ordre les fils de Volt à la fermeture ; obtenir une copie
  de la mémoire d'une machine figée.

Outils de l'enquête : branche `essai/gel`.

## Essai instable : copie dans le Bloc-notes

Vu une fois sur dix-sept environ, pendant la publication de la 1.2.0 : dans l'essai des
raccourcis de texte, `Ctrl+C` n'a rien copié en 0,3 s. Au même moment, le même code était vert
sur `main`, et la relance du seul groupe en échec l'a été aussi. Cause inconnue : lenteur de la
machine, ou presse-papiers tenu par une autre appli, peut-être Volt. L'essai de la v1.4 dira
laquelle s'il échoue de nouveau.

## Où reprendre

Toutes les versions de [ROADMAP.md](ROADMAP.md) sont publiées. Restent :

1. les essais manuels ci-dessous, sur un vrai PC ;
2. le risque de gel, toujours inexpliqué ;
3. l'essai instable du Bloc-notes, s'il se reproduit ;
4. idées non décidées : aperçu des fichiers, thèmes.

## Mesures

Version optimisée, machines `windows-latest` de GitHub (4 cœurs, 16 Go).

| Mesure | Processeur | p50 | p95 | Objectif (p95) |
| --- | --- | --- | --- | --- |
| raccourci → barre visible, pendant l'indexation | EPYC 9V74 | 33,5 ms | 49,2 ms | < 50 ms |
| idem | Xeon 8370C | 34,1 ms | 49,2 ms | < 50 ms |
| idem, version publiée | EPYC 7763 | 33,2 ms | 49,8 ms (max 64,9) | < 50 ms |
| raccourci → barre visible, au repos | EPYC 7763 | 33,3 ms | 49,3 ms (max 49,7) | < 50 ms |
| idem, version publiée | EPYC 7763 | 33,0 ms | 48,2 ms (max 58,9) | < 50 ms |
| frappe → résultats, 1 M de noms | EPYC 9V74 | 1,8 ms | 6,1 ms | < 10 ms |
| idem | Xeon 8370C | 2,3 ms | 8,1 ms | < 10 ms |
| recherche de contenu, 10 000 documents | EPYC 9V74 | 0,26 ms | 0,76 ms | < 100 ms |
| idem | Xeon 8370C | 0,31 ms | 0,72 ms | < 100 ms |

Version 1.1.0, EPYC 7763 : barre visible en 49,5 ms (p95) ; frappe sur 1 M de noms en 2,4 ms ;
contenu en 0,8 ms ; 132,5 Mo de mémoire privée au repos avec 1,51 M de noms.
Version 1.2.0, EPYC 9V74 : 49,2 ms ; 2,6 ms ; 0,9 ms ; 132,4 Mo.
Version 1.3.0, EPYC 9V74 : 48,8 ms ; 2,7 ms ; 0,9 ms ; 132,0 Mo.
Version 1.4.0, EPYC 9V74 : 49,2 ms ; 2,0 ms ; 0,7 ms ; 131,9 Mo.
Pendant l'indexation, la barre s'ouvre en 49 à 64 ms (p95) selon la machine : l'objectif de
50 ms n'y est pas toujours tenu.

L'index d'un million de noms occupe 72 Mo. Service NTFS : 1,41 M de noms listés en
11 à 15 s (version de débogage).

Programme entier au repos, après des recherches, avec 1 503 639 noms (Xeon 8573C) :
143,6 Mo de mémoire privée, 162,9 Mo résidents en comptant les bibliothèques partagées
de Windows, 0 ms de processeur en 60 s. Objectif : moins de 150 Mo avec 1 M de noms,
processeur proche de 0 %.

Première lecture de tous les disques, 1,5 M de noms : 12 s si Windows les a déjà en
mémoire, 5 à 8 minutes sur le disque froid des machines de GitHub, 11 à 15 s avec le
service NTFS. Pendant ce temps, Volt trouve déjà le profil de l'utilisateur (lu en 5 s)
et tout fichier créé depuis.

## Tests manuels à faire

Avec la [dernière version publiée](https://github.com/j32k40/volt/releases/latest).
Ce que la CI ne peut pas vérifier :

- saisie avec un IME (japonais, chinois) ;
- plusieurs écrans, avec des échelles différentes ;
- fenêtre de l'UAC à l'activation de l'indexation rapide NTFS ;
- éjection d'une clé USB pendant que Volt tourne ;
- barre sur plusieurs bureaux virtuels ;
- refus de l'UAC pendant la désinstallation : rien ne doit être retiré ;
- pause de l'indexation du contenu sur batterie ;
- avertissement SmartScreen : les fichiers ne sont pas signés.

Depuis la 1.2 :

- raccourcis de texte avec AltGr, le verrouillage des majuscules, le pavé numérique et les
  accents en deux touches (« ^ » puis « e ») ;
- raccourcis de texte dans vos applis habituelles : navigateur, messagerie, Word ;
- copie d'un mot de passe depuis votre gestionnaire : il ne doit pas apparaître avec `pp`.

Depuis la 1.3 :

- photo d'un document dans un dossier choisi, trouvée par son texte ;
- `Windows+Maj+S`, puis `ocr` dans la barre, avec du texte dans votre langue ;
- la même chose sans aucune langue de reconnaissance dans Windows : Volt doit le dire.

Depuis la 1.4 :

- recherche par le sens sur vos dossiers : durée de préparation, qualité, pause sur batterie ;
- `fav`, `jeu`, `ssh`, `fen` et `tuer` avec vos propres navigateurs, jeux et programmes ;
- volume, touches de musique, veille prolongée, écran coupé, mode sombre ;
- minuteur pendant que vous tapez dans une autre appli : votre texte ne doit pas arriver dans
  Volt ;
- minuteur après une mise en veille.
