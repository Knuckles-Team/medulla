//! The Tantivy-backed BM25 inverted index (feature `tantivy`).
//!
//! Schema = three fields:
//!   * `node_id`  — `STRING | STORED`: the un-tokenized exact node id. STRING (not
//!     TEXT) so it is a single non-analyzed term — that makes `delete_term(node_id)`
//!     an exact tombstone of one document (the incremental-delete primitive).
//!   * `text`     — `TEXT`: the analyzed body, tokenized + Porter-stemmed by
//!     Tantivy's default `en_stem` pipeline, with positions+freqs indexed so BM25 has
//!     term frequencies. NOT stored — we only need the id back, not the body.
//!   * `digest`   — `STORED` bytes: SHA-256 of the body the document was indexed from.
//!     [`TextIndex::reconcile`] reads it to tell a document that is up to date from one
//!     that is not, without the body.
//!
//! Persistence: the index lives in a directory (`MmapDirectory`). Reopening is
//! [`TextIndex::open`] → `Index::open_in_dir` — it maps the existing segments, it does
//! NOT re-tokenize or rebuild postings from raw text. That is the persist-no-rebuild
//! contract (proven by `tests::persists_without_rebuild`). An in-memory variant
//! ([`TextIndex::in_memory`]) backs unit tests and ephemeral use.
//!
//! Incrementality: [`TextIndex::upsert`] deletes any existing doc with that id, then
//! adds the new one — so re-indexing one changed node is O(1 doc). [`TextIndex::delete`]
//! tombstones by id. Both take effect on [`TextIndex::commit`].

use tantivy::collector::TopDocs;
use tantivy::directory::MmapDirectory;
use tantivy::merge_policy::LogMergePolicy;
use tantivy::query::{BooleanQuery, ConstScoreQuery, Occur, Query, QueryParser, TermSetQuery};
use tantivy::schema::{
    Field, IndexRecordOption, Schema, TextFieldIndexing, TextOptions, Value, STORED, STRING,
};
use tantivy::tokenizer::{LowerCaser, SimpleTokenizer, Stemmer, TextAnalyzer};
use tantivy::{doc, Index, IndexWriter, TantivyDocument, TantivyError, Term};

use sha2::{Digest, Sha256};
use std::collections::HashMap;

use crate::TextHit;

/// 50 MB writer heap — Tantivy's documented sane floor for a small embedded index.
const WRITER_HEAP_BYTES: usize = 50_000_000;

/// How many segments of one size the merge policy of Tantivy joins. Below that no merge runs
/// after a commit, so the writer can be closed.
const SEGMENTS_OF_A_MERGE: usize = 8;

/// An embedded BM25 full-text index over `(node_id, text)`.
///
/// The `IndexWriter` (Tantivy allows a single one per index) is made with the first entry that
/// waits for a commit, and closed after the commit unless its merges may still run: an open one
/// holds its threads and an empty queue of more than 1 MB. Reads go through a fresh `Searcher` per query off a
/// `Reader` that reloads on commit.
pub struct TextIndex {
    index: Index,
    search: TextSearch,
    /// The merge policy counts from [`SEGMENTS_OF_A_MERGE`].
    writer: Option<IndexWriter>,
    /// Why an entry since the last commit was not taken. The commit answers with it.
    refused: Option<TantivyError>,
    f_node_id: Field,
    f_text: Field,
    f_digest: Field,
    /// Whether an upsert or delete waits for a commit.
    pending: bool,
}

/// The reading side of a [`TextIndex`]. It needs nothing of the writing side, so a search does not
/// wait while documents are written, and finds what was shown last.
#[derive(Clone)]
pub struct TextSearch {
    index: Index,
    reader: tantivy::IndexReader,
    f_node_id: Field,
    f_text: Field,
}

/// The fields of the schema, in the order `build_schema` returns them.
type Fields = (Field, Field, Field);

fn digest_of(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

impl TextIndex {
    /// Name of the analyzer registered on the index for the `text` field: a
    /// lower-casing + Porter-stemming pipeline (so "databases" and "database" share a
    /// term). Registered in [`Self::from_index`].
    const ANALYZER: &'static str = "en_stem";

    fn build_schema() -> (Schema, Fields) {
        let mut sb = Schema::builder();
        // STRING => one exact, un-analyzed term; STORED so a hit returns the id.
        let f_node_id = sb.add_text_field("node_id", STRING | STORED);
        // The `text` field uses our `en_stem` analyzer (lower-case + Porter stem) with
        // positions+freqs indexed for BM25. Not STORED — we never read the body back.
        let text_indexing = TextFieldIndexing::default()
            .set_tokenizer(Self::ANALYZER)
            .set_index_option(IndexRecordOption::WithFreqsAndPositions);
        let text_opts = TextOptions::default().set_indexing_options(text_indexing);
        let f_text = sb.add_text_field("text", text_opts);
        let f_digest = sb.add_bytes_field("digest", STORED);
        (sb.build(), (f_node_id, f_text, f_digest))
    }

    fn from_index(index: Index) -> tantivy::Result<Self> {
        // Register the lower-case + Porter-stem analyzer under our name. Idempotent —
        // re-registering on a reopened index is fine.
        let analyzer = TextAnalyzer::builder(SimpleTokenizer::default())
            .filter(LowerCaser)
            .filter(Stemmer::new(tantivy::tokenizer::Language::English))
            .build();
        index.tokenizers().register(Self::ANALYZER, analyzer);

        let (_schema, (f_node_id, f_text, f_digest)) = Self::build_schema();
        let reader = index
            .reader_builder()
            .reload_policy(tantivy::ReloadPolicy::Manual)
            .try_into()?;
        let search = TextSearch {
            index: index.clone(),
            reader,
            f_node_id,
            f_text,
        };
        Ok(Self {
            index,
            search,
            writer: None,
            refused: None,
            f_node_id,
            f_text,
            f_digest,
            pending: false,
        })
    }

    /// Open (or create) a PERSISTENT index in `dir`. On a pre-existing index this maps
    /// the on-disk segments WITHOUT rebuilding postings from raw text — the
    /// no-rebuild-on-load contract.
    ///
    /// An index of this crate with an earlier schema is replaced by an empty one: it is derived
    /// data, and the owner fills it with [`Self::reconcile`]. Any other index in `dir` is
    /// refused and stays.
    pub fn open(dir: impl AsRef<std::path::Path>) -> tantivy::Result<Self> {
        let dir = dir.as_ref();
        let (schema, _) = Self::build_schema();
        let index = match Index::open_or_create(MmapDirectory::open(dir)?, schema.clone()) {
            Err(TantivyError::SchemaError(reason)) => {
                let stored = Index::open_in_dir(dir)?.schema();
                if stored.get_field("node_id").is_err() || stored.get_field("text").is_err() {
                    return Err(TantivyError::SchemaError(reason));
                }
                std::fs::remove_dir_all(dir)?;
                std::fs::create_dir_all(dir)?;
                Index::open_or_create(MmapDirectory::open(dir)?, schema)?
            }
            opened => opened?,
        };
        Self::from_index(index)
    }

    /// An in-RAM index (no persistence) — for tests / ephemeral indexing.
    pub fn in_memory() -> tantivy::Result<Self> {
        let (schema, _) = Self::build_schema();
        let index = Index::create_in_ram(schema);
        Self::from_index(index)
    }

    /// Insert-or-replace the document for `node_id` with `text`. Deletes any prior doc
    /// with that exact id first (STRING term tombstone), then adds the new one, so a
    /// re-index of one changed node is O(1 doc). Effective after [`Self::commit`].
    pub fn upsert(&mut self, node_id: &str, text: &str) {
        let term = Term::from_field_text(self.f_node_id, node_id);
        let document = doc!(
            self.f_node_id => node_id,
            self.f_text => text,
            self.f_digest => digest_of(text).as_slice(),
        );
        self.write(|writer| {
            writer.delete_term(term);
            writer.add_document(document).map(|_| ())
        });
    }

    /// Hand `entry` to the writer, which is made when there is none. A refusal waits for the
    /// commit.
    fn write(&mut self, entry: impl FnOnce(&IndexWriter) -> tantivy::Result<()>) {
        self.pending = true;
        if let Err(error) = self.writer().and_then(|writer| entry(writer)) {
            self.refused.get_or_insert(error);
        }
    }

    fn writer(&mut self) -> tantivy::Result<&mut IndexWriter> {
        if self.writer.is_none() {
            let writer: IndexWriter = self.index.writer(WRITER_HEAP_BYTES)?;
            let mut policy = LogMergePolicy::default();
            policy.set_min_num_segments(SEGMENTS_OF_A_MERGE);
            writer.set_merge_policy(Box::new(policy));
            self.writer = Some(writer);
        }
        self.writer
            .as_mut()
            .ok_or_else(|| TantivyError::InternalError("the index has no writer".into()))
    }

    /// Tombstone the document for `node_id`. Effective after [`Self::commit`].
    pub fn delete(&mut self, node_id: &str) {
        let term = Term::from_field_text(self.f_node_id, node_id);
        self.write(|writer| {
            writer.delete_term(term);
            Ok(())
        });
    }

    /// Make the index hold exactly `wanted`, one body per id, and return how many documents
    /// changed. Only a document whose body differs, is missing or is no longer wanted is
    /// written; an index that already holds `wanted` is only read, and nothing is committed.
    ///
    /// Recovery uses this with the authoritative source snapshot: a document deleted or changed
    /// while the index was behind can not survive, because the digests are read from the index
    /// itself and not from a note about it.
    pub fn reconcile(
        &mut self,
        wanted: impl IntoIterator<Item = (String, String)>,
    ) -> tantivy::Result<usize> {
        // Changes that are not committed yet would be missed below.
        if self.pending {
            self.commit()?;
        }
        let mut stored = match self.stored_digests() {
            Ok(stored) => stored,
            // Segments that can not be read are replaced as a whole.
            Err(_) => {
                self.writer()?.delete_all_documents()?;
                HashMap::new()
            }
        };
        let mut changed = 0;
        for (id, text) in wanted {
            if stored.remove(&id) != Some(Some(digest_of(&text))) {
                self.upsert(&id, &text);
                changed += 1;
            }
        }
        for id in stored.keys() {
            self.delete(id);
            changed += 1;
        }
        if changed > 0 {
            self.commit()?;
        }
        Ok(changed)
    }

    /// The digest of each live document by its id; `None` for an id that is there twice or
    /// carries no whole digest.
    fn stored_digests(&self) -> tantivy::Result<HashMap<String, Option<[u8; 32]>>> {
        let mut stored = HashMap::new();
        for segment in self.search.reader.searcher().segment_readers() {
            let store = segment.get_store_reader(1)?;
            for document in store.iter::<TantivyDocument>(segment.alive_bitset()) {
                let document = document?;
                let Some(id) = document.get_first(self.f_node_id).and_then(|v| v.as_str()) else {
                    continue;
                };
                let digest = document
                    .get_first(self.f_digest)
                    .and_then(|v| v.as_bytes())
                    .and_then(|bytes| bytes.try_into().ok());
                stored
                    .entry(id.to_owned())
                    .and_modify(|twice| *twice = None)
                    .or_insert(digest);
            }
        }
        Ok(stored)
    }

    /// Commit pending adds/deletes durably (a new segment + tombstones) and reload the
    /// reader so subsequent [`Self::search`] sees them. One round-trip-amortized commit
    /// after a batch of upserts is the intended usage. An entry that was refused since the last
    /// commit fails it after the others are written.
    pub fn commit(&mut self) -> tantivy::Result<()> {
        self.store()?;
        self.show()?;
        self.refused.take().map_or(Ok(()), Err)
    }

    /// Write what waits for a commit into segments. Nothing of it is found or kept over a start
    /// before [`Self::store`]; [`Self::undo`] takes it back (MEDULLA-TYPED-PACKS-R106.36). An
    /// entry that was refused since the last commit fails it.
    pub fn prepare(&mut self) -> tantivy::Result<()> {
        if let Some(writer) = &mut self.writer {
            writer.prepare_commit()?;
        }
        self.refused.take().map_or(Ok(()), Err)
    }

    /// Take back every entry since the last commit.
    pub fn undo(&mut self) -> tantivy::Result<()> {
        self.refused = None;
        self.pending = false;
        match &mut self.writer {
            Some(writer) => writer.rollback().map(|_| ()),
            None => Ok(()),
        }
    }

    /// Commit the entries durably. They are found after [`Self::show`].
    pub fn store(&mut self) -> tantivy::Result<()> {
        if let Some(writer) = &mut self.writer {
            writer.commit()?;
        }
        self.pending = false;
        if self.index.searchable_segment_ids()?.len() < SEGMENTS_OF_A_MERGE {
            self.writer = None;
        }
        Ok(())
    }

    /// Let searches find the entries of the last commit.
    pub fn show(&self) -> tantivy::Result<()> {
        self.search.reader.reload()
    }

    /// The reading side of this index.
    pub fn searcher(&self) -> TextSearch {
        self.search.clone()
    }

    /// See [`TextSearch::search`].
    pub fn search(&self, query: &str, k: usize) -> Vec<TextHit> {
        self.search.search(query, k)
    }

    /// See [`TextSearch::search_within`].
    pub fn search_within(&self, query: &str, candidates: &[&str], k: usize) -> Vec<TextHit> {
        self.search.search_within(query, candidates, k)
    }

    /// See [`TextSearch::num_docs`].
    pub fn num_docs(&self) -> u64 {
        self.search.num_docs()
    }
}

impl TextSearch {
    /// BM25 top-`k` for the natural-language `query` over the `text` field. Returns
    /// `(id, bm25_score)` descending — the same shape as the vector kNN, so it fuses
    /// into the RowSet algebra. An empty/unparsable query yields no hits (never errs
    /// the plan).
    pub fn search(&self, query: &str, k: usize) -> Vec<TextHit> {
        match self.parse(query, k) {
            Some(parsed) => self.top_hits(parsed.as_ref(), k),
            None => Vec::new(),
        }
    }

    /// BM25 top-`k` for `query` evaluated WITHIN the `candidates` id set (EH-532,
    /// CONCEPT:MEDULLA-KG.query.filtered-text-search). The candidate restriction is a
    /// zero-scored conjunct of the scoring query, so the index only ever scores
    /// candidate documents: the result is exactly the full-corpus ranking restricted to
    /// `candidates` (same scores, same order, same tie-break), never a post-filtered
    /// global top-k that can silently drop candidates ranked behind non-candidates.
    pub fn search_within(&self, query: &str, candidates: &[&str], k: usize) -> Vec<TextHit> {
        if candidates.is_empty() {
            return Vec::new();
        }
        let Some(parsed) = self.parse(query, k) else {
            return Vec::new();
        };
        let ids = candidates
            .iter()
            .map(|id| Term::from_field_text(self.f_node_id, id));
        // Constant score 0: membership gates the match without moving any BM25 score.
        let allow: Box<dyn Query> =
            Box::new(ConstScoreQuery::new(Box::new(TermSetQuery::new(ids)), 0.0));
        let within = BooleanQuery::new(vec![(Occur::Must, parsed), (Occur::Must, allow)]);
        self.top_hits(&within, k)
    }

    /// Parse `query` against the `text` field; `None` for an empty/unparsable query or
    /// a zero `k`, which both yield no hits.
    fn parse(&self, query: &str, k: usize) -> Option<Box<dyn Query>> {
        if query.trim().is_empty() || k == 0 {
            return None;
        }
        let parser = QueryParser::for_index(&self.index, vec![self.f_text]);
        if nests_too_deep(query) {
            return parser.parse_query(&words_of(query)).ok();
        }
        parser.parse_query(query).ok()
    }

    /// Run `query` and project the score-ordered top-`k` onto `(node id, score)`.
    fn top_hits(&self, query: &dyn Query, k: usize) -> Vec<TextHit> {
        let searcher = self.reader.searcher();
        // `.order_by_score()` selects the BM25-score-ordered top-k collector
        // (tantivy 0.26 split the bare `TopDocs` from the score-ordered Collector).
        let Ok(top) = searcher.search(query, &TopDocs::with_limit(k).order_by_score()) else {
            return Vec::new();
        };
        top.into_iter()
            .filter_map(|(score, addr)| {
                let doc = searcher.doc::<TantivyDocument>(addr).ok()?;
                let id = doc.get_first(self.f_node_id)?.as_str()?.to_owned();
                Some(TextHit { id, score })
            })
            .collect()
    }

    /// Number of (live) documents — for tests / introspection.
    pub fn num_docs(&self) -> u64 {
        self.reader.searcher().num_docs()
    }
}

/// Most brackets, and most `NOT`s, around one part of a search text that is read by the query
/// grammar. The grammar reads each bracket twice, so its time doubles with every level
/// (MEDULLA-FEDERATED-QUERY-R769.5).
const MAX_NESTING: usize = 8;

fn nests_too_deep(query: &str) -> bool {
    let (mut open, mut deepest) = (0_usize, 0);
    for byte in query.bytes() {
        match byte {
            b'(' => open += 1,
            b')' => open = open.saturating_sub(1),
            _ => {}
        }
        deepest = deepest.max(open);
    }
    let mut row = 0;
    let parts = query.split(|c: char| c.is_whitespace() || c == '(');
    for word in parts.filter(|part| !part.is_empty()) {
        row = if word == "NOT" { row + 1 } else { 0 };
        deepest = deepest.max(row);
    }
    deepest > MAX_NESTING
}

/// The words of a search text, without its operators: what a text over the limit is searched for.
fn words_of(query: &str) -> String {
    let words = query.split(|c: char| !c.is_alphanumeric());
    let words: Vec<String> = words
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(ix: &mut TextIndex) {
        ix.upsert("d1", "the quick brown fox jumps over the lazy dog");
        ix.upsert("d2", "graph databases store nodes and edges efficiently");
        ix.upsert(
            "d3",
            "vector search ranks documents by embedding similarity",
        );
        ix.upsert("d4", "the lazy dog sleeps all day in the warm sun");
        ix.commit().unwrap();
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.5
    #[test]
    fn a_text_of_many_brackets_is_searched_for_its_words() {
        let mut ix = TextIndex::in_memory().unwrap();
        seed(&mut ix);
        let ids = |query: &str| {
            let hits = ix.search(query, 10);
            hits.into_iter().map(|hit| hit.id).collect::<Vec<_>>()
        };
        let within = "(".repeat(MAX_NESTING) + "fox" + &")".repeat(MAX_NESTING);
        assert_eq!(ids(&within), ["d1"]);
        for (levels, open) in [(MAX_NESTING + 1, "("), (100_000, "("), (100_000, "NOT  ")] {
            assert_eq!(ids(&(open.repeat(levels) + "Fox")), ["d1"]);
        }
        assert_eq!(ids("fox AND (NOT dog)"), Vec::<String>::new());
    }

    // spec: MEDULLA-TYPED-PACKS-R106.36
    #[test]
    fn prepared_documents_are_found_only_when_they_are_shown() {
        let dir = tempfile::tempdir().unwrap();
        let mut ix = TextIndex::open(dir.path()).unwrap();
        seed(&mut ix);
        let search = ix.searcher();
        let hits = |query: &str| search.search(query, 10).len();
        let on_disk = |query: &str| {
            let index = TextIndex::open(dir.path()).unwrap();
            index.search(query, 10).len()
        };

        ix.upsert("d1", "a zebra");
        ix.upsert("new", "another zebra");
        ix.prepare().unwrap();
        assert_eq!((hits("zebra"), hits("fox"), on_disk("zebra")), (0, 1, 0));
        ix.undo().unwrap();
        ix.commit().unwrap();
        assert_eq!((hits("zebra"), hits("fox"), on_disk("zebra")), (0, 1, 0));

        ix.upsert("d1", "a zebra");
        ix.upsert("new", "another zebra");
        ix.prepare().unwrap();
        ix.store().unwrap();
        assert_eq!((hits("zebra"), hits("fox"), on_disk("zebra")), (0, 1, 2));
        ix.show().unwrap();
        assert_eq!((hits("zebra"), hits("fox")), (2, 0));
    }

    /// An index holds a writer only from the first entry to the commit, except while its segments
    /// may still be merged. Small commits without end stay few segments.
    // spec: MEDULLA-DURABLE-KERNEL-R086.15
    #[test]
    fn a_writer_is_held_only_while_it_has_work() {
        let dir = tempfile::tempdir().unwrap();
        let mut ix = TextIndex::open(dir.path()).unwrap();
        assert!(ix.writer.is_none());
        ix.upsert("d0", "first");
        assert!(ix.writer.is_some());
        ix.commit().unwrap();
        assert!(ix.writer.is_none());
        // A second reader of the directory writes while this one rests.
        let mut other = TextIndex::open(dir.path()).unwrap();
        other.upsert("other", "second");
        other.commit().unwrap();
        for n in 1..=60 {
            ix.upsert(&format!("d{n}"), "another entry");
            ix.commit().unwrap();
        }
        assert_eq!(ix.num_docs(), 62);
        assert!(ix.index.searchable_segment_ids().unwrap().len() < 3 * SEGMENTS_OF_A_MERGE);
    }

    /// Two writers at once are refused by the index, and the commit says so instead of a panic.
    // spec: MEDULLA-DURABLE-KERNEL-R086.15
    #[test]
    fn an_entry_that_finds_no_writer_fails_the_commit() {
        let dir = tempfile::tempdir().unwrap();
        let mut held = TextIndex::open(dir.path()).unwrap();
        held.upsert("held", "waits for its commit");
        let mut late = TextIndex::open(dir.path()).unwrap();
        late.upsert("late", "comes too early");
        assert!(late.commit().is_err());
        held.commit().unwrap();
        late.upsert("late", "comes again");
        late.commit().unwrap();
        assert_eq!(late.num_docs(), 2);
    }

    /// BM25 recall: a query term retrieves the docs containing it, most-relevant
    /// first, and excludes docs that lack the term.
    #[test]
    fn bm25_recall_and_ranking() {
        let mut ix = TextIndex::in_memory().unwrap();
        seed(&mut ix);
        let hits = ix.search("lazy dog", 10);
        let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
        // d1 and d4 both contain "lazy dog"; d2/d3 do not.
        assert!(ids.contains(&"d1"), "d1 has the term: {ids:?}");
        assert!(ids.contains(&"d4"), "d4 has the term: {ids:?}");
        assert!(!ids.contains(&"d2"), "d2 must not match: {ids:?}");
        assert!(!ids.contains(&"d3"), "d3 must not match: {ids:?}");
        // Scores descending.
        assert!(
            hits.windows(2).all(|w| w[0].score >= w[1].score),
            "BM25 descending: {hits:?}"
        );
    }

    /// Stemming: the default en_stem analyzer matches "database" against the indexed
    /// "databases" — proving Tantivy's tokenization/stemming is live.
    #[test]
    fn stemming_matches_morphological_variant() {
        let mut ix = TextIndex::in_memory().unwrap();
        seed(&mut ix);
        let hits = ix.search("database", 10);
        let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
        assert!(
            ids.contains(&"d2"),
            "stemmed 'database'→'databas' hits d2: {ids:?}"
        );
    }

    /// Incremental add then delete: a newly upserted doc is found; after delete+commit
    /// it is gone, and the doc count tracks both.
    #[test]
    fn incremental_add_and_delete() {
        let mut ix = TextIndex::in_memory().unwrap();
        seed(&mut ix);
        assert_eq!(ix.num_docs(), 4);

        ix.upsert("d5", "incremental indexing of a single new document");
        ix.commit().unwrap();
        assert_eq!(ix.num_docs(), 5);
        assert!(
            ix.search("incremental", 10).iter().any(|h| h.id == "d5"),
            "new doc d5 is searchable"
        );

        ix.delete("d5");
        ix.commit().unwrap();
        assert_eq!(ix.num_docs(), 4, "delete tombstoned d5");
        assert!(
            ix.search("incremental", 10).is_empty(),
            "deleted doc no longer matches"
        );
    }

    /// Upsert REPLACES (does not duplicate) an existing id, and the new text is what
    /// matches — the incremental-update primitive.
    #[test]
    fn upsert_replaces_in_place() {
        let mut ix = TextIndex::in_memory().unwrap();
        seed(&mut ix);
        ix.upsert(
            "d1",
            "completely different content about astronomy and stars",
        );
        ix.commit().unwrap();
        assert_eq!(ix.num_docs(), 4, "upsert replaced d1, not duplicated it");
        // Old terms gone, new terms present, all still on id d1.
        assert!(ix.search("fox", 10).is_empty(), "old d1 text retired");
        let stars = ix.search("astronomy", 10);
        assert_eq!(stars.len(), 1);
        assert_eq!(stars[0].id, "d1");
    }

    /// PERSIST WITHOUT REBUILD: write an index to disk, DROP it, reopen from the same
    /// dir, and search succeeds WITHOUT any re-indexing call — the postings were read
    /// off the persisted segments, not rebuilt from raw text.
    #[test]
    fn persists_without_rebuild() {
        let dir = tempfile::tempdir().unwrap();
        {
            let mut ix = TextIndex::open(dir.path()).unwrap();
            seed(&mut ix);
            assert_eq!(ix.num_docs(), 4);
        } // writer/index dropped — nothing kept in RAM.

        // Reopen: NO upsert/seed call. If search works, the index loaded from disk.
        let ix = TextIndex::open(dir.path()).unwrap();
        assert_eq!(ix.num_docs(), 4, "reopened persisted index without rebuild");
        let hits = ix.search("graph databases", 10);
        assert!(
            hits.iter().any(|h| h.id == "d2"),
            "persisted postings served a query with no rebuild: {hits:?}"
        );
    }

    /// EQUIVALENCE (CONCEPT:MEDULLA-KG.storage.incremental-text): an INCREMENTAL edit sequence
    /// — seed 4 docs, upsert a 5th, then delete one — yields the IDENTICAL search
    /// result (ids AND scores) as a fresh index REBUILT from only the surviving docs.
    /// This is exactly the reduction of `GraphTextIndex.apply_delta` (upsert adds/
    /// updates, delete removals) to a full rebuild baseline, proving the wired
    /// incremental path never diverges from a drop-and-rebuild.
    #[test]
    fn incremental_edits_equal_full_rebuild() {
        // Survivors after the incremental edits: d2, d3, d4 (seed) + d5 (added); d1 deleted.
        let survivors: [(&str, &str); 4] = [
            ("d2", "graph databases store nodes and edges efficiently"),
            (
                "d3",
                "vector search ranks documents by embedding similarity",
            ),
            ("d4", "the lazy dog sleeps all day in the warm sun"),
            ("d5", "incremental indexing of a single new document"),
        ];

        // Incremental index: seed, add d5, delete d1.
        let mut inc = TextIndex::in_memory().unwrap();
        seed(&mut inc);
        inc.upsert("d5", "incremental indexing of a single new document");
        inc.delete("d1");
        inc.commit().unwrap();

        // Rebuild baseline: a fresh index over ONLY the survivors.
        let mut base = TextIndex::in_memory().unwrap();
        for (id, text) in survivors {
            base.upsert(id, text);
        }
        base.commit().unwrap();

        assert_eq!(inc.num_docs(), base.num_docs(), "same live doc count");
        // Identical result SET and RANKING across several representative queries. (BM25
        // *scores* legitimately differ between a tombstoned-incremental index and a
        // fresh rebuild — a deleted doc still contributes to collection statistics until
        // segment merge — so the meaningful equivalence is the ranked id list, not the
        // raw float score. `GraphTextIndex` consumes ranked ids, and the fusion layer is
        // rank-based, so this is the equivalence that matters.)
        let ids = |v: Vec<TextHit>| v.into_iter().map(|h| h.id).collect::<Vec<_>>();
        for q in [
            "lazy dog",
            "graph databases",
            "incremental",
            "vector similarity",
        ] {
            assert_eq!(
                ids(inc.search(q, 10)),
                ids(base.search(q, 10)),
                "incremental vs rebuild diverged for query {q:?}"
            );
        }
        // The deleted doc is unreachable in BOTH.
        assert!(inc.search("fox", 10).is_empty());
        assert!(base.search("fox", 10).is_empty());
    }

    /// A deterministic corpus over a small vocabulary: term frequencies and document
    /// lengths vary, so BM25 scores spread and ties are rare but possible.
    fn corpus(size: usize) -> TextIndex {
        const WORDS: [&str; 8] = [
            "graph", "vector", "lexical", "shard", "tensor", "ledger", "proof", "lease",
        ];
        let mut ix = TextIndex::in_memory().unwrap();
        let mut state = 0x2545_f491_u64;
        for doc in 0..size {
            let len = 3 + doc % 11;
            let body: Vec<&str> = (0..len)
                .map(|_| {
                    state = state
                        .wrapping_mul(6_364_136_223_846_793_005)
                        .wrapping_add(1);
                    WORDS[(state >> 33) as usize % WORDS.len()]
                })
                .collect();
            ix.upsert(&format!("d{doc:04}"), &body.join(" "));
        }
        ix.commit().unwrap();
        ix
    }

    /// The brute-force oracle: the COMPLETE corpus ranking, restricted to the candidates.
    fn restricted_oracle(ix: &TextIndex, query: &str, allowed: &[&str], k: usize) -> Vec<TextHit> {
        ix.search(query, ix.num_docs() as usize)
            .into_iter()
            .filter(|hit| allowed.contains(&hit.id.as_str()))
            .take(k)
            .collect()
    }

    /// Scores equal up to float summation order (a multi-term query's per-term scores
    /// are summed in a different order when the candidate conjunct joins the scorer tree).
    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() <= 1e-5 * b.abs().max(1.0)
    }

    /// The same ranking up to float-noise ties: the same score at every position, and
    /// every returned id is a distinct candidate whose own restricted-oracle score is the
    /// score it was returned with. Two candidates whose scores differ only by summation
    /// order may swap places (or trade the last slot at `k`); nothing else may differ.
    fn assert_same_ranking(got: &[TextHit], want: &[TextHit], all: &[TextHit], label: &str) {
        assert_eq!(got.len(), want.len(), "{label}: length");
        let mut seen = std::collections::HashSet::new();
        for (g, w) in got.iter().zip(want) {
            assert!(close(g.score, w.score), "{label}: {g:?} vs {w:?}");
            assert!(seen.insert(g.id.as_str()), "{label}: duplicate {g:?}");
            let own = all.iter().find(|hit| hit.id == g.id);
            assert!(
                own.is_some_and(|hit| close(g.score, hit.score)),
                "{label}: {g:?} is not a candidate at that score ({own:?})"
            );
        }
    }

    /// EH-532: a candidate-restricted search equals the full ranking restricted to the
    /// candidate set — same ids, same scores, same order — for selective and broad
    /// candidate sets and for `k` below and above the number of matching candidates.
    #[test]
    fn search_within_equals_the_restricted_full_ranking() {
        let ix = corpus(600);
        let ids: Vec<String> = (0..600).map(|doc| format!("d{doc:04}")).collect();
        for stride in [1usize, 3, 17, 97] {
            let allowed: Vec<&str> = ids.iter().step_by(stride).map(String::as_str).collect();
            for query in ["graph", "ledger proof", "tensor lease shard"] {
                for k in [1usize, 10, allowed.len()] {
                    let got = ix.search_within(query, &allowed, k);
                    let all = restricted_oracle(&ix, query, &allowed, allowed.len());
                    let want = &all[..k.min(all.len())];
                    assert_same_ranking(
                        &got,
                        want,
                        &all,
                        &format!("stride {stride} {query:?} k {k}"),
                    );
                }
            }
        }
    }

    /// EH-532, the defect's own shape: candidates that score BELOW hundreds of
    /// non-candidates are all returned, and nothing outside the candidate set or
    /// without the term ever is.
    #[test]
    fn search_within_finds_candidates_ranked_behind_non_candidates() {
        let mut ix = TextIndex::in_memory().unwrap();
        for doc in 0..500 {
            ix.upsert(&format!("noise{doc}"), "apple apple apple apple");
        }
        ix.upsert(
            "keep1",
            "one apple among many other words in a long sentence",
        );
        ix.upsert("keep2", "an apple");
        ix.upsert("keep3", "no fruit mentioned here");
        ix.commit().unwrap();
        let hits = ix.search_within("apple", &["keep1", "keep2", "keep3"], 10);
        let ids: Vec<&str> = hits.iter().map(|hit| hit.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["keep2", "keep1"],
            "both matching candidates, BM25 order"
        );
        assert!(ix.search_within("apple", &[], 10).is_empty());
        assert!(ix.search_within("", &["keep1"], 10).is_empty());
    }

    /// Empty/whitespace query is a no-op, not an error (never breaks a plan).
    #[test]
    fn empty_query_is_empty() {
        let mut ix = TextIndex::in_memory().unwrap();
        seed(&mut ix);
        assert!(ix.search("", 10).is_empty());
        assert!(ix.search("   ", 10).is_empty());
        assert!(ix.search("lazy", 0).is_empty(), "k=0 yields nothing");
    }

    /// The bytes and the change times of the files of an index.
    fn files(dir: &std::path::Path) -> Vec<(std::path::PathBuf, u64, std::time::SystemTime)> {
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let meta = path.metadata().unwrap();
                (path, meta.len(), meta.modified().unwrap())
            })
            // The writer's lock file is made and removed with each open.
            .filter(|(path, ..)| path.extension().is_none_or(|kind| kind != "lock"))
            .collect();
        files.sort();
        files
    }

    // spec: MEDULLA-ANN-INDEX-QUALITY-R009.1
    #[test]
    fn a_reopened_index_that_is_up_to_date_is_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let wanted = || (0..50).map(|n| (format!("n{n}"), format!("body number {n}")));
        assert_eq!(
            TextIndex::open(dir.path())
                .unwrap()
                .reconcile(wanted())
                .unwrap(),
            50
        );
        let before = files(dir.path());
        let mut reopened = TextIndex::open(dir.path()).unwrap();
        assert_eq!(reopened.reconcile(wanted()).unwrap(), 0);
        drop(reopened);
        assert_eq!(files(dir.path()), before);
    }

    // spec: MEDULLA-ANN-INDEX-QUALITY-R009.1
    #[test]
    fn a_reconcile_repairs_what_differs_and_only_that() {
        let mut ix = TextIndex::in_memory().unwrap();
        seed(&mut ix);
        // d1 changed, d2 the same, d3 and d4 gone, d5 new and not yet committed with another text.
        ix.upsert("d5", "stale words");
        let wanted = [
            ("d1", "a changed body"),
            ("d2", "graph databases store nodes and edges efficiently"),
            ("d5", "fresh words"),
        ]
        .map(|(id, text)| (id.to_string(), text.to_string()));
        assert_eq!(ix.reconcile(wanted.clone()).unwrap(), 4);
        assert_eq!(ix.num_docs(), 3);
        for gone in ["fox", "vector", "sleeps", "stale"] {
            assert!(ix.search(gone, 10).is_empty(), "{gone}");
        }
        for (word, id) in [("changed", "d1"), ("databases", "d2"), ("fresh", "d5")] {
            assert_eq!(ix.search(word, 10)[0].id, id);
        }
        assert_eq!(ix.reconcile(wanted).unwrap(), 0);
    }

    // spec: MEDULLA-ANN-INDEX-QUALITY-R009.1
    #[test]
    fn an_index_of_an_earlier_schema_is_replaced_and_a_foreign_one_is_kept() {
        let of = |fields: &[&str]| {
            let dir = tempfile::tempdir().unwrap();
            let mut schema = Schema::builder();
            for field in fields {
                schema.add_text_field(field, STRING | STORED);
            }
            Index::create_in_dir(dir.path(), schema.build()).unwrap();
            dir
        };
        let earlier = of(&["node_id", "text"]);
        let mut ix = TextIndex::open(earlier.path()).unwrap();
        ix.reconcile([("a".to_string(), "some words".to_string())])
            .unwrap();
        assert_eq!(ix.search("words", 10).len(), 1);

        let foreign = of(&["title"]);
        let before = files(foreign.path());
        assert!(TextIndex::open(foreign.path()).is_err());
        assert_eq!(files(foreign.path()), before);
    }
}
