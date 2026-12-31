# Feuille de route de Volt

[SPEC.md](SPEC.md) reste la référence : ses règles d'architecture, de sécurité,
de performance et de méthode valent pour toutes les versions. Cette feuille de
route remplace son « hors périmètre » uniquement pour l'historique du
presse-papiers (v1.2), l'OCR (v1.3) et la recherche par le sens (v1.4). Le reste
de l'IA, les comptes, la synchronisation et le magasin d'extensions restent hors
périmètre.

Les versions s'enchaînent sans accord intermédiaire, dans l'ordre ci-dessous.

## Étapes

### v1.0 : périmètre de SPEC.md

Tout le « Périmètre v1 » de SPEC.md, points 1 à 8, avec l'installeur par
utilisateur, la version portable et la documentation demandée dans ses critères
de fin.

### v1.1 : revue, corrections, performances

- Revue complète du code : sécurité, concurrence et fuites, performances.
- Correction des bugs confirmés, chacun couvert par un test quand c'est possible.
- Optimisation des mesures les plus éloignées des objectifs de SPEC.md.
- Aucune nouvelle fonction.

### v1.2 : presse-papiers et raccourcis de texte

- Historique du presse-papiers :
  - mots de passe exclus ;
  - données chiffrées sur disque ;
  - fonction désactivable.
- Raccourcis de texte : une abréviation est remplacée par le texte associé.

### v1.3 : OCR local

- Reconnaissance du texte des images et des captures d'écran.
- Traitement entièrement local, sans connexion réseau.

### v1.4 : recherche par le sens

Ajoutée le 31 décembre 2026 à la demande de l'utilisateur. Elle remplace le « hors périmètre »
de l'IA pour cette fonction seulement.

- Trouver un document par son idée, même sans ses mots.
- Traitement entièrement local, sans connexion réseau, facultatif.
- Conception : [CONCEPTION-1.4.md](CONCEPTION-1.4.md).

Avec elle, à la demande de l'utilisateur : une trentaine d'extensions intégrées, inspirées de
Flow Launcher.

## Conditions de passage à la version suivante

Toutes sont obligatoires :

1. La CI Windows est verte et les critères de fin de SPEC.md sont remplis.
2. `docs/THREAT_MODEL.md` est à jour et les benchmarks n'ont pas régressé.
3. Une version GitHub est publiée, avec son tag et ses fichiers.
4. `docs/PROGRESS.md` est à jour, avec les tests manuels à faire.

## Règle d'arrêt

Si une étape échoue après plusieurs approches différentes, le travail s'arrête
et le blocage est expliqué dans `docs/PROGRESS.md`. Aucune version n'est
construite sur une base cassée.

## Suivi

| Version | État |
| --- | --- |
| v1.0 | publiée (1.0.1) |
| v1.1 | publiée (1.1.0) |
| v1.2 | publiée (1.2.0) |
| v1.3 | publiée (1.3.0) |
| v1.4 | codée et verte sous Windows, relecture à faire |
