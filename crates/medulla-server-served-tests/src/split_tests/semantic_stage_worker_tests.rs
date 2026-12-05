// The served proofs of the engine's semantic stage worker (MEDULLA-FEDERATED-QUERY-R756.9). The
// tests enter at the real served write path and call no semantic-index stage operation: the
// worker the server composition starts is the only thing that advances the index.

use std::sync::Arc;
use std::time::{Duration, Instant};

use medulla_exec::exec::HashEmbedder;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::TextEmbedderOverride;
use medulla_server_ops::api::query_txn::query_support::{HASH_ENCODER_ID, TEXT_ENCODER_REVISION};
use medulla_types_contract::bookmark_query::{
    BookmarkQueryLimitPolicy, BookmarkSearchResult, BookmarkSemanticSearchRequest,
};
use medulla_types_contract::introspect::{IntrospectPage, IntrospectSection};
use serde_json::json;

use medulla_served_test_harness::connector_pack_harness::{next_id, ok, Served, TENANT};

const CONNECTOR: &str = "bookmark-source";
const STREAM: &str = "bookmarks";

async fn worker_row(served: &Served) -> serde_json::Value {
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
    let embedder = TextEmbedderOverride::new(
        Arc::new(HashEmbedder::default()),
        HASH_ENCODER_ID,
        HASH_ENCODER_ID,
        TEXT_ENCODER_REVISION,
    )
    .expect("the hash embedder embeds text");
    let served = Served::provisioned_activating(
        "semantic-worker-graph",
        CONNECTOR,
        &[(STREAM, "Bookmark")],
        "semantic-worker-graph",
        Some(embedder),
    )
    .await;
    let before = worker_row(&served).await["completed_s5"]
        .as_u64()
        .unwrap_or(0);
    medulla_server::semantic_stage_worker::spawn(Arc::clone(served.state()));
    served
        .ingest(
            STREAM,
            &[(
                "record-alpha",
                json!({
                    "bookmark_id": "bm-alpha",
                    "record_key": "alpha",
                    "text": "a note on rust ownership",
                    "body": "a note on rust ownership",
                    "source_offset": 1,
                    "file_sha256": format!("{:0>64}", "alphaf11e"),
                    "export_revision": "export-1",
                    "vocabulary_revision": "vocabulary-1",
                    "vocabulary_sha256": "0".repeat(64),
                    "hashtags": [], "mentions": [], "tools": [], "urls": [], "domains": [],
                }),
            )],
        )
        .await;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let row = worker_row(&served).await;
        if row["completed_s5"].as_u64().unwrap_or(0) > before {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the worker did not complete S5 within 10s: {row}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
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
    // live generation inside the same deadline.
    let request = || BookmarkSemanticSearchRequest {
        query_embedding: Vec::new(),
        query_text: Some("a note on rust ownership".to_string()),
        source_ids: Vec::new(),
        limit_policy: BookmarkQueryLimitPolicy {
            max_hits: 5,
            max_relationships: 10,
            max_response_bytes: 1 << 20,
        },
        cursor: None,
    };
    let found: BookmarkSearchResult = loop {
        let response = served
            .verified(
                TENANT,
                &["kg:read"],
                Method::BookmarkSemanticSearch {
                    request: Box::new(request()),
                },
            )
            .await;
        if response.error.is_none() {
            break ok("BookmarkSemanticSearch", response);
        }
        assert!(
            Instant::now() < deadline && response.error.as_deref() == Some("BOOKMARK_INDEX_STALE"),
            "the bookmark search was refused: {response:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(
        found.hits.first().map(|hit| hit.id.as_str()),
        Some("bookmark:alpha"),
        "the written bookmark is the first hit"
    );
}
