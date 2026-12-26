use super::*;
use medulla_mutation_types::governance_record::GOVERNANCE_RECORD_KINDS;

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
    let kinds = [
        ("ApprovalReceipt", "approval-receipt:t:x"),
        ("OrderConfirmation", "order-confirmation:t:x"),
        ("ApprovalReauth", "approval-reauth:t:x"),
        ("ApprovalSpend", "approval-spent:x"),
        ("ApprovalRuleSeed", "approval-rule-seeded:t:x"),
        ("ApprovalRule", "approval-rule:default:t:x"),
        ("PlaybookRun", "playbook-run:t:p:r"),
        ("FleetServerRegistration", "fleet-server:t:x"),
        ("FleetServerRegistrationEvent", "fleet-server-event:t:x"),
        ("WalletEffectReservation", "wallet-effect:t:x"),
        // These kinds have no reserved id; the label alone names them.
        ("governance_rule", ""),
        ("QueryPolicy", ""),
    ];
    // Every kind of the list is tried, one added later as well.
    assert!(kinds
        .iter()
        .map(|(label, _)| *label)
        .eq(GOVERNANCE_RECORD_KINDS.iter().map(|kind| kind.label)));
    for (label, id) in kinds {
        // By label on an innocent id, and by id under an innocent label.
        refused(&add("innocent", serde_json::json!({"type": label})), label);
        refused(
            &add("innocent", serde_json::json!({"labels": ["x", label]})),
            label,
        );
        if id.is_empty() {
            continue;
        }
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

/// A batch may register the marking it uses, and may not take it away with it.
// spec: MEDULLA-IDENTITY-R944
#[test]
fn the_last_write_of_a_batch_says_whether_a_marking_is_registered() {
    let register = serde_json::json!(
        {"op": "add_node", "id": "marking:x", "properties": {"type": "Marking"}}
    );
    let remove = serde_json::json!({"op": "remove_node", "id": "marking:x"});
    let mark = serde_json::json!(
        {"op": "add_node", "id": "row", "properties": {"type": "Note", "_markings": ["x"]}}
    );
    let judge = |operations: &[&serde_json::Value], stored_marking: bool| {
        let batch = Method::BatchUpdate {
            operations_msgpack: msgpack(serde_json::json!(operations)),
        };
        refuse_unregistered_markings(&batch, &stored(), &|_| stored_marking)
    };
    assert!(judge(&[&mark], false).unwrap_err().contains("marking:x"));
    judge(&[&mark], true).unwrap();
    judge(&[&register, &mark], false).unwrap();
    judge(&[&remove, &register, &mark], false).unwrap();
    judge(&[&remove, &mark], true).unwrap_err();
    judge(&[&register, &remove, &mark], true).unwrap_err();
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn ordinary_rows_and_free_text_are_allowed() {
    let rows = stored();
    for method in [
        add(
            "note-2",
            serde_json::json!({"type": "Note", "text": "ApprovalRule approval-receipt:"}),
        ),
        Method::RemoveNode {
            node_id: "note-1".into(),
        },
    ] {
        refuse_governance_write(&method, &rows, false).unwrap();
    }
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn a_reserved_name_is_refused_whether_or_not_the_record_exists() {
    for id in ["approval-receipt:t:a1", "approval-receipt:t:gone"] {
        refused(
            &add(
                id,
                serde_json::json!({"type": "ApprovalReceipt", "status": "issued"}),
            ),
            "ApprovalReceipt",
        );
        refused(
            &Method::RemoveNode { node_id: id.into() },
            "ApprovalReceipt",
        );
    }
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn the_applier_judges_the_rows_of_a_commit_unless_it_is_admitted() {
    for method in [
        add("new", serde_json::json!({"type": "ApprovalRule"})),
        add(
            "approval-rule:default:t:x",
            serde_json::json!({"type": "Note"}),
        ),
        add("rule-1", serde_json::json!({"type": "Note"})),
        Method::RemoveNode {
            node_id: "rule-1".into(),
        },
    ] {
        let error =
            refuse_generic_row_write(&method, &stored(), RecordWrites::default()).unwrap_err();
        assert!(error.starts_with("POLICY_DENIED"), "{error}");
        refuse_generic_row_write(&method, &stored(), RecordWrites::ADMITTED).unwrap();
    }
    let note = add("note-1", serde_json::json!({"type": "Note", "text": "new"}));
    refuse_generic_row_write(&note, &stored(), RecordWrites::REFUSED).unwrap();
}

/// What decides, carries or states that a commit may write governance records, the one call that
/// makes a consensus log entry, and what names the work of a replica that applies one.
const RECORD_WRITER_NAMES: &[&str] = &[
    "RecordWrites::of_system(",
    "RecordWrites::ADMITTED",
    "RecordWrites::AS_STORED",
    "StateWrites::ByMachine",
    "StateWrites::AsStored",
    "with_record_writes(",
    "with_authors(",
    "as_record_writer(",
    "with_admitted_records(",
    "raft.client_write(",
    "apply_of_the_log(",
    "Admitted::Replicated",
    "Admission::Replicated",
    "REPLICATED_APPLY.scope(",
];

/// Every place outside tests that decides or carries what a commit may write.
const RECORD_WRITERS: &[(&str, &str, usize)] = &[
    // The decision, by the one question `writer_is_system`: a request, and a commit that did
    // not come through one.
    (
        "medulla-server-router/src/dispatch/request_boundary.rs",
        "RecordWrites::of_system(",
        1,
    ),
    (
        "medulla-server-router/src/dispatch/request_boundary.rs",
        "with_record_writes(",
        1,
    ),
    (
        "medulla-server-mutation/src/mutation/row_write_guard.rs",
        "RecordWrites::of_system(",
        1,
    ),
    // The author of a memory: the operation that remembers, and a merge of rows whose author was
    // judged in the source graph.
    (
        "medulla-server-mutation/src/mutation/row_write_guard.rs",
        "with_authors(",
        2,
    ),
    (
        "medulla-server-router-arms/src/dispatch/router/branch_merge.rs",
        "with_authors(",
        1,
    ),
    (
        "medulla-server-router-arms/src/dispatch/router/branch_merge.rs",
        "with_record_writes(",
        1,
    ),
    (
        "medulla-server-mutation/src/mutation/commit_replay.rs",
        "as_record_writer(",
        1,
    ),
    (
        "medulla-server-mutation/src/mutation_batch/commit/internal.rs",
        "RecordWrites::of_system(",
        1,
    ),
    // The object log and the consensus log, where a committed entry is applied again. The
    // uses in the context of an entry are its accessors and their test.
    (
        "medulla-persistence/src/object_store_backend/mod.rs",
        "RecordWrites::AS_STORED",
        2,
    ),
    (
        "medulla-persistence/src/object_store_backend/mod.rs",
        "with_record_writes(",
        1,
    ),
    ("medulla-raft/src/raft/mod.rs", "raft.client_write(", 1),
    // The work of a replica that applies a committed entry, which asks no rights: the state
    // machine, for an entry and the two halves of an image, and a request it dispatches again.
    (
        "medulla-raft/src/raft/store/state_machine.rs",
        "apply_of_the_log(",
        3,
    ),
    (
        "medulla-server-router/src/dispatch/router.rs",
        "Admission::Replicated",
        1,
    ),
    (
        "medulla-server-router-arms-request-boundary/src/dispatch/request_boundary/in_scope.rs",
        "Admission::Replicated",
        1,
    ),
    (
        "medulla-server-router-arms-request-boundary/src/dispatch/request_boundary/in_scope.rs",
        "Admitted::Replicated",
        1,
    ),
    (
        "medulla-server-api/src/request_scope.rs",
        "Admitted::Replicated",
        1,
    ),
    (
        "medulla-server-consensus/src/dispatch/consensus/replicated.rs",
        "REPLICATED_APPLY.scope(",
        7,
    ),
    (
        "medulla-kernel/src/kernel/dispatch_support.rs",
        "REPLICATED_APPLY.scope(",
        1,
    ),
    (
        "medulla-raft/src/raft/store/apply.rs",
        "with_record_writes(",
        1,
    ),
    (
        "medulla-raft-xshard/src/cross_shard_txn/mod.rs",
        "with_admitted_records(",
        1,
    ),
    (
        "medulla-server-api-knob-config/src/lib.rs",
        "RecordWrites::of_system(",
        1,
    ),
    (
        "medulla-server-api-knob-config/src/lib.rs",
        "with_admitted_records(",
        2,
    ),
    // Maintenance has no caller, and the shard hands on the mark of its batch.
    (
        "medulla-protocol-types/src/mutation_batch/model/envelope.rs",
        "RecordWrites::AS_STORED",
        1,
    ),
    // Who answers for the states of the records of a commit: the work of an operation, and
    // content that was judged before (an image, the entry of a log).
    (
        "medulla-kernel/src/kernel/dispatch_support.rs",
        "StateWrites::ByMachine",
        1,
    ),
    (
        "medulla-server-mutation/src/mutation/row_write_guard.rs",
        "StateWrites::AsStored",
        1,
    ),
    (
        "medulla-server-api-knob-config/src/lib.rs",
        "StateWrites::AsStored",
        1,
    ),
    (
        "medulla-row-guards/src/state_guard.rs",
        "StateWrites::ByMachine",
        1,
    ),
    (
        "medulla-row-guards/src/state_guard.rs",
        "StateWrites::AsStored",
        1,
    ),
    (
        "medulla-store-apply/src/redb_store/store_state.rs",
        "StateWrites::AsStored",
        1,
    ),
];

fn sources(directory: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if !name.contains("tests") && name != "target" {
                sources(&path, found);
            }
        } else if name.ends_with(".rs") && !name.contains("tests") {
            found.push(path);
        }
    }
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn no_other_place_decides_what_a_commit_may_write() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let mut files = Vec::new();
    sources(crates, &mut files);
    sources(&crates.parent().unwrap().join("src"), &mut files);
    let mut found = Vec::new();
    for file in &files {
        let relative = file.strip_prefix(crates).unwrap_or(file);
        let relative = relative.to_string_lossy().into_owned();
        // The type itself is not a use of it.
        if relative == "medulla-mutation-types/src/governance_record.rs" {
            continue;
        }
        let text = std::fs::read_to_string(file).unwrap();
        let code: String = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .flat_map(str::split_whitespace)
            .collect();
        for needle in RECORD_WRITER_NAMES {
            let uses = code.matches(needle).count();
            if uses > 0 {
                found.push((relative.clone(), *needle, uses));
            }
        }
    }
    let mut expected: Vec<_> = RECORD_WRITERS
        .iter()
        .map(|(file, needle, uses)| (file.to_string(), *needle, *uses))
        .collect();
    found.sort();
    expected.sort();
    assert_eq!(found, expected);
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
    type Forgery = (&'static str, Box<dyn FnOnce(&crate::graph::GraphCore)>);
    let forgeries: [Forgery; 4] = [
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

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn every_label_form_a_reader_could_accept_is_governed() {
    // An RDF load folds `rdf:type <iri>` into `type` as the whole IRI; a label may carry a
    // different case or stray whitespace; a `labels` array lists several. The guard
    // recognises each, judged by what a reader that resolved them would accept.
    let rows = [
        serde_json::json!({"type": "http://example.org/schema#ApprovalRule"}),
        serde_json::json!({"type": "urn:example:ApprovalRule"}),
        serde_json::json!({"type": "<http://example.org/ApprovalRule>"}),
        serde_json::json!({"node_type": "approvalrule"}),
        serde_json::json!({"label": "  ApprovalRule \t"}),
        serde_json::json!({"labels": ["Note", " approvalRULE "]}),
        serde_json::json!({"type": "Note", "labels": ["http://x/y#ApprovalRule"]}),
    ];
    for row in rows {
        refused(&add("any-node", row.clone()), "ApprovalRule");
        refused(
            &Method::CreateNodeIfAbsent {
                node_id: "any-node".into(),
                properties_msgpack: msgpack(row.clone()),
            },
            "ApprovalRule",
        );
        refused(
            &Method::CompareAndSetNodeFields {
                node_id: "note-1".into(),
                conditions_msgpack: msgpack(serde_json::json!({})),
                updates_msgpack: msgpack(row),
            },
            "ApprovalRule",
        );
    }
    // An id written as an RDF subject in angle brackets, or in another case, is the same id.
    for id in [
        "<approval-rule:t:op>",
        "APPROVAL-RULE:t:op",
        " approval-rule:t:op",
    ] {
        refused(
            &add(id, serde_json::json!({"type": "Note"})),
            "ApprovalRule",
        );
    }
    // A different word or free text classifies nothing.
    for row in [
        serde_json::json!({"type": "ApprovalRules"}),
        serde_json::json!({"type": "http://x/NotApprovalRule"}),
        serde_json::json!({"type": "Note", "text": "ApprovalRule approval-rule:x"}),
    ] {
        refuse_governance_write(&add("n", row), &stored(), false).unwrap();
    }
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn an_edge_that_attaches_to_redirects_from_or_removes_from_a_record_is_refused() {
    let edge = |source: &str, target: &str| Method::AddEdge {
        source_id: source.into(),
        target_id: target.into(),
        properties_msgpack: msgpack(serde_json::json!({"relationship": "approvedBy"})),
    };
    // By id, even when no such row exists yet (an edge may name an endpoint that is created).
    refused(&edge("playbook-run:t:p:r", "note-1"), "PlaybookRun");
    refused(&edge("note-1", "approval-receipt:t:a1"), "ApprovalReceipt");
    // By the stored row's label, whatever its id.
    refused(&edge("note-1", "rule-1"), "ApprovalRule");
    refused(
        &Method::RemoveEdge {
            source_id: "rule-1".into(),
            target_id: "note-1".into(),
            relationship: None,
        },
        "ApprovalRule",
    );
    // Inside a batch.
    let batch = |operations: serde_json::Value| Method::BatchUpdate {
        operations_msgpack: msgpack(operations),
    };
    refused(
        &batch(serde_json::json!([
            {"op": "add_edge", "source": "note-1", "target": "rule-1",
             "properties": {"relationship": "x"}},
        ])),
        "ApprovalRule",
    );
    // An edge between ordinary rows is unchanged.
    refuse_governance_write(&edge("note-1", "note-2"), &stored(), false).unwrap();
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn clearing_a_graph_that_holds_a_record_is_refused() {
    let with_record = crate::graph::GraphCore::new();
    with_record.add_node("n".into(), props(serde_json::json!({"type": "Note"})));
    with_record.add_node(
        "spent".into(),
        props(serde_json::json!({"type": "http://x/ApprovalSpend"})),
    );
    let error = refuse_governance_clear(&Method::ClearGraph, &with_record, false).unwrap_err();
    assert!(
        error.starts_with("POLICY_DENIED") && error.contains("ApprovalSpend"),
        "{error}"
    );
    refuse_governance_clear(&Method::ClearGraph, &with_record, true).unwrap();
    let plain = crate::graph::GraphCore::new();
    plain.add_node("n".into(), props(serde_json::json!({"type": "Note"})));
    refuse_governance_clear(&Method::ClearGraph, &plain, false).unwrap();
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn a_segment_of_a_large_load_is_judged_as_the_rows_it_writes() {
    let segment = |change: Box<dyn FnOnce(&crate::graph::GraphCore)>| {
        let (_, operations) = staged_delta(change);
        let delta = crate::graph_delta::GraphRowDelta::between(
            &crate::graph::GraphCore::new().snapshot(),
            &{
                let core = crate::graph::GraphCore::new();
                for operation in &operations {
                    if let Method::AddNode {
                        node_id,
                        properties_msgpack,
                    } = operation
                    {
                        core.add_node(node_id.clone(), properties_msgpack.clone());
                    }
                }
                core.snapshot()
            },
        )
        .unwrap();
        crate::graph_delta::GraphRowDelta::from_msgpack(&delta.to_msgpack().unwrap()).unwrap()
    };
    let forged = segment(Box::new(|c| {
        c.add_node(
            "x".into(),
            props(serde_json::json!({"type": "http://x/ApprovalReceipt"})),
        );
    }));
    let error = refuse_governance_segment(forged.operations(), &stored(), false).unwrap_err();
    assert!(
        error.starts_with("POLICY_DENIED") && error.contains("ApprovalReceipt"),
        "{error}"
    );
    refuse_governance_segment(forged.operations(), &stored(), true).unwrap();
    let ordinary = segment(Box::new(|c| {
        c.add_node("note-9".into(), props(serde_json::json!({"type": "Note"})));
    }));
    refuse_governance_segment(ordinary.operations(), &stored(), false).unwrap();
    // A removal of a stored record is judged by its row as well as by its id.
    let blob = receipt();
    assert!(refuse_governance_removal("some-id", &blob, false).is_err());
    refuse_governance_removal("some-id", &blob, true).unwrap();
    refuse_governance_removal(
        "note-1",
        &msgpack(serde_json::json!({"type": "Note"})),
        false,
    )
    .unwrap();
}

/// Rows whose store cannot be read.
struct Unreadable;

impl StoredNodeRows for Unreadable {
    fn stored(&self, _node_id: &str) -> Result<Option<Vec<u8>>, String> {
        Err("the stored row cannot be read".to_string())
    }
}

// spec: MEDULLA-IDENTITY-R760.8
#[test]
fn an_edge_to_a_row_that_cannot_be_read_is_refused() {
    let edge = Method::AddEdge {
        source_id: "note-1".into(),
        target_id: "note-2".into(),
        properties_msgpack: msgpack(serde_json::json!({"relationship": "x"})),
    };
    let error = refuse_governance_write(&edge, &Unreadable, false).unwrap_err();
    assert!(error.contains("cannot be read"), "{error}");
}
