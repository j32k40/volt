# Avancement

Reprendre ici après une interruption. Plan : [PLAN.md](PLAN.md), versions :
[ROADMAP.md](ROADMAP.md), choix : [DECISIONS.md](DECISIONS.md).

## État

**v1.0.1 publiée le 31 décembre 2026** :
[fichiers](https://github.com/j32k40/volt/releases/tag/v1.0.1), exécution 52899835283
entièrement verte. Fichiers retéléchargés, empreintes SHA-256 vérifiées. L'étiquette
`v1.0.0` existe, sans fichiers (décision 26 dans [DECISIONS.md](DECISIONS.md)).

**v1.1** : code terminé, branche `v1.1`
([demande de fusion 1](https://github.com/j32k40/volt/pull/1)). Publication retenue : voir le blocage ci-dessous.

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

## Blocage : machines Windows figées

**La v1.1 n'est pas publiée, et la 1.0.1 est probablement concernée aussi.** Pendant les
essais d'installation, 7 machines de GitHub sur environ 200 se sont figées entièrement :
aucun redémarrage constaté, réseau jamais revenu. Cause exacte inconnue.

| Essai (premier passage sur une machine neuve) | Machines figées |
| --- | --- |
| CI, étape d'installation | 2 sur environ 15 |
| Même parcours, en boucle ou répété | 4 sur 91 |
| Même parcours, la moitié sans service NTFS, étapes localisées | 1 sur 96, **sans service** |
| Même parcours, avec un court délai avant chaque étape | 0 sur 100 |
| Même lecture du disque par un autre programme, Volt fermé | 0 sur 80 |

- Le gel le mieux localisé survient moins de 2 secondes environ après le début de la mise à
  jour, quand l'installateur demande à Volt de se fermer, juste après l'enregistrement de
  l'index des noms. Les autres sont compatibles avec ce moment, sans le prouver.
- Le service NTFS n'est pas nécessaire au gel.
- Aucun gel vu aux passages suivants sur une même machine, soit plus de 300.
- Ces écarts restent fragiles : avec 3,5 % de gels, 0 sur 80 arrive par hasard 6 fois sur
  100, et 0 sur 100, 3 fois sur 100. Volt est suspect, pas encore coupable.
- Piste à essayer : à la fermeture, arrêter dans l'ordre la surveillance des disques et
  l'indexation, au lieu de laisser Windows couper les fils en cours. Il faut environ 300
  passages sans gel pour conclure.

Outils de l'enquête : branche `essai/gel`.

## Où reprendre

1. Lever le blocage ci-dessus. Aucune version n'est publiée d'ici là.
2. v1.1 : CI verte sur la branche `v1.1` (exécution 52904041188), relecture finale faite.
   Restent la fusion, l'étiquette `v1.1.0` et le contrôle des fichiers.
3. v1.2, puis v1.3 : branches locales `v1.2` et `v1.3`, relues et corrigées, à ne pousser
   qu'une fois la version précédente publiée. Rien de leur code n'a encore tourné sous
   Windows.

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
