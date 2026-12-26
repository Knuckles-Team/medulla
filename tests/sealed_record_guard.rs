//! EH-558 — a sealed record row is create-only on the SERVED write path.
//!
//! A sealed record class (`medulla_mutation_types::sealed_record`) is stored as an ordinary graph
//! node. Every request here goes through the real `dispatch` surface into the durable
//! generic row applier, which refuses any generic write that would change or remove a
//! stored sealed row. Creation, identical rewrites and create-if-absent retries still
//! succeed, and ordinary nodes keep their normal overwrite semantics.
// The durable gateway needs `redb` (pulled in by `security`), and a dispatched request
// needs the secure request context `security` provides.
#![cfg(all(feature = "server", feature = "security"))]

use crate::common;
use crate::test_support;

use serde_json::json;

use medulla_protocol_contracts::support_04::{Response, ResultPayload};
use medulla_protocol_types::protocol::Method;
use medulla_server_router::dispatch::request_boundary::dispatch;

const SECRET: &str = "sealed-record-guard-secret";

struct Served {
    state: test_support::SharedState,
    request: u64,
}

impl Served {
    fn new() -> Self {
        Self {
            state: test_support::durable_state(SECRET, common::current_isolation()),
            request: 0,
        }
    }

    async fn send(&mut self, method: Method) -> Response {
        self.request += 1;
        let request = test_support::commons_request(SECRET, self.request, method);
        Box::pin(dispatch(&self.state, request)).await
    }

    async fn props(&mut self, node_id: &str) -> Option<serde_json::Value> {
        let response = self
            .send(Method::GetNodeProperties {
                node_id: node_id.to_string(),
            })
            .await;
        match response.result {
            Some(ResultPayload::Raw(bytes)) => Some(rmp_serde::from_slice(&bytes).unwrap()),
            _ => None,
        }
    }

    /// The row of a node a generic write created, without the transaction time the engine
    /// records on it (MEDULLA-DURABLE-KERNEL-R078.1), and that time.
    async fn recorded(&mut self, node_id: &str) -> Option<(serde_json::Value, u64)> {
        let mut row = self.props(node_id).await?;
        let recorded = row
            .as_object_mut()
            .and_then(|row| row.remove("tx_from"))
            .and_then(|value| value.as_u64())
            .unwrap_or_else(|| panic!("{node_id} carries its transaction time"));
        Some((row, recorded))
    }

    /// [`Self::recorded`] without the time.
    async fn content(&mut self, node_id: &str) -> Option<serde_json::Value> {
        self.recorded(node_id).await.map(|(row, _)| row)
    }
}

fn bytes(value: serde_json::Value) -> Vec<u8> {
    test_support::json_bytes(value)
}

/// `value` as the engine stores it after a served write: the write chokepoint stamps the
/// writer's tenant scope on every node the caller creates (MEDULLA-IDENTITY-R760.6).
fn stored(mut value: serde_json::Value) -> serde_json::Value {
    value[medulla_types::tenant_identity::NODE_TENANT_PROPERTY] = json!(
        medulla_types::tenant_identity::tenant_scope_of(common::TEST_TENANT)
    );
    value
}

fn snapshot(record: &str) -> serde_json::Value {
    json!({"type": "AnalysisSnapshot", "analysisDigest": "sha256:ab", "record": record})
}

fn add_node(node_id: &str, value: serde_json::Value) -> Method {
    Method::AddNode {
        node_id: node_id.to_string(),
        properties_msgpack: bytes(value),
    }
}

fn batch(operations: serde_json::Value) -> Method {
    Method::BatchUpdate {
        operations_msgpack: bytes(operations),
    }
}

fn refused(response: &Response) -> bool {
    response
        .error_detail
        .as_deref()
        .is_some_and(|error| error.contains("create-only"))
}

async fn served_with_snapshot() -> Served {
    let mut served = Served::new();
    let create = served.send(add_node("snap", snapshot("{}"))).await;
    assert!(create.error.is_none(), "create: {:?}", create.error);
    served
}

/// Creating a sealed record, rewriting it identically and retrying its
/// create-if-absent all succeed; the row keeps its content.
#[tokio::test]
async fn sealed_records_can_be_created_and_idempotently_rewritten() {
    let mut served = Served::new();
    let create = served
        .send(Method::CreateNodeIfAbsent {
            node_id: "snap".to_string(),
            properties_msgpack: bytes(snapshot("{}")),
        })
        .await;
    assert!(create.error.is_none(), "create: {:?}", create.error);
    let (_, created_at) = served.recorded("snap").await.expect("the created record");
    let retry = served
        .send(Method::CreateNodeIfAbsent {
            node_id: "snap".to_string(),
            properties_msgpack: bytes(snapshot("{\"other\":1}")),
        })
        .await;
    assert!(
        retry.error.is_none(),
        "create-if-absent retry: {:?}",
        retry.error
    );
    let same = served.send(add_node("snap", snapshot("{}"))).await;
    assert!(same.error.is_none(), "identical rewrite: {:?}", same.error);
    assert_eq!(
        served.recorded("snap").await,
        Some((stored(snapshot("{}")), created_at)),
        "an identical rewrite keeps the content and its transaction time"
    );
}

/// Every generic write that would change or remove the stored record is refused,
/// and the stored record is unchanged afterwards.
#[tokio::test]
async fn generic_writes_cannot_change_or_remove_a_sealed_record() {
    let mut served = served_with_snapshot().await;

    let attempts = [
        add_node("snap", snapshot("{\"forged\":1}")),
        Method::CompareAndSetNodeFields {
            node_id: "snap".to_string(),
            conditions_msgpack: bytes(json!({})),
            updates_msgpack: bytes(json!({"record": "{\"forged\":1}"})),
        },
        Method::RemoveNode {
            node_id: "snap".to_string(),
        },
        batch(json!([{"op": "upsert_node", "id": "snap", "properties": {"note": "x"}}])),
        batch(json!([{"op": "remove_node", "id": "snap"}])),
    ];
    for attempt in attempts {
        let label = format!("{attempt:?}");
        let response = served.send(attempt).await;
        assert!(refused(&response), "{label}: {:?}", response.error);
    }
    assert_eq!(served.content("snap").await, Some(stored(snapshot("{}"))));
}

/// The guard is scoped to sealed classes: an ordinary node is still overwritten
/// and removed, and a decay sweep over a graph holding a sealed record succeeds
/// without touching it.
#[tokio::test]
async fn ordinary_nodes_and_maintenance_are_unaffected() {
    let mut served = Served::new();
    for method in [
        add_node("snap", snapshot("{}")),
        add_node("doc", json!({"type": "Doc", "text": "first"})),
        add_node("doc", json!({"type": "Doc", "text": "second"})),
    ] {
        let response = served.send(method).await;
        assert!(response.error.is_none(), "{:?}", response.error);
    }
    assert_eq!(
        served.content("doc").await,
        Some(stored(json!({"type": "Doc", "text": "second"})))
    );
    let sweep = served
        .send(Method::DecaySweep {
            half_life_secs: 1.0,
            floor: 0.0,
            prune: false,
        })
        .await;
    assert!(sweep.error.is_none(), "decay sweep: {:?}", sweep.error);
    assert_eq!(served.content("snap").await, Some(stored(snapshot("{}"))));
    let remove = served
        .send(Method::RemoveNode {
            node_id: "doc".to_string(),
        })
        .await;
    assert!(
        remove.error.is_none(),
        "remove ordinary: {:?}",
        remove.error
    );
    assert_eq!(served.props("doc").await, None);
}

fn retire(digest: &str, key: &str) -> Method {
    Method::RetireSealedRecord {
        request: medulla_mutation_types::sealed_record::RetireSealedRecordRequest {
            tenant: "integration-test-tenant".to_string(),
            node_id: "snap".to_string(),
            digest: digest.to_string(),
            reason: "share revoked".to_string(),
            retired_at_ms: 42,
            idempotency_key: key.to_string(),
            retired_by: "client-claimed-actor".to_string(),
        },
    }
}

fn outcome(response: &Response) -> serde_json::Value {
    assert!(response.error.is_none(), "retire: {:?}", response.error);
    match &response.result {
        Some(ResultPayload::Json(value)) => value.clone(),
        other => panic!("RetireSealedRecord answers JSON, got {other:?}"),
    }
}

/// The owning op: only the record's seal retires it, the row becomes an audited
/// tombstone stamped with the ENGINE's view of the actor, a retry is idempotent,
/// and no generic write can revive the id or forge a tombstone elsewhere.
// spec: MEDULLA-DURABLE-KERNEL-R057
#[tokio::test]
async fn retirement_is_the_owning_op_and_leaves_an_audited_tombstone() {
    let mut served = served_with_snapshot().await;

    let wrong = outcome(&served.send(retire("sha256:ff", "retire-wrong")).await);
    assert_eq!(wrong["outcome"], "digest_mismatch");
    assert_eq!(served.content("snap").await, Some(stored(snapshot("{}"))));

    let done = outcome(&served.send(retire("sha256:ab", "retire-1")).await);
    assert_eq!(done["outcome"], "retired");
    let tombstone = served.props("snap").await.expect("the tombstone row");
    assert_eq!(tombstone["type"], "SealedRecordTombstone");
    assert_eq!(tombstone["record_class"], "AnalysisSnapshot");
    assert_eq!(tombstone["digest"], "sha256:ab");
    assert_eq!(tombstone["reason"], "share revoked");
    assert_eq!(tombstone["retired_at_ms"], 42);
    let actor = tombstone["retired_by"].as_str().unwrap();
    assert!(
        actor.starts_with("principal:sha256:"),
        "engine-stamped actor: {actor}"
    );
    assert!(
        tombstone.get("record").is_none(),
        "the sealed content is gone"
    );

    let again = outcome(&served.send(retire("sha256:ab", "retire-2")).await);
    assert_eq!(again["outcome"], "already_retired");

    let revive = served.send(add_node("snap", snapshot("{}"))).await;
    assert!(refused(&revive), "revive: {:?}", revive.error);
    let forged = json!({"type": "SealedRecordTombstone", "digest": "sha256:cd"});
    let forge = served.send(add_node("other", forged)).await;
    assert!(
        forge
            .error_detail
            .as_deref()
            .is_some_and(|e| e.contains("owning op")),
        "forge: {:?}",
        forge.error
    );
}

/// Expiry is the same op, issued by the engine from the configured policy: the
/// record is retired at its expiry instant, attributed to the operator that
/// installed the policy (MEDULLA-PLACEMENT-R790.3, the Sealed-record-expiry
/// row — never to a standing service actor), and a second sweep has nothing
/// left to do. A secured sweep whose install names no operator retires nothing.
#[tokio::test]
async fn retention_policy_expires_records_through_the_owning_op() {
    use medulla_server_workers::sealed_retention::{
        expire_sealed_records_with_installer, parse_policy,
    };

    let mut served = Served::new();
    let mut young = snapshot("{}");
    young["sealedAtMs"] = json!(9_000);
    let mut old = snapshot("{\"old\":1}");
    old["sealedAtMs"] = json!(1_000);
    for (id, props) in [("young", young.clone()), ("old", old)] {
        let response = served.send(add_node(id, props)).await;
        assert!(response.error.is_none(), "{id}: {:?}", response.error);
    }
    let policy = parse_policy("AnalysisSnapshot=500").unwrap();
    assert_eq!(
        expire_sealed_records_with_installer(
            &served.state,
            &policy,
            5_000,
            Some("operator:install")
        )
        .await,
        1
    );
    let tombstone = served.props("old").await.expect("tombstone");
    assert_eq!(tombstone["type"], "SealedRecordTombstone");
    assert_eq!(
        tombstone["retired_by"],
        medulla_server_batch_compile::batch_compile::digest::principal_fingerprint(
            "operator:install"
        )
        .expect("the installer fingerprints"),
        "the tombstone names the installing operator, never a service actor"
    );
    assert_eq!(tombstone["retired_at_ms"], 1_500);
    assert_eq!(served.content("young").await, Some(stored(young)));
    assert_eq!(
        expire_sealed_records_with_installer(
            &served.state,
            &policy,
            5_000,
            Some("operator:install")
        )
        .await,
        0
    );
    // A second expired record proves the refusal: a secured sweep whose install
    // names no operator retires nothing at all, instead of falling back to a
    // standing identity.
    let mut later = snapshot("{\"later\":1}");
    later["sealedAtMs"] = json!(2_000);
    let response = served.send(add_node("later", later)).await;
    assert!(response.error.is_none(), "later: {:?}", response.error);
    assert_eq!(
        expire_sealed_records_with_installer(&served.state, &policy, 5_000, None).await,
        0,
        "the installer-less sweep refuses"
    );
    assert_eq!(
        served
            .props("later")
            .await
            .map(|row| row["type"].as_str().unwrap_or_default().to_string()),
        Some("AnalysisSnapshot".to_string()),
        "the refused sweep left the record in place"
    );
}
