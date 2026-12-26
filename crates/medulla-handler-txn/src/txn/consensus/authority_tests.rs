//! Parent-only phases must authenticate the durable tenant even without a plan.

use super::*;
use medulla_persistence::redb_backend::RedbBackend;
use medulla_server_api::api::persistence::PersistenceBackend;

fn carrier(tenant: &str) -> CarrierAuthority {
    CarrierAuthority::from_verified(&VerifiedRequestContext::verified_for_test_in_tenant(
        "same-principal",
        tenant,
    ))
    .unwrap()
}

fn phase_authority(
    carrier: &CarrierAuthority,
) -> medulla_server_request_identity::raft_authority::RaftMutationContext {
    medulla_server_request_identity::raft_authority::RaftMutationContext::from_verified_request(
        "phase-authority".into(),
        1,
        None,
        carrier.tenant_scope(),
        carrier.actor_scope().to_string(),
        false,
        medulla_server_request_identity::raft_authority::RaftMutationTiming {
            placement_epoch: 0,
            fencing_token: None,
            created_at_ms: 1,
        },
    )
    .unwrap()
}

async fn check_parent_only_phases(
    state: &Arc<RwLock<ServerState>>,
    redb: &RedbBackend,
    parent_id: &str,
    owner: &medulla_server_request_identity::raft_authority::RaftMutationContext,
    foreign: &medulla_server_request_identity::raft_authority::RaftMutationContext,
) {
    assert!(redb.xshard_prepare_get(parent_id, 7).unwrap().is_none());
    let denied = apply_consensus_participant_abort(state, foreign, parent_id, 7)
        .await
        .unwrap_err();
    assert!(denied.contains("tenant scope"), "{denied}");
    let denied = apply_consensus_transaction_decision(state, parent_id, foreign, false)
        .await
        .unwrap_err();
    assert!(denied.contains("tenant scope"), "{denied}");
    assert!(redb.xshard_decision_get(parent_id).unwrap().is_none());
    assert!(
        apply_consensus_participant_abort(state, owner, parent_id, 7)
            .await
            .unwrap()
    );
    assert!(
        !apply_consensus_transaction_decision(state, parent_id, owner, false)
            .await
            .unwrap()
    );
    let denied = apply_consensus_transaction_finalize(state, parent_id, foreign, false)
        .await
        .unwrap_err();
    assert!(denied.contains("tenant scope"), "{denied}");
    assert_eq!(redb.xshard_decision_get(parent_id).unwrap(), Some(false));
    assert!(
        !apply_consensus_transaction_finalize(state, parent_id, owner, false)
            .await
            .unwrap()
    );
    assert!(medulla_transaction::read_private_payload(
        &redb.admin_mutations_read().unwrap(),
        parent_id
    )
    .unwrap()
    .is_none());
    // The tenant check still works after terminalization erases the private plan.
    assert!(
        apply_consensus_participant_abort(state, foreign, parent_id, 7)
            .await
            .unwrap_err()
            .contains("tenant scope")
    );
    assert!(
        apply_consensus_transaction_decision(state, parent_id, foreign, false)
            .await
            .unwrap_err()
            .contains("tenant scope")
    );
    assert!(
        apply_consensus_transaction_finalize(state, parent_id, foreign, false)
            .await
            .unwrap_err()
            .contains("tenant scope")
    );
    assert!(
        apply_consensus_participant_abort(state, owner, parent_id, 7)
            .await
            .unwrap()
    );
    assert!(
        !apply_consensus_transaction_decision(state, parent_id, owner, false)
            .await
            .unwrap()
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R896
#[tokio::test]
async fn parent_only_phases_reject_foreign_tenant_with_same_principal() {
    let crypto = medulla_kernel::crypto::AtRestConfig::unencrypted()
        .with_txn_recovery_key(b"parent-tenant-test-key");
    let directory = std::env::temp_dir().join(format!(
        "medulla-parent-tenant-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let backend = Arc::new(
        RedbBackend::open_with_shards_and_crypto(
            directory.to_string_lossy().into_owned(),
            64,
            1,
            &crypto,
        )
        .unwrap(),
    );
    let mut server = medulla_server::seams_install::new_state_for_test(
        "parent-tenant-test",
        ServerState::test_isolation("same-principal"),
    );
    server.persistence = Some(backend.clone());
    server
        .registry
        .create_graph(
            "delegated-graph",
            medulla_protocol_contracts::support_04::GraphType::Global,
            None,
        )
        .unwrap();
    let state = Arc::new(RwLock::new(server));
    let owner = carrier("tenant-a");
    let foreign = carrier("tenant-b");
    assert_eq!(owner.actor_scope(), foreign.actor_scope());
    for key in [None, Some("stable-key")] {
        let mut txn = GraphTxnState::new(
            &medulla_graph_core::graph::GraphCore::new(),
            NewTxnArgs {
                graph: "graph".into(),
                tenant_scope: owner.tenant_scope().into(),
                begin_version: 0,
                isolation: medulla_server_api::txn::IsolationLevel::Snapshot,
                predicate: None,
                agent: owner.owner_scope().into(),
                now_ms: 1,
            },
        );
        txn.write_set.push(Method::RemoveNode {
            node_id: "delayed-node".into(),
        });
        let (receipt, replayed) = begin_txn_receipt(
            Some(backend.clone()),
            1,
            Some(owner.actor_scope()),
            "txn-parent",
            &txn,
            key,
            None,
        )
        .unwrap();
        assert!(replayed.is_none());
        let parent_id = receipt_coordinator_id(&receipt);
        drop(receipt);
        check_parent_only_phases(
            &state,
            &backend,
            &parent_id,
            &phase_authority(&owner),
            &phase_authority(&foreign),
        )
        .await;
        check_delayed_abort_phases(&state, &backend, &parent_id, &txn, &phase_authority(&owner))
            .await;
        check_terminal_success_replay(&state, &backend, &txn, &owner, key).await;
    }
    check_delegated_recovery(&state, &backend).await;
    check_plan_without_staged_writes(&state, &backend).await;
    backend.shutdown();
    state.write().await.persistence = None;
    drop(state);
    drop(backend);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn parent_tenant_binding_rejects_foreign_and_forged_routing_ids() {
    let parent = commit_receipt_id("txn", Some("key"), Some("tenant-a"));
    validate_transaction_receipt_tenant(&parent, "tenant-a").unwrap();
    assert!(validate_transaction_receipt_tenant(&parent, "tenant-b").is_err());
    assert!(validate_transaction_receipt_tenant(&format!("{parent}:changed"), "tenant-a").is_err());
    assert!(
        validate_transaction_receipt_tenant(&transaction_receipt_id("txn"), "tenant-a").is_err()
    );
}

#[test]
fn malformed_operation_ids_fail_even_with_a_matching_tenant_hash() {
    for malformed in [
        "",
        "unrelated:abcd",
        "transaction-receipt:abcd",
        "transaction-receipt-tenant:",
    ] {
        let binding = medulla_server_batch_compile::batch_compile::digest::opaque_coordinator_key(
            "transaction-receipt-scope",
            "tenant-a",
            malformed,
        );
        assert!(
            validate_transaction_receipt_tenant(&format!("{binding}:{malformed}"), "tenant-a")
                .is_err()
        );
    }
}

fn participant_plan(parent_id: &str, txn: &GraphTxnState) -> (u64, Vec<u8>) {
    let participant_id = consensus_participant_id(parent_id, &txn.graph);
    let plan = ConsensusParticipantPlan {
        schema_version: CONSENSUS_TXN_SCHEMA_VERSION,
        coordinator_id: parent_id.into(),
        participant_id,
        graph_name: txn.graph.clone(),
        graph_type: medulla_protocol_contracts::support_04::GraphType::Global,
        group_id: 0,
        placement_epoch: 0,
        fencing_token: None,
        recovery_plan: txn.encode_recovery_plan().unwrap(),
        row_owner: None,
    };
    (participant_id, rmp_serde::to_vec_named(&plan).unwrap())
}

async fn delayed_phases(
    state: &Arc<RwLock<ServerState>>,
    parent: &str,
    txn: &GraphTxnState,
    authority: &medulla_server_request_identity::raft_authority::RaftMutationContext,
) -> [Result<bool, String>; 2] {
    let (participant_id, bytes) = participant_plan(parent, txn);
    [
        apply_consensus_participant_prepare(
            state,
            0,
            0,
            None,
            authority,
            ConsensusParticipantRef {
                coordinator_id: parent,
                participant_id,
                plan_bytes: &bytes,
            },
        )
        .await,
        apply_consensus_participant_commit(
            state,
            1,
            0,
            authority,
            ConsensusParticipantRef {
                coordinator_id: parent,
                participant_id,
                plan_bytes: &bytes,
            },
        )
        .await,
    ]
}

async fn check_delayed_abort_phases(
    state: &Arc<RwLock<ServerState>>,
    backend: &RedbBackend,
    parent: &str,
    txn: &GraphTxnState,
    authority: &medulla_server_request_identity::raft_authority::RaftMutationContext,
) {
    for result in delayed_phases(state, parent, txn, authority).await {
        assert!(result.unwrap_err().contains("terminal parent outcome"));
    }
    let (id, _) = participant_plan(parent, txn);
    assert!(backend.xshard_prepare_get(parent, id).unwrap().is_none());
    assert!(!state.read().await.consensus_fences.is_prepared(&txn.graph));
}

async fn store_committed_child(
    backend: &Arc<RedbBackend>,
    parent: &str,
    txn: &GraphTxnState,
    actor: &str,
) {
    let (id, _) = participant_plan(parent, txn);
    let child_id = consensus_participant_child_id(parent, id, &txn.graph);
    let core = Arc::new(medulla_graph_core::graph::GraphCore::new());
    let persistence: Arc<dyn PersistenceBackend> = backend.clone();
    let result = medulla_server_mutation::mutation_batch::commit_internal_graph_methods_with_nonce(
        medulla_server_mutation::mutation_batch::InternalGraphCommitRequest::new(
            Some(&persistence),
            &core,
            medulla_server_mutation::mutation_batch::CommitOrigin {
                request_id: 3,
                principal: Some(actor),
            },
            medulla_server_mutation::mutation_batch::CommitScope {
                tenant: &txn.tenant_scope,
                graph: &txn.graph,
            },
            &child_id,
            txn.write_set.clone(),
            &ResultPayload::Bool(true),
        ),
    )
    .await
    .unwrap();
    assert_eq!(result.record.committing_tenant().unwrap(), txn.tenant_scope);
    let foreign =
        medulla_server_mutation::mutation_batch::commit_internal_graph_methods_with_nonce(
            medulla_server_mutation::mutation_batch::InternalGraphCommitRequest::new(
                Some(&persistence),
                &core,
                medulla_server_mutation::mutation_batch::CommitOrigin {
                    request_id: 4,
                    principal: Some(actor),
                },
                medulla_server_mutation::mutation_batch::CommitScope {
                    tenant: "foreign-tenant",
                    graph: &txn.graph,
                },
                &child_id,
                txn.write_set.clone(),
                &ResultPayload::Bool(true),
            ),
        )
        .await
        .unwrap_err();
    assert!(foreign.contains("tenant scope"));
    let authority = phase_authority(&carrier("tenant-a"));
    let fname = medulla_kernel::persist::sanitize(&txn.graph);
    validate_committed_participant_record(&result.record, &child_id, &fname, &authority).unwrap();
    let mut foreign_authority = authority.clone();
    foreign_authority.tenant_scope = carrier("tenant-b").tenant_scope().into();
    assert!(validate_committed_participant_record(
        &result.record,
        &child_id,
        &fname,
        &foreign_authority
    )
    .is_err());
    foreign_authority = authority.clone();
    foreign_authority.principal_fingerprint =
        medulla_server_batch_compile::batch_compile::digest::principal_fingerprint(
            "foreign-principal",
        )
        .unwrap();
    assert!(validate_committed_participant_record(
        &result.record,
        &child_id,
        &fname,
        &foreign_authority
    )
    .is_err());
    let mut prepared = result.record.clone();
    prepared.status = medulla_protocol_types::mutation_batch::MutationBatchStatus::Prepared;
    assert!(
        validate_committed_participant_record(&prepared, &child_id, &fname, &authority).is_err()
    );
}

async fn check_terminal_success_replay(
    state: &Arc<RwLock<ServerState>>,
    backend: &Arc<RedbBackend>,
    txn: &GraphTxnState,
    owner: &CarrierAuthority,
    original_key: Option<&str>,
) {
    let key = original_key.map(|_| "terminal-success-key");
    let (receipt, _) = begin_txn_receipt(
        Some(backend.clone()),
        2,
        Some(owner.actor_scope()),
        "terminal-success-txn",
        txn,
        key,
        None,
    )
    .unwrap();
    let parent = receipt_coordinator_id(&receipt);
    finish_txn_receipt(receipt, ResultPayload::Bool(true)).unwrap();
    let authority = phase_authority(owner);
    for result in delayed_phases(state, &parent, txn, &authority).await {
        assert!(result.unwrap_err().contains("no committed child receipt"));
    }
    let (id, bytes) = participant_plan(&parent, txn);
    assert!(backend.xshard_prepare_get(&parent, id).unwrap().is_none());
    // Install the exact historical child proof; replay may now only clean up.
    store_committed_child(backend, &parent, txn, owner.actor_scope()).await;
    backend
        .xshard_prepare_put(&parent, id, bytes)
        .await
        .unwrap();
    let before = backend
        .read_mutation_graph_version(&txn.graph)
        .await
        .unwrap();
    for result in delayed_phases(state, &parent, txn, &authority).await {
        assert!(result.unwrap());
    }
    assert_eq!(
        before,
        backend
            .read_mutation_graph_version(&txn.graph)
            .await
            .unwrap()
    );
    assert!(backend.xshard_prepare_get(&parent, id).unwrap().is_none());
    let mut changed = txn.clone();
    changed.write_set.push(Method::RemoveNode {
        node_id: "different-intent".into(),
    });
    for result in delayed_phases(state, &parent, &changed, &authority).await {
        assert!(result.unwrap_err().contains("parent intent"));
    }
}

/// A replica that holds neither the staged writes nor the parent commits from the prepare entry, and
/// a reopened one still reserves the graph in between.
async fn check_plan_without_staged_writes(
    state: &Arc<RwLock<ServerState>>,
    backend: &Arc<RedbBackend>,
) {
    let owner = carrier("tenant-a");
    let authority = phase_authority(&owner);
    let mut txn = GraphTxnState::new(
        &medulla_graph_core::graph::GraphCore::new(),
        NewTxnArgs {
            graph: "delegated-graph".into(),
            tenant_scope: owner.tenant_scope().into(),
            begin_version: 0,
            isolation: medulla_server_api::txn::IsolationLevel::Snapshot,
            predicate: None,
            agent: owner.owner_scope().into(),
            now_ms: 1,
        },
    );
    txn.write_set.push(Method::AddNode {
        node_id: "adopted".into(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"type": "Record"}))
            .unwrap(),
    });
    let parent = commit_receipt_id("lost-txn", None, Some(owner.tenant_scope()));
    let (id, bytes) = participant_plan(&parent, &txn);
    let foreign = phase_authority(&carrier("tenant-b"));
    adopt_consensus_parent(backend, &parent, &txn, &foreign).unwrap();
    assert!(validate_consensus_parent_authority(backend, &parent, &authority).is_err());

    adopt_consensus_parent(backend, &parent, &txn, &authority).unwrap();
    let digest = validate_consensus_parent_authority(backend, &parent, &authority)
        .and_then(|saga| transaction_plan_digest(&saga.batch));
    assert_eq!(digest.unwrap(), txn.replay_intent_digest().unwrap());

    backend
        .xshard_prepare_put(&parent, id, bytes)
        .await
        .unwrap();
    let reopened = medulla_server_api::txn::ConsensusGraphFences::default();
    reopened
        .restore(|| backend.xshard_scan_prepares())
        .await
        .unwrap();
    assert!(reopened.is_prepared("delegated-graph"));
    assert!(reopened.acquire("delegated-graph", "another", 1).is_err());
    assert!(
        apply_consensus_participant_abort(state, &authority, &parent, id)
            .await
            .unwrap()
    );
    reopened.release("delegated-graph", &parent, id);
    assert!(!reopened.is_prepared("delegated-graph"));
}

fn delegated_carrier(principal: &str) -> CarrierAuthority {
    let base = VerifiedRequestContext::verified_for_test_in_tenant("same-principal", "tenant-a");
    let mut claims = base.claims().clone();
    claims.principal = principal.into();
    CarrierAuthority::from_verified(&VerifiedRequestContext::from_verified_claims(
        claims,
        "delegated-key".into(),
    ))
    .unwrap()
}

async fn check_delegated_recovery(state: &Arc<RwLock<ServerState>>, backend: &Arc<RedbBackend>) {
    let owner = delegated_carrier("authenticated-user");
    let foreign = delegated_carrier("foreign-user");
    let core = state
        .read()
        .await
        .registry
        .get("delegated-graph")
        .unwrap()
        .core
        .clone();
    let mut txn = GraphTxnState::new(
        &core,
        NewTxnArgs {
            graph: "delegated-graph".into(),
            tenant_scope: owner.tenant_scope().into(),
            begin_version: core.version(),
            isolation: medulla_server_api::txn::IsolationLevel::Snapshot,
            predicate: None,
            agent: owner.owner_scope().into(),
            now_ms: 1,
        },
    );
    txn.write_set.push(Method::AddNode {
        node_id: "delegated-node".into(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"type":"Record"})).unwrap(),
    });
    let parent =
        medulla_server_ops::api::admin::saga::scope_admin_saga_authority(owner.clone(), async {
            let (receipt, _) = begin_txn_receipt(
                Some(backend.clone()),
                10,
                Some("same-principal"),
                "delegated-txn",
                &txn,
                Some("delegated-key"),
                None,
            )
            .unwrap();
            let parent = receipt_coordinator_id(&receipt);
            assert!(commit_cross_modal_txn_with_nonce(
                state,
                11,
                Some("same-principal"),
                &parent,
                txn,
                None
            )
            .await
            .unwrap());
            drop(receipt); // lost response: child committed, parent remains Prepared
            parent
        })
        .await;
    let child = medulla_server_batch_compile::batch_compile::digest::opaque_coordinator_key(
        "crossmodal",
        "delegated-graph",
        &parent,
    );
    let record = backend
        .read_mutation_batch("delegated-graph", &child)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.committing_actor().unwrap(), owner.actor_scope());
    assert_ne!(
        record.committing_actor().unwrap(),
        medulla_server_batch_compile::batch_compile::digest::principal_fingerprint(
            "same-principal"
        )
        .unwrap()
    );
    let denied = medulla_server_ops::api::admin::saga::scope_admin_saga_authority(foreign, async {
        reconcile_committed_txn(
            state,
            12,
            Some("same-principal"),
            "delegated-txn",
            Some("delegated-key"),
            Some(owner.tenant_scope()),
            None,
        )
        .await
    })
    .await
    .unwrap_err();
    assert!(denied.contains("principal"), "{denied}");
    let version = core.version();
    let replay =
        medulla_server_ops::api::admin::saga::scope_admin_saga_authority(owner.clone(), async {
            reconcile_committed_txn(
                state,
                13,
                Some("same-principal"),
                "delegated-txn",
                Some("delegated-key"),
                Some(owner.tenant_scope()),
                None,
            )
            .await
        })
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(replay.result, Some(ResultPayload::Bool(true))));
    assert_eq!(core.version(), version);
}

// spec: MEDULLA-IDENTITY-R760.9
/// A clustered plan is judged with the rows of the leader before a participant prepares it, and
/// each participant names the agent as the owner of the nodes it creates.
#[cfg(feature = "security")]
#[tokio::test]
async fn a_clustered_plan_is_judged_and_its_rows_get_their_owner() {
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    let mut server = medulla_server::seams_install::new_state_for_test(
        "clustered-plan-test",
        ServerState::test_isolation("engine-admin"),
    );
    server
        .isolation
        .try_register_agent(AgentIdentity {
            agent_id: "member".into(),
            role: AgentRole::Agent,
            teams: Vec::new(),
            roles: Vec::new(),
        })
        .unwrap();
    server
        .registry
        .create_graph(
            "clustered",
            medulla_protocol_contracts::support_04::GraphType::Global,
            None,
        )
        .unwrap();
    let core = server.registry.get("clustered").unwrap().core.clone();
    let row = |value: serde_json::Value| rmp_serde::to_vec_named(&value).unwrap();
    let foreign = row(serde_json::json!({"_owner_id": "other", "_shared_scope": "private"}));
    core.add_node("theirs".into(), foreign.clone());
    let plan = |method: Method| {
        let mut txn = GraphTxnState::new(
            &core,
            NewTxnArgs {
                graph: "clustered".into(),
                tenant_scope: medulla_types::tenant_identity::tenant_scope_of("tenant-a"),
                begin_version: core.version(),
                isolation: medulla_server_api::txn::IsolationLevel::Snapshot,
                predicate: None,
                agent: "member".into(),
                now_ms: 1,
            },
        );
        txn.stage(&core, method, 1);
        txn
    };
    let judge =
        |txn: &GraphTxnState| super::super::receipts::judge_clustered_plan(&server, "member", txn);
    let add = |id: &str, value: serde_json::Value| Method::AddNode {
        node_id: id.into(),
        properties_msgpack: row(value),
    };
    for refused in [
        Method::RemoveNode {
            node_id: "theirs".into(),
        },
        add("theirs", serde_json::json!({})),
        add("forged", serde_json::json!({"_owner_id": "other"})),
    ] {
        assert!(judge(&plan(refused.clone())).is_err(), "{refused:?}");
    }

    let mut own = plan(add("own", serde_json::json!({"type": "Note"})));
    judge(&own).unwrap();
    assert_eq!(
        super::super::receipts::row_owner(&server, "member").as_deref(),
        Some("member")
    );
    assert_eq!(
        super::super::receipts::row_owner(&server, "engine-admin"),
        None
    );
    own_participant_rows(&core, "member", &mut own);
    let [Method::AddNode {
        properties_msgpack, ..
    }] = own.write_set.as_slice()
    else {
        panic!("{:?}", own.write_set);
    };
    let stamped = medulla_types::msgpack::decode_property_value(properties_msgpack).unwrap();
    assert_eq!(stamped["_owner_id"], "member");
    assert_eq!(core.get_node_properties("theirs"), Some(foreign));
}
