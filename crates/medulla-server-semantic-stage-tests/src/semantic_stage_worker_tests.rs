// The served proofs of the engine's semantic stage worker (MEDULLA-FEDERATED-QUERY-R756). The
// tests enter at the real served write path and call no semantic-index stage operation: the
// worker the server composition starts is the only thing that advances the index. A test waits
// for the worker's finished-pass count to move (a `watch` the worker updates after every pass),
// never for a sleep, and moves time with the engine clock the served tests inject.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use medulla_exec_incremental::exec::TextEmbedder;
use medulla_handler_retrieve::semantic_index::search::search_live;
use medulla_handler_retrieve::semantic_index_runtime::{
    existing_semantic_service, graph_source::graph_source_entity_id,
};
use medulla_kernel::kernel::dispatch_support::{
    authoritative_now_ms, with_engine_clock_frozen_at, with_engine_clock_offset,
};
use medulla_kernel::metrics::semantic_worker::{refused_count, snapshot};
use medulla_method_contract::bookmark_query::{
    BookmarkQueryLimitPolicy, BookmarkSearchResult, BookmarkSemanticSearchRequest,
};
use medulla_method_contract::introspect::{IntrospectPage, IntrospectSection};
use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::TextEmbedderOverride;
use medulla_server_ops::api::query_txn::query_support::{
    pin_embedding_space, state_text_encoder_identity, HASH_ENCODER_ID, TEXT_ENCODER_REVISION,
};
use medulla_server_request_context::knob_config;
use medulla_types::tenant_identity::tenant_scope_of;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use medulla_index_types::embedding::EmbeddingSpaceRef;
use medulla_index_types::semantic_index::{
    GraphTextPropertyRef, SemanticAnnIndexMethod, SemanticAnnIndexSpec, SemanticBindingDraft,
    SemanticIndexOp, SemanticLexicalIndexSpec, SemanticModelIdentity, SemanticPolicyComponents,
    SemanticSourceKind, SemanticSourceSelector, SemanticStage, SemanticVectorMetric,
    SEMANTIC_GRAPH_SOURCE_ACL_REVISION,
};
use medulla_served_test_harness::connector_pack_harness::{next_id, ok, Served, TENANT};
use medulla_served_test_harness::semantic_live_generation::{
    binding_of, claim_stage_leases_as, complete_graph_source_s1, complete_projection_as,
};

const CONNECTOR: &str = "bookmark-source";
const STREAM: &str = "bookmarks";
const BINDING: &str = "bookmark";

/// The longest a test waits for the worker before it reports a failure. It bounds a hang; it is
/// never waited out.
const BOUND: Duration = Duration::from_secs(60);

/// A bookmark match scores above this and a bookmark of unrelated text scores below the other.
const MATCH: f32 = 0.9;
const MISS: f32 = 0.5;

/// The words the test embedder knows, one axis each; any other word lands on the last axis.
const VOCABULARY: [&str; 15] = [
    "ownership",
    "borrow",
    "lifetimes",
    "wasm",
    "component",
    "linker",
    "vector",
    "recall",
    "cosine",
    "graph",
    "traversal",
    "paths",
    "outbox",
    "lease",
    "epoch",
];

/// A bag-of-words embedder: texts that share no word are orthogonal, and a text is its own
/// nearest neighbour. The width is fixed, so a proof reads the same score on every run.
struct WordEmbedder;

impl TextEmbedder for WordEmbedder {
    fn embed(&self, text: &str) -> Result<Vec<f32>, String> {
        let mut values = vec![0.0_f32; VOCABULARY.len() + 1];
        for word in text.split_whitespace() {
            let axis = VOCABULARY
                .iter()
                .position(|known| *known == word)
                .unwrap_or(VOCABULARY.len());
            values[axis] += 1.0;
        }
        let norm = values.iter().map(|value| value * value).sum::<f32>().sqrt();
        if norm == 0.0 {
            values[VOCABULARY.len()] = 1.0;
            return Ok(values);
        }
        for value in &mut values {
            *value /= norm;
        }
        Ok(values)
    }
}

fn override_of(embedder: Arc<dyn TextEmbedder>) -> TextEmbedderOverride {
    TextEmbedderOverride::new(
        embedder,
        HASH_ENCODER_ID,
        HASH_ENCODER_ID,
        TEXT_ENCODER_REVISION,
    )
    .expect("the test embedder embeds text")
}

/// A served state with the bookmark pack imported and `embedder` bound to it.
async fn bookmark_served(graph: &str, embedder: Option<TextEmbedderOverride>) -> Served {
    Served::provisioned_activating(graph, CONNECTOR, &[(STREAM, "Bookmark")], graph, embedder).await
}

/// One bookmark record `(record id, payload)`. A new `revision` is a new file, so the record
/// names an edit of the same bookmark.
fn bookmark(key: &str, text: &str, offset: u64, revision: &str) -> (String, Value) {
    (
        format!("record-{key}"),
        json!({
            "bookmark_id": format!("bm-{key}"),
            "record_key": key,
            "text": text,
            "body": text,
            "source_offset": offset,
            "file_sha256": format!("{:0>64}", format!("{key}{revision}")),
            "export_revision": "export-1",
            "vocabulary_revision": "vocabulary-1",
            "vocabulary_sha256": "0".repeat(64),
            "hashtags": [], "mentions": [], "tools": [], "urls": [], "domains": [],
        }),
    )
}

async fn write(served: &Served, records: &[(String, Value)]) {
    let records: Vec<(&str, Value)> = records
        .iter()
        .map(|(id, payload)| (id.as_str(), payload.clone()))
        .collect();
    served.ingest(STREAM, &records).await;
}

/// The typed refusal codes of the worker, for a failure message.
const REFUSAL_CODES: [&str; 7] = [
    "SEMANTIC_WORKER_NO_EMBEDDER",
    "SEMANTIC_WORKER_SOURCE_STALE",
    "SEMANTIC_WORKER_LEASE_LOST",
    "SEMANTIC_WORKER_STAGE_FAILED",
    "SEMANTIC_WORKER_STAGE_TIMEOUT",
    "SEMANTIC_WORKER_BACKPRESSURE",
    "SEMANTIC_WORKER_GENERATION_SUPERSEDED",
];

/// Wait until `condition` holds, checking it after every pass the worker finishes. The first
/// check is made at once, so a condition that already holds returns without a pass.
async fn wait_until(served: &Served, what: &str, mut condition: impl FnMut() -> bool) {
    let wake = served.state().read().await.semantic_wake.clone();
    let mut passes = wake.subscribe_passes();
    tokio::time::timeout(BOUND, passes.wait_for(|_| condition()))
        .await
        .unwrap_or_else(|_| {
            let refusals: Vec<(&str, u64)> = REFUSAL_CODES
                .iter()
                .map(|code| (*code, refused_count(code)))
                .filter(|(_, count)| *count > 0)
                .collect();
            panic!(
                "{what} did not happen within {BOUND:?}: {:?}, refusals {refusals:?}",
                snapshot()
            )
        })
        .expect("the worker's pass channel stays open");
}

async fn search(
    served: &Served,
    text: &str,
    max_hits: u32,
) -> medulla_protocol_contracts::support_04::Response {
    served
        .verified(
            TENANT,
            &["kg:read"],
            Method::BookmarkSemanticSearch {
                request: Box::new(BookmarkSemanticSearchRequest {
                    query_embedding: Vec::new(),
                    query_text: Some(text.to_string()),
                    source_ids: Vec::new(),
                    limit_policy: BookmarkQueryLimitPolicy {
                        max_hits,
                        max_relationships: 10,
                        max_response_bytes: 1 << 20,
                    },
                    cursor: None,
                }),
            },
        )
        .await
}

/// Search for `text` until the answer satisfies `accept`, re-checking after each pass the worker
/// finishes. An index with no live generation answers `BOOKMARK_INDEX_STALE`, never an empty
/// success, so the stale answer is the one refusal that waits.
async fn search_until(
    served: &Served,
    text: &str,
    max_hits: u32,
    accept: impl Fn(&BookmarkSearchResult) -> bool,
) -> BookmarkSearchResult {
    let wake = served.state().read().await.semantic_wake.clone();
    loop {
        let mut passes = wake.subscribe_passes();
        let response = search(served, text, max_hits).await;
        let answer = if response.error.is_none() {
            let found: BookmarkSearchResult = ok("BookmarkSemanticSearch", response);
            if accept(&found) {
                return found;
            }
            format!("{found:?}")
        } else {
            assert_eq!(
                response.error.as_deref(),
                Some("BOOKMARK_INDEX_STALE"),
                "the bookmark search was refused: {response:?}"
            );
            format!("{response:?}")
        };
        tokio::time::timeout(BOUND, passes.changed())
            .await
            .unwrap_or_else(|_| {
                panic!(
                    "the search for {text:?} never answered as expected: {answer}; {:?}",
                    snapshot()
                )
            })
            .expect("the worker's pass channel stays open");
    }
}

/// The hit named `id` of `found`, with its score.
fn score_of(found: &BookmarkSearchResult, id: &str) -> Option<f32> {
    found
        .hits
        .iter()
        .find(|hit| hit.id == id)
        .map(|hit| hit.score)
}

fn first_is(found: &BookmarkSearchResult, id: &str) -> bool {
    found.hits.first().is_some_and(|hit| hit.id == id) && score_of(found, id) > Some(MATCH)
}

async fn worker_row(served: &Served) -> Value {
    let page: IntrospectPage = ok(
        "Introspect indexes",
        served
            .call_on(
                "__commons__",
                &format!("semantic-worker-introspect-{}", next_id()),
                Method::Introspect {
                    section: IntrospectSection::Indexes,
                    limit: None,
                    cursor: None,
                },
            )
            .await,
    );
    page.rows
        .into_iter()
        .find(|row| row["key"] == "semantic_worker")
        .expect("the indexes section reports the semantic worker")
}

// spec: MEDULLA-FEDERATED-QUERY-R756.9
// spec: MEDULLA-FEDERATED-QUERY-R756.3
// spec: MEDULLA-FEDERATED-QUERY-R756.4
// spec: MEDULLA-FEDERATED-QUERY-R756.8
#[tokio::test(flavor = "multi_thread")]
async fn a_written_bookmark_is_searchable_with_no_stage_calls() {
    let served = bookmark_served(
        "semantic-worker-graph",
        Some(override_of(Arc::new(WordEmbedder))),
    )
    .await;
    let before = snapshot().completed_s5;
    medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state()));
    write(
        &served,
        &[bookmark("alpha", "ownership borrow lifetimes", 1, "f11e")],
    )
    .await;
    wait_until(&served, "S5 of the first generation", || {
        snapshot().completed_s5 > before
    })
    .await;
    // The worker reports what it did: every claim is a completion or a refusal, and the lag of
    // the oldest pending lease is named.
    let row = worker_row(&served).await;
    let (claimed, completed, refused) = (
        row["claimed"].as_u64().expect("claimed is counted"),
        row["completed"].as_u64().expect("completed is counted"),
        row["refused"].as_u64().expect("refused is counted"),
    );
    assert!(completed >= 5, "S1 to S5 each completed once: {row}");
    assert!(claimed >= completed + refused, "{row}");
    assert!(row["lag_ms"].is_u64(), "the lag is reported: {row}");
    // S5 completes before the S6 worker activates the generation, so the search waits for the
    // live generation.
    let found = search_until(&served, "ownership borrow lifetimes", 5, |found| {
        first_is(found, "bookmark:alpha")
    })
    .await;
    assert_eq!(
        found.hits.first().map(|hit| hit.id.as_str()),
        Some("bookmark:alpha"),
        "the written bookmark is the first hit"
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R756.9
// spec: MEDULLA-FEDERATED-QUERY-R756.2
// spec: MEDULLA-FEDERATED-QUERY-R756.4
#[tokio::test(flavor = "multi_thread")]
async fn an_edited_bookmark_is_searchable_by_its_new_text_only() {
    const OLD: &str = "ownership borrow lifetimes";
    const NEW: &str = "graph traversal paths";
    const BETA: &str = "wasm component linker";
    const GAMMA: &str = "vector recall cosine";
    let served = bookmark_served(
        "semantic-worker-reindex",
        Some(override_of(Arc::new(WordEmbedder))),
    )
    .await;
    medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state()));

    // Two bookmarks are indexed in the first generation.
    write(
        &served,
        &[
            bookmark("alpha", OLD, 1, "f11e"),
            bookmark("beta", BETA, 2, "f11e"),
        ],
    )
    .await;
    wait_until(&served, "S5 of the first generation", || {
        snapshot().completed_s5 >= 2
    })
    .await;
    let first = search_until(&served, OLD, 5, |found| first_is(found, "bookmark:alpha")).await;
    let first_generation = first.binding.index_revision;

    // The text of the first bookmark is edited. The worker starts a new generation at the
    // revision it observes and indexes both bookmarks again; no test call touches a stage.
    write(&served, &[bookmark("alpha", NEW, 3, "f22e")]).await;
    wait_until(&served, "S5 of the second generation", || {
        snapshot().completed_s5 >= 4
    })
    .await;
    let edited = search_until(&served, NEW, 5, |found| {
        first_is(found, "bookmark:alpha") && found.binding.index_revision > first_generation
    })
    .await;
    assert!(edited.binding.index_revision > first_generation);
    let by_old_text = search_until(&served, OLD, 5, |found| {
        found.binding.index_revision == edited.binding.index_revision
    })
    .await;
    assert!(
        score_of(&by_old_text, "bookmark:alpha") < Some(MISS),
        "the old text no longer matches the edited bookmark: {by_old_text:?}"
    );
    assert_eq!(
        served
            .properties("bookmark:alpha")
            .await
            .expect("the edited node")["text"],
        NEW
    );
    // The bookmark that was not edited is still found: one generation holds every bookmark.
    let beta = search_until(&served, BETA, 5, |found| first_is(found, "bookmark:beta")).await;
    assert_eq!(beta.binding.index_revision, edited.binding.index_revision);

    // A bookmark written after that enters the next generation beside the two that exist.
    write(&served, &[bookmark("gamma", GAMMA, 4, "f11e")]).await;
    wait_until(&served, "S5 of the third generation", || {
        snapshot().completed_s5 >= 7
    })
    .await;
    let gamma = search_until(&served, GAMMA, 5, |found| {
        first_is(found, "bookmark:gamma") && found.binding.index_revision > first_generation + 1
    })
    .await;
    assert!(gamma.binding.index_revision > edited.binding.index_revision);
    for (text, id) in [
        (NEW, "bookmark:alpha"),
        (BETA, "bookmark:beta"),
        (GAMMA, "bookmark:gamma"),
    ] {
        let found = search_until(&served, text, 5, |found| first_is(found, id)).await;
        assert_eq!(found.binding.index_revision, gamma.binding.index_revision);
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R756.5
#[tokio::test(flavor = "multi_thread")]
async fn a_burst_over_the_batch_cap_is_drained_in_bounded_passes() {
    const BATCH_CAP: u64 = 2;
    // The caps are knobs read once per process; this test runs in its own process.
    let loaded = knob_config::load_knobs(
        &[
            format!("semantic_worker.batch_cap={BATCH_CAP}"),
            "semantic_worker.concurrency=1".to_string(),
        ],
        |_| None,
    )
    .expect("the worker caps load");
    knob_config::install(loaded);
    assert_eq!(knob_config::knobs().semantic_worker_batch_cap, BATCH_CAP);

    let texts: Vec<String> = VOCABULARY
        .iter()
        .take(7)
        .map(|word| (*word).to_string())
        .collect();
    let served = bookmark_served(
        "semantic-worker-burst",
        Some(override_of(Arc::new(WordEmbedder))),
    )
    .await;
    medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state()));
    // One commit of seven bookmarks: seven entities over a claim of two.
    let records: Vec<(String, Value)> = texts
        .iter()
        .enumerate()
        .map(|(at, text)| bookmark(&format!("b{at}"), text, at as u64 + 1, "f11e"))
        .collect();
    write(&served, &records).await;
    let entities = texts.len() as u64;
    wait_until(&served, "S5 of every bookmark", || {
        snapshot().completed_s5 >= entities
    })
    .await;

    // Nothing is dropped: every bookmark is a hit of its own text, and one search holds all.
    for (at, text) in texts.iter().enumerate() {
        let id = format!("bookmark:b{at}");
        search_until(&served, text, 10, |found| first_is(found, &id)).await;
    }
    let all = search_until(&served, &texts[0], 10, |found| {
        found.hits.len() == texts.len()
    })
    .await;
    assert_eq!(all.hits.len(), texts.len());

    let counts = snapshot();
    // Within the caps: no claim held more than the batch cap and no more than the one allowed
    // lease was worked at once.
    assert!(counts.max_claim <= BATCH_CAP, "{counts:?}");
    assert!(counts.max_claim >= 1, "{counts:?}");
    assert!(counts.peak_in_flight <= 1, "{counts:?}");
    // The cap was hit and the worker said so: typed backpressure, counted under its own code and
    // reported by Introspect, with every stage of every bookmark completed once.
    let passes_for_a_claim = entities.div_ceil(BATCH_CAP);
    assert!(counts.backpressure >= 1, "{counts:?}");
    assert_eq!(
        counts.backpressure,
        refused_count("SEMANTIC_WORKER_BACKPRESSURE")
    );
    assert_eq!(
        counts.refused, counts.backpressure,
        "no other refusal: {counts:?}"
    );
    assert_eq!(
        counts.completed,
        5 * entities,
        "each stage once: {counts:?}"
    );
    // Each pass finishes at least one lease, so the drain is bounded by the work it holds, and
    // a claim of at most two leases needs at least ceil(7 / 2) passes.
    assert!(counts.passes >= passes_for_a_claim, "{counts:?}");
    assert!(counts.passes <= counts.completed + 2, "{counts:?}");
    let row = worker_row(&served).await;
    assert_eq!(row["backpressure"], counts.backpressure);
    assert_eq!(row["in_flight"], 0, "no lease is left held: {row}");
}

/// A gate a blocking thread waits on until the test opens it.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn open(&self) {
        *self.open.lock().expect("the gate lock") = true;
        self.changed.notify_all();
    }

    /// Block until the gate opens. The wait is bounded so a failed test cannot hang its process.
    fn pass(&self) {
        let guard = self.open.lock().expect("the gate lock");
        let _ = self
            .changed
            .wait_timeout_while(guard, BOUND, |open| !*open)
            .expect("the gate wait");
    }
}

/// An embedder that stops inside `embed` until its gate opens, reports each text it was given
/// and records them in call order. An empty text, the width probe, never waits.
struct GatedEmbedder {
    gate: Arc<Gate>,
    entered: tokio::sync::mpsc::Sender<String>,
    order: Arc<Mutex<Vec<String>>>,
}

impl TextEmbedder for GatedEmbedder {
    fn embed(&self, text: &str) -> Result<Vec<f32>, String> {
        if !text.is_empty() {
            self.order
                .lock()
                .expect("the order lock")
                .push(text.to_string());
            // try_send, not send: `embed` is synchronous and the bounded send is
            // async; the tap discards the outcome either way.
            let _ = self.entered.try_send(text.to_string());
            self.gate.pass();
        }
        WordEmbedder.embed(text)
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R756.6
// spec: MEDULLA-FEDERATED-QUERY-R756.4
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_reclaims_an_expired_lease_and_finishes_the_generation() {
    const TEXTS: [&str; 3] = [
        "ownership borrow lifetimes",
        "wasm component linker",
        "vector recall cosine",
    ];
    let gate = Arc::new(Gate::default());
    let (entered, mut entered_rx) = tokio::sync::mpsc::channel(8);
    let order = Arc::new(Mutex::new(Vec::new()));
    let served = bookmark_served(
        "semantic-worker-restart",
        Some(override_of(Arc::new(GatedEmbedder {
            gate: Arc::clone(&gate),
            entered,
            order: Arc::clone(&order),
        }))),
    )
    .await;
    write(
        &served,
        &[
            bookmark("alpha", TEXTS[0], 1, "f11e"),
            bookmark("beta", TEXTS[1], 2, "f11e"),
            bookmark("gamma", TEXTS[2], 3, "f11e"),
        ],
    )
    .await;

    // The first worker completes S1 to S3 of the three bookmarks, claims their three S4 leases
    // and stops inside the embedding of the first. It is then killed holding all three.
    let first = medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state()))
        .expect("the worker is enabled");
    let entered_first = tokio::time::timeout(BOUND, entered_rx.recv())
        .await
        .expect("the worker reached S4")
        .expect("the embedder reports the text");
    assert!(TEXTS.contains(&entered_first.as_str()), "{entered_first}");
    first.abort();
    assert!(first
        .await
        .expect_err("the worker was killed")
        .is_cancelled());
    gate.open();
    let before = snapshot();
    assert_eq!(
        before.completed, 9,
        "S1 to S3 of three bookmarks: {before:?}"
    );
    assert_eq!(before.completed_s5, 0, "{before:?}");

    // A restart finds the leases still held by the dead process: they are not claimable until
    // their lease time passes. The restart runs on an engine clock moved past it, so no test
    // waits for the lease to expire.
    let lease_ms = knob_config::knobs().semantic_worker_lease_ms;
    let second = tokio::spawn(with_engine_clock_offset(
        lease_ms + 1_000,
        medulla_server_workers::semantic_stage_worker::run_loop(Arc::clone(served.state())),
    ));
    wait_until(&served, "S5 of the generation after the restart", || {
        snapshot().completed_s5 >= 3
    })
    .await;

    // The three expired leases were claimed again in outbox order, and every stage was
    // completed exactly once: the killed claim is the only one that never completed.
    let embedded = order.lock().expect("the order lock").clone();
    assert_eq!(embedded.len(), 4, "{embedded:?}");
    assert_eq!(
        embedded[0], embedded[1],
        "the killed lease is claimed again first: {embedded:?}"
    );
    let mut rest = embedded[1..].to_vec();
    rest.sort();
    let mut every = TEXTS.to_vec();
    every.sort();
    assert_eq!(
        rest, every,
        "each of the three leases is embedded once after the restart: {embedded:?}"
    );
    let after = snapshot();
    assert_eq!(
        after.completed, 15,
        "five stages of three bookmarks: {after:?}"
    );
    assert_eq!(after.claimed, after.completed + 1, "{after:?}");
    assert_eq!(refused_count("SEMANTIC_WORKER_LEASE_LOST"), 0);
    // The finished generation is live and holds all three bookmarks.
    for (key, text) in [("alpha", TEXTS[0]), ("beta", TEXTS[1]), ("gamma", TEXTS[2])] {
        let id = format!("bookmark:{key}");
        search_until(&served, text, 5, |found| {
            first_is(found, &id) && found.hits.len() == 3
        })
        .await;
    }
    second.abort();
}

// spec: MEDULLA-FEDERATED-QUERY-R756.4
#[tokio::test(flavor = "multi_thread")]
async fn no_embedder_releases_the_s4_lease_and_counts_it() {
    const TEXT: &str = "ownership borrow lifetimes";
    let served = bookmark_served(
        "semantic-worker-no-embedder",
        Some(override_of(Arc::new(WordEmbedder))),
    )
    .await;
    // The index was authored in the embedder's space; the engine then has none bound.
    served.state().write().await.text_embedder_override = None;
    medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state()));
    write(&served, &[bookmark("alpha", TEXT, 1, "f11e")]).await;
    wait_until(&served, "the S4 lease refused for no embedder", || {
        refused_count("SEMANTIC_WORKER_NO_EMBEDDER") >= 1
    })
    .await;
    let stopped = snapshot();
    // S1 to S3 completed; S4 embedded nothing and was counted, and its lease is released.
    assert_eq!(stopped.completed, 3, "{stopped:?}");
    assert_eq!(stopped.completed_s5, 0, "{stopped:?}");
    assert_eq!(
        stopped.in_flight, 0,
        "the S4 lease is released: {stopped:?}"
    );

    // The released lease is claimable again: bind an embedder, wake the worker, and S4 and S5
    // complete once each.
    let wake = {
        let mut state = served.state().write().await;
        state.text_embedder_override = Some(override_of(Arc::new(WordEmbedder)));
        state.semantic_wake.clone()
    };
    wake.signal();
    wait_until(&served, "S5 after the embedder is bound", || {
        snapshot().completed_s5 >= 1
    })
    .await;
    let done = snapshot();
    assert_eq!(done.completed, 5, "S4 and S5 completed once each: {done:?}");
    search_until(&served, TEXT, 5, |found| first_is(found, "bookmark:alpha")).await;
}

// spec: MEDULLA-FEDERATED-QUERY-R756.2
// spec: MEDULLA-FEDERATED-QUERY-R756.9
#[tokio::test(flavor = "multi_thread")]
async fn an_edit_made_while_a_generation_is_building_is_indexed_when_it_settles() {
    const OLD: &str = "ownership borrow lifetimes";
    const NEW: &str = "graph traversal paths";
    let served = bookmark_served(
        "semantic-worker-edit-during-build",
        Some(override_of(Arc::new(WordEmbedder))),
    )
    .await;
    // With no embedder bound the first generation stays `Building`: S1 to S3 complete and S4
    // has nothing to embed with.
    served.state().write().await.text_embedder_override = None;
    medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state()));
    write(&served, &[bookmark("alpha", OLD, 1, "f11e")]).await;
    wait_until(&served, "the first generation building", || {
        refused_count("SEMANTIC_WORKER_NO_EMBEDDER") >= 1
    })
    .await;
    // The bookmark is edited while that generation is building. The text its S4 would embed is
    // no longer the text S1 committed, so the generation can never finish as pinned: the next
    // admission supersedes it with a generation at the revision of the edit.
    write(&served, &[bookmark("alpha", NEW, 2, "f22e")]).await;
    wait_until(&served, "the building generation superseded", || {
        refused_count("SEMANTIC_WORKER_GENERATION_SUPERSEDED") >= 1
    })
    .await;
    assert_eq!(snapshot().completed_s5, 0, "{:?}", snapshot());

    // The embedder is bound: the generation that holds the edit finishes, and no test call
    // touches a stage.
    let wake = {
        let mut state = served.state().write().await;
        state.text_embedder_override = Some(override_of(Arc::new(WordEmbedder)));
        state.semantic_wake.clone()
    };
    wake.signal();
    wait_until(&served, "S5 of the generation that holds the edit", || {
        snapshot().completed_s5 >= 1
    })
    .await;
    let edited = search_until(&served, NEW, 5, |found| first_is(found, "bookmark:alpha")).await;
    let by_old_text = search_until(&served, OLD, 5, |found| {
        found.binding.index_revision == edited.binding.index_revision
    })
    .await;
    assert!(
        score_of(&by_old_text, "bookmark:alpha") < Some(MISS),
        "the old text no longer matches: {by_old_text:?}"
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R756.2
// spec: MEDULLA-FEDERATED-QUERY-R756.4
#[tokio::test(flavor = "multi_thread")]
async fn an_edit_committed_after_the_source_read_is_indexed_without_another_commit() {
    const OLD: &str = "ownership borrow lifetimes";
    const NEW: &str = "graph traversal paths";
    let served = bookmark_served(
        "semantic-worker-edit-in-gap",
        Some(override_of(Arc::new(WordEmbedder))),
    )
    .await;
    medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state()));
    write(&served, &[bookmark("alpha", OLD, 1, "f11e")]).await;
    search_until(&served, OLD, 5, |found| first_is(found, "bookmark:alpha")).await;

    // One pass has read the bookmark and has not claimed the wakeups: the edit commits there.
    let wake = served.state().read().await.semantic_wake.clone();
    let passes = wake.subscribe_passes();
    let (held, go_on) = medulla_server_workers::semantic_stage_worker::test_gate::hold_next_pass();
    wake.signal();
    tokio::time::timeout(BOUND, held)
        .await
        .expect("a pass reads the source")
        .expect("the pass is held");
    let before = *passes.borrow();
    write(&served, &[bookmark("alpha", NEW, 2, "f22e")]).await;
    go_on.send(()).expect("the held pass goes on");
    search_until(&served, NEW, 5, |found| first_is(found, "bookmark:alpha")).await;

    // The wakeup the held pass released starts a bounded number of passes, and then the worker
    // is idle. The window only gives a loop time to show: a retry runs every 100 ms.
    const MOST_PASSES: u64 = 12;
    let mut later = wake.subscribe_passes();
    let looped = tokio::time::timeout(
        Duration::from_secs(2),
        later.wait_for(|count| count - before > MOST_PASSES),
    )
    .await;
    assert!(
        looped.is_err(),
        "the worker loops: {} passes, {:?}",
        *wake.subscribe_passes().borrow() - before,
        snapshot()
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R756.6
// spec: MEDULLA-FEDERATED-QUERY-R756.7
#[tokio::test(flavor = "multi_thread")]
async fn a_completion_under_the_old_epoch_is_refused_lease_lost() {
    // The engine's worker and an external worker share one lease fence. An external worker
    // (this test, calling the wire ops) holds the S2 lease of a bookmark; its lease time passes
    // on the injected engine clock and the lease is claimed again under a higher epoch. The
    // completion the first holder then makes is refused, and the new holder's is accepted.
    let served = bookmark_served(
        "semantic-worker-epoch",
        Some(override_of(Arc::new(WordEmbedder))),
    )
    .await;
    served.subscribe_source_dirty().await;
    write(
        &served,
        &[bookmark("alpha", "ownership borrow lifetimes", 1, "f11e")],
    )
    .await;
    let dirty = served.source_dirty_records().await;
    assert_eq!(dirty.len(), 1, "one commit wakes the bound source once");
    complete_graph_source_s1(&served, BINDING, &dirty[0]).await;

    // The lease is the row's own length. The engine clock is stopped at one instant for each
    // call, so the host's speed never decides whether a lease has expired: the test moves the
    // clock past the expiry by choosing the instant.
    let lease_ms = knob_config::knobs().semantic_worker_lease_ms;
    let start = authoritative_now_ms();
    let claim = || {
        Box::pin(claim_stage_leases_as(
            &served,
            BINDING,
            "external-worker",
            SemanticStage::GraphProjection,
            lease_ms,
        ))
    };
    let old = frozen(start, claim()).await;
    assert_eq!(old.len(), 1, "one S2 lease");
    let expired = start + lease_ms + 1;
    let new = frozen(expired, claim()).await;
    assert_eq!(new.len(), 1, "the expired lease is claimed again");
    assert_eq!(old[0].intent, new[0].intent, "the same stage");
    assert!(
        new[0].lease.lease_epoch > old[0].lease.lease_epoch,
        "the second claim carries a higher epoch"
    );

    // A completion by the first holder that arrives inside its own lease time is fenced by the
    // epoch the second claim superseded.
    let replay = frozen(
        start + 1,
        Box::pin(complete_projection_as(&served, BINDING, &old[0])),
    )
    .await;
    let detail = format!("{replay:?}");
    assert!(
        replay.error.is_some() && detail.contains("STALE_OUTBOX_LEASE"),
        "a completion under the old epoch is refused: {detail}"
    );
    // One that arrives after the lease time is refused as an expired lease; the worker counts
    // both as one lost lease.
    let late = frozen(
        expired,
        Box::pin(complete_projection_as(&served, BINDING, &old[0])),
    )
    .await;
    let detail = format!("{late:?}");
    assert!(
        late.error.is_some() && detail.contains("EXPIRED"),
        "a completion after the lease time is refused: {detail}"
    );
    let accepted = frozen(
        expired,
        Box::pin(complete_projection_as(&served, BINDING, &new[0])),
    )
    .await;
    assert!(
        accepted.error.is_none(),
        "the current holder completes: {accepted:?}"
    );
}

/// `future` run with the engine clock stopped at `now_ms`, on the heap.
async fn frozen<T>(
    now_ms: u64,
    future: std::pin::Pin<Box<dyn std::future::Future<Output = T> + '_>>,
) -> T {
    Box::pin(with_engine_clock_frozen_at(now_ms, future)).await
}

/// The three bookmarks the multi-entity proofs write, in outbox order.
const THREE: [(&str, &str); 3] = [
    ("alpha", "ownership borrow lifetimes"),
    ("beta", "wasm component linker"),
    ("gamma", "vector recall cosine"),
];

/// Three bookmarks written in one commit; the worker is started and the first generation is
/// awaited through its S5. Returns the order the embedder saw the texts in.
async fn three_bookmarks_through_s5(graph: &str) -> (Served, Arc<Mutex<Vec<String>>>) {
    let gate = Arc::new(Gate::default());
    gate.open();
    let (entered, _entered_rx) = tokio::sync::mpsc::channel(8);
    let order = Arc::new(Mutex::new(Vec::new()));
    let served = bookmark_served(
        graph,
        Some(override_of(Arc::new(GatedEmbedder {
            gate,
            entered,
            order: Arc::clone(&order),
        }))),
    )
    .await;
    medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state()));
    let records: Vec<(String, Value)> = THREE
        .iter()
        .enumerate()
        .map(|(at, (key, text))| bookmark(key, text, at as u64 + 1, "f11e"))
        .collect();
    write(&served, &records).await;
    wait_until(&served, "S5 of the three bookmarks", || {
        snapshot().completed_s5 >= THREE.len() as u64
    })
    .await;
    (served, order)
}

// spec: MEDULLA-FEDERATED-QUERY-R756.4
#[tokio::test(flavor = "multi_thread")]
async fn a_commit_wake_claims_in_outbox_order_and_acks_in_claim_order() {
    let (served, order) = three_bookmarks_through_s5("semantic-worker-order").await;
    // S4 embeds each lease the claim hands out, one at a time, so the embedder saw each text
    // once: a lease claimed twice, or one released and worked again, would show as a repeat.
    // (The embedder is read before any search, which embeds its query through the same model.)
    let mut embedded = order.lock().expect("the order lock").clone();
    embedded.sort();
    let mut written: Vec<String> = THREE.iter().map(|(_, text)| (*text).to_string()).collect();
    written.sort();
    assert_eq!(embedded, written, "each lease is claimed and worked once");
    search_until(&served, THREE[0].1, 5, |found| {
        found.hits.len() == THREE.len()
    })
    .await;
    // Acknowledgements are made in claim order: an acknowledgement past a released or skipped
    // lease is refused as an outbox gap, so a single refusal of any code would show it. Every
    // claimed lease completed once: five stages of three bookmarks.
    let counts = snapshot();
    let refusals: Vec<(&str, u64)> = REFUSAL_CODES
        .iter()
        .map(|code| (*code, refused_count(code)))
        .filter(|(_, count)| *count > 0)
        .collect();
    assert!(refusals.is_empty(), "no lease was refused: {refusals:?}");
    assert_eq!(counts.completed, 15, "{counts:?}");
    assert_eq!(counts.claimed, counts.completed, "{counts:?}");
    assert_eq!(counts.in_flight, 0, "{counts:?}");
}

// spec: MEDULLA-FEDERATED-QUERY-R756.4
#[tokio::test(flavor = "multi_thread")]
async fn s5_completion_hands_off_to_s6_and_activates() {
    let (served, _order) = three_bookmarks_through_s5("semantic-worker-handoff").await;
    // The handoff is the end of the pass that completed S5: the generation holding all three
    // bookmarks goes live with no further wake, and every bookmark is the first hit of its text.
    let mut revision = None;
    for (key, text) in THREE {
        let id = format!("bookmark:{key}");
        let found = search_until(&served, text, 5, |found| {
            first_is(found, &id) && found.hits.len() == THREE.len()
        })
        .await;
        assert_eq!(
            *revision.get_or_insert(found.binding.index_revision),
            found.binding.index_revision,
            "one generation holds every bookmark"
        );
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R756.8
#[tokio::test(flavor = "multi_thread")]
async fn counts_and_lag_show_in_introspect_and_metrics() {
    let (served, _order) = three_bookmarks_through_s5("semantic-worker-introspect").await;
    search_until(&served, THREE[0].1, 5, |found| {
        found.hits.len() == THREE.len()
    })
    .await;
    let row = worker_row(&served).await;
    let counts = snapshot();
    assert_eq!(row["state"], "running", "{row}");
    for (key, expected) in [
        ("claimed", counts.claimed),
        ("completed", counts.completed),
        ("completed_s5", counts.completed_s5),
        ("refused", counts.refused),
        ("in_flight", counts.in_flight),
        ("peak_in_flight", counts.peak_in_flight),
        ("max_claim", counts.max_claim),
        ("backpressure", counts.backpressure),
    ] {
        assert_eq!(row[key].as_u64(), Some(expected), "{key}: {row}");
    }
    // Five stages of three bookmarks, each completed once, and S5 of each.
    assert_eq!(counts.completed, 15, "{counts:?}");
    assert_eq!(counts.completed_s5, 3, "{counts:?}");
    assert_eq!(counts.refused, 0, "{counts:?}");
    assert_eq!(counts.in_flight, 0, "{counts:?}");
    assert!(
        row["passes"].as_u64().is_some_and(|passes| passes >= 1),
        "{row}"
    );
    assert!(row["lag_ms"].is_u64(), "the lag is reported: {row}");
}

// spec: MEDULLA-FEDERATED-QUERY-R756.7
#[tokio::test(flavor = "multi_thread")]
async fn an_external_worker_and_the_engine_never_complete_one_intent_twice() {
    // An external worker admits the source, completes S1 and holds the S2 lease of the bookmark
    // on its own consumer. The engine then runs the whole generation on its consumer, so the
    // same S2 intent is completed once, by the engine. The external worker's completion of that
    // intent arrives inside its own lease time and is refused: the store holds one stage row.
    let served = bookmark_served(
        "semantic-worker-shared-fence",
        Some(override_of(Arc::new(WordEmbedder))),
    )
    .await;
    served.subscribe_source_dirty().await;
    write(
        &served,
        &[bookmark("alpha", "ownership borrow lifetimes", 1, "f11e")],
    )
    .await;
    let dirty = served.source_dirty_records().await;
    assert_eq!(dirty.len(), 1, "one commit wakes the bound source once");
    complete_graph_source_s1(&served, BINDING, &dirty[0]).await;
    let lease_ms = knob_config::knobs().semantic_worker_lease_ms;
    let start = authoritative_now_ms();
    let held = frozen(
        start,
        Box::pin(claim_stage_leases_as(
            &served,
            BINDING,
            "external-worker",
            SemanticStage::GraphProjection,
            lease_ms,
        )),
    )
    .await;
    assert_eq!(held.len(), 1, "the external worker holds one S2 lease");

    medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state()));
    wait_until(&served, "S5 of the generation the engine ran", || {
        snapshot().completed_s5 >= 1
    })
    .await;
    let found = search_until(&served, "ownership borrow lifetimes", 5, |found| {
        first_is(found, "bookmark:alpha")
    })
    .await;
    assert_eq!(found.hits.len(), 1, "{found:?}");

    let late = frozen(
        start + 1,
        Box::pin(complete_projection_as(&served, BINDING, &held[0])),
    )
    .await;
    assert!(
        late.error.is_some(),
        "the second completion of one intent is refused: {late:?}"
    );
    // The engine counted each of its stages once and the refused completion is not one of them.
    let counts = snapshot();
    assert_eq!(counts.completed_s5, 1, "{counts:?}");
    assert_eq!(counts.in_flight, 0, "{counts:?}");
}

// spec: MEDULLA-FEDERATED-QUERY-R756.3
#[tokio::test(flavor = "multi_thread")]
async fn boot_registers_the_worker_task() {
    let served = bookmark_served(
        "semantic-worker-registered",
        Some(override_of(Arc::new(WordEmbedder))),
    )
    .await;
    let handle = medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state()))
        .expect("the worker is enabled by default");
    let row = medulla_observe::global()
        .get("semantic-stage-worker")
        .expect("the worker is a registered task");
    assert_eq!(row.owner, "server");
    assert_eq!(
        row.kind,
        medulla_observe::registry::tasks::TaskKind::Maintenance
    );
    assert!(!handle.is_finished(), "the worker task is running");
}

// spec: MEDULLA-FEDERATED-QUERY-R756.3
#[tokio::test(flavor = "multi_thread")]
async fn a_disabled_knob_starts_nothing() {
    let loaded = knob_config::load_knobs(&["semantic_worker.enabled=false".to_string()], |_| None)
        .expect("the knob loads");
    knob_config::install(loaded);
    let served = bookmark_served(
        "semantic-worker-disabled",
        Some(override_of(Arc::new(WordEmbedder))),
    )
    .await;
    assert!(
        medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state())).is_none(),
        "a disabled worker starts no task"
    );
    assert!(
        medulla_observe::global()
            .get("semantic-stage-worker")
            .is_none(),
        "no task is registered"
    );
    let row = worker_row(&served).await;
    assert_eq!(row["state"], "disabled", "{row}");
}

// ── R756.9: the served kinds beyond the bookmark, and the unbound-type wake ───────────────

/// The sha256-labelled digest of the proof's policy parts, in the shape the built-in binding
/// uses (MEDULLA-MEDIA-VOCAB-R001.102.2).
fn sha256_label(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    format!("sha256:{}", hex::encode(hasher.finalize()))
}

/// The selector of a test-local binding: the `text` property of `type_id` nodes of `graph`.
fn local_selector(graph: &str, type_id: &str) -> GraphTextPropertyRef {
    GraphTextPropertyRef {
        graph_id: graph.to_string(),
        type_id: type_id.to_string(),
        property_id: "text".to_string(),
    }
}

/// The space the state's bound text embedder pins: the one `pin_embedding_space` feeds both the
/// binding and the S6 image, so a draft built from it is the space the worker activates in.
fn pinned_space_of(embedder: &TextEmbedderOverride) -> EmbeddingSpaceRef {
    let identity =
        state_text_encoder_identity(Some(embedder)).expect("the bound embedder has an identity");
    pin_embedding_space(&identity).expect("the embedder's space pins")
}

/// The test-local binding draft of R756.9: the built-in binding's shape over `type_id`'s `text`
/// property, authored before its source exists (epoch one), which the worker re-pins to the
/// revision the first admission observes (MEDULLA-FEDERATED-QUERY-R756.2). The identity fields
/// are claims: the engine stamps them from its verified carrier and never takes them as truth.
fn local_binding_draft(
    binding_id: &str,
    type_id: &str,
    graph: &str,
    space: &EmbeddingSpaceRef,
) -> SemanticBindingDraft {
    let tenant = tenant_scope_of(TENANT);
    let selector = local_selector(graph, type_id);
    let coordinates = selector.coordinates();
    let source_revision = SemanticSourceKind::Graph
        .revision_for_epoch(selector.authority_digest(&tenant), 1)
        .expect("the source revision forms");
    let revision_text = 1_u64.to_string();
    SemanticBindingDraft {
        binding_id: binding_id.to_string(),
        tenant_id: tenant.clone(),
        actor_scope: String::new(),
        effective_actor_scope: String::new(),
        purpose_id: "retrieval".to_string(),
        policy: SemanticPolicyComponents {
            rbac_policy_revision: 1,
            rbac_policy_digest: sha256_label(&["isolation-rbac-policy", &tenant, &revision_text]),
            row_policy_revision: 1,
            row_policy_digest: sha256_label(&["isolation-row-policy", &tenant, &revision_text]),
            source_acl_revision: SEMANTIC_GRAPH_SOURCE_ACL_REVISION,
            source_acl_digest: coordinates.acl_digest,
        },
        source_selector: SemanticSourceSelector::GraphTextPropertyRef(selector),
        source_schema_digest: coordinates.schema_digest,
        source_revision,
        source_field_set_digest: coordinates.field_set_digest,
        dimension: u32::try_from(space.dimensions).expect("the width fits a binding dimension"),
        metric: SemanticVectorMetric::Cosine,
        model: SemanticModelIdentity {
            model_id: space.id.clone(),
            model_revision: space.revision.clone(),
            preprocess_digest: space.preprocessing_hash.clone(),
            model_digest: space.digest.clone(),
        },
        generation: 1,
        maintenance_policy_id: "semantic-maintenance".to_string(),
        lexical_index: SemanticLexicalIndexSpec {
            analyzer_id: "standard".to_string(),
            analyzer_revision: "1".to_string(),
            analyzer_config_digest: sha256_label(&["lexical-analyzer", "standard", "1"]),
        },
        ann_index: SemanticAnnIndexSpec {
            method: SemanticAnnIndexMethod::IvfPq,
            parameters_digest: sha256_label(&["ann-parameters", "ivf_pq", "default"]),
        },
        created_at: format!("epoch-ms:{}", authoritative_now_ms()),
    }
}

/// Admits the test-local binding through the wire op the row names. The engine stamps the
/// draft's identity from its verified carrier, registers the binding in the graph-source
/// registry and installs the engine's S6 consumer, so the commit that writes its node is what
/// wakes the worker.
async fn admit_local_binding(
    served: &Served,
    binding_id: &str,
    type_id: &str,
    graph: &str,
    space: &EmbeddingSpaceRef,
) {
    let response = served
        .call_on(
            graph,
            &format!("admit-{binding_id}-{}", next_id()),
            Method::SemanticIndex {
                op: Box::new(SemanticIndexOp::AdmitBinding {
                    tenant_id: TENANT.to_string(),
                    binding_id: binding_id.to_string(),
                    draft: Box::new(local_binding_draft(binding_id, type_id, graph, space)),
                    idempotency_key: format!("semantic-worker-{binding_id}-admit"),
                }),
            },
        )
        .await;
    assert!(
        response.error.is_none(),
        "the admission of {binding_id} was refused: {:?}",
        response.refusal_text()
    );
}

/// One node of `type_id` written through the served write path the row names: `Method::AddNode`
/// carrying the node's `type` and its `text`.
async fn add_typed_node(served: &Served, graph: &str, node_id: &str, type_id: &str, text: &str) {
    let response = served
        .call_on(
            graph,
            &format!("add-{node_id}-{}", next_id()),
            Method::AddNode {
                node_id: node_id.to_string(),
                properties_msgpack: rmp_serde::to_vec(&json!({
                    "type": type_id,
                    "text": text,
                }))
                .expect("the node properties encode"),
            },
        )
        .await;
    assert!(
        response.error.is_none(),
        "the {type_id} write was refused: {:?}",
        response.refusal_text()
    );
}

/// The live generation of `binding_id`, waited for until it moves past `past`. The S6
/// activation lands in the pass that completes S5, so the wait is taken on the worker's pass
/// channel, never a sleep.
async fn wait_for_live_generation(
    served: &Served,
    graph: &str,
    binding_id: &str,
    past: u64,
) -> u64 {
    let wake = served.state().read().await.semantic_wake.clone();
    let mut passes = wake.subscribe_passes();
    loop {
        let response = served
            .call_on(
                graph,
                &format!("live-generation-{binding_id}-{}", next_id()),
                Method::SemanticIndex {
                    op: Box::new(SemanticIndexOp::LiveGeneration {
                        tenant_id: TENANT.to_string(),
                        binding_id: binding_id.to_string(),
                    }),
                },
            )
            .await;
        if let Some(generation) =
            ok::<Option<u64>>("LiveGeneration", response).filter(|generation| *generation > past)
        {
            return generation;
        }
        tokio::time::timeout(BOUND, passes.changed())
            .await
            .unwrap_or_else(|_| {
                panic!(
                    "the live generation of {binding_id} never moved past {past}: {:?}",
                    snapshot()
                )
            })
            .expect("the worker's pass channel stays open");
    }
}

/// One kind the R756.9 proof runs over: the served pack's graph and stream, the test-local
/// binding id and node type, and the encoder id the proof registers for the live search.
struct KindProof {
    graph: &'static str,
    connector: &'static str,
    stream: (&'static str, &'static str),
    binding_id: &'static str,
    type_id: &'static str,
    node_id: &'static str,
    encoder_id: &'static str,
}

/// R756.9's proof for one kind. The test calls no semantic-index stage op: it admits one
/// binding through `SemanticIndexOp::AdmitBinding`, writes one node through `Method::AddNode`,
/// waits on the `semantic_worker` indexes row, reads `SemanticIndexOp::LiveGeneration`, opens
/// the binding with `existing_semantic_service` and answers the node's text with `search_live`
/// — the written node's entity id is the first hit. A second write of changed text is indexed
/// again: the live generation advances.
async fn written_node_becomes_searchable_with_no_stage_calls(proof: KindProof) {
    const TEXT: &str = "ownership borrow lifetimes";
    const EDITED: &str = "graph traversal paths";

    let embedder = override_of(Arc::new(WordEmbedder));
    let space = pinned_space_of(&embedder);
    let served = Served::provisioned_activating(
        proof.graph,
        proof.connector,
        &[proof.stream],
        proof.graph,
        Some(embedder),
    )
    .await;
    let before = snapshot().completed_s5;
    admit_local_binding(
        &served,
        proof.binding_id,
        proof.type_id,
        proof.graph,
        &space,
    )
    .await;
    // The live search embeds the query text through the engine-local encoder registry at the
    // binding's space tuple; the proof's encoder is the same bag-of-words embedder the worker
    // embeds the source text with, so the written node answers its own text at distance zero.
    medulla_plan::embed_registry::modality_encoders()
        .register(
            proof.encoder_id,
            &space.id,
            space.dimensions,
            &space.revision,
            Box::new(WordEmbedder),
        )
        .expect("the proof's encoder registers once");
    medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state()));
    add_typed_node(&served, proof.graph, proof.node_id, proof.type_id, TEXT).await;
    wait_until(&served, "S5 of the first generation", || {
        snapshot().completed_s5 > before
    })
    .await;
    let generation = wait_for_live_generation(&served, proof.graph, proof.binding_id, 0).await;

    let binding = binding_of(&served, proof.binding_id).await;
    let persist_dir = {
        let guard = served.state().read().await;
        std::path::PathBuf::from(
            guard
                .persist_dir
                .as_deref()
                .expect("the harness state has a persistence root"),
        )
    };
    let service = existing_semantic_service(&persist_dir, &binding.tenant_id, proof.binding_id)
        .unwrap_or_else(|error| panic!("the admitted binding has a semantic owner: {error}"));
    let found = search_live(&service, &binding, TEXT, 1)
        .unwrap_or_else(|error| panic!("the live generation answers the search: {error}"));
    let expected = graph_source_entity_id(
        &local_selector(proof.graph, proof.type_id),
        &binding.tenant_id,
        proof.node_id,
    );
    assert_eq!(
        found.hits.first().map(|hit| hit.0.as_str()),
        Some(expected.as_str()),
        "the written {} is the first hit: {found:?}",
        proof.type_id
    );

    // A second write of changed text is indexed again at the revision it observes: the live
    // generation moves past the one the first write activated. The counter is read before the
    // write, so a generation that finishes before the test looks again still moves it.
    let settled = snapshot().completed_s5;
    add_typed_node(&served, proof.graph, proof.node_id, proof.type_id, EDITED).await;
    wait_until(&served, "S5 of the second generation", || {
        snapshot().completed_s5 > settled
    })
    .await;
    let advanced =
        wait_for_live_generation(&served, proof.graph, proof.binding_id, generation).await;
    assert!(
        advanced > generation,
        "the edited write advanced the live generation: {generation}, then {advanced}"
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R756.9
#[tokio::test(flavor = "multi_thread")]
async fn code_explanation_becomes_searchable_with_no_stage_calls() {
    written_node_becomes_searchable_with_no_stage_calls(KindProof {
        graph: "semantic-worker-explanation",
        connector: "explanation-source",
        stream: ("explanations", "CodeExplanation"),
        binding_id: "code-explanation",
        type_id: "CodeExplanation",
        node_id: "explanation-1",
        encoder_id: "r756-9-code-explanation",
    })
    .await;
}

// spec: MEDULLA-FEDERATED-QUERY-R756.9
#[tokio::test(flavor = "multi_thread")]
async fn design_becomes_searchable_with_no_stage_calls() {
    written_node_becomes_searchable_with_no_stage_calls(KindProof {
        graph: "semantic-worker-design",
        connector: "design-source",
        stream: ("designs", "Design"),
        binding_id: "design",
        type_id: "Design",
        node_id: "design-1",
        encoder_id: "r756-9-design",
    })
    .await;
}

// spec: MEDULLA-FEDERATED-QUERY-R756.9
#[tokio::test(flavor = "multi_thread")]
async fn an_unbound_type_wakes_nothing() {
    const GRAPH: &str = "semantic-worker-unbound";
    const TEXT: &str = "ownership borrow lifetimes";
    let served =
        Served::provisioned_activating(GRAPH, "note-source", &[("notes", "Note")], GRAPH, None)
            .await;
    served.subscribe_source_dirty().await;

    // The node is committed and durable, and the commit wakes nothing: no binding covers
    // `Note`, so the commit writes no bound `(type, property)` node and the source-dirty
    // derivation records no intent for it. No worker runs here: the record is the wakeup the
    // commit would have signalled.
    add_typed_node(&served, GRAPH, "note-1", "Note", TEXT).await;
    assert_eq!(
        served
            .properties("note-1")
            .await
            .expect("the node is durable")["text"],
        TEXT
    );
    assert!(
        served.source_dirty_records().await.is_empty(),
        "a node of an unbound type woke nothing"
    );

    // The control: once a binding covers the type, the next write of it emits exactly one
    // wakeup — so the empty claim above was the missing binding, not a derivation that never
    // fires.
    let embedder = override_of(Arc::new(WordEmbedder));
    let space = pinned_space_of(&embedder);
    admit_local_binding(&served, "note-index", "Note", GRAPH, &space).await;
    add_typed_node(&served, GRAPH, "note-2", "Note", TEXT).await;
    assert_eq!(
        served.source_dirty_records().await.len(),
        1,
        "the bound control write woke the source once"
    );
}
