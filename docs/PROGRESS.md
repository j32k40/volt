# Avancement

Reprendre ici après une interruption. Plan : [PLAN.md](PLAN.md), versions :
[ROADMAP.md](ROADMAP.md), choix : [DECISIONS.md](DECISIONS.md).

## État

**v1.0.1** : première version à publier. L'étiquette `v1.0.0` existe, mais rien n'a été
publié : un essai instable a bloqué la publication, et une seconde relecture a trouvé
quatre défauts graves (F1 à F4 dans [REVIEW.md](REVIEW.md)), corrigés dans la 1.0.1.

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

## Où reprendre

1. CI verte sur `main`, étiquette `v1.0.1`, puis contrôle des fichiers publiés et de
   leurs empreintes.
2. v1.1 : corriger les constats « à corriger » de [REVIEW.md](REVIEW.md), puis performances.
   Points déjà connus :
   - barre visible : p95 de 49 à 50 ms, juste sous l'objectif de 50 ms ;
   - premier lancement sur un disque froid : montrer les noms déjà lus au lieu
     d'attendre la fin ;
   - une machine de la CI s'est figée pendant l'essai de l'installateur (exécution
     52885241830), sans journal. Non reproduit depuis.

## Mesures

Version optimisée, machines `windows-latest` de GitHub (4 cœurs, 16 Go).

| Mesure | Processeur | p50 | p95 | Objectif (p95) |
| --- | --- | --- | --- | --- |
| raccourci → barre visible, pendant l'indexation | EPYC 9V74 | 33,5 ms | 49,2 ms | < 50 ms |
| idem | Xeon 8370C | 34,1 ms | 49,2 ms | < 50 ms |
| raccourci → barre visible, au repos | EPYC 7763 | 33,3 ms | 49,3 ms (max 49,7) | < 50 ms |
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
