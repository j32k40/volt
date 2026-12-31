//! Recherche par le sens : tient les vecteurs à jour par rapport à l'index de contenu.

use crate::index::{ContentHit, ContentIndex, Stamp};
use crate::passages;
use crate::vectors::Vectors;

/// Passages donnés au modèle en une fois.
const BATCH: usize = 16;

/// Place dans le travail, quand il est possible de l'arrêter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// Entre deux documents : rien n'est perdu.
    Document,
    /// Au milieu d'un document, qui serait à reprendre depuis le début.
    Passage,
}

/// Change des textes en vecteurs, un par texte. `None` si le modèle est indisponible.
pub type Embed<'a> = dyn Fn(&[&str]) -> Option<Vec<Vec<f32>>> + 'a;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Complete,
    /// Arrêté par `go_on`. Le prochain appel reprendra le reste.
    Interrupted,
    /// `embed` n'a rien donné pour ce document.
    Failed(Vec<u8>, Stamp),
}

/// Oublie les documents qui ont changé ou disparu, puis prépare ceux qui manquent.
/// `go_on` est consulté avant chaque document et chaque lot de passages.
pub fn prepare(
    index: &ContentIndex,
    vectors: &Vectors,
    embed: &Embed,
    go_on: &dyn Fn(At) -> bool,
) -> tantivy::Result<Progress> {
    let wanted = index.known()?;
    vectors.retain(|path, stamp| wanted.get(path) == Some(&stamp))?;
    let ready = vectors.known();
    for (path, stamp) in wanted {
        if ready.contains_key(&path) {
            continue;
        }
        if !go_on(At::Document) {
            return Ok(Progress::Interrupted);
        }
        let text = index.text(&path, stamp)?.unwrap_or_default();
        let ranges = passages::split(&text);
        let mut done = Vec::with_capacity(ranges.len());
        for batch in ranges.chunks(BATCH) {
            if !go_on(At::Passage) {
                return Ok(Progress::Interrupted);
            }
            let texts: Vec<&str> = batch.iter().map(|r| &text[r.clone()]).collect();
            let Some(found) = embed(&texts).filter(|v| v.len() == texts.len()) else {
                return Ok(Progress::Failed(path, stamp));
            };
            done.extend(batch.iter().cloned().zip(found));
        }
        vectors.put(&path, stamp, &done)?;
    }
    Ok(Progress::Complete)
}

/// Documents proches de `query`, le vecteur de la phrase tapée. Un document modifié ou
/// retiré depuis sa préparation n'est pas montré.
pub fn search(
    index: &ContentIndex,
    vectors: &Vectors,
    query: &[f32],
    limit: usize,
    min_score: f32,
    keep: &dyn Fn(&[u8]) -> bool,
) -> tantivy::Result<Vec<ContentHit>> {
    /// Quelques documents changés entre-temps peuvent encore être écartés ci-dessous.
    const SPARE: usize = 20;
    let mut hits = Vec::new();
    for near in vectors.nearest(query, limit + SPARE, min_score, &|path, _| keep(path))? {
        if hits.len() == limit {
            break;
        }
        if let Some(text) = index.text(&near.path, near.stamp)?
            && let Some(passage) = text.get(near.range)
        {
            hits.push(ContentHit {
                path: near.path,
                excerpt: crate::excerpt::start_of(passage),
            });
        }
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vectors::Model;
    use std::cell::Cell;

    const AT: Stamp = Stamp {
        modified: 1,
        size: 1,
    };

    /// Faux modèle : un axe par thème, d'après quelques mots.
    fn embed(texts: &[&str]) -> Option<Vec<Vec<f32>>> {
        let themes = [["garage", "moteur"], ["recette", "farine"]];
        let about = |text: &str, words: &[&str; 2]| words.iter().any(|w| text.contains(w));
        let vector = |t: &&str| themes.iter().map(|w| f32::from(about(t, w))).collect();
        Some(texts.iter().map(vector).collect())
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        index: ContentIndex,
        vectors: Vectors,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let model = Model {
            hash: [1; 32],
            dimension: 2,
        };
        let index = ContentIndex::open(&dir.path().join("content")).unwrap();
        let vectors = Vectors::open(&dir.path().join("sens"), model).unwrap();
        let mut update = index.update().unwrap();
        update.put(b"auto", AT, "Le moteur est réparé.").unwrap();
        update.put(b"pain", AT, "Verser la farine.").unwrap();
        update.put(b"vide", AT, "").unwrap();
        update.commit().unwrap();
        drop(update);
        Fixture {
            _dir: dir,
            index,
            vectors,
        }
    }

    fn found(f: &Fixture, query: &str) -> Vec<(String, String)> {
        let query = embed(&[query]).unwrap().remove(0);
        let hits = search(&f.index, &f.vectors, &query, 5, 0.5, &|_| true).unwrap();
        hits.into_iter()
            .map(|h| (String::from_utf8(h.path).unwrap(), h.excerpt))
            .collect()
    }

    #[test]
    fn finds_a_document_without_its_words() {
        let f = fixture();
        assert_eq!(
            prepare(&f.index, &f.vectors, &embed, &|_| true).unwrap(),
            Progress::Complete
        );
        assert_eq!(
            found(&f, "facture du garage"),
            [("auto".into(), "Le moteur est réparé.".into())]
        );
        assert!(f.index.search("garage", 5).unwrap().is_empty());
    }

    #[test]
    fn prepares_only_what_changed() {
        let f = fixture();
        let count = Cell::new(0);
        let counted = |texts: &[&str]| {
            count.set(count.get() + texts.len());
            embed(texts)
        };
        prepare(&f.index, &f.vectors, &counted, &|_| true).unwrap();
        assert_eq!(count.get(), 2);

        let later = Stamp { modified: 2, ..AT };
        let mut update = f.index.update().unwrap();
        update.put(b"auto", later, "Une recette.").unwrap();
        update.remove(b"pain");
        update.commit().unwrap();
        // Avant même la préparation, l'ancien contenu n'est plus montré.
        assert!(found(&f, "garage").is_empty());
        assert!(found(&f, "recette").is_empty());
        prepare(&f.index, &f.vectors, &counted, &|_| true).unwrap();
        assert_eq!(count.get(), 3);
        assert_eq!(found(&f, "farine").len(), 1);
        assert_eq!(f.vectors.known().len(), 2);
    }

    #[test]
    fn resumes_after_an_interruption_or_a_missing_model() {
        let f = fixture();
        let stopped = prepare(&f.index, &f.vectors, &embed, &|_| false).unwrap();
        assert_eq!(stopped, Progress::Interrupted);
        let missing = prepare(&f.index, &f.vectors, &|_| None, &|_| true).unwrap();
        assert!(matches!(missing, Progress::Failed(..)));
        let short = prepare(&f.index, &f.vectors, &|_| Some(vec![]), &|_| true).unwrap();
        assert!(matches!(short, Progress::Failed(..)));
        assert!(found(&f, "garage").is_empty());
        prepare(&f.index, &f.vectors, &embed, &|_| true).unwrap();
        assert_eq!(found(&f, "garage").len(), 1);
    }
}
