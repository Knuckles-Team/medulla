//! MEDULLA-IDENTITY-R760.8: a governance record (an approval receipt, an order confirmation,
//! a re-authentication, a spent mark, an approval rule, a rule seed marker, a playbook run) is
//! written only by the System identity. The forgery an agent with general graph write could
//! make is replayed through the real request boundary: a ready receipt, a rule naming a role
//! the agent holds, a changed or removed record, a relabelled record. Each is refused
//! `POLICY_DENIED` naming the kind and leaves no row; the System identity writes the same
//! records, and reads stay as they are.

use super::*;
use medulla_protocol_types_result_contract::support_04::ResultPayload as Payload;

const AGENT: &str = "agent:forger";
const PERSON: &str = "usr:person";
const SYSTEM: &str = "engine-root";

async fn served() -> Arc<RwLock<ServerState>> {
    let state = durable_provisioned_state(&[AGENT, PERSON]);
    // A row that carries a `state` is committed through the authoritative MutationBatch route,
    // which needs the graph's persistence backend (the System identity writes a playbook run).
    #[cfg(feature = "redb")]
    {
        state.write().await.persistence = Some(std::sync::Arc::new(
            medulla_persistence::redb_backend::RedbBackend::open(
                medulla_server_api::api::dispatch_support::unique_temp_dir(
                    "medulla-governance-record-dispatch",
                )
                .to_string_lossy()
                .into_owned(),
                256,
            )
            .expect("open governance record test redb backend"),
        ));
    }
    state
}

fn encode(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).expect("encode")
}

async fn call(
    state: &Arc<RwLock<ServerState>>,
    who: &str,
    method: Method,
) -> medulla_protocol_types_result_contract::support_04::Response {
    send_method(
        state,
        context(
            who,
            medulla_server_api_knob_config::authority_context::TEST_MEMBER_SCOPES,
        ),
        method,
    )
    .await
}

fn add(id: &str, row: serde_json::Value) -> Method {
    Method::AddNode {
        node_id: id.to_string(),
        properties_msgpack: encode(row),
    }
}

fn create(id: &str, row: serde_json::Value) -> Method {
    Method::CreateNodeIfAbsent {
        node_id: id.to_string(),
        properties_msgpack: encode(row),
    }
}

fn update(id: &str, fields: serde_json::Value) -> Method {
    Method::CompareAndSetNodeFields {
        node_id: id.to_string(),
        conditions_msgpack: encode(serde_json::json!({})),
        updates_msgpack: encode(fields),
    }
}

fn refused_naming(
    response: &medulla_protocol_types_result_contract::support_04::Response,
    kind: &str,
) {
    let text = response.refusal_text().unwrap_or_default();
    assert!(
        text.contains("POLICY_DENIED") && text.contains(kind),
        "expected POLICY_DENIED naming {kind}, got {:?}",
        response.error
    );
}

/// The row a node holds, read as the System identity (`None` when it is absent).
async fn row(
    state: &Arc<RwLock<ServerState>>,
    id: &str,
) -> Option<serde_json::Map<String, serde_json::Value>> {
    let response = call(
        state,
        SYSTEM,
        Method::GetNodeProperties {
            node_id: id.to_string(),
        },
    )
    .await;
    match response.result {
        Some(Payload::Raw(bytes)) if !bytes.is_empty() => {
            medulla_types::msgpack::decode_property_object(&bytes).ok()
        }
        Some(Payload::Json(serde_json::Value::Object(object))) => Some(object),
        _ => None,
    }
}

// spec: MEDULLA-IDENTITY-R760.8
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_cannot_forge_a_receipt_a_rule_or_a_run_through_a_generic_write() {
    let state = served().await;
    let forgeries = [
        (
            "approval-receipt:t:a1",
            "ApprovalReceipt",
            serde_json::json!({"status": "ready"}),
        ),
        (
            "order-confirmation:t:p1",
            "OrderConfirmation",
            serde_json::json!({}),
        ),
        (
            "approval-reauth:t:a1",
            "ApprovalReauth",
            serde_json::json!({}),
        ),
        (
            "approval-spent:lease-1",
            "ApprovalSpend",
            serde_json::json!({}),
        ),
        (
            "approval-rule-seeded:t:op",
            "ApprovalRuleSeed",
            serde_json::json!({}),
        ),
        (
            "approval-rule:forged",
            "ApprovalRule",
            serde_json::json!({"approvalActionKind": "deploy.apply", "approvalRequiredRole": "agent", "approvalQuorum": 1}),
        ),
        ("playbook-run:t:p:r1", "PlaybookRun", serde_json::json!({})),
    ];
    for (id, kind, extra) in forgeries {
        let mut body = extra.as_object().cloned().unwrap_or_default();
        body.insert("type".into(), kind.into());
        body.insert("node_type".into(), kind.into());
        let body = serde_json::Value::Object(body);
        // The same record by label under an innocent id, and by id under an innocent label.
        let innocent = serde_json::json!({"type": "Note"});
        for method in [
            add(id, body.clone()),
            create(id, body.clone()),
            add("innocent-id", body.clone()),
            create("innocent-id", body.clone()),
            add(id, innocent.clone()),
            create(id, innocent),
            Method::BatchUpdate {
                operations_msgpack: encode(serde_json::json!([
                    {"op": "add_node", "id": id, "properties": body}
                ])),
            },
        ] {
            let refused = call(&state, AGENT, method).await;
            refused_naming(&refused, kind);
            // A person is refused the same way: only the System identity writes one.
            let person = call(&state, PERSON, add(id, serde_json::json!({"type": kind}))).await;
            refused_naming(&person, kind);
        }
        assert!(row(&state, id).await.is_none(), "{id} was written");
        assert!(row(&state, "innocent-id").await.is_none());
    }
}

// spec: MEDULLA-IDENTITY-R760.8
#[tokio::test(flavor = "multi_thread")]
async fn a_stored_record_cannot_be_changed_relabelled_or_removed_by_an_agent() {
    let state = served().await;
    let written = call(
        &state,
        SYSTEM,
        add(
            "approval-rule:default:t:deploy",
            serde_json::json!({"type": "ApprovalRule", "approvalRequiredRole": "operator"}),
        ),
    )
    .await;
    assert!(written.error.is_none(), "{:?}", written.error);
    let receipt = call(
        &state,
        SYSTEM,
        create(
            "approval-receipt:t:a1",
            serde_json::json!({"type": "ApprovalReceipt", "status": "issued"}),
        ),
    )
    .await;
    assert!(receipt.error.is_none(), "{:?}", receipt.error);

    // The role an agent holds, a ready receipt, a relabel (label removal) and a removal.
    refused_naming(
        &call(
            &state,
            AGENT,
            update(
                "approval-rule:default:t:deploy",
                serde_json::json!({"approvalRequiredRole": "agent"}),
            ),
        )
        .await,
        "ApprovalRule",
    );
    refused_naming(
        &call(
            &state,
            AGENT,
            update(
                "approval-receipt:t:a1",
                serde_json::json!({"status": "ready"}),
            ),
        )
        .await,
        "ApprovalReceipt",
    );
    refused_naming(
        &call(
            &state,
            AGENT,
            update(
                "approval-rule:default:t:deploy",
                serde_json::json!({"type": "Note", "node_type": "Note"}),
            ),
        )
        .await,
        "ApprovalRule",
    );
    refused_naming(
        &call(
            &state,
            AGENT,
            Method::RemoveNode {
                node_id: "approval-receipt:t:a1".into(),
            },
        )
        .await,
        "ApprovalReceipt",
    );
    refused_naming(
        &call(
            &state,
            AGENT,
            add(
                "approval-receipt:t:a1",
                serde_json::json!({"type": "ApprovalReceipt", "status": "spent"}),
            ),
        )
        .await,
        "ApprovalReceipt",
    );
    let after = row(&state, "approval-receipt:t:a1").await.expect("kept");
    assert_eq!(after.get("status").and_then(|v| v.as_str()), Some("issued"));
    let rule = row(&state, "approval-rule:default:t:deploy")
        .await
        .expect("kept");
    assert_eq!(
        rule.get("approvalRequiredRole").and_then(|v| v.as_str()),
        Some("operator")
    );

    // The System identity changes and removes them: the process owns the records.
    let spent = call(
        &state,
        SYSTEM,
        update(
            "approval-receipt:t:a1",
            serde_json::json!({"status": "spent"}),
        ),
    )
    .await;
    assert!(spent.error.is_none(), "{:?}", spent.error);
    let removed = call(
        &state,
        SYSTEM,
        Method::RemoveNode {
            node_id: "approval-rule:default:t:deploy".into(),
        },
    )
    .await;
    assert!(removed.error.is_none(), "{:?}", removed.error);
}

// spec: MEDULLA-IDENTITY-R760.8
#[tokio::test(flavor = "multi_thread")]
async fn ordinary_rows_and_free_text_naming_a_kind_are_written_as_before() {
    let state = served().await;
    let note = call(
        &state,
        AGENT,
        add(
            "note-1",
            serde_json::json!({"type": "Note", "text": "the ApprovalRule and approval-receipt: of a playbook-run: are described here"}),
        ),
    )
    .await;
    assert!(note.error.is_none(), "{:?}", note.error);
}

// spec: MEDULLA-IDENTITY-R760.8
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_cannot_redirect_an_edge_of_a_record_or_clear_the_graph_that_holds_one() {
    let state = served().await;
    let made = call(
        &state,
        SYSTEM,
        add(
            "playbook-run:t:p:r1",
            serde_json::json!({"type": "PlaybookRun", "state": "running"}),
        ),
    )
    .await;
    assert!(made.error.is_none(), "{:?}", made.error);
    let note = call(
        &state,
        AGENT,
        add("note-1", serde_json::json!({"type": "Note"})),
    )
    .await;
    assert!(note.error.is_none(), "{:?}", note.error);

    // An edge into or out of the record, and its removal, by an agent.
    // The reserved id decides, so a record the graph does not hold answers the same.
    for (source, target) in [
        ("note-1", "playbook-run:t:p:r1"),
        ("playbook-run:t:p:r1", "note-1"),
        ("note-1", "playbook-run:t:p:absent"),
    ] {
        refused_naming(
            &call(
                &state,
                AGENT,
                Method::AddEdge {
                    source_id: source.into(),
                    target_id: target.into(),
                    properties_msgpack: encode(serde_json::json!({"relationship": "approvedBy"})),
                },
            )
            .await,
            "PlaybookRun",
        );
    }
    // Clearing the graph would remove every record at once.
    refused_naming(
        &call(&state, AGENT, Method::ClearGraph).await,
        "PlaybookRun",
    );
    assert!(row(&state, "playbook-run:t:p:r1").await.is_some(), "kept");
    // The System identity attaches the edge.
    let edge = call(
        &state,
        SYSTEM,
        Method::AddEdge {
            source_id: "playbook-run:t:p:r1".into(),
            target_id: "note-1".into(),
            properties_msgpack: encode(serde_json::json!({"relationship": "ranStep"})),
        },
    )
    .await;
    assert!(edge.error.is_none(), "{:?}", edge.error);
}

// spec: MEDULLA-IDENTITY-R760.8
#[tokio::test(flavor = "multi_thread")]
async fn a_label_the_readers_could_resolve_is_governed_as_the_label_is() {
    let state = served().await;
    for (id, row_value) in [
        (
            "iri-1",
            serde_json::json!({"type": "http://example.org/schema#ApprovalRule"}),
        ),
        ("case-1", serde_json::json!({"node_type": "approvalrule"})),
        ("space-1", serde_json::json!({"label": "  ApprovalRule \t"})),
        (
            "list-1",
            serde_json::json!({"type": "Note", "labels": ["x", " ApprovalReceipt"]}),
        ),
    ] {
        let kind = if id == "list-1" {
            "ApprovalReceipt"
        } else {
            "ApprovalRule"
        };
        refused_naming(&call(&state, AGENT, add(id, row_value)).await, kind);
        assert!(row(&state, id).await.is_none(), "{id} was written");
    }
}

/// Without sign-in the owner is the registered System identity; a program that has a name of its
/// own is judged by that name, on every way that asks who writes.
// spec: MEDULLA-IDENTITY-R760.8
#[tokio::test(flavor = "multi_thread")]
async fn without_sign_in_only_the_owner_writes_a_record() {
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    let state = served().await;
    {
        let mut state = state.write().await;
        state.local_anonymous = true;
        let owner = AgentIdentity {
            agent_id: "anonymous".to_string(),
            role: AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        };
        state
            .isolation
            .try_register_agent(owner)
            .expect("the owner");
    }
    let program = |key: &str| {
        VerifiedRequestContext::sandbox_tenant(AGENT, "acme", vec!["*".to_string()], key.into())
    };
    let owner = |key: &str| VerifiedRequestContext::anonymous_local(Some(key.to_string()));
    let receipt = || serde_json::json!({"type": "ApprovalReceipt", "status": "ready"});

    let plain = serde_json::json!({"type": "Note"});
    let note = send_method(&state, program("note"), add("note:1", plain)).await;
    assert_eq!(note.refusal_text(), None, "the program may write the graph");
    let forged = send_method(&state, program("a"), add("approval-receipt:p", receipt())).await;
    refused_naming(&forged, "ApprovalReceipt");
    let forged = send_method(
        &state,
        program("b"),
        create("approval-receipt:p", receipt()),
    )
    .await;
    refused_naming(&forged, "ApprovalReceipt");
    let written = send_method(&state, owner("c"), add("approval-receipt:o", receipt())).await;
    assert_eq!(written.refusal_text(), None, "the owner writes the record");
    let change = serde_json::json!({"status": "spent"});
    let changed = send_method(&state, program("d"), update("approval-receipt:o", change)).await;
    refused_naming(&changed, "ApprovalReceipt");

    let state = state.read().await;
    let core = &state.registry.get("__commons__").expect("the graph").core;
    assert!(!core.has_node("approval-receipt:p"));
    let stored = core
        .get_node_properties("approval-receipt:o")
        .expect("the record");
    let stored = medulla_types::msgpack::decode_property_value(&stored).expect("a stored row");
    assert_eq!(stored["status"], "ready");
}
