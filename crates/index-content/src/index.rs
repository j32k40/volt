//! Index tantivy : ouverture, mise à jour et recherche.

use crate::excerpt;
use std::collections::HashMap;
use std::ops::Bound;
use std::path::Path;
use tantivy::collector::TopDocs;
use tantivy::indexer::NoMergePolicy;
use tantivy::query::{BooleanQuery, InvertedIndexRangeQuery, Query, TermQuery};
use tantivy::schema::{
    BytesOptions, FAST, Field, IndexRecordOption, STORED, Schema, TextFieldIndexing, TextOptions,
    Value,
};
use tantivy::tokenizer::{
    AsciiFoldingFilter, LowerCaser, RemoveLongFilter, SimpleTokenizer, TextAnalyzer,
};
use tantivy::{
    Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, TantivyError, Term, doc,
};

const ANALYZER: &str = "volt";
/// Un seul fil d'indexation, avec le minimum de mémoire admis par tantivy.
const WRITER_MEMORY: usize = 16 << 20;
/// Blocs de documents décompressés gardés par segment.
const CACHED_BLOCKS: usize = 4;
/// Un début de mot plus court désigne trop de mots différents.
const MIN_PREFIX: usize = 3;
/// Mots essayés pour un début de mot, dans chaque partie de l'index. Au-delà, un document
/// peut manquer jusqu'à la lettre suivante : lire les documents de 50 000 mots en « mot… »
/// prendrait plus de 50 ms à chaque frappe.
const MAX_WORDS: u64 = 2_000;
/// Change dès que le schéma ou l'analyse changent : l'index est alors refait.
const VERSION: &str = "1";

/// Ce qui permet de savoir si un fichier a changé depuis son indexation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub modified: u64,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentHit {
    /// Chemin en WTF-8.
    pub path: Vec<u8>,
    pub excerpt: String,
}

#[derive(Clone, Copy)]
struct Fields {
    path: Field,
    modified: Field,
    size: Field,
    body: Field,
}

pub struct ContentIndex {
    index: Index,
    reader: IndexReader,
    fields: Fields,
}

fn schema() -> (Schema, Fields) {
    let mut b = Schema::builder();
    let body = TextOptions::default()
        .set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer(ANALYZER)
                .set_index_option(IndexRecordOption::WithFreqs),
        )
        .set_stored();
    let path = BytesOptions::default()
        .set_indexed()
        .set_fast()
        .set_stored();
    let fields = Fields {
        path: b.add_bytes_field("path", path),
        modified: b.add_u64_field("modified", FAST | STORED),
        size: b.add_u64_field("size", FAST | STORED),
        body: b.add_text_field("body", body),
    };
    (b.build(), fields)
}

fn analyzer() -> TextAnalyzer {
    TextAnalyzer::builder(SimpleTokenizer::default())
        .filter(RemoveLongFilter::limit(64))
        .filter(LowerCaser)
        .filter(AsciiFoldingFilter)
        .build()
}

impl ContentIndex {
    /// Ouvre l'index du dossier `dir`, réservé à Volt. S'il est illisible ou d'une
    /// autre version, il est effacé et recréé vide.
    pub fn open(dir: &Path) -> tantivy::Result<Self> {
        let marker = dir.join("volt-version");
        if std::fs::read_to_string(&marker).is_ok_and(|v| v == VERSION)
            // Un fichier tronqué fait paniquer tantivy au lieu de donner une erreur :
            // les deux cas signifient que l'index est abîmé. La panique libère ses
            // fichiers, et rien de partagé n'a pu rester à moitié modifié.
            && let Ok(Ok(index)) = std::panic::catch_unwind(|| Self::open_existing(dir))
        {
            return Ok(index);
        }
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
        std::fs::create_dir_all(dir)?;
        let (schema, fields) = schema();
        let opened = Self::with(Index::create_in_dir(dir, schema)?, fields)?;
        std::fs::write(marker, VERSION)?;
        Ok(opened)
    }

    fn open_existing(dir: &Path) -> tantivy::Result<Self> {
        let index = Index::open_in_dir(dir)?;
        let (expected, fields) = schema();
        if index.schema() != expected || !index.validate_checksum()?.is_empty() {
            return Err(TantivyError::SchemaError("index altéré".into()));
        }
        Self::with(index, fields)
    }

    fn with(index: Index, fields: Fields) -> tantivy::Result<Self> {
        index.tokenizers().register(ANALYZER, analyzer());
        // Relu par `commit` : la surveillance automatique réveillerait le processeur
        // deux fois par seconde, même sans aucun dossier choisi.
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .doc_store_cache_num_blocks(CACHED_BLOCKS)
            .try_into()?;
        Ok(Self {
            index,
            reader,
            fields,
        })
    }

    pub fn len(&self) -> u64 {
        self.reader.searcher().num_docs()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn update(&self) -> tantivy::Result<Update<'_>> {
        let writer = self.index.writer_with_num_threads(1, WRITER_MEMORY)?;
        Ok(Update {
            owner: self,
            writer,
        })
    }

    /// Fichiers déjà indexés, avec leur état au moment de l'indexation.
    pub fn known(&self) -> tantivy::Result<HashMap<Vec<u8>, Stamp>> {
        let searcher = self.reader.searcher();
        let mut out = HashMap::new();
        for segment in searcher.segment_readers() {
            let fast = segment.fast_fields();
            let paths = fast.bytes("path")?;
            let (modified, size) = (fast.u64("modified")?, fast.u64("size")?);
            for id in segment.doc_ids_alive() {
                let mut path = Vec::new();
                if let Some(paths) = &paths
                    && let Some(ord) = paths.term_ords(id).next()
                {
                    paths.ord_to_bytes(ord, &mut path)?;
                }
                let stamp = Stamp {
                    modified: modified.first(id).unwrap_or(0),
                    size: size.first(id).unwrap_or(0),
                };
                out.insert(path, stamp);
            }
        }
        Ok(out)
    }

    /// Vrai si l'index contient ce fichier, ou un fichier de ce dossier.
    pub fn knows(&self, path: &[u8]) -> bool {
        let searcher = self.reader.searcher();
        searcher.segment_readers().iter().any(|segment| {
            let Ok(index) = segment.inverted_index(self.fields.path) else {
                return false;
            };
            let from = Term::from_field_bytes(self.fields.path, path);
            let range = index.terms().range().ge(from.serialized_value_bytes());
            range
                .into_stream()
                .is_ok_and(|mut terms| terms.advance() && crate::sync::is_inside(terms.key(), path))
        })
    }

    /// Texte d'un document, s'il n'a pas changé depuis `stamp`.
    pub fn text(&self, path: &[u8], stamp: Stamp) -> tantivy::Result<Option<String>> {
        let f = self.fields;
        let searcher = self.reader.searcher();
        let query = TermQuery::new(
            Term::from_field_bytes(f.path, path),
            IndexRecordOption::Basic,
        );
        let found = searcher.search(&query, &TopDocs::with_limit(1).order_by_score())?;
        let Some((_, at)) = found.first() else {
            return Ok(None);
        };
        let doc: TantivyDocument = searcher.doc(*at)?;
        let number = |field| doc.get_first(field).and_then(|v| v.as_u64());
        if (number(f.modified), number(f.size)) != (Some(stamp.modified), Some(stamp.size)) {
            return Ok(None);
        }
        let body = doc.get_first(f.body).and_then(|v| v.as_str());
        Ok(Some(body.unwrap_or_default().to_owned()))
    }

    /// Documents contenant tous les mots ; le dernier peut être incomplet.
    pub fn search(&self, query: &str, limit: usize) -> tantivy::Result<Vec<ContentHit>> {
        let words = self.words(query)?;
        let Some((last, complete)) = words.split_last() else {
            return Ok(Vec::new());
        };
        if limit == 0 {
            return Ok(Vec::new());
        }
        let term = |w: &str| Term::from_field_text(self.fields.body, w);
        let mut parts: Vec<Box<dyn Query>> = complete
            .iter()
            .map(|w| Box::new(TermQuery::new(term(w), IndexRecordOption::WithFreqs)) as _)
            .collect();
        // Un mot entier compte plus qu'un simple début de mot.
        let exact = TermQuery::new(term(last), IndexRecordOption::WithFreqs);
        if last.chars().count() >= MIN_PREFIX {
            let end = Term::from_field_text(self.fields.body, &format!("{last}\u{10FFFF}"));
            let mut prefix =
                InvertedIndexRangeQuery::new(Bound::Included(term(last)), Bound::Excluded(end));
            prefix.limit(MAX_WORDS);
            parts.push(Box::new(BooleanQuery::union(vec![
                Box::new(exact),
                Box::new(prefix),
            ])));
        } else {
            parts.push(Box::new(exact));
        }
        let query = BooleanQuery::intersection(parts);

        let searcher = self.reader.searcher();
        let top = searcher.search(&query, &TopDocs::with_limit(limit).order_by_score())?;
        top.into_iter()
            .map(|(_, at)| {
                let doc: TantivyDocument = searcher.doc(at)?;
                let path = doc.get_first(self.fields.path).and_then(|v| v.as_bytes());
                let body = doc.get_first(self.fields.body).and_then(|v| v.as_str());
                Ok(ContentHit {
                    path: path.unwrap_or_default().to_vec(),
                    excerpt: excerpt::around(body.unwrap_or(""), &words).unwrap_or_default(),
                })
            })
            .collect()
    }

    fn words(&self, query: &str) -> tantivy::Result<Vec<String>> {
        let mut analyzer = self.index.tokenizer_for_field(self.fields.body)?;
        let mut stream = analyzer.token_stream(query);
        let mut words = Vec::new();
        stream.process(&mut |t| words.push(t.text.clone()));
        Ok(words)
    }
}

/// Modifications en cours, visibles après `commit`.
pub struct Update<'a> {
    owner: &'a ContentIndex,
    writer: IndexWriter,
}

impl Update<'_> {
    pub fn put(&mut self, path: &[u8], stamp: Stamp, body: &str) -> tantivy::Result<()> {
        self.remove(path);
        let f = self.owner.fields;
        self.writer.add_document(doc!(
            f.path => path,
            f.modified => stamp.modified,
            f.size => stamp.size,
            f.body => body,
        ))?;
        Ok(())
    }

    pub fn remove(&mut self, path: &[u8]) {
        self.writer
            .delete_term(Term::from_field_bytes(self.owner.fields.path, path));
    }

    pub fn commit(&mut self) -> tantivy::Result<()> {
        self.writer.commit()?;
        self.owner.reader.reload()
    }

    /// Efface pour de bon les textes retirés : tantivy les marque seulement, et ils
    /// resteraient lisibles dans ses fichiers.
    pub fn erase_removed(self) -> tantivy::Result<()> {
        // tantivy regroupe de lui-même les petites parties après un enregistrement. Viser
        // une partie qu'il regroupe au même moment ferait échouer l'un des deux.
        self.writer.wait_merging_threads()?;
        let mut writer: IndexWriter = self.owner.index.writer_with_num_threads(1, WRITER_MEMORY)?;
        writer.set_merge_policy(Box::new(NoMergePolicy));
        for segment in self.owner.index.searchable_segment_metas()? {
            if segment.has_deletes() {
                writer.merge(&[segment.id()]).wait()?;
            }
        }
        // Les anciens fichiers ne sont supprimés que s'ils ne sont plus lus.
        self.owner.reader.reload()?;
        writer.garbage_collect_files().wait()?;
        Ok(())
    }
}
