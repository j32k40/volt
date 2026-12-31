# Avancement

Reprendre ici après une interruption. Plan : [PLAN.md](PLAN.md), versions :
[ROADMAP.md](ROADMAP.md), choix : [DECISIONS.md](DECISIONS.md).

## État

Version en cours : **v1.0, non publiée**. Tout le code du périmètre est écrit ; la CI
Windows n'est pas encore verte.

| Partie | Sous Windows (GitHub Actions) |
| --- | --- |
| Compilation, clippy | réussis |
| `cargo audit`, `cargo deny` | réussis |
| Raccourci global, saisie accentuée, confirmation avant redémarrage | réussis |
| Applis du menu Démarrer et icônes | réussis (175 applis) |
| Fichiers par nom, suivi en direct | réussi |
| Bac à sable (PDF, Office) | corrigé et réussi dans un essai isolé ; à confirmer sur `main` |
| Contenu des PDF et Office | **échec** avant cette correction ; à revérifier |
| Service NTFS | liste réussie ; fuite de noms et désinstallation non vérifiées |
| Installateur et version portable | fichiers créés ; installation non vérifiée |

## Où reprendre

1. Lire la dernière exécution de `main`. Elle doit confirmer sous Windows les
   corrections du bac à sable (Windows exige `LOCALAPPDATA` pour un AppContainer ;
   cause confirmée par un essai isolé), de l'arrêt du service, du mot de passe du
   compte d'essai et du test `live_changes`.
2. Tâche `fuzz` : la cible musl de `cargo-fuzz` est remplacée par la cible gnu.
3. Pour la v1.1 : un début de mot commun à 50 000 mots différents (« mo » dans le
   corpus du banc, qui en invente autant) prend 85 à 145 ms sous Linux. tantivy
   parcourt alors chacun de ces mots.
4. Latence raccourci → barre visible en version optimisée : à lire dans le job
   `package`. Si le p95 dépasse 50 ms, garder la fenêtre dessinée et masquée.
5. Ajouter `docs/images/barre.png` (artefact `captures`) et
   `docs/releases/1.0.0.md`, exigé par `release.yml`.
6. Relecture par trois agents : sécurité, concurrence et fuites, performance.
7. Étiquette `v1.0.0`, puis contrôle des fichiers publiés.

## Mesures

| Mesure | Machine | Résultat | Objectif |
| --- | --- | --- | --- |
| frappe → résultats, 1 M de noms, p95 | VM Linux, Core Ultra 7 155H | 5,5 à 6,1 ms | < 10 ms |
| recherche de contenu, 10 000 documents, p95 | idem | 1,3 à 1,5 ms (max 146 ms) | < 100 ms |
| index de 1 M de noms, mémoire | idem | 72 Mo | < 150 Mo pour l'appli entière |
| raccourci → barre visible, p95, **version de débogage** | GitHub `windows-latest` | 94,6 à 110,1 ms | < 50 ms en version optimisée |
| service NTFS, 1 413 311 noms listés | idem, débogage | 35 s | aucun |

Pas encore mesurés sous Windows : version optimisée, mémoire et processeur au repos.

## Tests manuels à faire

Attendre la v1.0 publiée. Ce que la CI ne peut pas vérifier :

- saisie avec un IME (japonais, chinois) ;
- plusieurs écrans, avec des échelles différentes ;
- fenêtre de l'UAC à l'activation de l'indexation rapide NTFS ;
- pause de l'indexation du contenu sur batterie ;
- avertissement SmartScreen : les fichiers ne sont pas signés.
