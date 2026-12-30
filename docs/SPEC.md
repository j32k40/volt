# Mission

Développe « Volt » (nom provisoire), un lanceur open source pour Windows 10/11
x64, en Rust : une barre unique pour ouvrir des applis, trouver des fichiers par
nom ou contenu, et chercher sur le web. Priorités, dans l'ordre : sécurité,
fiabilité, latence, sobriété mémoire, richesse fonctionnelle.

Inspire-toi des usages des lanceurs existants, mais n'utilise ni le nom, ni le
logo, ni les icônes, ni le code de Raycast. Le design doit être original.

Travaille en autonomie jusqu'aux critères de fin. Pour un choix réversible,
tranche et note-le dans docs/DECISIONS.md. Arrête-toi seulement si une action
est irréversible, payante, ou exige un accès que tu n'as pas.

# Environnement

Détecte l'OS au départ.

- Windows : compile, lance et teste l'appli réellement.
- Linux : isole le code Windows derrière des traits, teste le cœur localement,
  vérifie la cible x86_64-pc-windows-msvc avec cargo-xwin, et exécute les tests
  Windows sur GitHub Actions (windows-latest). Si je ne l'ai pas déjà donné,
  demande-moi une seule fois, au début, l'accord pour créer le dépôt et pousser
  dessus, et s'il doit être public. Wine ne valide ni NTFS, ni les raccourcis,
  ni les performances.

N'affirme jamais qu'une fonction Windows marche si elle n'a pas tourné sur
Windows : classe-la « non vérifiée ».

# Périmètre v1

1. Barre ouverte par un raccourci global configurable (Alt+Espace par défaut,
   conflit signalé), utilisable entièrement au clavier, multi-écran, haute
   résolution, thèmes clair et sombre, saisie des accents et IME.
2. Applis : menu Démarrer et Microsoft Store, icônes, recherche approximative,
   classement selon la fréquence et la récence d'usage.
3. Fichiers par nom : tous les disques locaux, mise à jour en temps réel.
4. Contenu : txt, md, code, PDF, docx, pptx, xlsx, dans les dossiers choisis
   par l'utilisateur, avec extrait du passage trouvé.
5. Web : moteur configurable et raccourcis du type « yt chat » ; ouverture dans
   le navigateur par défaut.
6. Calculatrice, conversions d'unités hors ligne, commandes système
   (confirmation avant arrêt ou redémarrage).
7. Actions : ouvrir, afficher dans l'Explorateur, copier le chemin.
8. Réglages, icône de zone de notification, démarrage automatique optionnel.
   Interface en français et en anglais.

Hors périmètre : IA, comptes, synchronisation, magasin d'extensions, historique
du presse-papiers, OCR. Prévois les points d'extension sans les implémenter.

# Architecture

- Workspace Cargo : core (requête, classement), index-names, index-content,
  platform-windows, ui, app, bench. Rust stable, versions verrouillées.
- UI en Slint, sans webview. Licence du projet : GPL-3.0. Vérifie d'abord par un
  prototype la fenêtre sans bordure, le focus, l'IME et la latence. Si Slint
  échoue, change et documente pourquoi.
- Index des noms compact en mémoire, persistant sur disque, reconstruit si
  corrompu.
- Par défaut, sans droits administrateur : parcours parallèle puis
  ReadDirectoryChangesW, avec rescan si le tampon déborde.
- Option « indexation rapide NTFS » : service séparé et minimal lisant MFT et
  journal USN. Il ne doit jamais révéler à un utilisateur des noms de fichiers
  auxquels il n'a pas accès.
- Contenu : tantivy, indexation incrémentale en basse priorité, en pause sur
  batterie.
- Aucun accès disque ni calcul long sur le thread UI. Toute nouvelle frappe
  annule la requête précédente.

# Sécurité

- Commence par docs/THREAT_MODEL.md : fichiers piégés, noms de fichiers
  hostiles, autre processus local, service privilégié, dépendances.
- Interface jamais élevée. Service : privilèges minimaux, canal nommé avec ACL
  stricte, messages bornés et validés, aucune commande d'écriture ou
  d'exécution.
- Extraction PDF et Office dans un processus séparé à privilèges réduits, avec
  limites de temps, mémoire et taille décompressée.
- Aucune télémétrie ni connexion réseau par l'appli.
- N'assemble jamais une ligne de commande à partir d'un nom de fichier.
- Exclus par défaut de l'index de contenu : clés privées, .env, coffres de mots
  de passe, profils de navigateur. Index lisible par le seul utilisateur.
- `unsafe` limité à platform-windows, chaque bloc justifié par un commentaire
  SAFETY. cargo-deny et cargo-audit en CI, fuzzing des parseurs maison et du
  protocole du service.
- Ne contourne ni ne désactive Defender, SmartScreen ou l'UAC.

# Objectifs de performance

Mesure en build release, avec p50, p95 et configuration matérielle :

- raccourci → barre visible : p95 < 50 ms, appli résidente
- frappe → résultats sur 1 million de noms : p95 < 10 ms
- recherche de contenu sur 10 000 documents : p95 < 100 ms
- mémoire au repos avec 1 million de noms : < 150 Mo
- CPU au repos : proche de 0 %

Fournis un générateur de données et des benchmarks reproductibles. Si un
objectif est manqué, profile et optimise. S'il reste manqué, publie le vrai
chiffre. Ne modifie jamais un test ou un seuil pour le faire passer.

# Méthode

1. Écris le plan, le modèle de menace et les critères d'acceptation.
2. Livre d'abord une tranche complète : raccourci → barre → applis → lancement.
3. Ajoute noms de fichiers, contenu, web, puis réglages.
4. Parallélise seulement les modules aux interfaces déjà figées.
5. À chaque étape : tests, clippy sans avertissement, commit clair. Pas de
   TODO, de fonction factice ou de données simulées dans le produit.
6. À la fin, fais relire tout le code par des agents n'ayant pas écrit les
   parties relues : un pour la sécurité, un pour la concurrence et les fuites,
   un pour les performances. Corrige les problèmes confirmés, puis reteste.

Tiens docs/PROGRESS.md à jour pour pouvoir reprendre après une interruption.

# Critères de fin

- Compilation, tests et audits verts sur Windows.
- Installeur par utilisateur et version portable, avec sommes SHA-256 ;
  désinstallation propre, service et index compris.
- README, SECURITY.md, architecture et instructions de compilation.
- Rapport final : ce qui marche avec preuve, ce qui n'est pas vérifié,
  benchmarks réels, failles ou limites connues, et liste courte des tests
  manuels que je dois faire.
