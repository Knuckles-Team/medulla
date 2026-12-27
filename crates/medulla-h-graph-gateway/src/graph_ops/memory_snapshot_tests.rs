//! Planned content of a memory snapshot sync (MEDULLA-DURABLE-KERNEL-R085.4):
//! the bytes the CAS receives before the graph commit are the bytes the commit
//! stores, read from the plan alone.

use super::memory_snapshot::{decide_sync, planned_content};
use medulla_core::memory_snapshot as store;
use medulla_core::memory_snapshot::SnapshotSlot;
use medulla_graph_core::graph::GraphCore;
use medulla_mutation_types::memory_sync::{
    DocId, DocKey, RequestId, SyncAction, SyncOutcome, SyncRequest, SyncStamp,
};
use medulla_types_contract::contract::Digest256;

const DOC: &str = "notes/plan.md";

fn stamp() -> SyncStamp {
    SyncStamp {
        actor: "writer".into(),
        policy_digest: Digest256::sha256(b"policy"),
        graph_incarnation: "incarnation-1".into(),
        committed_at_ms: 1_000,
    }
}

fn submit(id: &str, expected: Option<u64>, content: &str) -> SyncRequest {
    SyncRequest {
        request_id: RequestId::new(id).unwrap(),
        doc_id: DocId::new(DOC).unwrap(),
        owner: None,
        doc_kind: Default::default(),
        action: SyncAction::Submit {
            expected_revision: expected,
            content: content.into(),
            content_digest: Digest256::sha256(content.as_bytes()),
        },
        admit_receipt_digests: Vec::new(),
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R085.4
#[test]
fn planned_content_is_read_from_the_plan_before_the_commit() {
    let core = GraphCore::new();
    let doc = DocKey::new("writer", &DocId::new(DOC).unwrap());
    let first = submit("p1", None, "one");
    let (outcome, plan) = decide_sync(
        &core,
        (&first, "writer"),
        &stamp(),
        true,
        &Default::default(),
    );
    // Nothing is committed yet: the content comes from the plan alone.
    assert!(store::load_head(&core, &doc).is_none());
    assert_eq!(
        planned_content(&plan, &doc, &outcome),
        Some((SnapshotSlot::Revision(1), "one".to_string()))
    );
    store::apply_plan(&core, &plan);

    // A competing save is retained as a candidate and its bytes are staged.
    let competing = submit("p2", None, "two");
    let (outcome, plan) = decide_sync(
        &core,
        (&competing, "writer"),
        &stamp(),
        true,
        &Default::default(),
    );
    let SyncOutcome::ConflictRetained {
        candidate_revision, ..
    } = outcome
    else {
        panic!("a stale save is retained as a candidate: {outcome:?}");
    };
    assert_eq!(
        planned_content(&plan, &doc, &outcome),
        Some((
            SnapshotSlot::Candidate(candidate_revision),
            "two".to_string()
        ))
    );

    // An outcome that stores no content stages nothing.
    let refused = SyncOutcome::Refused {
        code: medulla_mutation_types::memory_sync::MemorySyncRefusal::NotAvailable,
    };
    assert_eq!(planned_content(&plan, &doc, &refused), None);
}

/// Set `keys` on the stored head.
fn mark_head(core: &GraphCore, doc: &DocKey, keys: &serde_json::Value) {
    let id = store::head_node_id(doc);
    let blob = core.get_node_properties(&id).unwrap();
    let mut row = medulla_types::msgpack::decode_property_object(&blob).unwrap();
    row.extend(keys.as_object().unwrap().clone());
    core.add_node(id, store::encode_row(&row));
}

// spec: MEDULLA-DURABLE-KERNEL-R085.12
#[test]
fn a_save_writes_every_row_with_the_stored_access() {
    let core = GraphCore::new();
    let doc = DocKey::new("writer", &DocId::new(DOC).unwrap());
    let plan_of = |request: &SyncRequest| {
        decide_sync(
            &core,
            (request, "writer"),
            &stamp(),
            true,
            &Default::default(),
        )
        .1
    };
    store::apply_plan(&core, &plan_of(&submit("k1", None, "one")));
    let keys = medulla_graph_core::rls::HELD_KEYS;
    let check = |plan: &medulla_mutation_types::memory_sync::SnapshotPlan,
                 access: &serde_json::Value| {
        assert!(!plan.writes.is_empty());
        for write in &plan.writes {
            let row =
                medulla_types::msgpack::decode_property_object(&write.properties_msgpack).unwrap();
            // Only the head is shared; every other row is the owner's alone.
            let mut access = access.clone();
            if write.node_id != store::head_node_id(&doc) {
                let access = access.as_object_mut().unwrap();
                access.remove("_grants");
                access.insert("_shared_scope".into(), "private".into());
                access.insert("_visibility".into(), "private".into());
            }
            for key in keys {
                assert_eq!(row.get(key), access.get(key), "{} {key}", write.node_id);
            }
        }
    };

    // A head of an earlier version names no owner: it belongs to its writer and is private.
    let save = submit("k2", Some(1), "two");
    let of_writer = serde_json::json!({"_owner_id": "writer", "_shared_scope": "private"});
    check(&plan_of(&save), &of_writer);

    let access = serde_json::json!({
        "_owner_id": "owner", "_owner": "owner", "_shared_scope": "org", "_visibility": "private",
        "_grants": ["team:one", "reader"], "tenant": "t", "_markings": ["closed"],
        "source_access_markings": ["secret"],
    });
    mark_head(&core, &doc, &access);
    let plan = plan_of(&save);
    check(&plan, &access);
    // A conflict is kept with the same access.
    check(&plan_of(&submit("k3", None, "three")), &access);

    // The sharing changed after the plan was made: the plan is not applied.
    assert!(store::plan_is_current(&core, &doc, &plan));
    mark_head(&core, &doc, &serde_json::json!({"_grants": []}));
    assert!(!store::plan_is_current(&core, &doc, &plan));
}

// spec: MEDULLA-DURABLE-KERNEL-R085.4
#[test]
fn a_head_the_cas_cannot_serve_reads_as_the_unavailable_standing() {
    use medulla_mutation_types::memory_sync::SyncStanding;
    let core = GraphCore::new();
    let (_, plan) = decide_sync(
        &core,
        (&submit("u1", None, "one"), "writer"),
        &stamp(),
        true,
        &Default::default(),
    );
    store::apply_plan(&core, &plan);
    let observe = SyncRequest {
        request_id: RequestId::new("u2").unwrap(),
        doc_id: DocId::new(DOC).unwrap(),
        owner: None,
        doc_kind: Default::default(),
        action: SyncAction::ObserveFile {
            observed_digest: Digest256::sha256(b"one"),
        },
        admit_receipt_digests: Vec::new(),
    };
    let (held, _) = decide_sync(
        &core,
        (&observe, "writer"),
        &stamp(),
        true,
        &Default::default(),
    );
    assert!(matches!(
        held,
        SyncOutcome::Observed {
            standing: SyncStanding::InSync,
            ..
        }
    ));
    let (lost, plan) = decide_sync(
        &core,
        (&observe, "writer"),
        &stamp(),
        false,
        &Default::default(),
    );
    assert!(matches!(
        lost,
        SyncOutcome::Observed {
            standing: SyncStanding::Unavailable,
            ..
        }
    ));
    assert!(plan.writes.is_empty());
}
