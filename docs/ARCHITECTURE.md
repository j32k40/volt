# Architecture

## Programmes

```mermaid
flowchart LR
    U[Utilisateur] --> V[volt.exe<br>barre, index, réglages]
    V -->|document, par tube| E[volt-extract.exe<br>AppContainer, un par document]
    V -->|canal nommé, optionnel| S[volt-service.exe<br>LocalSystem, lecture seule]
    V -->|textes, par tube, optionnel| M[volt-sense.exe<br>AppContainer, à la demande]
    V --> D[(%LOCALAPPDATA%\Volt)]
    S --> N[(MFT et journal NTFS)]
```

- **`volt.exe`** tourne sous le compte de l'utilisateur, sans élévation.
- **`volt-extract.exe`** lit les PDF, les fichiers Office et le texte des images, sans aucun
  droit.
- **`volt-sense.exe`** est un module installé à part. Il change des textes en vecteurs pour la
  recherche par le sens, et n'est lancé que lorsqu'elle sert.
- **`volt-service.exe`** n'existe que si l'utilisateur active l'indexation rapide.

## Crates

| Crate | Rôle | Testée sous |
| --- | --- | --- |
| `core` | recherche approchée, usage, calculs, unités, web, réglages, textes, protocoles | Linux et Windows |
| `index-names` | index des noms, format disque, parcours, changements | Linux et Windows |
| `index-content` | index du contenu (tantivy), exclusions, extraits | Linux et Windows |
| `extract` | texte des PDF, docx, pptx, xlsx et images | Linux et Windows, images sous Windows |
| `tools` | extensions qui ne font que calculer, lecture des favoris | Linux et Windows |
| `sense` | modèle de la recherche par le sens | Linux et Windows |
| `service` | service NTFS | Windows |
| `platform-windows` | tous les appels à Windows, seule crate avec de l'`unsafe` | Windows |
| `ui` | fenêtres Slint | Windows |
| `app` | assemblage et fils d'exécution | Windows, moteur de résultats aussi sous Linux |
| `bench` | mesures reproductibles | Linux et Windows |
| `sandbox-probe` | programme hostile pour les tests, jamais livré | Windows |

## Fils d'exécution de `volt.exe`

| Fil | Travail |
| --- | --- |
| interface | affichage et clavier, jamais d'accès disque ni de calcul long |
| `volt-hotkey` | attend le raccourci global |
| `volt-worker` | recherche des noms, applis, calculs et classement |
| `volt-passages` | recherche dans le contenu |
| `volt-live` | extensions qui interrogent Windows : fenêtres, programmes, favoris, dossiers |
| `volt-meaning` | recherche par le sens, après une pause dans la frappe |
| `volt-timer` (un par minuteur) | attend l'heure dite, qu'il vérifie chaque minute |
| `volt-shell` | liste des applis et icônes, demandées à Windows |
| `volt-launch` (un par action) | ouvre, copie ou exécute |
| `volt-names` | index des noms : lecture initiale, puis changements en direct |
| `volt-watch` (un par disque) | reçoit les changements de Windows |
| `volt-volumes` | apprend l'arrivée, le départ et l'éjection des disques |
| `volt-content` | index du contenu, en priorité basse, en pause sur batterie |
| `volt-clipboard` | apprend chaque copie, si l'historique est activé |
| `volt-typing` | suit la frappe, s'il y a des raccourcis de texte |
| `volt-ocr` | lit l'image copiée, à la demande |
| `volt-instance` | attend un second lancement ou une demande de fermeture |

Tous attendent un événement : aucun ne se réveille quand il n'y a rien à faire,
sauf une vérification du focus toutes les 100 ms pendant que la barre est visible.

## La barre

Sa fenêtre existe en permanence. Fermée, elle est masquée par le compositeur de Windows
(*cloaking*) mais déjà dessinée, vide. L'ouvrir consiste à la placer sur l'écran du
pointeur, la démasquer et lui donner le clavier : rien n'est à dessiner.

## Une frappe

1. L'interface envoie le texte avec un numéro croissant.
2. `volt-worker` ignore toute demande dont le numéro n'est plus le dernier ; la
   recherche des noms s'interrompt aussi en cours de route.
3. Applis, calculs, web et fichiers sont classés ensemble et affichés.
4. Les passages trouvés dans les documents complètent la liste sans changer la ligne
   choisie. Les icônes manquantes arrivent de leur côté.
5. Entrée, pressée avant l'arrivée des résultats, attend ceux de la dernière frappe.

## Index des noms

Les noms repliés (minuscules, sans accents) se suivent dans un seul bloc, parcouru
en parallèle. Un million de noms tient dans environ 72 Mo. L'index est enregistré
avec une somme de contrôle ; altéré ou d'une autre version, il est reconstruit.

Au lancement, Volt surveille d'abord les disques, puis les lit : aucun changement
ne se perd entre les deux. Au tout premier, il commence par le profil de
l'utilisateur. Si Windows signale un débordement, tout est relu, après une pause d'une
à huit minutes depuis la relecture précédente.

Une relecture se fait dans l'index en service, par lots de 2 000 noms pour ne jamais
bloquer longtemps une recherche. Ce qui est lu est trouvé aussitôt ; ce qui n'a pas été
revu n'est retiré qu'à la fin. Les changements reçus entre-temps sont appliqués tout de
suite, puis de nouveau à la fin : un dossier a pu être lu juste avant de changer.

Avec le service NTFS, la liste vient de la MFT. Le journal USN permet de rattraper les
changements survenus pendant que Volt était fermé : le service donne les numéros des
dossiers changés, et Volt les relit lui-même.

## Données

Dans `%LOCALAPPDATA%\Volt`, ou dans `data` à côté de `volt.exe` en version
portable. Seul l'utilisateur y a accès.

| Fichier | Contenu |
| --- | --- |
| `settings.toml` | réglages |
| `usage.toml` | fréquence d'utilisation, pour le classement |
| `clipboard.bin` | historique du presse-papiers, chiffré, seulement s'il est activé |
| `names.idx`, `names.journal` | index des noms et position dans le journal NTFS |
| `content\` | index du contenu |
