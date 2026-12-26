use super::super::test_shard::{check_guard, open, with_node_rows, with_write, GRAPH};
use super::*;

fn request(run: &str, revision: u64, predecessor: Option<&str>) -> SubmitWorkItemRequest {
    let mut request = super::super::test_shard::run_request();
    request.run_id = Some(run.into());
    request.idempotency_key = run.into();
    request.conversation = Some(Box::new(ConversationTurnAdmission {
        schema_version: NativeControlSchemaVersion::V1,
        context_id: "context".into(),
        expected_revision: revision,
        predecessor_run_id: predecessor.map(str::to_owned),
    }));
    request
}

fn admit(shard: &Shard, request: &SubmitWorkItemRequest, owner: &str) -> Result<String, String> {
    with_write(shard, &request.idempotency_key, 1000, |admitted| {
        super::super::test_shard::submit_run_rows(admitted, request, owner).map(|result| {
            if request.conversation.is_some() {
                assert!(result
                    .changed_work_item_ids
                    .contains(&head_id("tenant", "context")));
            }
            result.work_item_id
        })
    })
}

fn state(shard: &Shard, run: &str, status: &str) {
    let id = medulla_work_item_records::redb_store::work_item::run_owner::work_item_id(
        GRAPH, "tenant", run,
    )
    .unwrap();
    with_node_rows(
        shard,
        &format!("state-{run}-{status}"),
        |nodes, transitions| {
            let bytes = nodes.get((GRAPH, id.as_str()))?.unwrap();
            let mut row: serde_json::Map<String, serde_json::Value> =
                decode_durable(bytes.value())?;
            drop(bytes);
            row.insert("status".into(), status.into());
            // Deliberately reverse wall-clock order: it must not decide continuity.
            row.insert("updated_at".into(), 0.into());
            if medulla_work_types_orchestration::work_item_read::WorkItemStatus::from_stored(status)
                .is_none()
            {
                // The writer refuses a status no lifecycle state names, so a damaged row is
                // stored raw: admission must still fail closed on it.
                let bytes = rmp_serde::to_vec_named(&row).map_err(|e| e.to_string())?;
                nodes
                    .insert(
                        (GRAPH, id.as_str()),
                        DurableCrypto::none().seal(&bytes).as_ref(),
                    )
                    .map_err(|e| e.to_string())?;
                return Ok(());
            }
            write_work_item_props(
                nodes,
                transitions,
                GRAPH,
                &id,
                &mut row,
                DurableCrypto::none(),
            )
        },
    );
}

fn read_head(shard: &Shard) -> Head {
    let handle = shard.graph(GRAPH).unwrap();
    let snapshot = shard.read(&handle).unwrap();
    let nodes = snapshot.scoped_owner_table(NODES).unwrap();
    let id = head_id("tenant", "context");
    decode_durable(nodes.get((GRAPH, id.as_str())).unwrap().unwrap().value()).unwrap()
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.3
#[test]
fn admission_reserves_one_ordered_turn_and_refusals_do_not_advance_head() {
    let temp = open("conversation-admission-cas");
    admit(&temp.shard, &request("one", 0, None), "owner").unwrap();
    let first = read_head(&temp.shard);
    assert_eq!(first.revision, 1);
    assert_eq!(first.run_id, "one");
    for (next, owner, refusal) in [
        (request("stale", 0, None), "owner", "CONVERSATION_CONFLICT"),
        (
            request("wrong", 1, Some("other")),
            "owner",
            "CONVERSATION_CONFLICT",
        ),
        (
            request("foreign", 1, Some("one")),
            "foreign",
            "ACCESS_DENIED",
        ),
        (
            request("busy", 1, Some("one")),
            "owner",
            "CONVERSATION_BUSY",
        ),
    ] {
        assert!(admit(&temp.shard, &next, owner)
            .unwrap_err()
            .contains(refusal));
        assert_eq!(read_head(&temp.shard).revision, 1);
        assert!(
            medulla_work_item_records::redb_store::work_item::run_owner::read_admission(
                &temp.shard,
                GRAPH,
                "tenant",
                next.run_id.as_deref().unwrap(),
                owner,
                DurableCrypto::none()
            )
            .unwrap()
            .is_none()
        );
    }
    state(&temp.shard, "one", "succeeded");
    admit(&temp.shard, &request("two", 1, Some("one")), "owner").unwrap();
    assert_eq!(read_head(&temp.shard).revision, 2);
    let recovered = medulla_work_item_records::redb_store::work_item::run_owner::read_admission(
        &temp.shard,
        GRAPH,
        "tenant",
        "two",
        "owner",
        DurableCrypto::none(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        recovered
            .admission
            .conversation
            .unwrap()
            .predecessor_run_id
            .as_deref(),
        Some("one")
    );
    // Another caller based on the same head loses, even after the first finishes.
    state(&temp.shard, "two", "succeeded");
    assert!(
        admit(&temp.shard, &request("race", 1, Some("one")), "owner")
            .unwrap_err()
            .contains("CONVERSATION_CONFLICT")
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.3
#[test]
fn admission_refuses_failed_cancelled_and_unknown_predecessors() {
    let temp = open("conversation-admission-state");
    admit(&temp.shard, &request("one", 0, None), "owner").unwrap();
    for status in ["failed", "cancelled", "dead_letter", "unknown"] {
        state(&temp.shard, "one", status);
        // An unrecognized stored status fails closed with the WorkItem machine's typed
        // refusal (MEDULLA-ORCH-VOCAB-R812.4) before continuity is examined.
        let refusal = if status == "unknown" {
            "WORK_ITEM_STATUS_UNKNOWN"
        } else {
            "CONVERSATION_PREDECESSOR_FAILED"
        };
        let err = admit(&temp.shard, &request(status, 1, Some("one")), "owner").unwrap_err();
        assert!(err.contains(refusal), "{status}: {err}");
        assert_eq!(read_head(&temp.shard).revision, 1);
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.3
#[test]
fn reservation_survives_restart_without_reading_clock_order() {
    let path = medulla_store::redb_store::temp_path("medulla-conversation-head", "restart");
    let shard = Shard::open(&path).unwrap();
    admit(&shard, &request("one", 0, None), "owner").unwrap();
    state(&shard, "one", "succeeded");
    drop(shard);
    let shard = Shard::open(&path).unwrap();
    assert_eq!(read_head(&shard).revision, 1);
    admit(&shard, &request("two", 1, Some("one")), "owner").unwrap();
    assert_eq!(read_head(&shard).run_id, "two");
    drop(shard);
    std::fs::remove_file(path).unwrap();
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.3
#[test]
fn generic_writes_cannot_forge_replace_or_delete_conversation_heads() {
    let temp = open("conversation-admission-guard");
    for label in ["node_type", "type", "label", "labels"] {
        let value = if label == "labels" {
            serde_json::json!(["ConversationHead"])
        } else {
            serde_json::json!("ConversationHead")
        };
        let properties = serde_json::json!({label: value});
        let method = Method::CreateNodeIfAbsent {
            node_id: "forged".into(),
            properties_msgpack: rmp_serde::to_vec_named(&properties).unwrap(),
        };
        assert!(check_guard(&temp.shard, label, method).is_err());
    }
    admit(&temp.shard, &request("one", 0, None), "owner").unwrap();
    let id = head_id("tenant", "context");
    for (index, method) in [
        Method::RemoveNode {
            node_id: id.clone(),
        },
        Method::AddNode {
            node_id: id.clone(),
            properties_msgpack: vec![0xc0],
        },
        Method::CompareAndSetNodeFields {
            node_id: id,
            conditions_msgpack: rmp_serde::to_vec_named(&serde_json::json!({})).unwrap(),
            updates_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"revision":0})).unwrap(),
        },
    ]
    .into_iter()
    .enumerate()
    {
        assert!(check_guard(&temp.shard, &format!("protected-{index}"), method).is_err());
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.3
#[test]
fn typed_admission_validates_context_without_changing_legacy_serialization() {
    let mut next = request("one", 0, None);
    next.conversation = None;
    let legacy = serde_json::to_value(&next).unwrap();
    assert!(legacy.get("conversation").is_none());
    assert_eq!(
        serde_json::from_value::<SubmitWorkItemRequest>(legacy).unwrap(),
        next
    );
    next = request("one", 0, None);
    next.metadata
        .insert("a2a_context_id".into(), "different".into());
    assert!(validate(&next, next.conversation.as_ref().unwrap(), Some("owner")).is_err());
    let mut value = serde_json::to_value(request("one", 0, None)).unwrap();
    value["conversation"]["unknown"] = true.into();
    assert!(serde_json::from_value::<SubmitWorkItemRequest>(value).is_err());
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.3
#[test]
fn legacy_context_metadata_cannot_bypass_a_reserved_head() {
    let temp = open("conversation-admission-legacy");
    admit(&temp.shard, &request("one", 0, None), "owner").unwrap();
    let mut legacy = request("legacy", 0, None);
    legacy.conversation = None;
    legacy
        .metadata
        .insert("a2a_context_id".into(), "context".into());
    assert!(admit(&temp.shard, &legacy, "owner")
        .unwrap_err()
        .contains("CONVERSATION_INVALID"));
    assert_eq!(read_head(&temp.shard).revision, 1);
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.3
#[test]
fn native_metadata_cas_cannot_mutate_a_conversation_head() {
    let temp = open("conversation-admission-native-cas");
    admit(&temp.shard, &request("one", 0, None), "owner").unwrap();
    let original = read_head(&temp.shard);
    let props = serde_json::to_value(&original)
        .unwrap()
        .as_object()
        .unwrap()
        .clone();
    let cas = medulla_result_types::epistemic_operations_ext::CasWorkItemMetadataRequest {
        schema_version:
            medulla_result_types::epistemic_operations_ext::CasWorkItemMetadataRequestSchemaVersion::V1,
        now_ms: 1000,
        tenant_ref: "tenant".into(),
        work_item_id: head_id("tenant", "context"),
        expected_status: vec![String::new()],
        expected_lease: None,
        expected_checkpoint_id: None,
        set_checkpoint_id: None,
        expected_metadata_msgpack: None,
        set_metadata_msgpack: None,
        expected_prio_bucket: None,
        set_prio_bucket: Some(1),
    };
    assert!(!super::super::cas_work_item_metadata_preconditions_ok(
        &cas, &props, 1000
    ));
    super::super::test_shard::apply(
        &temp.shard,
        "native-cas-refused",
        Method::CasWorkItemMetadata { request: cas },
        1000,
    )
    .unwrap();
    assert_eq!(read_head(&temp.shard).revision, 1);
}

fn child_request(
    run: &str,
    key: &str,
    digest: &str,
    revision: u64,
    state: ChildInputState,
) -> SubmitWorkItemRequest {
    let mut request = super::super::test_shard::run_request();
    request.run_id = Some(run.into());
    request.idempotency_key = run.into();
    request.child_input = Some(Box::new(ChildInputAdmission {
        child_run_id: "kid".into(),
        expected_revision: revision,
        content_digest: digest.into(),
        idempotency_key: key.into(),
        state,
    }));
    request
}

fn lifecycle(shard: &Shard, run: &str) -> u64 {
    let handle = shard.graph(GRAPH).unwrap();
    let snapshot = shard.read(&handle).unwrap();
    let nodes = snapshot.scoped_owner_table(NODES).unwrap();
    let id = medulla_work_item_records::redb_store::work_item::run_owner::work_item_id(
        GRAPH, "tenant", run,
    )
    .unwrap();
    let row: serde_json::Map<String, serde_json::Value> =
        decode_durable(nodes.get((GRAPH, id.as_str())).unwrap().unwrap().value()).unwrap();
    property_u64(&row, WORK_ITEM_LIFECYCLE_REVISION)
}

fn read_child_input(shard: &Shard, key: &str) -> ChildInputRecord {
    let handle = shard.graph(GRAPH).unwrap();
    let snapshot = shard.read(&handle).unwrap();
    let nodes = snapshot.scoped_owner_table(NODES).unwrap();
    let id = child_input_id("tenant", "kid", key);
    decode_durable(nodes.get((GRAPH, id.as_str())).unwrap().unwrap().value()).unwrap()
}

// spec: MEDULLA-DURABLE-KERNEL-R865
#[test]
fn child_input_states_replay_and_refusals() {
    let temp = open("child-input-admission");
    let (a, b) = ("a".repeat(64), "b".repeat(64));
    let mut kid = super::super::test_shard::run_request();
    kid.run_id = Some("kid".into());
    kid.idempotency_key = "kid".into();
    admit(&temp.shard, &kid, "owner").unwrap();
    assert_eq!(lifecycle(&temp.shard, "kid"), 0);

    admit(
        &temp.shard,
        &child_request("m1", "k1", &a, 0, ChildInputState::Queued),
        "owner",
    )
    .unwrap();
    assert_eq!(
        read_child_input(&temp.shard, "k1").state,
        ChildInputState::Queued
    );
    // Same key and digest return the stored record; a different digest conflicts.
    admit(
        &temp.shard,
        &child_request("m1b", "k1", &a, 0, ChildInputState::Queued),
        "owner",
    )
    .unwrap();
    assert!(admit(
        &temp.shard,
        &child_request("m1c", "k1", &b, 0, ChildInputState::Queued),
        "owner"
    )
    .unwrap_err()
    .contains("IDEMPOTENCY_CONFLICT"));

    // Each state transition raises lifecycle_revision by exactly one.
    state(&temp.shard, "kid", "running");
    assert_eq!(lifecycle(&temp.shard, "kid"), 1);
    assert!(admit(
        &temp.shard,
        &child_request("m2", "k2", &a, 0, ChildInputState::Queued),
        "owner"
    )
    .unwrap_err()
    .contains("REVISION_CONFLICT"));
    admit(
        &temp.shard,
        &child_request("m3", "k2", &a, 1, ChildInputState::Applied),
        "owner",
    )
    .unwrap();
    assert_eq!(
        read_child_input(&temp.shard, "k2").state,
        ChildInputState::Applied
    );
    assert!(admit(
        &temp.shard,
        &child_request("m4", "k3", &a, 1, ChildInputState::Queued),
        "foreign"
    )
    .unwrap_err()
    .contains("ACCESS_DENIED"));

    state(&temp.shard, "kid", "succeeded");
    assert_eq!(lifecycle(&temp.shard, "kid"), 2);
    assert!(admit(
        &temp.shard,
        &child_request("m5", "k4", &a, 2, ChildInputState::Queued),
        "owner"
    )
    .unwrap_err()
    .contains("CHILD_TARGET_TERMINAL"));
}
