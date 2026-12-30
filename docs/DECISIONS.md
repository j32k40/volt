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
