# Modèle de menace

Version couverte : v1.4. À relire avant chaque version (voir ROADMAP.md).

Les parades signalées ici sont essayées sous Windows à chaque CI, sauf mention
contraire dans PROGRESS.md.

## Ce que Volt protège

- Le contenu et les noms des fichiers de l'utilisateur, y compris l'index.
- L'intégrité de la session : Volt ne doit pas devenir un moyen d'exécuter du code.
- La séparation entre comptes Windows d'une même machine.

## Frontières de confiance

| Composant | Privilèges | Entrées non fiables |
| --- | --- | --- |
| `volt.exe` (interface, index) | utilisateur, jamais élevé | noms de fichiers, titres de fenêtres, textes copiés, réponses du service et des processus isolés, fichiers de réglages et d'index, favoris des navigateurs, fichiers de Steam et de SSH |
| `volt-extract.exe` | AppContainer sans capacité, job limité | contenu des PDF, fichiers Office et images |
| `volt-sense.exe` (module à part, optionnel) | AppContainer sans capacité, job limité, lecture de ses deux fichiers | textes des documents, phrase cherchée |
| `volt-service.exe` (optionnel) | LocalSystem à privilèges réduits, jeton restreint en écriture | tout message reçu sur le canal nommé, structures NTFS |

## Menaces et parades

### T1. Fichier piégé (PDF, docx, pptx, xlsx, image)

Risque : exécution de code, blocage, épuisement mémoire, bombe de décompression.

- Extraction dans un processus séparé, dans un AppContainer sans capacité : ni
  réseau, ni accès aux fichiers de l'utilisateur. Un job plafonne sa mémoire à
  512 Mo, interdit les processus enfants et le termine avec Volt.
- Un processus par document : un fichier piégé ne voit jamais le suivant.
- Le parent ouvre le fichier et transmet son contenu : l'extracteur ne reçoit
  aucun chemin et n'a pas besoin d'accès au disque.
- 20 secondes de calcul et 120 secondes de délai réel par fichier, 64 Mo en entrée,
  4 Mo de texte en sortie. Un fichier Office est limité à 256 Mo décompressés ; un PDF
  l'est par la mémoire et le temps de calcul. Au-delà, le processus est tué. Un
  dépassement du seul délai réel peut venir d'une machine chargée : le document est
  alors réessayé, trois fois au plus.
- Si l'AppContainer n'est pas disponible, aucun PDF, fichier Office ni image n'est lu.
- Images : décodées et lues par les composants de Windows, dans ce même processus isolé.
  Au-delà de 40 millions de pixels, elles sont réduites pendant le décodage. La
  reconnaissance se fait sur l'ordinateur : l'AppContainer n'a pas accès au réseau.
- L'image du presse-papiers n'est lue que sur demande, par la commande « ocr ».
- Aucune entité XML externe ni DTD ; aucune macro n'est lue.

### T2. Nom de fichier hostile

Risque : injection de commande, affichage trompeur, plantage.

- Aucun nom de fichier n'entre dans une ligne de commande. L'ouverture passe par
  `ShellExecuteExW` avec le chemin seul, sans paramètre ; l'affichage dans
  l'Explorateur passe par `SHOpenFolderAndSelectItems`.
- Caractères de contrôle et marques bidirectionnelles rendus visibles à l'écran,
  suites d'espaces réduites, noms longs coupés au milieu : l'extension reste visible.
  Un fichier qui lance un programme porte l'étiquette « Programme ».
- Noms UTF-16 invalides conservés sans perte pour l'ouverture, remplacés à
  l'affichage.
- Afficher un résultat ne provoque aucun accès hors du disque local. Un raccourci
  (`.lnk`, `.url`) ou un dossier peut désigner son icône sur un serveur : Volt montre
  l'icône générique du type. Seuls les programmes montrent la leur, sauf s'ils sont « en
  ligne seulement » : les lire les téléchargerait.
- Exception : une appli du menu Démarrer montre l'icône choisie par son raccourci, comme
  dans Windows. Si un administrateur l'a placée sur un serveur, Windows s'y connecte.
- Ouvrir un exécutable trouvé par Volt suit les contrôles normaux de Windows
  (SmartScreen, UAC, marque de provenance), qui ne sont jamais contournés.

### T3. Autre processus local du même utilisateur

Un tel processus a déjà les droits de l'utilisateur. Volt ne prétend pas s'en
protéger, mais n'élargit pas ses possibilités : aucun canal d'écoute dans
`volt.exe` hormis deux signaux propres à la session, qui savent seulement afficher
la barre et fermer Volt.

Cas particulier : Volt s'installe sans droits d'administrateur, dans un dossier
que l'utilisateur peut modifier. Un programme déjà actif sous son compte pourrait
donc y remplacer `volt-service.exe` avant que l'utilisateur n'accepte
l'installation du service. L'UAC affiche alors « Éditeur inconnu », comme pour le
vrai fichier, qui n'est pas signé. Seule une signature de code réglerait ce point.

Volt réduit ce qui peut l'être sans signature :

- Aucune DLL n'est cherchée à côté des programmes : la bibliothèque C est incluse, et
  les autres DLL ne viennent que de `System32`, même chargées en cours de route
  (`SetDefaultDllDirectories`, sauf dans l'extracteur, qui est isolé).
- Le programme élevé verrouille le fichier qu'il copie dans `Program Files`. Il le rouvre
  par son chemin : un échange dans l'instant qui suit l'accord reste possible, comme
  avant l'accord.

### T4. Autre utilisateur de la machine

- Index, réglages et journaux sous `%LOCALAPPDATA%\Volt`, avec une ACL protégée
  limitée à l'utilisateur (et SYSTEM).
- Sur un disque sans droits d'accès (clé USB en FAT ou exFAT), aucun index n'est écrit
  et le contenu n'est pas indexé. Réglages et statistiques d'usage, eux, le sont.
- L'objet d'instance unique est propre à la session.
- Un dossier que l'administrateur ferme à l'utilisateur disparaît des résultats à la
  prochaine lecture : au changement suivant, ou une heure après le lancement au plus
  tard avec le service. Sans lui, le disque est relu au lancement.

### T5. Service privilégié d'indexation NTFS (désactivé par défaut)

Risque : élévation de privilèges, fuite de noms de fichiers inaccessibles.

- Le service ne sait que lire : MFT et journal USN. Aucune commande d'écriture ni
  d'exécution n'existe dans le protocole.
- Canal nommé : clients distants refusés, première instance exigée puis gardée ouverte
  toute la vie du service, pour que son nom ne soit jamais libre, ACL limitée
  aux utilisateurs ouverts localement, sans droit de créer une instance. Demandes
  de 32 octets au plus, validées avant toute allocation. Un client muet est
  abandonné après 10 secondes, toute connexion après 5 minutes. Un seul volume est lu
  à la fois, pour borner la mémoire.
- Avant de répondre, le service prend l'identité du client et ne descend que dans
  les dossiers que celui-ci peut lister, depuis la racine. Un nom non accessible
  n'est ni renvoyé, ni compté, ni signalé par une erreur distincte. Les dossiers sont
  ouverts par numéro, et non par lettre de disque, que le client pourrait rediriger.
- Du journal, qui garde des noms anciens, le service ne tire aucun nom : il ne donne
  que les numéros des dossiers changés que le client peut lister. Volt les relit
  ensuite avec les droits de l'utilisateur.
- Volt n'ouvre le canal que si le service tourne, puis vérifie que le processus du
  canal est bien le sien avant d'écrire. Avant cette écriture, un faux serveur ne peut
  pas prendre l'identité de l'utilisateur (suivi dynamique).
- Le service tourne depuis `Program Files\Volt Service`, jamais depuis le dossier
  de l'utilisateur : sinon, tout programme pourrait devenir SYSTEM.
- Seuls deux privilèges sont conservés (prise d'identité et traversée des
  dossiers), et le jeton est restreint en écriture. Le service est créé désactivé, et
  n'est activé qu'une fois ces restrictions en place.
- Refuser l'accord de Windows à la désinstallation l'interrompt : le service ne reste
  jamais seul sur la machine.
- Volt prévient si le service installé n'est pas celui livré avec sa version : une
  correction de sécurité ne reste pas ignorée.
- Limites acceptées : quatre clients à la fois, donc un utilisateur peut empêcher
  les autres d'en profiter (Volt parcourt alors le disque).

### T6. Fichiers de Volt corrompus ou modifiés

- Index versionné avec somme de contrôle, longueurs vérifiées avant allocation ;
  s'il est invalide, il est supprimé puis reconstruit.
- Une valeur de réglage invalide reprend son défaut, sans toucher aux autres.
  L'utilisateur est prévenu et l'ancien fichier est conservé.

### T7. Secrets dans l'index de contenu

- Le contenu n'est indexé que dans les dossiers choisis par l'utilisateur.
- Exclus par défaut : clés privées (PEM, SSH2, PuTTY, age, WireGuard), `.env`, coffres,
  documents dont le nom annonce des mots de passe ou des codes de secours, `AppData` et
  profils de navigateur, fichiers système ou cachés.
- Le texte d'un document supprimé ou exclu est effacé des fichiers de l'index à la mise à
  jour suivante ; l'ancienne version d'un document modifié, au lancement suivant.
- Ces règles reconnaissent des noms et des emplacements : un secret collé dans un
  `.txt` ordinaire, ou visible sur une capture d'écran, sera indexé. L'utilisateur en est
  prévenu dans les réglages.

### T8. Dépendances et chaîne de publication

- Versions verrouillées, `cargo-deny` et `cargo-audit` à chaque CI. Huit avis « non
  maintenu », sans faille connue, sont acceptés un par un dans `.cargo/audit.toml`.
- Analyseurs maison et protocoles soumis au fuzzing à chaque CI.
- Une version publiée est compilée sans cache, celui-ci pouvant venir d'une autre
  exécution.
- Actions GitHub épinglées par empreinte de commit, jeton en lecture seule par
  défaut, droit d'écriture limité à la publication.
- Sommes SHA-256 publiées. Les binaires ne sont pas signés : SmartScreen
  affichera un avertissement, et Volt n'explique pas comment le contourner.

### T9. Réseau

- `volt.exe` n'ouvre aucune connexion. La recherche web ouvre une adresse
  `https` dans le navigateur par défaut, avec la requête encodée.
- Seuls les schémas `https` et `http` sont acceptés dans les raccourcis web, les favoris et
  les adresses tapées.
- L'extension « ip » lit les adresses des cartes réseau de l'ordinateur, sans rien envoyer.
- Le modèle de la recherche par le sens est livré avec son module : Volt ne le télécharge pas.

### T10. Historique du presse-papiers (désactivé par défaut)

Risque : retenir un mot de passe, ou exposer ce que l'utilisateur a copié.

- Rien n'est lu tant que l'utilisateur n'a pas activé l'historique. Le désactiver efface
  le fichier.
- Rien n'est retenu si l'appli qui copie le demande (marques
  `ExcludeClipboardContentFromMonitorProcessing`, `Clipboard Viewer Ignore`,
  `CanIncludeInClipboardHistory`), ou si c'est un gestionnaire de mots de passe connu.
- Un texte qui ressemble à un secret est écarté : mot seul mêlant lettres et chiffres,
  jeton d'accès, clé privée, code à usage unique, carte bancaire, « mot de passe : … ».
  Les règles sont volontairement larges, mais ne peuvent pas tout reconnaître.
- Limite acceptée : un mot de passe fait seulement de mots ordinaires, de moins de six
  caractères, ou noyé dans un texte sans rien qui l'annonce, ne se distingue pas du reste. Il se retire par
  Ctrl+Suppr, et un échec de l'effacement est signalé.
- Textes seulement : 200 au plus, 30 jours au plus.
- Des réglages abîmés n'effacent pas l'historique : seul un refus clairement écrit le fait.
- À la fermeture, Volt finit d'abord d'effacer ce qui vient d'être demandé, 3 secondes au
  plus.
- Fichier chiffré par Windows pour ce compte (DPAPI), dans le dossier réservé à
  l'utilisateur. Un programme déjà actif sous ce compte peut le déchiffrer, comme il peut
  lire le presse-papiers lui-même (T3).

### T11. Raccourcis de texte (aucun au départ)

Risque : devenir un enregistreur de frappe, ou écrire au mauvais endroit.

- Sans raccourci défini, Volt ne reçoit aucune touche des autres applis.
- Sinon, il en reçoit une copie, qu'il ne peut ni retarder ni retenir. Seul le mot en cours
  est gardé, 32 caractères au plus, en mémoire : jamais enregistré ni affiché.
- Rien n'est suivi dans les champs de mot de passe classiques de Windows. Ceux des pages
  web et des applis récentes ne sont pas reconnaissables : le mot en cours y est suivi comme
  ailleurs, puis oublié.
- Volt ne peut rien écrire dans une appli élevée : Windows l'en empêche.
- Un remplacement attend que Maj, Ctrl et Alt soient relâchées, et tient compte de ce qui
  est tapé entre-temps. Une touche pressée au moment exact de l'écriture peut encore se
  placer avant le texte.
- Seuls les textes écrits par l'utilisateur dans ses réglages sont saisis. Un saut de ligne
  devient Maj+Entrée, pour ne pas envoyer un message à moitié écrit.
- Ces textes sont dans le fichier de réglages, non chiffrés : l'utilisateur en est prévenu.

### T12. Extensions intégrées

Risque : exécuter ce que l'utilisateur n'a pas demandé, ou lire plus que nécessaire.

- Elles font partie de Volt : aucune extension extérieure ne peut être ajoutée.
- « > commande » donne à `cmd.exe` le texte tapé, et lui seul. C'est la seule ligne de
  commande libre. Rien ne la remplit à la place de l'utilisateur, et rien ne s'exécute avant
  Entrée. La commande a les droits de l'utilisateur, jamais ceux d'un administrateur.
- Les noms SSH, les pages de réglages et les numéros de jeux Steam sont limités à des lettres,
  chiffres et quelques signes avant d'être transmis. Un nom SSH ne peut pas passer pour une
  option.
- Arrêter un programme demande une confirmation. Volt vérifie que le numéro de processus
  correspond encore au même programme.
- « Ouvrir en administrateur » passe par l'accord habituel de Windows (UAC). Volt lui-même
  n'est jamais élevé.
- Les favoris des navigateurs sont lus dès une recherche de trois lettres, au plus une fois par
  minute, et gardés en mémoire, jamais enregistrés. Seules les adresses `http` et `https` sont
  montrées. L'extension `bookmarks` se désactive dans les réglages.
- Un chemin tapé dans la barre n'est jamais proposé à un moteur de recherche. Ce qui suit le
  mot-clé d'une commande, d'une connexion SSH ou d'un mot de passe non plus, tant que
  l'extension est active.
- Les mots de passe proposés viennent du hasard de Windows. Ils sont copiés avec les marques
  qui demandent aux historiques de ne pas les retenir : un programme qui les ignore les verra.
- Un dossier tapé dans la barre n'est lu que sur une lettre de lecteur. Un lecteur réseau
  absent retarde seulement les extensions, pas la recherche.
- Les saisies rappelées par la flèche du haut restent en mémoire et disparaissent à la
  fermeture.

### T13. Recherche par le sens (désactivée par défaut)

Risque : texte hostile qui exploite le modèle ; vecteurs qui trahissent un document.

- Le module tourne dans le même genre de bac à sable que l'extracteur : ni réseau, ni accès
  aux fichiers, sauf le modèle et son découpage, en lecture. 1 Go de mémoire au plus.
- Contrairement à l'extracteur, un même processus voit plusieurs documents à la suite. Un
  texte qui en prendrait le contrôle pourrait fausser les vecteurs suivants, sans pouvoir
  rien envoyer ni écrire.
- Chaque réponse est vérifiée : nombre, taille, valeurs finies. Un module muet est arrêté
  après cinq minutes, sans bloquer le reste de Volt.
- Un vecteur laisse deviner le sujet d'un texte. Ils sont donc gardés comme l'index : dossier
  réservé à l'utilisateur, non chiffrés, effacés avec le document ou quand le réglage est
  désactivé ; un échec est signalé.
- Un document modifié, supprimé ou sorti des dossiers choisis n'est plus montré, même avant
  l'effacement de ses vecteurs.
- L'installation du module repose sur l'empreinte publiée. Volt ne vérifie pas le modèle : un
  programme capable de le remplacer pourrait aussi remplacer Volt (T3).

## Hors du modèle

Administrateur malveillant, noyau compromis, accès physique au disque non chiffré.
