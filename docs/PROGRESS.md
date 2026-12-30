# Avancement

Reprendre ici après une interruption. Plan : [PLAN.md](PLAN.md), versions :
[ROADMAP.md](ROADMAP.md).

## État

- Version en cours : v1.0, étape 1 (socle).
- `core` : requête approchée, usage, calculatrice, unités, web, raccourci, réglages.
- `index-names` : index en mémoire et format disque. Pas encore relié au disque.
- Vérifié sous Linux seulement. Slint 1.19 et tantivy 0.27 passent `cargo check`
  pour `x86_64-pc-windows-msvc`.

## Mesures

| Mesure | Machine | Résultat | Objectif |
| --- | --- | --- | --- |
| frappe → résultats, 1 M de noms, p95 | VM Linux, 6 cœurs, Core Ultra 7 155H | 5,5 à 6,1 ms | < 10 ms |
| index de 1 M de noms, mémoire | idem | 72 Mo | < 150 Mo pour l'appli entière |

## Tests manuels à faire

Aucun pour l'instant.
