use super::*;

fn msgpack(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).unwrap()
}

/// Rows keyed by node id, for judging whole `Method`s.
struct Rows(Vec<(&'static str, Vec<u8>)>);

impl StoredNodeRows for Rows {
    fn stored(&self, node_id: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self
            .0
            .iter()
            .find(|(id, _)| *id == node_id)
            .map(|(_, blob)| blob.clone()))
    }
}

fn receipt() -> Vec<u8> {
    msgpack(serde_json::json!({"type": "ApprovalReceipt", "status": "issued"}))
}

fn stored() -> Rows {
    Rows(vec![
        ("approval-receipt:t:a1", receipt()),
        (
            "rule-1",
            msgpack(
                serde_json::json!({"type": "ApprovalRule", "approvalRequiredRole": "operator"}),
            ),
        ),
        ("note-1", msgpack(serde_json::json!({"type": "Note"}))),
    ])
}

fn add(id: &str, props: serde_json::Value) -> Method {
    Method::AddNode {
        node_id: id.into(),
        properties_msgpack: msgpack(props),
    }
}

fn refused(method: &Method, kind: &str) {
    let error = refuse_governance_write(method, &stored(), false).unwrap_err();
    assert!(error.starts_with("POLICY_DENIED"), "{error}");
    assert!(error.contains(kind), "{error}");
    refuse_governance_write(method, &stored(), true).unwrap();
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn a_create_of_each_governance_kind_is_refused_by_label_and_by_id() {
    for (label, id) in [
        ("ApprovalReceipt", "approval-receipt:t:x"),
        ("OrderConfirmation", "order-confirmation:t:x"),
        ("ApprovalReauth", "approval-reauth:t:x"),
        ("ApprovalSpend", "approval-spent:x"),
        ("ApprovalRuleSeed", "approval-rule-seeded:t:x"),
        ("ApprovalRule", "approval-rule:default:t:x"),
        ("PlaybookRun", "playbook-run:t:p:r"),
    ] {
        // By label on an innocent id, and by id under an innocent label.
        refused(&add("innocent", serde_json::json!({"type": label})), label);
        refused(
            &add("innocent", serde_json::json!({"labels": ["x", label]})),
            label,
        );
        refused(&add(id, serde_json::json!({"type": "Note"})), label);
        let create = Method::CreateNodeIfAbsent {
            node_id: id.into(),
            properties_msgpack: msgpack(serde_json::json!({"type": label})),
        };
        refused(&create, label);
    }
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn changing_relabelling_or_removing_a_stored_record_is_refused() {
    let property = Method::CompareAndSetNodeFields {
        node_id: "approval-receipt:t:a1".into(),
        conditions_msgpack: msgpack(serde_json::json!({})),
        updates_msgpack: msgpack(serde_json::json!({"status": "ready"})),
    };
    refused(&property, "ApprovalReceipt");
    // A rule's role is a property update; removing its label is a label removal.
    let role = Method::CompareAndSetNodeFields {
        node_id: "rule-1".into(),
        conditions_msgpack: msgpack(serde_json::json!({})),
        updates_msgpack: msgpack(serde_json::json!({"approvalRequiredRole": "agent"})),
    };
    refused(&role, "ApprovalRule");
    let unlabel = Method::CompareAndSetNodeFields {
        node_id: "rule-1".into(),
        conditions_msgpack: msgpack(serde_json::json!({})),
        updates_msgpack: msgpack(serde_json::json!({"type": "Note"})),
    };
    refused(&unlabel, "ApprovalRule");
    refused(
        &add("rule-1", serde_json::json!({"type": "Note"})),
        "ApprovalRule",
    );
    refused(
        &Method::RemoveNode {
            node_id: "rule-1".into(),
        },
        "ApprovalRule",
    );
    refused(
        &Method::AddNode {
            node_id: "approval-receipt:t:a1".into(),
            properties_msgpack: b"opaque".to_vec(),
        },
        "ApprovalReceipt",
    );
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn a_batch_cannot_carry_a_governance_record() {
    let operations = serde_json::json!([
        {"op": "add_node", "id": "fine", "properties": {"type": "Note"}},
        {"op": "add_node", "id": "x", "properties": {"type": "ApprovalReceipt"}},
    ]);
    let batch = Method::BatchUpdate {
        operations_msgpack: msgpack(operations),
    };
    refused(&batch, "ApprovalReceipt");
    let remove = Method::BatchUpdate {
        operations_msgpack: msgpack(serde_json::json!([{"op": "remove_node", "id": "rule-1"}])),
    };
    refused(&remove, "ApprovalRule");
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn ordinary_rows_text_and_identical_rewrites_are_allowed() {
    let rows = stored();
    for method in [
        add(
            "note-2",
            serde_json::json!({"type": "Note", "text": "ApprovalRule approval-receipt:"}),
        ),
        add(
            "approval-receipt:t:a1",
            serde_json::json!({"type": "ApprovalReceipt", "status": "issued"}),
        ),
        Method::CreateNodeIfAbsent {
            node_id: "approval-receipt:t:a1".into(),
            properties_msgpack: msgpack(
                serde_json::json!({"type": "ApprovalReceipt", "status": "ready"}),
            ),
        },
        Method::RemoveNode {
            node_id: "approval-rule:default:t:gone".into(),
        },
        Method::RemoveNode {
            node_id: "note-1".into(),
        },
    ] {
        refuse_governance_write(&method, &rows, false).unwrap();
    }
}

fn props(value: serde_json::Value) -> Vec<u8> {
    msgpack(value)
}

/// A staged write is judged as the row delta between the base and the staged image.
fn staged_delta(
    change: impl FnOnce(&crate::graph::GraphCore),
) -> (crate::graph::GraphSnapshot, Vec<Method>) {
    let base = crate::graph::GraphCore::new();
    base.add_node("note-1".into(), props(serde_json::json!({"type": "Note"})));
    base.add_node(
        "rule-1".into(),
        props(serde_json::json!({"type": "ApprovalRule", "approvalRequiredRole": "operator"})),
    );
    let snapshot = base.snapshot();
    let staged = crate::graph::GraphCore::from_snapshot(base.snapshot(), 0).unwrap();
    change(&staged);
    let delta = crate::graph_delta::GraphRowDelta::between(&snapshot, &staged.snapshot()).unwrap();
    (snapshot, delta.operations().to_vec())
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn a_staged_write_of_any_syntax_is_judged_as_the_rows_it_changes() {
    let forgeries: [(&str, Box<dyn FnOnce(&crate::graph::GraphCore)>); 4] = [
        (
            "ApprovalReceipt",
            Box::new(|c| {
                c.add_node(
                    "r".into(),
                    props(serde_json::json!({"type": "ApprovalReceipt"})),
                );
            }),
        ),
        (
            "ApprovalRule",
            Box::new(|c| {
                c.add_node(
                    "rule-1".into(),
                    props(serde_json::json!({"type": "ApprovalRule", "approvalRequiredRole": "agent"})),
                );
            }),
        ),
        (
            "ApprovalRule",
            Box::new(|c| {
                c.remove_node("rule-1".into());
            }),
        ),
        (
            "PlaybookRun",
            Box::new(|c| {
                c.add_node(
                    "playbook-run:t:p:r".into(),
                    props(serde_json::json!({"type": "Note"})),
                );
            }),
        ),
    ];
    for (kind, change) in forgeries {
        let (base, operations) = staged_delta(change);
        let error = refuse_governance_delta(&base, &operations, false).unwrap_err();
        assert!(
            error.starts_with("POLICY_DENIED") && error.contains(kind),
            "{error}"
        );
        refuse_governance_delta(&base, &operations, true).unwrap();
    }
    let (base, operations) = staged_delta(|c| {
        c.add_node("note-2".into(), props(serde_json::json!({"type": "Note"})));
    });
    refuse_governance_delta(&base, &operations, false).unwrap();
}
