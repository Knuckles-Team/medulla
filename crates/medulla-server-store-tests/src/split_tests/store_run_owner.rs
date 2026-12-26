use medulla_protocol_types::protocol::Method;
use medulla_store::redb_store::{decode_durable, write_work_item_props, DurableCrypto, Shard};
use medulla_work_item_records::redb_store::work_item::run_owner::*;
use medulla_work_store::redb_store::work_item::test_shard::run_request as request;
use medulla_work_store::{
    redb_store::work_item::test_shard::apply, redb_store::work_item::test_shard::open,
    redb_store::work_item::test_shard::with_node_rows,
    redb_store::work_item::test_shard::with_write, redb_store::work_item::test_shard::GRAPH,
};
use medulla_work_types_orchestration::native_control::SubmitWorkItemRequest;
use medulla_work_types_orchestration::work_item_read::RUN_ADMISSION_REQUEST as ADMISSION_REQUEST;

type Row = serde_json::Map<String, serde_json::Value>;

fn admit(shard: &Shard) -> String {
    admit_request(shard, &request())
}

fn admit_request(shard: &Shard, request: &SubmitWorkItemRequest) -> String {
    with_write(shard, "admit", 1000, |admitted| {
        medulla_work_store::redb_store::work_item::test_shard::submit_run_rows(
            admitted, request, "owner",
        )
        .map(|result| result.work_item_id)
    })
    .unwrap()
}

fn read(
    shard: &Shard,
    tenant: &str,
    run: &str,
    actor: &str,
) -> Result<Option<medulla_work_types_orchestration::work_item_read::RunWorkItemView>, String> {
    read_admission(shard, GRAPH, tenant, run, actor, DurableCrypto::none())
}

fn change(shard: &Shard, id: &str, tag: &str, update: impl FnOnce(&mut Row)) {
    with_node_rows(shard, tag, |nodes, transitions| {
        let bytes = nodes.get((GRAPH, id))?.unwrap();
        let mut row: Row = decode_durable(bytes.value())?;
        drop(bytes);
        update(&mut row);
        write_work_item_props(
            nodes,
            transitions,
            GRAPH,
            id,
            &mut row,
            DurableCrypto::none(),
        )
    });
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.1
#[test]
fn run_admission_recovery_preserves_original_request() {
    let path = medulla_store::redb_store::temp_path("medulla-run-recovery", "restart");
    let shard = Shard::open(&path).unwrap();
    let id = admit(&shard);
    let first = read(&shard, "tenant", "run", "owner").unwrap().unwrap();
    assert_eq!(first.admission, request());
    assert_eq!(first.work_item.work_item_id, id);
    // Native execution may change the caller view, but never the original admission.
    change(&shard, &id, "finish", |row| {
        row.insert("metadata".into(), serde_json::json!({"new":true}));
        row.insert("status".into(), "succeeded".into());
        row.insert("lease_expires_at".into(), 0.into());
    });
    drop(shard);
    let shard = Shard::open(&path).unwrap();
    let restored = read(&shard, "tenant", "run", "owner").unwrap().unwrap();
    assert_eq!(restored.admission, first.admission);
    assert_eq!(restored.work_item.status.as_stored(), "succeeded");
    assert_ne!(
        serde_json::to_value(&restored.work_item.metadata).unwrap(),
        serde_json::to_value(&restored.admission.metadata).unwrap()
    );
    let value = serde_json::to_value(&restored).unwrap();
    for key in [
        "lease_owner",
        "lease_epoch",
        "fencing_token",
        "execution_grant",
    ] {
        assert!(value.get(key).is_none());
        assert!(value["work_item"].get(key).is_none());
        assert!(value["admission"].get(key).is_none());
    }
    drop(shard);
    std::fs::remove_file(path).unwrap();
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.1
#[test]
fn run_admission_recovery_checks_complete_owner() {
    let temp = open("run-recovery-owner");
    let id = admit(&temp.shard);
    for (tenant, run, actor) in [
        ("tenant", "run", "foreign"),
        ("other", "run", "owner"),
        ("tenant", "missing", "owner"),
        ("tenant", "run", ""),
    ] {
        assert!(read(&temp.shard, tenant, run, actor).unwrap().is_none());
    }
    assert!(read(&temp.shard, "tenant", "", "owner").is_err());
    assert!(read(&temp.shard, "tenant", &"x".repeat(513), "owner").is_err());
    for key in ["graph", "tenant", "run_id", "work_item_id", "principal"] {
        change(&temp.shard, &id, key, |row| {
            let mut binding = serde_json::json!({"graph":GRAPH, "tenant":"tenant", "run_id":"run",
                "work_item_id":id, "principal":"owner"});
            binding[key] = "wrong".into();
            row.insert("run_owner_binding".into(), binding);
        });
        assert!(read(&temp.shard, "tenant", "run", "owner")
            .unwrap()
            .is_none());
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.1
#[test]
fn run_admission_recovery_refuses_missing_evidence() {
    let temp = open("run-recovery-missing");
    let id = admit(&temp.shard);
    change(&temp.shard, &id, "legacy", |row| {
        row.remove(ADMISSION_REQUEST);
    });
    assert!(read(&temp.shard, "tenant", "run", "owner")
        .unwrap_err()
        .contains("RUN_ADMISSION_UNAVAILABLE"));
    assert!(read(&temp.shard, "tenant", "run", "foreign")
        .unwrap()
        .is_none());
    for (i, value) in [serde_json::json!({}), serde_json::json!(null), {
        let mut original = request();
        original.run_id = Some("wrong".into());
        serde_json::to_value(original).unwrap()
    }]
    .into_iter()
    .enumerate()
    {
        change(&temp.shard, &id, &format!("malformed-{i}"), |row| {
            row.insert(ADMISSION_REQUEST.into(), value);
        });
        assert!(read(&temp.shard, "tenant", "run", "owner")
            .unwrap_err()
            .contains("RUN_ADMISSION_UNAVAILABLE"));
    }
}

// Exercise the real native backend and handler, then the MessagePack wire codec.
// spec: MEDULLA-DURABLE-KERNEL-R028.4.1
#[cfg(feature = "server")]
#[tokio::test]
async fn run_admission_unavailable_is_a_declared_wire_refusal() {
    use medulla_handler_work_items::work_item_read::answer;
    use medulla_handler_work_items::work_item_read::WorkItemRead;
    use medulla_persistence::redb_backend::RedbBackend;
    use medulla_result_types::epistemic_operations::WorkItemSubmitter;
    use medulla_server_api::api::persistence::PersistenceBackend;
    use medulla_work_types_orchestration::work_item_read::WorkItemReader;
    use std::sync::Arc;
    // The owner of the run, without a right on the items of others.
    let reader = WorkItemReader {
        submitter: WorkItemSubmitter {
            principal: "owner".into(),
            tenant: "tenant".into(),
        },
        all_items: false,
    };
    // The rows below are written unsealed (`DurableCrypto::none()`), so the backend opens them
    // under an explicit unencrypted posture: no process-environment key is read or changed.
    let crypto = medulla_kernel::crypto::AtRestConfig::unencrypted();
    for (tag, evidence) in [("legacy", None), ("malformed", Some(serde_json::json!({})))] {
        let dir = medulla_store::redb_store::temp_path("medulla-run-wire-refusal", tag);
        std::fs::create_dir_all(&dir).unwrap();
        let shard = Shard::open(&dir.join("graph-0.redb")).unwrap();
        let id = admit(&shard);
        change(&shard, &id, "old-evidence", |row| {
            row["run_owner_binding"]["principal"] =
                medulla_server_batch_compile::batch_compile::digest::principal_fingerprint("owner")
                    .unwrap()
                    .into();
            row.remove(ADMISSION_REQUEST);
            if let Some(evidence) = evidence {
                row.insert(ADMISSION_REQUEST.into(), evidence);
            }
        });
        drop(shard);
        let backend = Arc::new(
            RedbBackend::open_with_crypto(dir.to_string_lossy().into_owned(), 8192, &crypto)
                .unwrap(),
        );
        let persistence: Option<Arc<dyn PersistenceBackend>> = Some(backend.clone());
        let response = answer(
            77,
            GRAPH,
            &reader,
            &persistence,
            WorkItemRead::RunAdmission {
                tenant: "tenant".into(),
                run_id: "run".into(),
                actor: "owner".into(),
            },
        )
        .await;
        let wire = rmp_serde::to_vec_named(&response).unwrap();
        let decoded: medulla_protocol_contracts::support_04::Response =
            rmp_serde::from_slice(&wire).unwrap();
        assert_eq!(decoded.error.as_deref(), Some("RUN_ADMISSION_UNAVAILABLE"));
        assert_eq!(
            decoded.error_detail.as_deref(),
            Some("immutable original submission is unavailable")
        );
        assert!(decoded.result.is_none());
        drop(persistence);
        backend.shutdown();
        drop(backend);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R028.6
#[test]
fn ordinary_completion_requires_original_run_owner() {
    let temp = open("completion-owner");
    let id = admit(&temp.shard);
    let (_, row) = medulla_work_item_records::redb_store::work_item::read::snapshot_row(
        &temp.shard,
        GRAPH,
        &id,
        DurableCrypto::none(),
    )
    .unwrap();
    let row = row.unwrap();
    assert!(validate_completion_owner(&row, GRAPH, "tenant", "run", &id).is_ok());
    for (graph, tenant, run, item) in [
        ("foreign", "tenant", "run", id.as_str()),
        (GRAPH, "foreign", "run", id.as_str()),
        (GRAPH, "tenant", "foreign", id.as_str()),
        (GRAPH, "tenant", "run", "foreign"),
    ] {
        assert!(validate_completion_owner(&row, graph, tenant, run, item).is_err());
    }
    assert!(read(&temp.shard, "tenant", "run", "foreign")
        .unwrap()
        .is_none());
    let mut changed = row.clone();
    changed.remove(ADMISSION_REQUEST);
    assert!(validate_completion_owner(&changed, GRAPH, "tenant", "run", &id).is_err());
}

// spec: MEDULLA-DURABLE-KERNEL-R028.6
#[test]
fn ordinary_completion_binding_corruption_is_not_legacy_unavailability() {
    let temp = open("completion-corrupt");
    let id = admit(&temp.shard);
    assert!(read(&temp.shard, "tenant", "run", "owner")
        .unwrap()
        .unwrap()
        .run_completion
        .is_none());
    change(&temp.shard, &id, "corrupt", |row| {
        row.insert(
            medulla_work_types_orchestration::run_completion::RUN_COMPLETION_BATCH.into(),
            "missing".into(),
        );
    });
    assert!(read(&temp.shard, "tenant", "run", "owner")
        .unwrap_err()
        .contains("incomplete"));
    assert!(read(&temp.shard, "tenant", "run", "foreign")
        .unwrap()
        .is_none());
}

// spec: MEDULLA-DURABLE-KERNEL-R028.6
// Reads committed batches through the transaction crate, which the `redb` feature brings in.
#[cfg(feature = "redb")]
#[test]
fn ordinary_completion_projection_requires_exact_committed_payload() {
    use medulla_work_types_orchestration::run_completion::*;
    use sha2::{Digest, Sha256};
    let temp = open("completion-project");
    let id = admit(&temp.shard);
    let handle = temp.shard.graph(GRAPH).unwrap();
    let snapshot = temp.shard.read(&handle).unwrap();
    let mut receipt = medulla_transaction::read_batches(&snapshot)
        .unwrap()
        .remove(0);
    let payload = RunCompletionPayload {
        completion: RunCompletionInput {
            schema_version: 1,
            run_id: "run".into(),
            usage: Some(RunUsage::default()),
            timings: Vec::new(),
        },
        tenant: "tenant".into(),
        work_item_id: id.clone(),
        batch_id: receipt.batch.batch_id.clone(),
        outcome: "failed".into(),
        result_ref: None,
        error_ref: Some("error".into()),
    };
    let intent = medulla_mutation_types::mutation_scope::MutationOutboxIntent {
        topic: RUN_COMPLETION_TOPIC.into(),
        key: receipt.batch.batch_id.clone(),
        payload: rmp_serde::to_vec_named(&payload).unwrap(),
        headers: Default::default(),
    };
    let digest = hex::encode(Sha256::digest(&intent.payload));
    receipt.batch.outbox = vec![intent.clone()].into();
    let event = medulla_mutation_types::mutation_scope::MutationOutboxRecord {
        schema_version: 1,
        batch_id: receipt.batch.batch_id.clone(),
        ordinal: 0,
        identity: receipt.identity.clone(),
        committed_version: receipt.committed_version,
        commit_sequence: Some(receipt.committed_version.target().unwrap_or(1)),
        intent,
        created_at_ms: receipt.committed_at_ms,
    };
    let project =
        |tenant: &str,
         run: &str,
         status: &str,
         digest: &str,
         event: &medulla_mutation_types::mutation_scope::MutationOutboxRecord| {
            project_completion(
                snapshot.scope(),
                tenant,
                run,
                &id,
                status,
                &receipt.batch.batch_id,
                digest,
                &receipt,
                std::slice::from_ref(event),
            )
        };
    assert_eq!(
        project("tenant", "run", "failed", &digest, &event)
            .unwrap()
            .payload,
        payload
    );
    assert!(project("foreign", "run", "failed", &digest, &event).is_err());
    assert!(project("tenant", "foreign", "failed", &digest, &event).is_err());
    assert!(project("tenant", "run", "succeeded", &digest, &event).is_err());
    assert!(project("tenant", "run", "failed", "forged", &event).is_err());
    let mut corrupt = event.clone();
    corrupt.ordinal = 1;
    assert!(project("tenant", "run", "failed", &digest, &corrupt).is_err());
    corrupt = event.clone();
    corrupt.commit_sequence = None;
    assert!(project("tenant", "run", "failed", &digest, &corrupt).is_err());
}

// spec: MEDULLA-DURABLE-KERNEL-R028.6
// Row-authority regression; this does not qualify ledger/outbox integration.
#[test]
fn ordinary_completion_native_fence_and_terminal_noop_preserve_binding() {
    use medulla_result_types::{
        epistemic_operations::ClaimWorkItemRequest,
        epistemic_operations::ClaimWorkItemRequestSchemaVersion,
        epistemic_operations::ClaimWorkItemResult,
    };
    use medulla_work_types_orchestration::run_completion::*;

    let path = medulla_store::redb_store::temp_path("medulla-completion", "native-fence");
    let shard = Shard::open(&path).unwrap();
    let id = admit(&shard);
    let claim = Method::ClaimWorkItem {
        request: ClaimWorkItemRequest {
            schema_version: ClaimWorkItemRequestSchemaVersion::V1,
            tenant_ref: "tenant".into(),
            work_item_id: Some(id.clone()),
            queue_ref: None,
            resource_class: None,
            fairness_group: None,
            worker_ref: "worker".into(),
            now_ms: 2000,
            lease_ms: 60000,
            expected_submitter: None,
            max_tenant_in_flight: 64,
        },
    };
    let hold: ClaimWorkItemResult = match apply(&shard, "claim", claim, 2000).unwrap() {
        medulla_protocol_contracts::support_04::ResultPayload::Raw(bytes) => {
            decode_durable(&bytes).unwrap()
        }
        other => panic!("unexpected claim {other:?}"),
    };
    assert!(hold.claimed);
    let commit = |fence, result_ref| {
        completion_method(
            &id,
            hold.lease_epoch.unwrap(),
            fence,
            "failed",
            result_ref,
            None,
        )
    };

    let row = |shard: &Shard| {
        medulla_work_item_records::redb_store::work_item::read::snapshot_row(
            shard,
            GRAPH,
            &id,
            DurableCrypto::none(),
        )
        .unwrap()
        .1
        .unwrap()
    };
    let before = row(&shard);
    for tag in ["wrong-worker", "wrong-epoch", "expired"] {
        let mut method = commit(hold.fencing_token.unwrap(), None);
        if let Method::CommitWorkItemResult {
            worker_id,
            lease_epoch,
            ..
        } = &mut method
        {
            if tag == "wrong-worker" {
                *worker_id = "intruder".into();
            }
            if tag == "wrong-epoch" {
                *lease_epoch += 1;
            }
        }
        let response = apply(
            &shard,
            tag,
            method,
            if tag == "expired" { 62_001 } else { 3000 },
        )
        .unwrap();
        let medulla_protocol_contracts::support_04::ResultPayload::Json(refusal) = response else {
            panic!("expected a typed commit refusal");
        };
        assert_eq!(refusal["outcome"], "fenced", "{tag} must be fenced");
        assert_eq!(row(&shard), before, "{tag} must not alter terminal binding");
    }
    apply(
        &shard,
        "stale",
        commit(hold.fencing_token.unwrap() + 1, None),
        3000,
    )
    .unwrap();
    assert_eq!(row(&shard), before);
    assert!(apply(
        &shard,
        "bad-answer",
        commit(hold.fencing_token.unwrap(), Some("answer".into())),
        3000
    )
    .is_err());
    assert_eq!(row(&shard), before);
    apply(
        &shard,
        "finish",
        commit(hold.fencing_token.unwrap(), None),
        4000,
    )
    .unwrap();
    let finished = row(&shard);
    assert_eq!(finished["status"], "failed");
    // Backdated caller time cannot choose the durable terminal timestamp.
    assert_eq!(finished["completed_at"], serde_json::json!(4.0));
    assert!(finished["result_ref"].is_null());
    assert_eq!(finished[RUN_COMPLETION_BATCH], "finish");
    assert!(finished[RUN_COMPLETION_DIGEST].as_str().unwrap().len() == 64);
    apply(
        &shard,
        "duplicate",
        commit(hold.fencing_token.unwrap(), None),
        3000,
    )
    .unwrap();
    assert_eq!(row(&shard), finished);
    drop(shard);
    let shard = Shard::open(&path).unwrap();
    assert_eq!(row(&shard), finished);
    drop(shard);
    std::fs::remove_file(path).unwrap();
}

// spec: MEDULLA-DURABLE-KERNEL-R028.6, MEDULLA-DURABLE-KERNEL-R028.4.1
// Exercise the production compiler and atomic ledger, not the row-only helper.
#[cfg(feature = "server")]
#[test]
fn ordinary_completion_native_ledger_outbox_restart_atomicity() {
    use medulla_mutation_types::mutation_scope::MutationSurface;
    use medulla_protocol_types::mutation_batch::MutationBatch;
    use medulla_result_types::epistemic_operations::{ClaimWorkItemRequest, ClaimWorkItemResult};
    use medulla_server_batch_compile::batch_compile::compile::compile_methods;
    use medulla_server_batch_compile::batch_compile::compile::CompileBatch;
    use medulla_server_batch_compile::batch_compile::digest::principal_fingerprint;
    use medulla_work_types_orchestration::run_completion::*;
    let compile = |shard: &Shard, tag: &str, method: Method, now| {
        compile_methods(
            CompileBatch {
                status_writer: medulla_types::edit_machine::StatusWriter::Caller,
                batch_id: tag,
                request_id: now,
                attempt_nonce: None,
                principal: Some("owner"),
                tenant: "tenant",
                graph: GRAPH,
                placement_epoch: 0,
                idempotency_key: tag,
                expected_graph_version: Some(
                    medulla_store::redb_store::store_read::read_mutation_graph_version(
                        shard, GRAPH,
                    )
                    .unwrap(),
                ),
                fencing_token: None,
                created_at_ms: now,
                default_surface: MutationSurface::Job,
                authoritative_state: None,
            },
            vec![method],
        )
        .unwrap()
    };
    let commit = |shard: &Shard, batch: &MutationBatch| {
        medulla_store_apply::redb_store::store_mutation::commit_mutation_batch(
            shard,
            medulla_store_apply::redb_store::store_mutation::CompactCommitInput {
                graph_fname: GRAPH,
                batch,
                result_msgpack: None,
                committed_at_ms: batch.created_at_ms,
                write_count: None,
                pre_bound: false,
            },
            DurableCrypto::none(),
            &mut medulla_store::redb_store::AuditTailCache::new(),
        )
        .unwrap()
    };
    let decode_result = |bytes: &[u8]| -> serde_json::Value {
        match rmp_serde::from_slice::<medulla_protocol_contracts::support_04::ResultPayload>(bytes)
            .unwrap()
        {
            medulla_protocol_contracts::support_04::ResultPayload::Raw(bytes) => {
                rmp_serde::from_slice(&bytes).unwrap()
            }
            medulla_protocol_contracts::support_04::ResultPayload::Json(value) => value,
            other => panic!("unexpected native result {other:?}"),
        }
    };
    let events = |shard: &Shard| {
        let handle = shard.graph(GRAPH).unwrap();
        let snapshot = shard.read(&handle).unwrap();
        medulla_transaction::read_batches(&snapshot)
            .unwrap()
            .iter()
            .flat_map(|b| medulla_transaction::read_outbox(&snapshot, &b.batch.batch_id).unwrap())
            .filter(|e| e.intent.topic == RUN_COMPLETION_TOPIC)
            .collect::<Vec<_>>()
    };
    let counters = |shard: &Shard| {
        let handle = shard.graph(GRAPH).unwrap();
        let snapshot = shard.read(&handle).unwrap();
        let table = snapshot
            .scoped_owner_table(medulla_lane_store::redb_store::development_lane::COUNTERS)
            .unwrap();
        table
            .range_inclusive((GRAPH, ""), (GRAPH, "\u{10ffff}"))
            .unwrap()
            .map(|entry| {
                let (key, value) = entry.unwrap();
                let (graph, counter) = key.value();
                (
                    graph.to_string(),
                    counter.to_string(),
                    value.value().to_vec(),
                )
            })
            .collect::<Vec<_>>()
    };
    let row = |shard: &Shard, id: &str| {
        medulla_work_item_records::redb_store::work_item::read::snapshot_row(
            shard,
            GRAPH,
            id,
            DurableCrypto::none(),
        )
        .unwrap()
        .1
        .unwrap()
    };
    for (tag, outcome, usage) in [
        (
            "measured",
            "failed",
            RunUsage {
                requests: Some(1),
                total_tokens: Some(5),
                ..Default::default()
            },
        ),
        (
            "zero",
            "succeeded",
            RunUsage {
                requests: Some(0),
                ..Default::default()
            },
        ),
        ("unknown", "failed", RunUsage::default()),
        ("cancelled", "cancelled", RunUsage::default()),
        (
            "success",
            "succeeded",
            RunUsage {
                requests: Some(5),
                input_tokens: Some(15),
                output_tokens: Some(10),
                total_tokens: Some(25),
                ..Default::default()
            },
        ),
    ] {
        let path = medulla_store::redb_store::temp_path("medulla-completion-ledger", tag);
        let shard = Shard::open(&path).unwrap();
        let mut original = request();
        original
            .metadata
            .insert("a2a_context_id".into(), "context".into());
        let submitted = compile(
            &shard,
            "submit",
            Method::SubmitWorkItem {
                request: Box::new(original),
            },
            1000,
        );
        commit(&shard, &submitted);
        let owner = principal_fingerprint("owner").unwrap();
        let id = read(&shard, "tenant", "run", &owner)
            .unwrap()
            .unwrap()
            .work_item
            .work_item_id;
        let claim: ClaimWorkItemRequest = serde_json::from_value(serde_json::json!({
            "schema_version":"1", "tenant_ref":"tenant", "work_item_id":id,
            "queue_ref":null, "resource_class":null, "fairness_group":null,
            "worker_ref":"worker", "now_ms":2000, "lease_ms":60000, "max_tenant_in_flight":64
        }))
        .unwrap();
        let claimed = commit(
            &shard,
            &compile(
                &shard,
                "claim",
                Method::ClaimWorkItem { request: claim },
                2000,
            ),
        );
        let hold: ClaimWorkItemResult = serde_json::from_value(decode_result(
            claimed.record.result_msgpack.as_ref().unwrap(),
        ))
        .unwrap();
        assert!(hold.claimed);
        let finish = |fence| {
            completion_method(
                &id,
                hold.lease_epoch.unwrap(),
                fence,
                outcome,
                (outcome == "succeeded").then(|| "answer:verified".into()),
                Some(usage.clone()),
            )
        };

        let before = row(&shard, &id);
        let counters_before = counters(&shard);
        let stale = commit(
            &shard,
            &compile(
                &shard,
                "stale",
                finish(hold.fencing_token.unwrap() + 1),
                3000,
            ),
        );
        let refusal: serde_json::Value =
            decode_result(stale.record.result_msgpack.as_ref().unwrap());
        assert_eq!(refusal["outcome"], "fenced");
        assert_eq!(row(&shard, &id), before);
        assert!(events(&shard).is_empty());
        assert_eq!(counters(&shard), counters_before);
        let batch = compile(&shard, "finish", finish(hold.fencing_token.unwrap()), 3000);
        // Failure after row staging must roll back row, receipt and outbox together.
        let failed = medulla_store_apply::redb_store::store_mutation::commit_mutation_batch_inner(
            &shard,
            medulla_store_apply::redb_store::store_mutation::BatchCommitInput::compact(GRAPH, &batch, None, 3000)
                .with_crashpoint(Some(
                    medulla_store_apply::redb_store::store_mutation::MutationBatchCrashpoint::AfterRowsBeforeMetadata,
                )),
            DurableCrypto::none(),
            &mut medulla_store::redb_store::AuditTailCache::new(),
        );
        assert!(failed.is_err());
        assert_eq!(row(&shard, &id), before);
        assert_eq!(counters(&shard), counters_before);
        assert!(events(&shard).is_empty());
        assert!(
            medulla_store::redb_store::read_mutation_batch_for_graph(&shard, GRAPH, "finish")
                .unwrap()
                .is_none()
        );
        let accepted = commit(&shard, &batch);
        assert!(!accepted.replayed);
        let summary = assert_session_measurements(&shard, &owner, &usage);
        let finished = row(&shard, &id);
        let counters_finished = counters(&shard);
        assert_eq!(finished["status"], outcome);
        assert_eq!(
            finished["result_ref"].as_str(),
            (outcome == "succeeded").then_some("answer:verified")
        );
        let evidence = events(&shard);
        assert_eq!(evidence.len(), 1);
        // A transport retry retains the idempotency key but mints a fresh
        // attempt nonce; replaying a consumed nonce is intentionally refused.
        let replay = compile(&shard, "finish", finish(hold.fencing_token.unwrap()), 3000);
        assert!(commit(&shard, &replay).replayed);
        assert_eq!(events(&shard), evidence);
        assert_eq!(row(&shard, &id), finished);
        assert_eq!(counters(&shard), counters_finished);
        // A fresh command against an already terminal row is also event-free.
        let noop = commit(
            &shard,
            &compile(
                &shard,
                "duplicate",
                finish(hold.fencing_token.unwrap()),
                4000,
            ),
        );
        let result: serde_json::Value = decode_result(noop.record.result_msgpack.as_ref().unwrap());
        assert_eq!(result["outcome"], "noop");
        assert_eq!(events(&shard), evidence);
        assert_eq!(row(&shard, &id), finished);
        assert_eq!(counters(&shard), counters_finished);
        assert_eq!(assert_session_measurements(&shard, &owner, &usage), summary);
        // Mutable annotations cannot move historical usage to another context.
        change(&shard, &id, "metadata", |row| {
            row.insert(
                "metadata".into(),
                serde_json::json!({"a2a_context_id":"foreign"}),
            );
        });
        assert_eq!(assert_session_measurements(&shard, &owner, &usage), summary);
        drop(shard);
        let shard = Shard::open(&path).unwrap();
        assert_eq!(assert_session_measurements(&shard, &owner, &usage), summary);
        let restored = read(&shard, "tenant", "run", &owner).unwrap().unwrap();
        let receipt = restored.run_completion.unwrap();
        assert_eq!(receipt.payload.completion.usage, Some(usage.clone()));
        assert_eq!(receipt.payload.outcome, outcome);
        assert_eq!(
            receipt.payload.result_ref.as_deref(),
            (outcome == "succeeded").then_some("answer:verified")
        );
        assert_eq!(receipt.payload.batch_id, "finish");
        assert_eq!(events(&shard), evidence);
        if tag == "unknown" {
            assert_eq!(serde_json::to_value(usage).unwrap(), serde_json::json!({}));
        }
        assert!(read(&shard, "tenant", "run", "intruder").unwrap().is_none());
        drop(shard);
        std::fs::remove_file(path).unwrap();
    }
}

/// Construct the same owner-bound completion for row and atomic-ledger tests.
fn completion_method(
    id: &str,
    lease_epoch: u64,
    fencing_token: u64,
    outcome: &str,
    result_ref: Option<String>,
    usage: Option<medulla_work_types_orchestration::run_completion::RunUsage>,
) -> Method {
    Method::CommitWorkItemResult {
        tenant: "tenant".into(),
        work_item_id: id.into(),
        worker_id: "worker".into(),
        lease_epoch,
        fencing_token,
        idempotency_key: "finish".into(),
        outcome: outcome.into(),
        result_ref,
        error_ref: Some("error".into()),
        retryable: false,
        now_ms: 3000,
        outcome_extension: None,
        run_completion: Some(Box::new(
            medulla_work_types_orchestration::run_completion::RunCompletionInput {
                schema_version: 1,
                run_id: "run".into(),
                usage,
                timings: Vec::new(),
            },
        )),
    }
}

fn session_summary(
    shard: &Shard,
    tenant: &str,
    actor: &str,
    context: &str,
) -> Result<medulla_work_types::run_usage::SessionUsage, String> {
    medulla_work_store::redb_store::work_item::read_session_usage(
        shard,
        GRAPH,
        tenant,
        context,
        actor,
        DurableCrypto::none(),
    )
}

#[cfg(feature = "server")]
fn assert_session_measurements(
    shard: &Shard,
    owner: &str,
    usage: &medulla_work_types_orchestration::run_completion::RunUsage,
) -> medulla_work_types::run_usage::SessionUsage {
    let result = session_summary(shard, "tenant", owner, "context").unwrap();
    let expected: std::collections::BTreeMap<String, u64> =
        serde_json::from_value(serde_json::to_value(usage).unwrap()).unwrap();
    assert_eq!(result.counts, expected);
    assert_eq!(result.expected_runs, 1);
    assert_eq!(result.recorded_runs, usize::from(!expected.is_empty()));
    assert_eq!(result.missing_runs, usize::from(expected.is_empty()));
    assert!(result.inventory_complete);
    assert!(result.count_coverage.values().all(|n| *n == 1));
    for (tenant, actor, context) in [
        ("tenant", "intruder", "context"),
        ("foreign", owner, "context"),
        ("tenant", owner, "foreign"),
    ] {
        let hidden = session_summary(shard, tenant, actor, context).unwrap();
        assert_eq!(hidden.expected_runs, 0);
        assert!(hidden.counts.is_empty());
    }
    result
}

// spec: MEDULLA-DECISION-ENGINE-R801.8
#[test]
fn session_inventory_uses_original_context_and_marks_missing_admission_partial() {
    let temp = open("session-inventory");
    let mut original = request();
    original
        .metadata
        .insert("a2a_context_id".into(), "context".into());
    let id = admit_request(&temp.shard, &original);
    assert_eq!(
        session_summary(&temp.shard, "tenant", "owner", "context")
            .unwrap()
            .expected_runs,
        0
    );
    change(&temp.shard, &id, "terminal", |row| {
        row.insert("status".into(), "failed".into());
        row.insert(
            "metadata".into(),
            serde_json::json!({"a2a_context_id":"foreign"}),
        );
    });
    let missing = session_summary(&temp.shard, "tenant", "owner", "context").unwrap();
    assert_eq!(missing.expected_runs, 1);
    assert_eq!(missing.missing_runs, 1);
    assert!(missing.counts.is_empty());
    assert!(missing.inventory_complete);
    assert_eq!(
        session_summary(&temp.shard, "tenant", "owner", "foreign")
            .unwrap()
            .expected_runs,
        0
    );
    change(&temp.shard, &id, "corrupt-completion", |row| {
        row.insert(
            medulla_work_types_orchestration::run_completion::RUN_COMPLETION_BATCH.into(),
            "absent".into(),
        );
        row.insert(
            medulla_work_types_orchestration::run_completion::RUN_COMPLETION_DIGEST.into(),
            "forged".into(),
        );
    });
    assert!(session_summary(&temp.shard, "tenant", "owner", "context").is_err());
    change(&temp.shard, &id, "unavailable", |row| {
        row.remove(ADMISSION_REQUEST);
    });
    let unavailable = session_summary(&temp.shard, "tenant", "owner", "context").unwrap();
    assert!(!unavailable.inventory_complete);
    assert_eq!(unavailable.expected_runs, 0);
}

/// Store `count` finished runs of `principal` in the session `context`, each a copy of the
/// admitted run `id` under its own name.
fn finished_runs(shard: &Shard, id: &str, principal: &str, count: usize) {
    with_node_rows(shard, principal, |nodes, transitions| {
        let bytes = nodes.get((GRAPH, id))?.unwrap();
        let admitted: Row = decode_durable(bytes.value())?;
        drop(bytes);
        for n in 0..count {
            let run = format!("{principal}-{n:05}");
            let own = work_item_id(GRAPH, "tenant", &run)?;
            let mut row = admitted.clone();
            row.insert("status".into(), "failed".into());
            row["run_owner_binding"]["run_id"] = run.clone().into();
            row["run_owner_binding"]["work_item_id"] = own.clone().into();
            row["run_owner_binding"]["principal"] = principal.into();
            row[ADMISSION_REQUEST]["run_id"] = run.into();
            write_work_item_props(
                nodes,
                transitions,
                GRAPH,
                &own,
                &mut row,
                DurableCrypto::none(),
            )?;
        }
        Ok(())
    });
}

// spec: MEDULLA-IDENTITY-R763.7
#[test]
fn session_usage_is_bounded_by_the_own_runs_and_says_when_it_is_partial() {
    let max = medulla_work_types::run_usage::MAX_SESSION_USAGE_RUNS;
    let temp = open("session-bound");
    let mut admitted = request();
    admitted
        .metadata
        .insert("a2a_context_id".into(), "context".into());
    let id = admit_request(&temp.shard, &admitted);
    with_node_rows(&temp.shard, "inventory", |nodes, transitions| {
        for n in 0..=max {
            let id = format!("unrelated:{n:05}");
            let mut row = serde_json::json!({"node_type":"Other","tenant":"tenant"})
                .as_object()
                .unwrap()
                .clone();
            write_work_item_props(
                nodes,
                transitions,
                GRAPH,
                &id,
                &mut row,
                DurableCrypto::none(),
            )?;
        }
        Ok(())
    });
    finished_runs(&temp.shard, &id, "colleague", max + 1);
    finished_runs(&temp.shard, &id, "person", 2);
    let runs_of = |who: &str| session_summary(&temp.shard, "tenant", who, "context").unwrap();

    // Neither the other rows of the graph nor the runs of a colleague take the place of the own.
    let own = runs_of("person");
    assert_eq!((own.expected_runs, own.inventory_complete), (2, true));
    // Whoever has more finished runs than one answer covers is told that it is partial.
    let most = runs_of("colleague");
    assert_eq!((most.expected_runs, most.inventory_complete), (max, false));
    let nobody = runs_of("stranger");
    assert_eq!((nobody.expected_runs, nobody.inventory_complete), (0, true));
}
