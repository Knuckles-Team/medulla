//! Server-layer secondary indexes wired into the per-graph [`IndexManager`] seam
//! (CONCEPT:MEDULLA-KG.storage.incremental-text / .incremental-temporal / .incremental-derived-owl).
//!
//! ## Why this module exists — the D3 remainder
//!
//! D1 opened the [`crate::index::SecondaryIndex`] / [`crate::index::IndexManager`]
//! write-maintenance seam and wired the ONE index that lives ON `GraphCore` — the
//! vector `SemanticStore` — so a committed write batch maintains it incrementally
//! (`apply_delta`) instead of drop-and-rebuild. The remaining heavy indexes —
//! **text** (`medulla-text` Tantivy `TextIndex`), **temporal** (`medulla-tsdb` `SeriesStore`),
//! and **derived-OWL** (`medulla-rdf` reasoner) — do NOT live on `GraphCore`: they sit in
//! the server layer, ABOVE `medulla-core` in the crate DAG, so `medulla-core`'s
//! `GraphCore::maintain_indexes` cannot reach them.
//!
//! This module is the **server-dispatch registration hook**: each store is wrapped as
//! a [`crate::index::SecondaryIndex`] and registered into a graph's `IndexManager`
//! (via [`GraphCore::register_index`], installed per-graph by [`ServerIndexFactory`]).
//! The coalescer's committed batch then threads the [`crate::index::ChangeSet`] —
//! whose `NodeChange` carries the captured node property blob — through their
//! `apply_delta` under the SAME topology write lock as the vector store, so text/
//! temporal/derived-OWL stay coherent with the graph and never torn.
//!
//! Spatial indexes additionally carry an explicit completeness state. Recovery
//! replays graph material before the factory is installed, and paged lazy-open
//! temporarily exposes only a prefix; neither case is planner-visible until a
//! full source-graph backfill completes. A question that needs an index is refused by
//! name while it is absent or incomplete (MEDULLA-FEDERATED-QUERY-R769.1).
//!
//! ## Deadlock discipline
//!
//! `apply_delta` runs INSIDE the batch's topology write lock. It therefore reads a
//! node's content ONLY from the `ChangeSet`'s captured blob — NEVER by calling back
//! into `core` (`get_node_properties` would re-enter the held topology lock and
//! deadlock). `full_rebuild`, which DOES re-read every live node from `core`, is an
//! explicit OUT-OF-LOCK startup/recovery operation and is never reached from the
//! in-lock commit path.

use medulla_graph_core::graph::GraphCore;
use medulla_graph_core::index::ChangeSet;
use medulla_graph_core::index::IndexColumns;
use medulla_graph_core::index::IndexDescriptor;
use medulla_graph_core::index::IndexError;
use medulla_graph_core::index::IndexKind;
#[cfg(any(feature = "text", feature = "geo"))]
use medulla_graph_core::index::IndexManager;
use medulla_graph_core::index::IndexManifest;
#[cfg(any(feature = "text", feature = "geo"))]
use medulla_graph_core::index::IndexValidity;
#[cfg(feature = "text")]
use medulla_graph_core::index::PreparedDelta;
use medulla_graph_core::index::SecondaryIndex;
use medulla_graph_core::index::SecondaryIndexFactory;
#[cfg(feature = "text")]
use medulla_kernel::commit_clock::{note, Stage};
use medulla_kernel::lock_recovery::LockRecovery;

/// Decode a captured `NodeChange.properties_msgpack` blob into a JSON value map. The
/// coalescer captures the FULL property blob for an added node, and the CAS `updates`
/// map for an updated node — both MessagePack maps.
fn decode_props(blob: &[u8]) -> Option<serde_json::Map<String, serde_json::Value>> {
    medulla_types::msgpack::decode_property_object(blob).ok()
}

fn source_counts(core: &GraphCore) -> (u64, u64, u64) {
    (
        core.version(),
        core.node_count() as u64,
        core.edge_count() as u64,
    )
}

#[cfg(any(feature = "text", feature = "geo"))]
fn stands_at_its_rows(core: &GraphCore, kind: IndexKind) -> bool {
    let (version, nodes, edges) = source_counts(core);
    core.indexes()
        .with_server_index(kind, |index| {
            index.manifest().answers_from(version, nodes, edges)
        })
        .unwrap_or(false)
}

/// Read the kept index `kind` of a graph, or say why it can not answer (`what` is its name in the
/// refusal). It answers when it holds every row of the version the graph shows, or of a later
/// one: a commit changes the rows and their indexes in one step and shows its version after it,
/// so an index that is ahead belongs to rows that a reader may see as well. A question is judged
/// against the rows of its own view in any case (MEDULLA-FEDERATED-QUERY-R769.1).
#[cfg(any(feature = "text", feature = "geo"))]
fn read_kept_index<I: SecondaryIndex, T>(
    core: &std::sync::Arc<GraphCore>,
    kind: IndexKind,
    what: &str,
    read: impl FnOnce(&I) -> T,
) -> Result<T, String> {
    // An index that a version passed by takes the rows it missed. One that has to be built again
    // is, and the question is refused for that time.
    if !stands_at_its_rows(core, kind) && !core.indexes().catch_up(core, kind) {
        IndexManager::rebuild_lagging(core);
    }
    // In this order: an index that is read after the counts is never behind them.
    let (version, nodes, edges) = source_counts(core);
    let refusal = |why| medulla_exec_incremental::exec::index_not_ready(what, why);
    core.indexes()
        .with_server_index(kind, |index| {
            let kept = index.manifest();
            if !kept.answers_from(version, nodes, edges) {
                return Err(refusal(match kept.validity {
                    IndexValidity::Building => "being built",
                    _ => "behind its rows",
                }));
            }
            match index.as_any().downcast_ref::<I>() {
                Some(index) => Ok(read(index)),
                None => Err(refusal("absent")),
            }
        })
        .unwrap_or_else(|| Err(refusal("absent")))
}

// ── text (CONCEPT:MEDULLA-KG.storage.incremental-text) ────────────────────────────────────

/// The fields of a row that are searched as its text, in the order they are read. All of them
/// count: a row with a description is found by its name as well (MEDULLA-FEDERATED-QUERY-R769.1).
#[cfg(feature = "text")]
const TEXT_KEYS: &[&str] = &[
    "text",
    "content",
    "body",
    "description",
    "summary",
    "title",
    "name",
];

/// The text of a row: every text field it has. Empty when it has none.
#[cfg(feature = "text")]
fn extract_text(props: &serde_json::Map<String, serde_json::Value>) -> String {
    let fields = TEXT_KEYS.iter().filter_map(|key| props.get(*key)?.as_str());
    fields.collect::<Vec<_>>().join("\n")
}

/// Server-layer medulla-text Tantivy BM25 index over one graph's node text, driven
/// incrementally by the committed write batch (CONCEPT:MEDULLA-KG.storage.incremental-text).
#[cfg(feature = "text")]
pub struct GraphTextIndex {
    writing: std::sync::Mutex<TextWriting>,
    /// A search waits for no writer, unless it is the first one after a small change.
    search: medulla_text::TextSearch,
    /// Whether documents wait for a search.
    waits: std::sync::atomic::AtomicBool,
    manifest: std::sync::Mutex<IndexManifest>,
}

/// The writing side of a [`GraphTextIndex`].
#[cfg(feature = "text")]
struct TextWriting {
    index: medulla_text::TextIndex,
    ahead: Ahead,
    /// The documents of small changes that no search has asked for yet, by the id of their row. A
    /// segment costs the same for one document as for some hundred, so the next search writes
    /// them together (MEDULLA-TYPED-PACKS-R106.36).
    waiting: std::collections::BTreeMap<String, String>,
    waiting_bytes: usize,
}

/// As many documents wait for a search, and as many bytes of text.
#[cfg(feature = "text")]
const WAITING_DOCUMENTS: usize = 4096;
#[cfg(feature = "text")]
const WAITING_BYTES: usize = 4 * 1024 * 1024;

/// How far the documents of a change are that were written before the change is published
/// (MEDULLA-TYPED-PACKS-R106.36).
#[cfg(feature = "text")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ahead {
    /// There are none.
    Nothing,
    /// They are in segments that a start would not find.
    Prepared(PreparedDelta),
    /// Their change is durable and so are they; no search finds them yet.
    Stored(PreparedDelta),
}

#[cfg(feature = "text")]
impl TextWriting {
    /// Whether the documents of `change` may wait for the next search. A row that is taken out
    /// leaves the index at once.
    fn may_wait(change: &ChangeSet) -> bool {
        change.removed_nodes.is_empty() && Self::is_small(change)
    }

    fn is_small(change: &ChangeSet) -> bool {
        let written = change.added_nodes.len() + change.updated_nodes.len();
        written + change.removed_nodes.len() <= WAITING_DOCUMENTS / 8
    }

    /// The text of each row that `change` writes.
    fn documents(change: &ChangeSet) -> impl Iterator<Item = (&str, String)> {
        let written = change.added_nodes.iter();
        let updated = change.updated_nodes.iter();
        written
            .chain(updated.filter(|nc| nc.touches(TEXT_KEYS)))
            .map(|nc| {
                let row = nc.properties_msgpack.as_deref().and_then(decode_props);
                (
                    nc.id.as_str(),
                    row.as_ref().map(extract_text).unwrap_or_default(),
                )
            })
    }

    /// Write the documents of `change` without a commit.
    fn write(&mut self, change: &ChangeSet) {
        if !Self::is_small(change) {
            self.index.expect_many();
        }
        for id in &change.removed_nodes {
            self.index.delete(id);
        }
        for (id, body) in Self::documents(change) {
            self.index.upsert(id, &body);
        }
    }

    /// Keep the documents of `change` for the next search.
    fn keep(&mut self, change: &ChangeSet) {
        for (id, body) in Self::documents(change) {
            self.waiting_bytes += id.len() + body.len();
            self.waiting.insert(id.to_owned(), body);
        }
    }

    /// Whether more is waiting than one search should write.
    fn is_full(&self) -> bool {
        self.waiting.len() > WAITING_DOCUMENTS || self.waiting_bytes > WAITING_BYTES
    }

    /// Write and show the documents that wait. They stay when that fails.
    fn write_waiting(&mut self) -> Result<(), String> {
        if self.waiting.is_empty() {
            return Ok(());
        }
        for (id, body) in &self.waiting {
            self.index.upsert(id, body);
        }
        self.index
            .commit()
            .map_err(|e| format!("text commit: {e}"))?;
        self.waiting.clear();
        self.waiting_bytes = 0;
        Ok(())
    }

    /// Nothing is ahead any more. Documents of a change that is not durable are taken back, so
    /// the commit of another change does not show them.
    fn settle(&mut self) {
        if matches!(self.ahead, Ahead::Prepared(_)) {
            if let Err(e) = self.index.undo() {
                tracing::warn!("GraphTextIndex kept documents of a change that failed: {e}");
            }
        }
        self.ahead = Ahead::Nothing;
    }
}

#[cfg(feature = "text")]
impl GraphTextIndex {
    pub fn new(index: medulla_text::TextIndex) -> Self {
        Self {
            search: index.searcher(),
            writing: std::sync::Mutex::new(TextWriting {
                index,
                ahead: Ahead::Nothing,
                waiting: Default::default(),
                waiting_bytes: 0,
            }),
            waits: Default::default(),
            manifest: std::sync::Mutex::new(IndexManifest::default()),
        }
    }

    /// BM25 top-`k` search over the graph's node text — the read surface a hybrid
    /// planner (lexical `Rank`) consumes. Reflects the last committed batch.
    pub fn search(&self, query: &str, k: usize) -> Result<Vec<medulla_text::TextHit>, String> {
        self.show_waiting()?;
        Ok(self.search.search(query, k))
    }

    fn show_waiting(&self) -> Result<(), String> {
        if self.waits.load(std::sync::atomic::Ordering::Acquire) {
            self.tell_waiting(&mut self.writing.lock_recovering("text index"), true)?;
        }
        Ok(())
    }

    /// Write what waits when `write` says so, and note whether a search has to look.
    fn tell_waiting(&self, writing: &mut TextWriting, write: bool) -> Result<(), String> {
        let done = if write {
            writing.write_waiting()
        } else {
            Ok(())
        };
        let waits = !writing.waiting.is_empty();
        self.waits
            .store(waits, std::sync::atomic::Ordering::Release);
        done
    }

    /// BM25 top-`k` evaluated within `candidates` (EH-532) — the filtered read surface a
    /// served `RankText` consumes. Reflects the last committed batch.
    pub fn search_within(
        &self,
        query: &str,
        candidates: &[&str],
        k: usize,
    ) -> Result<Vec<medulla_text::TextHit>, String> {
        self.show_waiting()?;
        Ok(self.search.search_within(query, candidates, k))
    }
}

#[cfg(feature = "text")]
impl SecondaryIndex for GraphTextIndex {
    fn kind(&self) -> IndexKind {
        IndexKind::Text
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn descriptor(&self) -> IndexDescriptor {
        IndexDescriptor {
            kind: IndexKind::Text,
            columns: IndexColumns::NonColumnar,
            serves_lookup: false,
        }
    }
    fn needs_content(&self) -> bool {
        true
    }
    fn manifest(&self) -> IndexManifest {
        *self.manifest.lock_recovering("text index manifest")
    }
    fn publish_manifest(&self, manifest: IndexManifest) {
        *self.manifest.lock_recovering("text index manifest") = manifest;
    }
    fn maintains_manifest(&self) -> bool {
        true
    }

    /// Incremental BM25 maintenance for a committed batch. Reads content from the
    /// captured blobs only (never `core`). Infallible: a commit error is logged and
    /// swallowed (the index self-heals on the next commit / `full_rebuild`), so the
    /// in-lock `commit_batch` never falls back to the core-reading `full_rebuild`.
    fn apply_delta(&self, _core: &GraphCore, change: &ChangeSet) -> Result<(), IndexError> {
        let began = std::time::Instant::now();
        let mut writing = self.writing.lock_recovering("text index");
        let stored = change.prepared.map(Ahead::Stored);
        let done = if stored == Some(writing.ahead) {
            writing.ahead = Ahead::Nothing;
            writing.index.show().map_err(|e| e.to_string())
        } else {
            writing.settle();
            if TextWriting::may_wait(change) {
                writing.keep(change);
                let full = writing.is_full();
                self.tell_waiting(&mut writing, full)
            } else {
                self.tell_waiting(&mut writing, true).and_then(|()| {
                    writing.write(change);
                    writing.index.commit().map_err(|e| e.to_string())
                })
            }
        };
        note(Stage::Text, began.elapsed());
        done.map_err(|e| {
            tracing::warn!("the text index lacks a change and is built again: {e}");
            IndexError::Failed(format!("text commit: {e}"))
        })
    }

    fn prepare_delta(&self, change: &ChangeSet) {
        let Some(prepared) = change.prepared else {
            return;
        };
        if TextWriting::may_wait(change) {
            return;
        }
        let mut writing = self.writing.lock_recovering("text index");
        writing.settle();
        // What waits belongs to earlier changes, so it is not taken back with this one.
        if let Err(e) = self.tell_waiting(&mut writing, true) {
            tracing::warn!("GraphTextIndex prepares nothing ahead: {e}");
            return;
        }
        writing.write(change);
        writing.ahead = Ahead::Prepared(prepared);
        if let Err(e) = writing.index.prepare() {
            tracing::warn!("GraphTextIndex prepares nothing ahead: {e}");
            writing.settle();
        }
    }

    fn settle_prepared(&self, prepared: PreparedDelta, durable: bool) {
        let mut writing = self.writing.lock_recovering("text index");
        if writing.ahead != Ahead::Prepared(prepared) {
            return;
        }
        if !durable {
            writing.settle();
            return;
        }
        match writing.index.store() {
            Ok(()) => writing.ahead = Ahead::Stored(prepared),
            Err(e) => {
                tracing::warn!("GraphTextIndex writes the change in its turn: {e}");
                writing.settle();
            }
        }
    }

    fn write_waiting(&self) {
        if let Err(e) = self.show_waiting() {
            tracing::warn!("the text index still holds documents back: {e}");
        }
    }

    /// OUT-OF-LOCK rebuild from the live nodes of `core` (safe here — no topology lock is held
    /// on the kill-switch / maintenance path). It leaves exactly the live set and writes only
    /// the documents that differ, so a graph whose stored index is up to date is loaded without
    /// a write (MEDULLA-ANN-INDEX-QUALITY-R009.1).
    fn full_rebuild(&self, core: &GraphCore) -> Result<(), IndexError> {
        let wanted = core.node_ids().into_iter().map(|id| {
            let body = core
                .get_node_properties(&id)
                .as_deref()
                .and_then(decode_props)
                .map(|row| extract_text(&row))
                .unwrap_or_default();
            (id, body)
        });
        let mut writing = self.writing.lock_recovering("text index");
        writing.settle();
        // The rows of the graph hold what waited.
        writing.waiting.clear();
        writing.waiting_bytes = 0;
        let _ = self.tell_waiting(&mut writing, false);
        writing
            .index
            .reconcile(wanted)
            .map(|_| ())
            .map_err(|e| IndexError::Failed(format!("text rebuild: {e}")))
    }
}

/// Planner pushdown adapter (CONCEPT:MEDULLA-KG.query.served-text-index-binding, MEDULLA-P1-4): lets a served
/// `RankText`/`FuseRrf` leg search the MAINTAINED per-graph [`GraphTextIndex`] directly
/// instead of `medulla-plan`'s prior behavior of building a throwaway BM25 index from the
/// queried snapshot on EVERY request. Cheap to construct per request — it only holds an
/// `Arc<GraphCore>` clone — and each [`medulla_plan::TextSource::search_within`] call re-resolves the
/// registered index through the generic [`crate::index::IndexManager`] (a downcast via
/// [`crate::index::SecondaryIndex::as_any`]) and searches it fresh under a brief internal
/// lock, so it always reflects the LAST COMMITTED batch with no per-query rebuild. `medulla-core`
/// cannot expose this directly (the concrete `GraphTextIndex` type lives ABOVE it in the
/// crate DAG — see this module's top docs), so the adapter lives here, at the server layer,
/// where both `medulla-core`'s generic registry AND the concrete text index are in scope.
#[cfg(feature = "text")]
pub struct ServedTextIndex {
    core: std::sync::Arc<GraphCore>,
}

#[cfg(feature = "text")]
impl ServedTextIndex {
    pub fn new(core: std::sync::Arc<GraphCore>) -> Self {
        Self { core }
    }

    /// Read the kept text index of the graph, or say why it can not answer.
    pub fn read<T>(&self, read: impl FnOnce(&GraphTextIndex) -> T) -> Result<T, String> {
        read_kept_index(&self.core, IndexKind::Text, "text index", read)
    }
}

#[cfg(feature = "text")]
impl medulla_exec_incremental::exec::TextSource for ServedTextIndex {
    fn search_within(
        &self,
        query: &str,
        candidates: &[&str],
        k: usize,
    ) -> Result<Vec<medulla_text::TextHit>, String> {
        self.read(|text| text.search_within(query, candidates, k))?
    }
}

// ── temporal (CONCEPT:MEDULLA-KG.storage.incremental-temporal) ────────────────────────────

/// 1-hour buckets (ns) for a node's temporal series — a storage-layout constant only;
/// range reads are bucket-agnostic.
#[cfg(feature = "tsdb")]
const TEMPORAL_BUCKET_NS: u64 = 3_600_000_000_000;

/// The per-graph series id for a node's temporal series (NUL-separated so it can't
/// collide across graphs/nodes).
#[cfg(feature = "tsdb")]
fn temporal_series_id(graph: &str, node_id: &str) -> String {
    format!("{graph}\u{0}{node_id}")
}

/// Extract a node's temporal series from its property map — a `measurements` array of
/// `{ts:int, value:number}` objects. `Some` iff the node carries the field (so a CAS
/// that didn't touch it leaves the prior series intact).
#[cfg(feature = "tsdb")]
fn extract_measurements(
    props: &serde_json::Map<String, serde_json::Value>,
) -> Option<Vec<medulla_tsdb::point::Point>> {
    let arr = props.get("measurements")?.as_array()?;
    let mut pts = Vec::with_capacity(arr.len());
    for m in arr {
        let ts = m.get("ts").and_then(|v| v.as_i64())?;
        let value = m.get("value").and_then(|v| v.as_f64())?;
        pts.push(medulla_tsdb::point::Point::single(ts, value));
    }
    // Deterministic order (append handles out-of-order, but keep rebuild == incremental).
    pts.sort_by_key(|p| p.ts);
    Some(pts)
}

/// Server-layer medulla-tsdb temporal index over one graph's node measurement series,
/// driven incrementally by the committed write batch (CONCEPT:MEDULLA-KG.storage.incremental-temporal).
/// A node's series is idempotently REPLACED on add/update (delete-then-append) and
/// dropped on removal, so the store never diverges from a full rebuild.
#[cfg(feature = "tsdb")]
pub struct GraphTemporalIndex {
    store: std::sync::Arc<medulla_tsdb::store::SeriesStore>,
    graph: String,
    manifest: std::sync::Mutex<IndexManifest>,
}

#[cfg(feature = "tsdb")]
impl GraphTemporalIndex {
    pub fn new(
        store: std::sync::Arc<medulla_tsdb::store::SeriesStore>,
        graph: impl Into<String>,
    ) -> Self {
        Self {
            store,
            graph: graph.into(),
            manifest: std::sync::Mutex::new(IndexManifest::default()),
        }
    }

    /// Whether `node_id`'s durable series is not exactly `points` (an unreadable
    /// series counts as different, so the rebuild rewrites it).
    fn stored_differs(&self, node_id: &str, points: &[medulla_tsdb::point::Point]) -> bool {
        let sid = temporal_series_id(&self.graph, node_id);
        !matches!(self.store.scan_all(&sid), Ok(stored) if stored == points)
    }

    /// Idempotent replace of a node's series: drop the old one, then append the new
    /// points (empty ⇒ just the drop). Keeps incremental == rebuild.
    fn replace(&self, node_id: &str, points: &[medulla_tsdb::point::Point]) {
        let sid = temporal_series_id(&self.graph, node_id);
        if let Err(e) = self.store.delete_series(&sid) {
            tracing::warn!("GraphTemporalIndex delete_series({sid}) failed: {e}");
            return;
        }
        if !points.is_empty() {
            let fields = [String::from("value")];
            if let Err(e) = self
                .store
                .append_batch(&sid, 1, TEMPORAL_BUCKET_NS, &fields, points)
            {
                tracing::warn!("GraphTemporalIndex append_batch({sid}) failed: {e}");
            }
        }
    }
}

#[cfg(feature = "tsdb")]
impl SecondaryIndex for GraphTemporalIndex {
    fn kind(&self) -> IndexKind {
        IndexKind::Temporal
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn descriptor(&self) -> IndexDescriptor {
        IndexDescriptor {
            kind: IndexKind::Temporal,
            columns: IndexColumns::NonColumnar,
            serves_lookup: false,
        }
    }
    fn needs_content(&self) -> bool {
        true
    }
    fn manifest(&self) -> IndexManifest {
        *self.manifest.lock_recovering("temporal index manifest")
    }
    fn publish_manifest(&self, manifest: IndexManifest) {
        *self.manifest.lock_recovering("temporal index manifest") = manifest;
    }
    fn maintains_manifest(&self) -> bool {
        true
    }

    fn apply_delta(&self, _core: &GraphCore, change: &ChangeSet) -> Result<(), IndexError> {
        for id in &change.removed_nodes {
            let sid = temporal_series_id(&self.graph, id);
            if let Err(e) = self.store.delete_series(&sid) {
                tracing::warn!("GraphTemporalIndex delete_series({sid}) failed: {e}");
            }
        }
        let updated = change.updated_nodes.iter();
        let updated = updated.filter(|nc| nc.touches(&["measurements"]));
        for nc in change.added_nodes.iter().chain(updated) {
            if let Some(pts) = nc
                .properties_msgpack
                .as_deref()
                .and_then(decode_props)
                .and_then(|m| extract_measurements(&m))
            {
                self.replace(&nc.id, &pts);
            }
        }
        Ok(())
    }

    /// OUT-OF-LOCK rebuild from live nodes: every node whose durable series differs
    /// from its current content is replaced. Safe (no topology lock held on this path).
    ///
    /// EH-559: every `replace` is a durable kernel commit, and this runs on every
    /// graph re-open. Replacing unconditionally cost one commit per node -- ~30 ms a
    /// document, so a 3,000-document graph stayed unreadable for 90 s after a
    /// restart. A series that already matches (almost always: the write path keeps
    /// it current) is only read. The names of the stored series are read once, so a node with
    /// neither a measurement nor a series costs no read of the store: a catalog of 40,000 nodes
    /// without one took four seconds of the first question after a restart
    /// (MEDULLA-FEDERATED-QUERY-R768.3).
    fn full_rebuild(&self, core: &GraphCore) -> Result<(), IndexError> {
        let of_this_graph = temporal_series_id(&self.graph, "");
        let stored: Option<std::collections::HashSet<String>> = match self.store.list_series() {
            Ok(all) => Some(
                all.into_iter()
                    .filter(|series| series.starts_with(&of_this_graph))
                    .collect(),
            ),
            Err(error) => {
                tracing::warn!("GraphTemporalIndex list_series failed: {error}");
                None
            }
        };
        for id in core.node_ids() {
            let pts = core
                .get_node_properties(&id)
                .as_deref()
                .and_then(decode_props)
                .and_then(|m| extract_measurements(&m))
                .unwrap_or_default();
            let absent = |held: &std::collections::HashSet<String>| {
                !held.contains(&temporal_series_id(&self.graph, &id))
            };
            if pts.is_empty() && stored.as_ref().is_some_and(absent) {
                continue;
            }
            if self.stored_differs(&id, &pts) {
                self.replace(&id, &pts);
            }
        }
        Ok(())
    }
}

// ── derived-OWL (CONCEPT:MEDULLA-KG.storage.incremental-derived-owl) ───────────────────────

/// Server-layer derived-OWL index (CONCEPT:MEDULLA-KG.storage.incremental-derived-owl).
///
/// The medulla-rdf OWL reasoner ([`medulla_reasoner::owl::Reasoner`], CONCEPT:MEDULLA-KG.ontology.incremental-materialization)
/// is ALREADY a differential materializer: `Reasoner::add_axioms(delta)` resumes from
/// the prior `S`/`R` closure and derives ONLY the new entailments, and it is invoked
/// ON-DEMAND at query time — not rebuilt on each topology write. So the correct wiring
/// here is a **no-op** `apply_delta`: re-running materialization on the write batch
/// would duplicate the reasoner's own incremental pass. The index is registered so it
/// PARTICIPATES in the seam (discoverable via the manager, counted in the batch tally),
/// keeping derived-OWL a first-class member of the one registry, while the actual
/// differential materialization stays owned by the reasoner. The incremental ≡ rebuild
/// equivalence of THAT materializer is proven directly against `Reasoner` in the tests.
#[cfg(feature = "owl")]
pub struct DerivedOwlIndex {
    manifest: std::sync::Mutex<IndexManifest>,
}

#[cfg(feature = "owl")]
impl Default for DerivedOwlIndex {
    fn default() -> Self {
        Self {
            manifest: std::sync::Mutex::new(IndexManifest::default()),
        }
    }
}

#[cfg(feature = "owl")]
impl SecondaryIndex for DerivedOwlIndex {
    fn kind(&self) -> IndexKind {
        IndexKind::DerivedOwl
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn descriptor(&self) -> IndexDescriptor {
        IndexDescriptor {
            kind: IndexKind::DerivedOwl,
            columns: IndexColumns::NonColumnar,
            serves_lookup: false,
        }
    }
    // No content needed: the reasoner reads the graph's triples/axioms itself on-demand.
    fn needs_content(&self) -> bool {
        false
    }
    fn manifest(&self) -> IndexManifest {
        *self.manifest.lock_recovering("derived-OWL index manifest")
    }
    fn publish_manifest(&self, manifest: IndexManifest) {
        *self.manifest.lock_recovering("derived-OWL index manifest") = manifest;
    }
    fn maintains_manifest(&self) -> bool {
        true
    }
    /// No-op: the reasoner already differentially materialized this delta (see the
    /// struct docs). Returns Ok so the batch never falls back to a rebuild.
    fn apply_delta(&self, _core: &GraphCore, _change: &ChangeSet) -> Result<(), IndexError> {
        Ok(())
    }
    /// No-op: the on-demand reasoner rebuilds its own closure when next invoked.
    fn full_rebuild(&self, _core: &GraphCore) -> Result<(), IndexError> {
        Ok(())
    }
}

// ── spatial (CONCEPT:MEDULLA-KG.storage.incremental-spatial, L37) ─────────────────────────

/// The keys that hold the geometry of a row, the first one it has counts.
#[cfg(feature = "geo")]
const GEOMETRY_KEYS: [&str; 2] = ["geometry", "geom"];

/// Decode `props`'s `type` (the spatial LAYER, matching medulla-plan's `spatial_scan`
/// convention) and its `geometry` WKT into a `(layer, bbox)` pair — `None` when either is
/// absent/unparsable/has no bbox (e.g. an empty `GeometryCollection`).
#[cfg(feature = "geo")]
fn extract_layer(props: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    props.get("type")?.as_str().map(str::to_string)
}

#[cfg(feature = "geo")]
fn extract_bbox(props: &serde_json::Map<String, serde_json::Value>) -> Option<medulla_geo::Bbox> {
    let wkt = GEOMETRY_KEYS
        .iter()
        .find_map(|key| props.get(*key))?
        .as_str()?;
    medulla_geo::parse_wkt(wkt).ok()?.bbox()
}

/// One layer's cached packed Hilbert R-tree over `items` — invalidated (removed) by
/// [`SpatialState`] whenever a write touches ANY member of that layer, rebuilt lazily on
/// the NEXT query. `ids[i]` is the original item id backing the tree's positional index
/// `i` (mirrors `medulla_geo::RTree::build`'s own `(usize, Bbox)` id convention).
#[cfg(feature = "geo")]
struct LayerTree {
    ids: Vec<String>,
    tree: medulla_geo::RTree,
}

/// The maintained item set + per-layer cached trees backing [`GraphSpatialIndex`]
/// (CONCEPT:MEDULLA-KG.storage.incremental-spatial). `items` (`id -> (layer, bbox)`) is the SINGLE
/// source of truth, updated incrementally off the committed batch; `built` caches each
/// layer's packed Hilbert R-tree, invalidated (removed) whenever a write touches that
/// layer's item set and rebuilt lazily on the layer's NEXT query — so `query` amortizes
/// the (immutable, batch-built) R-tree's construction cost across every read between two
/// writes, instead of medulla-plan's `spatial_scan` v1 fallback, which rebuilds it on EVERY
/// scan.
#[cfg(feature = "geo")]
#[derive(Default)]
struct SpatialState {
    items: std::collections::HashMap<String, (String, medulla_geo::Bbox)>,
    built: std::collections::HashMap<String, LayerTree>,
    /// `true` only after a full source-graph backfill completed. A freshly
    /// registered index starts incomplete so recovery/paged lazy-open can never
    /// advertise its initially empty or partial item set to the planner.
    manifest: IndexManifest,
    /// Incremented by every node delta. A full rebuild samples this before and
    /// after reading the graph and retries if a concurrent maintained write
    /// landed, preventing the replacement from overwriting that delta.
    maintenance_revision: u64,
}

#[cfg(feature = "geo")]
impl SpatialState {
    /// Record/replace `id`'s `(layer, bbox)`. Invalidates the cached tree for the OLD
    /// layer too (if `id` moved layers — an unusual but handled case), so neither the
    /// old nor the new layer's next query sees a stale tree.
    fn upsert(&mut self, id: &str, layer: String, bbox: medulla_geo::Bbox) {
        if let Some((old_layer, _)) = self.items.get(id) {
            if *old_layer != layer {
                self.built.remove(old_layer);
            }
        }
        self.built.remove(&layer);
        self.items.insert(id.to_string(), (layer, bbox));
    }

    fn remove(&mut self, id: &str) {
        if let Some((layer, _)) = self.items.remove(id) {
            self.built.remove(&layer);
        }
    }

    /// (Re)build `layer`'s tree if its cache is dirty (absent), then query it. The
    /// rebuild filters `items` down to `layer`'s members — O(live nodes) — same as a
    /// `full_rebuild`, but paid at most ONCE per write batch that touched the layer,
    /// never per query.
    fn query(&mut self, layer: &str, bbox: [f64; 4]) -> Vec<String> {
        if !self.built.contains_key(layer) {
            let mut ids: Vec<String> = Vec::new();
            let mut boxes: Vec<(usize, medulla_geo::Bbox)> = Vec::new();
            for (id, (l, b)) in self.items.iter() {
                if l == layer {
                    boxes.push((ids.len(), *b));
                    ids.push(id.clone());
                }
            }
            let tree = medulla_geo::RTree::build(&boxes);
            self.built
                .insert(layer.to_string(), LayerTree { ids, tree });
        }
        let lt = self
            .built
            .get(layer)
            .expect("just built or already cached above");
        lt.tree
            .query_bbox(&medulla_geo::Bbox::from_array(bbox))
            .into_iter()
            .map(|i| lt.ids[i].clone())
            .collect()
    }
}

/// Server-layer maintained spatial index over one graph's geometry-bearing nodes
/// (CONCEPT:MEDULLA-KG.storage.incremental-spatial, L37) — the persistent counterpart to
/// medulla-plan's `spatial_scan` v1 ephemeral per-query R-tree build. Keyed by `layer` (the
/// node's `type` property, exactly as `Op::SpatialScan`); each layer's item set is
/// maintained incrementally off the committed write batch, and its packed Hilbert
/// R-tree (immutable once built — `medulla_geo::RTree` has no incremental insert/remove) is
/// rebuilt lazily on the layer's next query after a write invalidated it, not on every
/// query — see [`SpatialState`]'s docs.
#[cfg(feature = "geo")]
pub struct GraphSpatialIndex {
    state: std::sync::Mutex<SpatialState>,
}

#[cfg(feature = "geo")]
impl Default for GraphSpatialIndex {
    fn default() -> Self {
        Self {
            state: std::sync::Mutex::new(SpatialState::default()),
        }
    }
}

#[cfg(feature = "geo")]
impl GraphSpatialIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// bbox query over `layer`'s maintained item set — the read surface a served
    /// `Op::SpatialScan` pushdown (`ServedSpatialIndex`) consumes. Reflects the last
    /// committed batch.
    pub fn query_bbox(&self, layer: &str, bbox: [f64; 4]) -> Vec<String> {
        self.state
            .lock_recovering("spatial index")
            .query(layer, bbox)
    }

    /// Whether the maintained item set covers the graph material from which it
    /// was registered. Planner pushdown is legal only in this state; otherwise
    /// the served path keeps its snapshot-derived fallback.
    pub fn is_complete(&self, source_snapshot_version: u64, nodes: u64, edges: u64) -> bool {
        let state = self.state.lock_recovering("spatial index");
        state
            .manifest
            .covers_source(source_snapshot_version, nodes, edges)
    }
}

#[cfg(feature = "geo")]
impl SecondaryIndex for GraphSpatialIndex {
    fn kind(&self) -> IndexKind {
        IndexKind::Spatial
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn descriptor(&self) -> IndexDescriptor {
        IndexDescriptor {
            kind: IndexKind::Spatial,
            columns: IndexColumns::NonColumnar,
            serves_lookup: false,
        }
    }
    fn needs_content(&self) -> bool {
        true
    }
    fn manifest(&self) -> IndexManifest {
        self.state
            .lock_recovering("spatial index manifest")
            .manifest
    }
    fn publish_manifest(&self, manifest: IndexManifest) {
        self.state
            .lock_recovering("spatial index manifest")
            .manifest = manifest;
    }
    fn maintains_manifest(&self) -> bool {
        true
    }

    /// Incremental maintenance for a committed batch. Reads content from the captured
    /// blobs only (never `core`). An ADD carries the FULL blob, so a node with no
    /// `type`/`geometry` simply has neither key (no-op — nothing to index). An UPDATE
    /// carries the row as it is after the write. A row without a type keeps the last known
    /// layer of its entry.
    fn apply_delta(&self, _core: &GraphCore, change: &ChangeSet) -> Result<(), IndexError> {
        let mut st = self.state.lock_recovering("spatial index");
        for id in &change.removed_nodes {
            st.remove(id);
        }
        for nc in change.added_nodes.iter().chain(change.updated_nodes.iter()) {
            let Some(props) = nc.properties_msgpack.as_deref().and_then(decode_props) else {
                continue;
            };
            let Some(bbox) = extract_bbox(&props) else {
                continue;
            };
            let layer =
                extract_layer(&props).or_else(|| st.items.get(&nc.id).map(|(l, _)| l.clone()));
            if let Some(layer) = layer {
                st.upsert(&nc.id, layer, bbox);
            }
        }
        if !change.added_nodes.is_empty()
            || !change.updated_nodes.is_empty()
            || !change.removed_nodes.is_empty()
        {
            st.maintenance_revision = st.maintenance_revision.wrapping_add(1);
        }
        Ok(())
    }

    /// OUT-OF-LOCK rebuild: re-derive every live node's `(layer, bbox)` from `core`,
    /// dropping any node that no longer carries both. Safe here — no topology lock held
    /// on this path.
    fn full_rebuild(&self, core: &GraphCore) -> Result<(), IndexError> {
        const MAX_STABLE_REBUILD_ATTEMPTS: usize = 8;

        for _ in 0..MAX_STABLE_REBUILD_ATTEMPTS {
            let revision = self
                .state
                .lock_recovering("spatial index")
                .maintenance_revision;
            let mut rebuilt = SpatialState::default();
            for id in core.node_ids() {
                let Some(props) = core
                    .get_node_properties(&id)
                    .as_deref()
                    .and_then(decode_props)
                else {
                    continue;
                };
                if let (Some(layer), Some(bbox)) = (extract_layer(&props), extract_bbox(&props)) {
                    rebuilt.upsert(&id, layer, bbox);
                }
            }

            let mut current = self.state.lock_recovering("spatial index");
            if current.maintenance_revision != revision {
                continue;
            }
            rebuilt.maintenance_revision = revision;
            *current = rebuilt;
            return Ok(());
        }

        Err(IndexError::Failed(
            "spatial index source changed throughout backfill".to_string(),
        ))
    }
}

/// Planner pushdown adapter (CONCEPT:MEDULLA-KG.storage.incremental-spatial, L37): lets a served
/// `Op::SpatialScan` search the MAINTAINED per-graph [`GraphSpatialIndex`] directly
/// instead of medulla-plan's `spatial_scan`'s prior behavior of building a throwaway packed
/// Hilbert R-tree from the queried snapshot on EVERY request. Cheap to construct per
/// request — it only holds an `Arc<GraphCore>` clone — and each
/// [`medulla_plan::SpatialSource::query_bbox`] call re-resolves the registered index through
/// the generic [`crate::index::IndexManager`] (a downcast via
/// [`crate::index::SecondaryIndex::as_any`]) and queries it fresh under a brief internal
/// lock, so it always reflects the LAST COMMITTED batch with no per-query rebuild.
/// Mirrors [`ServedTextIndex`] exactly.
#[cfg(feature = "geo")]
pub struct ServedSpatialIndex {
    core: std::sync::Arc<GraphCore>,
}

#[cfg(feature = "geo")]
impl ServedSpatialIndex {
    pub fn new(core: std::sync::Arc<GraphCore>) -> Self {
        Self { core }
    }
}

#[cfg(feature = "geo")]
impl medulla_exec_incremental::exec::SpatialSource for ServedSpatialIndex {
    fn query_bbox(&self, layer: &str, bbox: [f64; 4]) -> Result<Vec<String>, String> {
        read_kept_index(
            &self.core,
            IndexKind::Spatial,
            "spatial index",
            |index: &GraphSpatialIndex| index.query_bbox(layer, bbox),
        )
    }
}

/// Map a graph/tenant name to a bounded, INJECTIVE, filesystem-safe directory
/// name for the per-graph text index root. Every byte outside `[A-Za-z0-9._-]`
/// — including `~` itself — is escaped as `~XX` (lowercase hex), so distinct
/// inputs can never collide: the old scheme collapsed EVERY such byte to a
/// single `_`, so `"agent:planner"`, `"agent-planner"`, `"agent.planner"`, and
/// `"agent_planner"` (four distinct tenants) all sanitized to the identical
/// `"agent_planner"` directory — a multi-tenant text-index collision in every
/// deployment that sets `GRAPH_SERVICE_PERSIST_DIR` (mandatory in served mode).
/// An escaped name over 200 bytes falls back to a fixed-width SHA-256 hash of
/// the raw name to stay filesystem-safe. Mirrors `crate::redb_store::sanitize`'s
/// collision-free escape scheme exactly, duplicated here (rather than reused)
/// because that module lives behind the `redb` feature and this one must not —
/// see `build_text`'s doc.
#[cfg(feature = "text")]
fn sanitize_text_dir_name(name: &str) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;

    let mut key = String::with_capacity(name.len());
    for &byte in name.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
            key.push(char::from(byte));
        } else {
            write!(&mut key, "~{byte:02x}").expect("write to String cannot fail");
        }
    }
    if key.len() <= 200 {
        return key;
    }
    let digest = Sha256::digest(name.as_bytes());
    let mut bounded = String::with_capacity(66);
    bounded.push_str("~h");
    for byte in digest {
        write!(&mut bounded, "{byte:02x}").expect("write to String cannot fail");
    }
    bounded
}

// ── the factory (registered per-graph by the registry) ───────────────────────────

/// Builds the enabled server-layer secondary indexes for each graph and hands them to
/// the [`crate::registry::GraphRegistry`] (CONCEPT:MEDULLA-KG.storage.incremental-text /
/// .incremental-temporal / .incremental-derived-owl). Installed once at startup via
/// `registry.set_secondary_index_factory(...)`; the registry then registers the
/// per-graph indexes onto every existing graph and every future `create_graph`.
#[derive(Default)]
pub struct ServerIndexFactory {
    /// The shared `SeriesStore` the `Ts*` handlers use — graph-node series live beside
    /// explicit measurements. `None` ⇒ no temporal index wired.
    #[cfg(feature = "tsdb")]
    series: Option<std::sync::Arc<medulla_tsdb::store::SeriesStore>>,
    /// When set, roots each graph's Tantivy index at `<dir>/<sanitized-graph>`; `None`
    /// ⇒ in-memory per-graph indexes.
    #[cfg(feature = "text")]
    text_persist_dir: Option<std::path::PathBuf>,
}

impl ServerIndexFactory {
    /// An empty factory — refine it with the cfg-gated builder methods below, then
    /// `into_arc()` and hand to `registry.set_secondary_index_factory`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Attach the shared time-series store (temporal index).
    #[cfg(feature = "tsdb")]
    pub fn with_series(mut self, series: std::sync::Arc<medulla_tsdb::store::SeriesStore>) -> Self {
        self.series = Some(series);
        self
    }

    /// Root the per-graph text indexes at `dir` (in-memory when `None`).
    #[cfg(feature = "text")]
    pub fn with_text_dir(mut self, dir: Option<std::path::PathBuf>) -> Self {
        self.text_persist_dir = dir;
        self
    }

    /// Wrap into the trait object the registry stores.
    pub fn into_arc(self) -> std::sync::Arc<dyn SecondaryIndexFactory> {
        std::sync::Arc::new(self)
    }

    #[cfg(feature = "text")]
    fn build_text(&self, name: &str) -> Option<Box<dyn SecondaryIndex>> {
        let ix = match &self.text_persist_dir {
            Some(root) => {
                // Injective, filesystem-safe graph/tenant name — dependency-free (no
                // coupling to the redb-gated `redb_store::sanitize`), but the SAME
                // collision-free escape scheme: every byte outside
                // `[A-Za-z0-9._-]` is `~`-hex-escaped rather than collapsed, so two
                // distinct tenant names can never sanitize to the same directory
                // (see `sanitize_text_dir_name`'s doc for why the old scheme could).
                let safe = sanitize_text_dir_name(name);
                let dir = root.join(safe);
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    tracing::warn!(
                        "text index dir {} unavailable ({e}); skipping",
                        dir.display()
                    );
                    return None;
                }
                match medulla_text::TextIndex::open(&dir) {
                    Ok(ix) => ix,
                    Err(e) => {
                        tracing::warn!(
                            "open text index at {} failed ({e}); skipping",
                            dir.display()
                        );
                        return None;
                    }
                }
            }
            None => match medulla_text::TextIndex::in_memory() {
                Ok(ix) => ix,
                Err(e) => {
                    tracing::warn!("in-memory text index for {name} failed ({e}); skipping");
                    return None;
                }
            },
        };
        Some(Box::new(GraphTextIndex::new(ix)))
    }
}

impl SecondaryIndexFactory for ServerIndexFactory {
    fn for_graph(&self, _name: &str) -> Vec<Box<dyn SecondaryIndex>> {
        let mut out: Vec<Box<dyn SecondaryIndex>> = Vec::new();
        #[cfg(feature = "text")]
        if let Some(ix) = self.build_text(_name) {
            out.push(ix);
        }
        #[cfg(feature = "tsdb")]
        if let Some(series) = &self.series {
            out.push(Box::new(GraphTemporalIndex::new(series.clone(), _name)));
        }
        #[cfg(feature = "owl")]
        out.push(Box::new(DerivedOwlIndex::default()));
        #[cfg(feature = "geo")]
        out.push(Box::new(GraphSpatialIndex::new()));
        out
    }
}

#[cfg(all(test, feature = "tsdb"))]
mod temporal_rebuild_tests {
    use super::*;

    /// A node without a measurement is passed by, but not when a series of it is still stored.
    // spec: MEDULLA-FEDERATED-QUERY-R768.3
    #[test]
    fn a_rebuild_repairs_every_series_and_leaves_other_graphs_alone() {
        let dir = tempfile::tempdir().unwrap();
        let authority = medulla_kernel::store_authority::process_authority();
        let store = medulla_tsdb::store::SeriesStore::open_in_dir(
            dir.path(),
            medulla_kernel::store_authority::process_verifier(),
            authority.principal(),
            &authority.proof(),
        );
        let store = std::sync::Arc::new(store.unwrap());
        let point =
            |ts: i64, value: f64| serde_json::json!({"measurements": [{"ts": ts, "value": value}]});
        let core = GraphCore::new();
        for (id, row) in [
            ("measured", point(1, 1.0)),
            ("unmeasured", serde_json::json!({"type": "Note"})),
            ("never", serde_json::json!({"type": "Note"})),
        ] {
            core.add_node(id.to_string(), rmp_serde::to_vec_named(&row).unwrap());
        }
        let old = extract_measurements(point(9, 9.0).as_object().unwrap()).unwrap();
        let other = GraphTemporalIndex::new(store.clone(), "another");
        other.replace("unmeasured", &old);
        let index = GraphTemporalIndex::new(store.clone(), "graph");
        index.replace("measured", &old);
        index.replace("unmeasured", &old);

        index.full_rebuild(&core).unwrap();

        let held = |graph: &str, node: &str| store.scan_all(&temporal_series_id(graph, node));
        let expected = extract_measurements(point(1, 1.0).as_object().unwrap()).unwrap();
        assert_eq!(held("graph", "measured").unwrap(), expected);
        assert!(held("graph", "unmeasured").unwrap().is_empty());
        assert_eq!(held("another", "unmeasured").unwrap(), old);
    }
}

#[cfg(all(test, feature = "text"))]
mod batch_update_tests {
    use super::*;

    fn text_hits(core: &GraphCore, query: &str) -> Vec<String> {
        core.indexes()
            .with_server_index(medulla_graph_core::index::IndexKind::Text, |index| {
                index
                    .as_any()
                    .downcast_ref::<GraphTextIndex>()
                    .expect("graph text index")
                    .search(query, 10)
                    .unwrap()
                    .into_iter()
                    .map(|hit| hit.id)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Documents written ahead are found when their change is published and not before. A change
    /// that failed leaves none, also when another write is the next to commit.
    // spec: MEDULLA-TYPED-PACKS-R106.36
    #[test]
    fn documents_written_ahead_are_found_with_their_change() {
        // A small change waits for a search; a large one is written before it is published.
        for beside in [0, WAITING_DOCUMENTS / 8] {
            written_ahead(beside);
        }
    }

    fn written_ahead(beside: usize) {
        use medulla_kernel::graph_delta::{GraphRowDelta, GroupPublication};
        let core = std::sync::Arc::new(GraphCore::new());
        core.register_index(Box::new(GraphTextIndex::new(
            medulla_text::TextIndex::in_memory().unwrap(),
        )));
        core.indexes().rebuild_server_indexes(&core);
        let adds = |id: &str, text: &str| {
            let after = GraphCore::new();
            let row = rmp_serde::to_vec_named(&serde_json::json!({"text": text})).unwrap();
            after.add_node(id.to_string(), row.clone());
            for n in 0..beside {
                after.add_node(format!("beside-{n}"), b"\x80".to_vec());
            }
            GraphRowDelta::between(&GraphCore::new().snapshot(), &after.snapshot()).unwrap()
        };
        let of = |deltas: Vec<GraphRowDelta>| {
            let deltas = deltas.into_iter().map(std::borrow::Cow::Owned).collect();
            let mut group = GroupPublication::of(&core, deltas);
            group.prepare(&core);
            group
        };

        let failed = of(vec![adds("failed", "zebra")]);
        assert!(text_hits(&core, "zebra").is_empty());
        failed.settle(&core, false);
        let cut = of(vec![adds("cut", "zebra")]);
        drop(cut);
        adds("other", "horse").publish_to(&core, 1).unwrap();
        core.mark_dirty_at(1);
        assert!(text_hits(&core, "zebra").is_empty());
        assert_eq!(text_hits(&core, "horse"), ["other"]);

        let group = of(vec![
            adds("one", "zebra"),
            adds("two", "zebra"),
            adds("one", "lion"),
        ]);
        group.settle(&core, true);
        let ahead = |text: &GraphTextIndex| text.writing.lock().unwrap().ahead != Ahead::Nothing;
        let is_ahead = core.indexes().with_server_index(IndexKind::Text, |index| {
            ahead(index.as_any().downcast_ref().unwrap())
        });
        assert_eq!(is_ahead, Some(beside > 0));
        assert!(text_hits(&core, "zebra").is_empty());
        group.publish_to(&core, 2).unwrap();
        assert_eq!(text_hits(&core, "zebra"), ["two"]);
        assert_eq!(text_hits(&core, "lion"), ["one"]);
        assert_eq!(core.version(), 4);
        assert!(ServedTextIndex::new(core.clone()).read(|_| ()).is_ok());
    }

    /// The documents of small changes are written together by the next search, or by the engine
    /// when none comes. A row that is taken out leaves the index at once.
    // spec: MEDULLA-TYPED-PACKS-R106.36
    #[test]
    fn small_changes_wait_for_a_search_and_a_removal_does_not() {
        let core = GraphCore::new();
        let text = GraphTextIndex::new(medulla_text::TextIndex::in_memory().unwrap());
        let row = |body: &str| rmp_serde::to_vec_named(&serde_json::json!({"text": body})).unwrap();
        let write = |id: &str, body: &str| {
            let mut change = ChangeSet::new();
            let node = medulla_graph_core::index::NodeChange::with_properties(id.into(), row(body));
            change.added_nodes.push(node);
            text.apply_delta(&core, &change).unwrap();
        };
        let waiting = || text.writing.lock().unwrap().waiting.len();
        let found = |word: &str| -> Vec<String> {
            let hits = text.search(word, 9).unwrap();
            let mut ids: Vec<_> = hits.into_iter().map(|hit| hit.id).collect();
            ids.sort();
            ids
        };
        write("a", "zebra");
        write("b", "zebra");
        write("a", "lion");
        assert_eq!(waiting(), 2);
        assert_eq!(found("zebra"), ["b"]);
        assert_eq!(waiting(), 0);
        assert_eq!(found("lion"), ["a"]);

        write("c", "zebra");
        text.write_waiting();
        assert_eq!(
            (waiting(), found("zebra")),
            (0, vec!["b".into(), "c".into()])
        );

        write("d", "zebra");
        let mut removal = ChangeSet::new();
        removal.removed_nodes.push("b".into());
        text.apply_delta(&core, &removal).unwrap();
        assert_eq!(
            (waiting(), found("zebra")),
            (0, vec!["c".into(), "d".into()])
        );

        for n in 0..=WAITING_DOCUMENTS {
            write(&format!("n{n}"), "zebra");
        }
        assert!(waiting() < WAITING_DOCUMENTS, "what waits has a bound");
    }

    #[test]
    fn public_batch_keeps_text_manifest_complete_and_tombstones_removed_docs() {
        let core = std::sync::Arc::new(GraphCore::new());
        core.add_node(
            "doc".to_string(),
            rmp_serde::to_vec_named(&serde_json::json!({"text": "legacy phrase"})).unwrap(),
        );
        core.register_index(Box::new(GraphTextIndex::new(
            medulla_text::TextIndex::in_memory().unwrap(),
        )));
        core.indexes().rebuild_server_indexes(&core);
        assert_eq!(text_hits(&core, "legacy"), vec!["doc"]);

        let update = rmp_serde::to_vec_named(&serde_json::json!([
            {"op": "upsert_node", "id": "doc", "properties": {"text": "current phrase"}},
            {"op": "add_embedding", "id": "doc", "embedding": [1.0, 0.0]}
        ]))
        .unwrap();
        medulla_graph_algos::algorithms::batch_update(&core, &update).unwrap();
        core.mark_dirty();
        assert!(ServedTextIndex::new(core.clone()).read(|_| ()).is_ok());
        assert!(text_hits(&core, "legacy").is_empty());
        assert_eq!(text_hits(&core, "current"), vec!["doc"]);

        let remove = rmp_serde::to_vec_named(&serde_json::json!([
            {"op": "remove_node", "id": "doc"}
        ]))
        .unwrap();
        medulla_graph_algos::algorithms::batch_update(&core, &remove).unwrap();
        core.mark_dirty();
        assert!(text_hits(&core, "current").is_empty());
        assert_eq!(core.semantic_store.read().get_embedding("doc"), None);
        assert!(core
            .indexes()
            .server_manifests()
            .iter()
            .all(|(_, manifest)| {
                manifest.covers_source(
                    core.version(),
                    core.node_count() as u64,
                    core.edge_count() as u64,
                )
            }));
    }
}

#[cfg(all(test, feature = "text"))]
mod sanitize_tenant_dir_tests {
    use super::*;

    /// The exact four-tenant collision the OLD `map(|c| ...).collect()` scheme
    /// produced (every non-alphanumeric byte collapsed to the same `_`):
    /// `"agent:planner"`, `"agent-planner"`, `"agent.planner"`, and
    /// `"agent_planner"` all sanitized to the identical `"agent_planner"`
    /// string, so two distinct tenants' Tantivy text indexes silently shared
    /// one on-disk directory. The injective scheme must map all four to
    /// pairwise-DISTINCT names.
    #[test]
    fn distinct_tenant_names_no_longer_collide() {
        let names = [
            "agent:planner",
            "agent-planner",
            "agent.planner",
            "agent_planner",
        ];
        let sanitized: Vec<String> = names.iter().map(|n| sanitize_text_dir_name(n)).collect();

        let mut unique = sanitized.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(
            unique.len(),
            names.len(),
            "expected {} pairwise-distinct sanitized names, got {:?}",
            names.len(),
            sanitized
        );

        // Confirm this is exactly the collision the old scheme produced — i.e.
        // the fix actually changed the outcome, not just that the new scheme is
        // injective in the abstract.
        let old_scheme = |n: &str| -> String {
            n.chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect()
        };
        let old_sanitized: Vec<String> = names.iter().map(|n| old_scheme(n)).collect();
        let mut old_unique = old_sanitized.clone();
        old_unique.sort();
        old_unique.dedup();
        assert_eq!(
            old_unique.len(),
            1,
            "expected the OLD scheme to collide all four names (regression baseline), got {:?}",
            old_sanitized
        );
    }

    /// End-to-end proof at the level `build_text` actually operates: two
    /// previously-colliding tenant names must root their text indexes at two
    /// different, independently-created directories on disk.
    #[test]
    fn build_text_creates_distinct_directories_for_colliding_tenant_names() {
        let tmp = tempfile::tempdir().unwrap();
        let factory = ServerIndexFactory::new().with_text_dir(Some(tmp.path().to_path_buf()));

        assert!(factory.build_text("agent:planner").is_some());
        assert!(factory.build_text("agent-planner").is_some());
        assert!(factory.build_text("agent.planner").is_some());
        assert!(factory.build_text("agent_planner").is_some());

        let dirs: Vec<std::path::PathBuf> = [
            "agent:planner",
            "agent-planner",
            "agent.planner",
            "agent_planner",
        ]
        .iter()
        .map(|n| tmp.path().join(sanitize_text_dir_name(n)))
        .collect();
        let mut unique = dirs.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(
            unique.len(),
            dirs.len(),
            "expected 4 distinct on-disk directories, got {:?}",
            dirs
        );
        for dir in &dirs {
            assert!(dir.is_dir(), "{} was not created", dir.display());
        }
    }

    #[test]
    fn long_name_falls_back_to_bounded_hash() {
        let long = "x".repeat(5000);
        let sanitized = sanitize_text_dir_name(&long);
        assert!(
            sanitized.len() < 100,
            "expected a bounded hash fallback, got length {}",
            sanitized.len()
        );
        assert!(sanitized.starts_with("~h"));
        // Two different long names must still map to different hashes.
        let other = "y".repeat(5000);
        assert_ne!(
            sanitize_text_dir_name(&long),
            sanitize_text_dir_name(&other)
        );
    }
}
