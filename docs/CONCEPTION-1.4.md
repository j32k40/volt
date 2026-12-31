# Volt 1.4 : recherche par le sens

État : conception et socle. Aucun modèle n'est encore choisi, livré ni essayé.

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
| Petit modèle local, dans un processus à part (**retenue**) | privé, comprend les phrases, mémoire rendue après usage | environ 120 Mo à livrer, préparation longue en arrière-plan |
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

## Modèles à comparer

| Modèle | Licence | Taille réduite | Remarque |
| --- | --- | --- | --- |
| `intfloat/multilingual-e5-small` | MIT | 118 Mo | bon en français dans les comparaisons publiées |
| `ibm-granite/granite-embedding-97m-multilingual-r2` | Apache 2.0 | 98 Mo | plus récent |

EmbeddingGemma est écarté : licence particulière et accès sur demande.

Choix sur mesures : qualité sur des questions en français et en anglais, temps par passage,
mémoire, temps de démarrage. Moteur en Rust pur de préférence (`tract`, `rten` ou `candle`),
pour ne pas livrer une bibliothèque C++ de plus.

## Livraison

Installateur séparé pour le modèle, avec sa somme SHA-256, vérifiée avant chaque chargement.
L'installateur ordinaire ne grossit pas.

## Reste à faire

- [x] Découpage, rangement et mise à jour des vecteurs, avec un faux modèle dans les essais.
- [ ] Choisir le modèle et le moteur sur mesures.
- [ ] Processus isolé et chargement du modèle.
- [ ] Seuil de ressemblance, réglage, affichage des résultats.
- [ ] Modèle de menace, fuzzing du fichier de vecteurs, mesures et essais sous Windows.
