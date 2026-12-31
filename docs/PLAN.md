# Plan de la v1.0

**But :** livrer tout le « Périmètre v1 » de [SPEC.md](SPEC.md), vérifié sur
Windows par GitHub Actions.

**Architecture :** un cœur portable testé sous Linux ; tout l'appel à Windows est
dans `platform-windows`, derrière des traits ; l'interface Slint ne fait que
dessiner et transmettre les frappes. Extraction et lecture NTFS tournent dans des
processus séparés.

**Contraintes communes :** Rust stable, versions verrouillées, GPL-3.0, `unsafe`
seulement dans `platform-windows` avec commentaire SAFETY, aucun réseau, aucun
TODO ni donnée simulée, clippy sans avertissement.

## Crates

| Crate | Rôle |
| --- | --- |
| `core` | requête, correspondance approchée, classement, calculatrice, unités, web, réglages, textes FR/EN |
| `index-names` | index des noms en mémoire, format disque, mises à jour |
| `index-content` | tantivy, exclusions, indexation incrémentale, client de l'extracteur |
| `extract` | `volt-extract.exe` : PDF, docx, pptx, xlsx vers texte |
| `service` | `volt-service.exe` : MFT, journal USN, protocole du canal |
| `platform-windows` | raccourci global, applis, icônes, disques, surveillance, shell, bac à sable, ACL |
| `ui` | fenêtres Slint : barre et réglages |
| `app` | `volt.exe` : assemblage, fils d'exécution, annulation |
| `bench` | générateur de données et mesures p50/p95 |

## Étapes et critères d'acceptation

- [x] **1. Socle.** Workspace, CI Windows, `cargo-deny`, `cargo-audit`.
  *Accepté si* la CI compile et teste sur `windows-latest`.
- [x] **2. Prototype Slint.** Fenêtre sans bordure, focus, IME, latence.
  *Accepté si* un test Windows ouvre la fenêtre, lui donne le focus et mesure le
  délai d'affichage. L'IME réel reste un test manuel.
- [x] **3. Tranche complète.** Raccourci → barre → applis → lancement.
  *Accepté si* la CI trouve une appli du menu Démarrer par une saisie approchée et
  la lance ; un raccourci déjà pris est signalé.
- [x] **4. Fichiers par nom.** Parcours, index, surveillance, rescan.
  *Accepté si* création, renommage et suppression apparaissent dans les résultats,
  un débordement déclenche un rescan et un index corrompu est reconstruit.
- [x] **5. Contenu.** Texte et code, puis PDF et Office dans le bac à sable.
  *Accepté si* chaque format donne un extrait, si une bombe de décompression, un
  blocage et un dépassement mémoire sont arrêtés, et si les secrets sont exclus.
- [x] **6. Web, calculatrice, unités, commandes système.**
  *Accepté si* « yt chat » produit la bonne adresse encodée et si l'arrêt demande
  une confirmation.
- [x] **7. Actions, réglages, zone de notification, démarrage automatique, FR/EN.**
  *Accepté si* chaque réglage survit à un redémarrage de l'appli.
- [x] **8. Service NTFS.** Protocole, MFT, USN, contrôle d'accès.
  *Accepté si* un compte sans droits n'obtient aucun nom d'un dossier interdit.
- [x] **9. Benchmarks et fuzzing.** Les cinq objectifs de SPEC.md, chiffres réels.
- [x] **10. Installeur et version portable.** Installation, désinstallation propre
  et sommes SHA-256 vérifiées en CI.
- [ ] **11. Relecture indépendante** (sécurité, concurrence, performances),
  corrections, rapport final, publication.

## Cas à ne pas oublier

- Nom avec UTF-16 invalide, marque bidirectionnelle ou plus de 260 caractères.
- Disque retiré pendant le parcours ; lecteur réseau ou amovible lent.
- Jonction ou lien symbolique formant une boucle.
- Fichier OneDrive « en ligne seulement » : ne jamais déclencher son téléchargement.
- Écran débranché ou changement d'échelle entre deux ouvertures de la barre.
