//! What a client of release 3.3.5 reads: it does not ask for the full answer, and it refuses a
//! field it does not know (MEDULLA-CONTRACT-R081.5).

use std::collections::BTreeSet;

use medulla_catalog_types::connector_pack::{
    ConnectorPackOp, ConnectorPackStatus, ConnectorPackStatusRequest,
};
use medulla_ingest_job_types::source_document::SourceIngestionOutcome;
use medulla_ingest_job_types::source_ingestion::{SourceIngestionRequest, SourceJson};
use medulla_method_contract::contract::{BoundedVec, ResourceId};
use medulla_protocol_contracts::support_04::Response;
use medulla_protocol_types::protocol::Method;
use serde_json::Value;

use super::scale::{declaration, first_ingest, ingest, pack_graph, CONNECTOR, GRAPH};
use super::sql_columns::accepted;
use medulla_handler_admin_test_harness::connector_pack_served::{
    build_pack, head_of, imported, ok, tool, Served, TENANT,
};

async fn status(served: &Served, full: bool) -> Response {
    let request = ConnectorPackStatusRequest {
        tenant_id: TENANT.to_string(),
        connector: ResourceId::new(CONNECTOR).unwrap(),
        full,
    };
    let op = ConnectorPackOp::Status { request };
    served.pack(&format!("status:{full}"), op).await
}

async fn plain_ingest(served: &Served, key: &str, request: SourceIngestionRequest) -> Response {
    let method = Method::SourceIngest {
        request: Box::new(request),
        full: false,
    };
    served.call_on(GRAPH, key, method).await
}

/// The first batch with a text the engine cannot normalize.
fn broken_ingest() -> SourceIngestionRequest {
    let mut batch = first_ingest().as_batch().clone();
    let mut records = batch.records.as_slice().to_vec();
    records[0].payload =
        SourceJson::new(serde_json::json!({"name": "one", "id": 1, "text": "   "})).unwrap();
    batch.records = BoundedVec::new(records).unwrap();
    SourceIngestionRequest::new(batch).unwrap()
}

fn fields(value: &Value) -> BTreeSet<&str> {
    let object = value.as_object().expect("an object");
    object.keys().map(String::as_str).collect()
}

// spec: MEDULLA-CONTRACT-R081.5
#[tokio::test]
async fn a_status_without_the_wish_has_the_fields_of_the_previous_release() {
    let (served, _guard) = pack_graph("previous-status").await;
    let full: ConnectorPackStatus = ok("full status", status(&served, true).await);
    let plain: Value = ok("plain status", status(&served, false).await);
    assert_eq!(
        fields(&plain),
        BTreeSet::from([
            "schema_version",
            "tenant_id",
            "connector",
            "head",
            "members",
            "last_receipt",
            "warnings",
            "importer",
            "projection",
        ])
    );
    assert_eq!(
        fields(&plain["head"]),
        BTreeSet::from([
            "binding_revision",
            "pack_digest",
            "catalog",
            "server_contract_version",
            "server_package_version",
            "record_id",
            "visible_record_id",
            "committed_at_ms",
        ])
    );
    assert_eq!(
        fields(&plain["last_receipt"]),
        BTreeSet::from([
            "schema_version",
            "tenant_id",
            "connector",
            "binding_revision",
            "pack_digest",
            "catalog",
            "previous_pack_digest",
            "record_id",
            "batch_id",
            "committed_version",
            "counts",
            "warnings",
            "projection",
        ])
    );
    let head = serde_json::to_value(full.head.expect("a head")).unwrap();
    for field in fields(&plain["head"]) {
        assert_eq!(plain["head"][field], head[field], "{field}");
    }
}

// spec: MEDULLA-CONTRACT-R081.5
#[tokio::test]
async fn an_ingest_without_the_wish_answers_the_plain_receipt() {
    let (served, _guard) = pack_graph("previous-ingest").await;
    let status: ConnectorPackStatus = ok("status", status(&served, true).await);
    let head = serde_json::to_value(status.head.expect("a head")).unwrap();

    let first = plain_ingest(&served, "previous-ingest:first", first_ingest()).await;
    let plain: Value = ok("plain SourceIngest", first);
    assert_eq!(
        fields(&plain),
        BTreeSet::from([
            "receipt_id",
            "disposition",
            "mode",
            "batch_digest",
            "mappings",
            "raw_admissions",
            "relationship_raw_admissions",
            "tombstones",
            "relationship_tombstones",
            "accepted_checkpoint",
            "accepted_checkpoint_digest",
            "content_hash",
            "live_set_digest",
            "relationship_live_set_digest",
            "affected_count",
            "relationship_count",
            "tombstoned_count",
            "relationship_tombstoned_count",
            "governance",
            "report",
            "classes",
            "committed_graph_version",
            "stream_object_id",
            "previous_content_digest",
            "receipt_digest",
        ])
    );
    assert_eq!(plain["disposition"], "committed");
    // The connector compares this digest with the one it read from the status.
    let mappings = plain["mappings"].as_array().expect("mappings");
    assert!(!mappings.is_empty());
    for mapping in mappings {
        assert_eq!(mapping["connector_pack_digest"], head["pack_digest"]);
        assert!(mapping.get("connector_pack_content_digest").is_none());
    }

    // The same batch with the wish is a replay of the same receipt.
    let again = ingest(&served, "previous-ingest:again", &first_ingest()).await;
    let receipt = accepted(ok("SourceIngest", again));
    assert_eq!(receipt.receipt_id, plain["receipt_id"].as_str().unwrap());
}

// spec: MEDULLA-CONTRACT-R081.5
/// The batch was mapped with the first pack, so its replay does not claim the second one.
#[tokio::test]
async fn a_replay_after_a_new_pack_does_not_claim_the_new_pack() {
    let (served, _guard) = pack_graph("previous-replay").await;
    let before: ConnectorPackStatus = ok("first status", status(&served, true).await);
    let first = plain_ingest(&served, "previous-replay:first", first_ingest()).await;
    let _: Value = ok("first ingest", first);

    let pack = build_pack(
        CONNECTOR,
        &[declaration(), tool(CONNECTOR, "added", "One more tool.")],
    );
    let head = head_of(before.last_receipt.as_ref().expect("a receipt"));
    let second = imported(&served, &pack, Some(head)).await;

    let again = plain_ingest(&served, "previous-replay:again", first_ingest()).await;
    let replay: Value = ok("replay", again);
    assert_eq!(replay["disposition"], "replayed");
    let before = serde_json::to_value(before.head.expect("a head")).unwrap();
    let current = serde_json::to_value(second.pack_digest).unwrap();
    for mapping in replay["mappings"].as_array().expect("mappings") {
        assert_ne!(mapping["connector_pack_digest"], current);
        assert_eq!(mapping["connector_pack_digest"], before["content_digest"]);
    }
}

// spec: MEDULLA-CONTRACT-R081.5
#[tokio::test]
async fn a_quarantined_batch_is_a_refusal_that_names_the_quarantine() {
    let (served, _guard) = pack_graph("previous-quarantine").await;
    let refused = plain_ingest(&served, "previous-quarantine:plain", broken_ingest()).await;
    assert_eq!(refused.error.as_deref(), Some("SOURCE_BATCH_QUARANTINED"));
    let detail = refused.error_detail.expect("a detail");
    assert!(detail.contains("stored in quarantine"), "{detail}");
    assert!(detail.contains("do not send it again"), "{detail}");

    // The evidence is stored: the full answer of the same batch names it.
    let full = ingest(&served, "previous-quarantine:full", &broken_ingest()).await;
    let SourceIngestionOutcome::Quarantined(receipt) = ok("SourceIngest", full) else {
        panic!("the batch is quarantined");
    };
    assert!(!receipt.restricted_evidence_ref.is_empty());
}
