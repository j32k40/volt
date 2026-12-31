# Volt 1.4 : recherche par le sens

État : codée, essayée sous Windows et relue.

## But

Trouver un document par son idée, même sans ses mots : « facture du garage » doit
trouver un texte qui parle de « réparation auto ». Tout se passe sur l'ordinateur.

## Règles

- Facultative et désactivée au départ.
- Aucune connexion réseau : Volt ne télécharge jamais le modèle.
- Seulement les documents des dossiers choisis, déjà lus par l'index de contenu.
- Les résultats par mots passent avant et ne ralentissent pas.
- Au repos : aucun modèle en mémoire, les objectifs de SPEC.md restent valables.
- Pas de réponse rédigée ni de résumé : Volt trouve des documents, il n'écrit pas.

## Approches

| Approche | Avantage | Inconvénient |
| --- | --- | --- |
| Petit modèle local, dans un processus à part (**retenue**) | privé, comprend les phrases, mémoire rendue après usage | environ 100 Mo à livrer, préparation longue en arrière-plan |
| Vecteurs de mots, sans réseau de neurones | très rapide | 512 Mo pour le modèle multilingue trouvé, comprend mal les phrases |
| Service en ligne | meilleurs modèles | payant, envoie les documents ailleurs, contraire à SPEC.md |

## Parcours d'un document

1. L'index de contenu garde déjà le texte de chaque document.
2. Le texte est coupé en passages (`passages.rs`), aux fins de paragraphe ou de phrase.
3. Un processus isolé, sans réseau ni fichiers, change chaque passage en vecteur.
4. Les vecteurs sont rangés dans un fichier (`vectors.rs`), à côté de l'index de contenu et
   avec les mêmes droits d'accès.

À la recherche, la phrase tapée devient un vecteur, comparé à tous les autres. Le fichier est
lu par morceaux : il n'occupe pas la mémoire entre deux recherches.

Un vecteur laisse deviner le sujet du texte : il est donc aussi privé que lui. Celui d'un
document modifié, supprimé ou retiré est effacé du fichier, et n'est jamais montré entre-temps.

## Modèle retenu

Comparés sur trente questions en français et en anglais, sans mot commun avec le bon texte, sur
une machine virtuelle Linux de 6 cœurs :

| | `multilingual-e5-small` | `granite-embedding-97m-multilingual-r2` |
| --- | --- | --- |
| Licence | MIT | Apache 2.0 |
| Bon document en premier | 21 / 30 | **23 / 30** |
| Bon document dans les trois premiers | 26 / 30 | **27 / 30** |
| Mémoire une fois chargé | 429 Mo | **272 Mo** |
| Passage de 1 000 octets | 683 ms | **524 ms** |

Granite est retenu, avec le moteur `rten`, en Rust. Trente questions suffisent pour choisir, pas
pour annoncer une qualité.

**Piège corrigé.** Tels que publiés, ces modèles donnent des résultats faux sur les processeurs
sans instructions VNNI : leurs entiers de 8 bits débordent. Granite tombait à 0 / 30.
`packaging/modele.py` prépare une version sans débordement, la même pour tous les processeurs.

## Utilisation

Rien ne se lance sans l'utilisateur :

1. il installe le module séparé, puis coche le réglage ;
2. Volt prépare les documents en arrière-plan, sur secteur seulement ;
3. il tape « sens » suivi d'une idée, ou choisit « Chercher par le sens » sous les résultats.

Le modèle est chargé à la première recherche et rend sa mémoire après deux minutes.

## Livraison

`volt-1.4.0-sense-setup.exe`, ou `-sense-portable.zip` à décompresser à côté de `volt.exe`.
L'installateur ordinaire ne grossit pas. Le modèle est téléchargé pendant la fabrication, à une
révision fixe et avec son empreinte vérifiée ; Volt lui-même ne télécharge rien.

## Reste à faire

- [x] Découpage, rangement et mise à jour des vecteurs.
- [x] Choix du modèle et du moteur sur mesures.
- [x] Processus isolé, réglage, affichage et installateur séparé.
- [x] Modèle de menace, fuzzing du fichier de vecteurs, mesures sous Windows.
- [x] Relecture indépendante (Y1 à Y20 dans [REVIEW.md](REVIEW.md)).
- [ ] Contrôle des corrections, puis publication.
