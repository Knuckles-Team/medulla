//! Recovery-window regressions for keyed native transactions.  These tests use
//! the private parent/child helpers directly so each crash point is explicit:
//! the first leaves only a Prepared parent, while the second commits the child
//! and deliberately drops the parent receipt before the retry reconciles it.

use super::*;
use medulla_persistence::redb_backend::RedbBackend;
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::state::ServerState;
use std::path::{Path, PathBuf};

const CALLER: &str = "txn-recovery-agent";
const TENANT: &str = "tenant-recovery-scope";
const KEY: &str = "txn-recovery-stable-key";

fn test_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "medulla-{label}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).expect("create transaction recovery test dir");
    dir
}

/// The posture of a store whose transaction-recovery plans seal under a dedicated key,
/// injected into the store instead of set in the process environment.
fn recovery_posture() -> medulla_kernel::crypto::AtRestConfig {
    medulla_kernel::crypto::AtRestConfig::unencrypted()
        .with_txn_recovery_key(b"txn-handler-recovery-window-test-key")
}

fn test_state(
    graph: &str,
    dir: &Path,
    crypto: &medulla_kernel::crypto::AtRestConfig,
) -> (
    Arc<RwLock<ServerState>>,
    Arc<RedbBackend>,
    Arc<medulla_graph_core::graph::GraphCore>,
) {
    let backend = Arc::new(
        RedbBackend::open_with_shards_and_crypto(dir.to_string_lossy().into_owned(), 64, 1, crypto)
            .expect("open transaction recovery backend"),
    );
    let mut server = medulla_server::seams_install::new_state_for_test(
        "txn-recovery-test-secret",
        ServerState::test_isolation(CALLER),
    );
    server.persist_dir = Some(dir.to_string_lossy().into_owned());
    server.persistence = Some(backend.clone());
    server
        .registry
        .create_graph(graph, GraphType::Global, None)
        .expect("create transaction recovery graph");
    let core = server
        .registry
        .get(graph)
        .expect("transaction recovery graph is resident")
        .core
        .clone();
    (Arc::new(RwLock::new(server)), backend, core)
}

fn staged_cross_modal_txn(
    core: &medulla_graph_core::graph::GraphCore,
    graph: &str,
) -> GraphTxnState {
    let mut txn = GraphTxnState::new(
        core,
        NewTxnArgs {
            graph: graph.to_string(),
            tenant_scope: TENANT.to_string(),
            begin_version: core.version(),
            isolation: medulla_server_api::txn::IsolationLevel::Snapshot,
            predicate: None,
            agent: CALLER.to_string(),
            now_ms: now_ms(),
        },
    );
    txn.stage(
        core,
        Method::AddNode {
            node_id: "recovery-node".to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
                "kind": "recovery-window"
            }))
            .expect("encode staged recovery node"),
        },
        now_ms(),
    );
    txn.stage_vector(
        core,
        "recovery-node".to_string(),
        vec![0.25, 0.75],
        now_ms(),
    );
    txn
}

fn assert_keyed_commit(response: &Response, replayed: bool) {
    assert_eq!(response.error, None, "keyed commit failed: {response:?}");
    let Some(ResultPayload::Json(value)) = response.result.as_ref() else {
        panic!(
            "expected keyed commit JSON result, got {:?}",
            response.result
        );
    };
    assert_eq!(value["committed"], serde_json::json!(true));
    assert_eq!(value["replayed"], serde_json::json!(replayed));
}

fn assert_nonce_rejected(response: &Response) {
    assert!(
        response
            .error
            .as_deref()
            .is_some_and(|error| error == "REPLAY_NONCE_CONSUMED"),
        "exact keyed commit retry must be rejected by the kernel: {response:?}"
    );
}

fn lifecycle_authority(key: &str, nonce: [u8; 32]) -> CarrierAuthority {
    let base =
        medulla_server_api_knob_config::authority_context::VerifiedRequestContext::verified_for_test_with_scopes(
            CALLER,
            TENANT,
            &["*"],
        );
    let context = medulla_server_api_knob_config::authority_context::VerifiedRequestContext::from_verified_claims_with_nonce(
        base.claims().clone(),
        key.to_string(),
        Some(Nonce::from_bytes(nonce)),
    );
    CarrierAuthority::from_verified(&context).expect("build lifecycle authority")
}

async fn close_test_state(
    state: Arc<RwLock<ServerState>>,
    backend: Arc<RedbBackend>,
    dir: PathBuf,
) {
    backend.shutdown();
    state.write().await.persistence = None;
    drop(state);
    drop(backend);
    let _ = std::fs::remove_dir_all(dir);
}

async fn restart_test_backend(
    state: &Arc<RwLock<ServerState>>,
    backend: Arc<RedbBackend>,
    dir: &Path,
    crypto: &medulla_kernel::crypto::AtRestConfig,
) -> Arc<RedbBackend> {
    backend.shutdown();
    state.write().await.persistence = None;
    drop(backend);
    for _ in 0..50 {
        match RedbBackend::open_with_shards_and_crypto(
            dir.to_string_lossy().into_owned(),
            64,
            1,
            crypto,
        ) {
            Ok(reopened) => {
                let reopened = Arc::new(reopened);
                state.write().await.persistence = Some(reopened.clone());
                return reopened;
            }
            Err(_) => tokio::task::yield_now().await,
        }
    }
    panic!("reopen transaction recovery backend");
}

const LEDGER: &str = "several-graphs-ledger";
const JOURNAL: &str = "several-graphs-journal";

fn node(id: &str, value: u64) -> Method {
    Method::AddNode {
        node_id: id.to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({ "value": value }))
            .expect("encode node"),
    }
}

/// A store with the graphs [`LEDGER`] and [`JOURNAL`]; `LEDGER` holds `account` = 1.
async fn two_graphs(
    label: &str,
) -> (
    Arc<RwLock<ServerState>>,
    Arc<RedbBackend>,
    Arc<medulla_graph_core::graph::GraphCore>,
    PathBuf,
) {
    let dir = test_dir(label);
    let (state, backend, ledger) = test_state(LEDGER, &dir, &recovery_posture());
    state
        .write()
        .await
        .registry
        .create_graph(JOURNAL, GraphType::Global, None)
        .expect("create the second graph");
    open_txn(&state, &ledger, "seed", vec![node("account", 1)], vec![]).await;
    assert!(committed(&commit_txn(&state, "seed").await));
    (state, backend, ledger, dir)
}

/// Open the transaction `id` on [`LEDGER`] with writes to it and to [`JOURNAL`].
async fn open_txn(
    state: &Arc<RwLock<ServerState>>,
    ledger: &medulla_graph_core::graph::GraphCore,
    id: &str,
    to_ledger: Vec<Method>,
    to_journal: Vec<Method>,
) {
    open_txn_of(state, ledger, (TENANT, id), to_ledger, to_journal).await;
}

async fn open_txn_of(
    state: &Arc<RwLock<ServerState>>,
    ledger: &medulla_graph_core::graph::GraphCore,
    (tenant_scope, id): (&str, &str),
    to_ledger: Vec<Method>,
    to_journal: Vec<Method>,
) {
    let mut txn = GraphTxnState::new(
        ledger,
        NewTxnArgs {
            graph: LEDGER.to_string(),
            tenant_scope: tenant_scope.to_string(),
            begin_version: ledger.version(),
            isolation: medulla_server_api::txn::IsolationLevel::Snapshot,
            predicate: None,
            agent: receipts::txn_owner_scope(tenant_scope, CALLER).expect("the owner scope"),
            now_ms: now_ms(),
        },
    );
    for (graph, methods) in [(LEDGER, to_ledger), (JOURNAL, to_journal)] {
        for method in methods {
            txn.stage_in(ledger, graph, method, now_ms());
        }
    }
    let open = state.read().await.open_txns.clone();
    open.insert(id.to_string(), parking_lot::Mutex::new(txn));
}

async fn commit_txn(state: &Arc<RwLock<ServerState>>, id: &str) -> Response {
    commit(state, 1, Some(CALLER), id, None, None, Some(TENANT)).await
}

fn committed(response: &Response) -> bool {
    let causes =
        medulla_protocol_types_result_contract::support_04::unclassified_refusals(|_| true);
    assert_eq!(response.error, None, "{response:?} {causes:?}");
    match response.result.as_ref() {
        Some(ResultPayload::Bool(value) | ResultPayload::Json(serde_json::Value::Bool(value))) => {
            *value
        }
        other => panic!("a commit answers a boolean, got {other:?}"),
    }
}

async fn value_of(backend: &RedbBackend, graph: &str, id: &str) -> Option<u64> {
    let stored = backend.read_node(graph, id).await.expect("read node")?;
    let row = medulla_types::msgpack::decode_property_value(&stored).expect("decode node");
    row["value"].as_u64()
}

/// A transaction that read a node which another writer then changed is refused, and nothing of
/// it is written, whether it writes one graph or two.
// spec: MEDULLA-DURABLE-KERNEL-R068.5
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_commit_over_two_graphs_never_overwrites_a_newer_value() {
    for to_journal in [vec![], vec![node("entry", 2)]] {
        let (state, backend, ledger, dir) = two_graphs("txn-lost-update").await;
        open_txn(
            &state,
            &ledger,
            "late",
            vec![node("account", 2)],
            to_journal,
        )
        .await;
        open_txn(&state, &ledger, "other", vec![node("account", 3)], vec![]).await;
        assert!(committed(&commit_txn(&state, "other").await));

        assert!(!committed(&commit_txn(&state, "late").await));

        assert_eq!(value_of(&backend, LEDGER, "account").await, Some(3));
        assert_eq!(value_of(&backend, JOURNAL, "entry").await, None);
        close_test_state(state, backend, dir).await;
    }
}

/// The typed record a transaction writes names its writer, whoever its body names, in the store
/// and in the serving graph, whether the transaction writes one graph or two.
// spec: MEDULLA-IDENTITY-R023.18
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_transaction_stores_and_serves_only_a_record_of_its_writer() {
    let record = Method::AddNode {
        node_id: "taste".to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
            "type": "Preference", "key": "theme", "value": "dark", "share": "private",
            "owner": "usr:somebody", "owner_tenant": TENANT, "actor": "usr:somebody",
        }))
        .expect("encode record"),
    };
    let writer = txn_receipt_principal(Some(CALLER)).expect("principal");
    for to_journal in [vec![], vec![node("entry", 2)]] {
        let (state, backend, ledger, dir) = two_graphs("txn-person-record").await;
        open_txn(&state, &ledger, "record", vec![record.clone()], to_journal).await;
        assert!(committed(&commit_txn(&state, "record").await));

        let stored = backend.read_node(LEDGER, "taste").await.expect("read node");
        for row in [stored, ledger.get_node_properties("taste")] {
            let row = medulla_types::msgpack::decode_property_value(&row.expect("a record"))
                .expect("decode record");
            assert_eq!(row["owner"], writer.as_str());
            assert_eq!(row["actor"], writer.as_str());
        }
        close_test_state(state, backend, dir).await;
    }
}

/// An interaction is one edge, in the store a restart loads and in the serving graph, on the
/// route over one graph, the route over two and the one that also writes a vector.
// spec: MEDULLA-IDENTITY-R023.18
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_transaction_stores_and_serves_the_edge_of_an_interaction_once() {
    let record = Method::AddNode {
        node_id: "met".to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
            "type": "InteractionNetwork", "subject": CALLER, "peer": CALLER,
            "relation": "collaborates", "weight_milli": 750,
        }))
        .expect("encode record"),
    };
    let person = format!("principal:{CALLER}");
    for (two, vector) in [(false, false), (true, false), (false, true)] {
        let (state, backend, ledger, dir) = two_graphs("txn-interaction-edge").await;
        let to_journal = if two { vec![node("entry", 2)] } else { vec![] };
        open_txn(&state, &ledger, "record", vec![record.clone()], to_journal).await;
        if vector {
            let open = state.read().await.open_txns.clone();
            let txn = open.get("record").expect("open transaction");
            txn.lock().vectors.push(("met".to_string(), vec![1.0, 0.0]));
        }
        assert!(committed(&commit_txn(&state, "record").await));

        let (stored, _) = backend
            .read_authoritative_graph_snapshot(LEDGER)
            .await
            .expect("read graph")
            .expect("a stored graph");
        for image in [stored, ledger.snapshot()] {
            let edges = image
                .edges
                .iter()
                .filter(|(source, target, _)| *source == person && *target == person);
            assert_eq!(edges.count(), 1, "two graphs: {two}, vector: {vector}");
        }
        close_test_state(state, backend, dir).await;
    }
}

/// Prepare the open transaction `id` and write its part for [`LEDGER`] only, as a commit does
/// that is cut off between its two graphs.
async fn cut_after_ledger(
    state: &Arc<RwLock<ServerState>>,
    backend: &Arc<RedbBackend>,
    ledger: &Arc<medulla_graph_core::graph::GraphCore>,
    id: &str,
) {
    use medulla_server_mutation::mutation_batch as batch;
    let mut txn = state
        .read()
        .await
        .open_txns
        .get(id)
        .expect("open transaction")
        .lock()
        .clone();
    bind_txn_rows(state, Some(CALLER), &mut txn)
        .await
        .expect("bind rows");
    let (receipt, _) =
        begin_txn_receipt(Some(backend.clone()), 1, Some(CALLER), id, &txn, None, None)
            .expect("prepare the transaction");
    let child = commit_multi_graph::child_batch_id(&receipt_coordinator_id(&receipt), LEDGER);
    let persistence: Arc<dyn PersistenceBackend> = backend.clone();
    let principal = txn_receipt_principal(Some(CALLER)).expect("principal");
    batch::commit_internal_graph_methods_with_nonce(
        batch::InternalGraphCommitRequest::new(
            Some(&persistence),
            ledger,
            batch::CommitOrigin {
                request_id: 1,
                principal: Some(&principal),
            },
            batch::CommitScope {
                tenant: &txn.tenant_scope,
                graph: LEDGER,
            },
            &child,
            txn.write_set.clone(),
            &ResultPayload::Bool(true),
        )
        .with_row_owner(batch::RowOwner::Agent(CALLER)),
    )
    .await
    .expect("write the first graph");
}

fn edge(source: &str, target: &str) -> Method {
    Method::AddEdge {
        source_id: source.to_string(),
        target_id: target.to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({})).expect("encode edge"),
    }
}

/// A commit that was cut off after its first graph writes the second one when it is repeated.
/// The write to the first graph is its own and not a conflict.
// spec: MEDULLA-DURABLE-KERNEL-R068.5
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_repeated_commit_writes_the_graph_that_is_missing() {
    let (state, backend, ledger, dir) = two_graphs("txn-cut-between").await;
    open_txn(
        &state,
        &ledger,
        "cut",
        vec![node("account", 2)],
        vec![node("entry", 2)],
    )
    .await;
    cut_after_ledger(&state, &backend, &ledger, "cut").await;

    assert!(committed(&commit_txn(&state, "cut").await));

    assert_eq!(value_of(&backend, LEDGER, "account").await, Some(2));
    assert_eq!(value_of(&backend, JOURNAL, "entry").await, Some(2));
    close_test_state(state, backend, dir).await;
}

/// A write that one graph cannot take stops the commit before any graph is written, whichever
/// of the two graphs it is.
// spec: MEDULLA-DURABLE-KERNEL-R068.6
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_one_graph_cannot_take_leaves_both_graphs_unchanged() {
    let (state, backend, ledger, dir) = two_graphs("txn-dry-run").await;
    let dangling = || edge("absent", "absent");
    for (id, to_ledger, to_journal) in [
        ("ledger", vec![dangling()], vec![node("entry", 2)]),
        ("journal", vec![node("account", 2)], vec![dangling()]),
    ] {
        open_txn(&state, &ledger, id, to_ledger, to_journal).await;

        let refused = commit_txn(&state, id).await;

        assert_eq!(refused.error.as_deref(), Some("INVALID_ARGUMENT"), "{id}");
        assert_eq!(value_of(&backend, LEDGER, "account").await, Some(1), "{id}");
        assert_eq!(value_of(&backend, JOURNAL, "entry").await, None, "{id}");
    }
    close_test_state(state, backend, dir).await;
}

/// A commit that stopped after a graph was written says which graph has it, which graph refused
/// and how to finish. The repeat finishes it once the graph can take the write, also after a
/// restart of the store.
// spec: MEDULLA-DURABLE-KERNEL-R068.6
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_half_written_commit_names_its_graphs_and_can_be_finished() {
    let (state, backend, ledger, dir) = two_graphs("txn-half-written").await;
    open_txn(
        &state,
        &ledger,
        "half",
        vec![node("account", 2)],
        vec![edge("entry", "entry")],
    )
    .await;
    cut_after_ledger(&state, &backend, &ledger, "half").await;

    let stopped = commit_txn(&state, "half").await;

    assert_eq!(
        stopped.error.as_deref(),
        Some("TRANSACTION_PARTIALLY_COMMITTED")
    );
    let detail = stopped.error_detail.expect("the refusal has a detail");
    for part in [
        format!("written: '{LEDGER}'"),
        format!("graph '{JOURNAL}' refused (INVALID_ARGUMENT: "),
        "repeat Commit".to_string(),
    ] {
        assert!(detail.contains(&part), "{part} is missing in {detail}");
    }

    // The repeat does not need the open transaction: the plan is durable.
    let backend = restart_test_backend(&state, backend, &dir, &recovery_posture()).await;
    open_txn(&state, &ledger, "entry", vec![], vec![node("entry", 2)]).await;
    assert!(committed(&commit_txn(&state, "entry").await));
    assert!(committed(&commit_txn(&state, "half").await));
    let journal = state
        .read()
        .await
        .registry
        .get(JOURNAL)
        .unwrap()
        .core
        .clone();
    assert_eq!(journal.edge_count(), 1);
    close_test_state(state, backend, dir).await;
}

/// A half-written commit of [`CALLER`] whose identity is gone since, as a stop of the process
/// leaves it: the state, the store and the open receipt.
async fn half_written_by_a_caller_who_is_gone(
    label: &str,
    to_journal: Vec<Method>,
) -> (
    Arc<RwLock<ServerState>>,
    Arc<dyn PersistenceBackend>,
    Arc<RedbBackend>,
    PathBuf,
) {
    let (state, backend, ledger, dir) = two_graphs(label).await;
    let authority = lifecycle_authority("half", [7; 32]);
    let key = (authority.tenant_scope(), "half");
    let work = async {
        open_txn_of(&state, &ledger, key, vec![node("account", 2)], to_journal).await;
        cut_after_ledger(&state, &backend, &ledger, "half").await;
    };
    saga_scope(&authority, work).await;
    state.write().await.isolation = medulla_isolation::isolation::IsolationLayer::new();
    let store: Arc<dyn PersistenceBackend> = backend.clone();
    (state, store, backend, dir)
}

async fn saga_scope<T>(
    authority: &CarrierAuthority,
    work: impl std::future::Future<Output = T>,
) -> T {
    medulla_server_ops::api::admin::saga::scope_admin_saga_authority(authority.clone(), work).await
}

fn open_receipts(
    backend: &RedbBackend,
) -> Vec<medulla_protocol_types::mutation_batch::MutationBatchRecord> {
    let read = backend.admin_mutations_read().expect("the receipts");
    medulla_transaction::read_open_sealed(&read, "", 10).expect("the open receipts")
}

/// The rights were judged when the plan was sealed: the engine finishes it, as the caller, though
/// the caller could not write any more. A second run changes nothing.
// spec: MEDULLA-DURABLE-KERNEL-R034.2
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_engine_finishes_a_half_written_commit_of_a_caller_who_is_gone() {
    let (state, store, backend, dir) =
        half_written_by_a_caller_who_is_gone("txn-engine-finish", vec![node("entry", 2)]).await;
    let authority = lifecycle_authority("half", [8; 32]);
    let tenant = Some(authority.tenant_scope());
    let own = saga_scope(
        &authority,
        commit(&state, 1, Some(CALLER), "half", None, None, tenant),
    )
    .await;
    assert_eq!(own.error.as_deref(), Some("ACCESS_DENIED"), "{own:?}");

    let open = open_receipts(&backend);
    let [record] = open.as_slice() else {
        panic!("one receipt is open, got {}", open.len());
    };
    assert!(finish_sealed::is_transaction(record));
    let caller = finish_sealed::sealed_caller(&store, record).expect("the caller");
    assert_eq!(
        (caller.tenant.as_str(), caller.agent.as_str()),
        (TENANT, CALLER)
    );
    let progress = finish_sealed::progress(&store, record)
        .await
        .expect("the parts");
    assert_eq!(progress.written, [LEDGER]);
    assert_eq!(progress.missing, [JOURNAL]);

    for _ in 0..2 {
        finish_sealed::finish(&state, record)
            .await
            .expect("finished");
        assert_eq!(value_of(&backend, LEDGER, "account").await, Some(2));
        assert_eq!(value_of(&backend, JOURNAL, "entry").await, Some(2));
        assert!(open_receipts(&backend).is_empty());
    }
    drop(store);
    close_test_state(state, backend, dir).await;
}

/// A commit that the engine gives up has ended: the refusal names the parts, and every repeat
/// answers it.
// spec: MEDULLA-DURABLE-KERNEL-R034.2
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_commit_the_engine_gives_up_answers_the_same_refusal_to_every_repeat() {
    let (state, store, backend, dir) =
        half_written_by_a_caller_who_is_gone("txn-engine-give-up", vec![edge("a", "b")]).await;
    let record = open_receipts(&backend).remove(0);
    let cause = finish_sealed::finish(&state, &record)
        .await
        .expect_err("the journal cannot take the edge");
    let refusal = finish_sealed::give_up(&state, &record, &cause)
        .await
        .expect("the receipt ends");
    for part in [
        "TRANSACTION_PARTIALLY_COMMITTED: ".to_string(),
        format!("written: '{LEDGER}'"),
        format!("missing: '{JOURNAL}'"),
    ] {
        assert!(refusal.contains(&part), "{part} is missing in {refusal}");
    }
    assert!(open_receipts(&backend).is_empty());

    let authority = lifecycle_authority("half", [9; 32]);
    let tenant = Some(authority.tenant_scope());
    // Who is still gone is told nothing of it.
    let gone = commit(&state, 1, Some(CALLER), "half", None, None, tenant);
    let gone = saga_scope(&authority, gone).await;
    assert_eq!(gone.error.as_deref(), Some("ACCESS_DENIED"), "{gone:?}");
    state.write().await.isolation = ServerState::test_isolation(CALLER);
    for _ in 0..2 {
        let work = commit(&state, 1, Some(CALLER), "half", None, None, tenant);
        let repeat = saga_scope(&authority, work).await;
        assert_eq!(repeat.refusal_text().as_deref(), Some(refusal.as_str()));
    }
    assert_eq!(value_of(&backend, JOURNAL, "a").await, None);
    drop(store);
    close_test_state(state, backend, dir).await;
}

/// What is no node and no edge is refused beside writes to a second graph, not dropped.
// spec: MEDULLA-DURABLE-KERNEL-R068.5
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_commit_over_two_graphs_never_drops_what_it_cannot_write() {
    type Stage = fn(&mut GraphTxnState);
    let kinds: [(&str, Stage); 6] = [
        ("vector", |txn| {
            txn.vectors.push(("account".to_string(), vec![0.25, 0.75]));
        }),
        ("blob reference", |txn| {
            txn.blob_refs
                .push(("account".to_string(), "sha256:abc".to_string()));
        }),
        ("measurement", |txn| {
            txn.measurements
                .push(medulla_server_api::txn::StagedMeasurement {
                    series: "sensor".to_string(),
                    n_fields: 1,
                    bucket_ns: 1,
                    field_names: vec!["f0".to_string()],
                    points: vec![(1, vec![10.0])],
                });
        }),
        ("axiom", |txn| txn.axioms.push(node("axiom", 1))),
        ("construct", |txn| txn.constructs.push(node("construct", 1))),
        ("plan result", |txn| {
            txn.plan_writeback.push(node("plan", 1));
        }),
    ];
    let (state, backend, ledger, dir) = two_graphs("txn-dropped-kind").await;
    let open = state.read().await.open_txns.clone();
    for (kind, stage) in kinds {
        open_txn(&state, &ledger, kind, vec![], vec![node("entry", 2)]).await;
        stage(&mut open.get(kind).expect("open transaction").lock());

        let refused = commit_txn(&state, kind).await;

        let error = refused.error.unwrap_or_else(|| panic!("{kind} is dropped"));
        assert!(error.contains("INVALID_ARGUMENT"), "{kind}: {error}");
        assert_eq!(value_of(&backend, JOURNAL, "entry").await, None, "{kind}");
        assert!(open.contains_key(kind), "{kind}: the caller can roll back");
    }
    close_test_state(state, backend, dir).await;
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.1
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prepared_lifecycle_retry_refuses_ambiguous_volatile_effect() {
    let crypto = recovery_posture();
    let graph = "prepared-lifecycle-graph";
    let dir = test_dir("txn-prepared-lifecycle");
    let (state, backend, _core) = test_state(graph, &dir, &crypto);
    let first = lifecycle_authority("prepared-lifecycle-key", [21; 32]);
    let begun = begin_txn(
        &state,
        20,
        Some(CALLER),
        first.owner_scope(),
        &first,
        Some(graph.to_string()),
        None,
    )
    .await;
    let txn_id = match begun.result {
        Some(ResultPayload::String(txn_id)) => txn_id,
        other => panic!(
            "unexpected lifecycle BeginTxn result: {:?} / {other:?}",
            begun.error
        ),
    };
    let method = Method::TxnAddNode {
        txn_id: txn_id.clone(),
        node_id: "node".to_string(),
        properties_msgpack: vec![1, 2, 3],
        graph: Some(graph.to_string()),
    };
    let receipt = begin_txn_lifecycle_receipt(&state, 21, CALLER, &first, &method)
        .await
        .expect("prepare lifecycle receipt");
    let staged = stage(
        &state,
        22,
        &txn_id,
        Some(graph),
        Method::AddNode {
            node_id: "node".to_string(),
            properties_msgpack: vec![1, 2, 3],
        },
    )
    .await;
    assert!(
        staged.error.is_none(),
        "stage effect failed: {:?}",
        staged.error
    );
    drop(receipt);
    let backend = restart_test_backend(&state, backend, &dir, &crypto).await;
    state.write().await.open_txns.clear();

    // A crash after the volatile stage effect but before finish leaves only the
    // Prepared coordinator.  A fresh attempt must fail closed instead of
    // appending the stage a second time; the exact original nonce still
    // reaches the kernel and receives its consumed-nonce rejection.
    let fresh = lifecycle_authority("prepared-lifecycle-key", [22; 32]);
    let error = begin_txn_lifecycle_receipt(&state, 22, CALLER, &fresh, &method)
        .await
        .err()
        .expect("Prepared lifecycle must refuse re-execution");
    assert!(error.contains("Prepared"), "{error}");

    let exact = lifecycle_authority("prepared-lifecycle-key", [21; 32]);
    let error = begin_txn_lifecycle_receipt(&state, 23, CALLER, &exact, &method)
        .await
        .err()
        .expect("exact lifecycle retry must be rejected");
    assert!(error.contains("REPLAY_NONCE_CONSUMED"), "{error}");

    close_test_state(state, backend, dir).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn terminal_lifecycle_replay_refuses_missing_volatile_handle() {
    let state = Arc::new(RwLock::new(
        medulla_server::seams_install::new_state_for_test(
            "txn-lifecycle-replay-test-secret",
            ServerState::test_isolation(CALLER),
        ),
    ));
    let authority = lifecycle_authority("terminal-lifecycle-key", [31; 32]);
    let method = Method::BeginTxn {
        graph: Some("lost-after-restart".to_string()),
        isolation: None,
    };
    let error = validate_txn_lifecycle_replay(
        &state,
        &method,
        authority.owner_scope(),
        &ResultPayload::String("txn-lost-after-restart".to_string()),
    )
    .await
    .expect_err("missing volatile handle must not replay success");
    assert!(
        error.contains("volatile staging state is unavailable"),
        "{error}"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.1
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keyed_prepared_parent_recovers_before_child_exists() {
    let crypto = recovery_posture();
    let graph = "prepared-before-child-graph";
    let dir = test_dir("txn-prepared-before-child");
    let (state, backend, core) = test_state(graph, &dir, &crypto);
    let txn = staged_cross_modal_txn(&core, graph);
    let txn_id = "prepared-before-child-txn";
    let tenant = Some(TENANT);
    let key = Some(KEY);

    let (receipt, replayed) = begin_txn_receipt(
        Some(backend.clone()),
        1,
        Some(CALLER),
        txn_id,
        &txn,
        key,
        Some(Nonce::from_bytes([1; 32])),
    )
    .expect("prepare keyed parent receipt");
    assert!(replayed.is_none());

    // The encrypted recovery plan is the only surviving transaction state
    // at this crash point; proving it can be reopened also binds the retry
    // to the verified tenant independently of the graph name.
    let resumed = resume_txn_receipt(
        Some(backend.clone()),
        2,
        Some(CALLER),
        txn_id,
        key,
        tenant,
        None,
    )
    .expect("resume prepared parent")
    .expect("prepared parent receipt exists");
    assert!(resumed.1.is_none(), "parent must still be Prepared");
    assert!(resumed.2.is_some(), "prepared parent must retain its plan");
    drop(resumed);
    drop(receipt);

    // Reopen the durable tier before the child exists.  The in-memory
    // registry is deliberately retained only as the serving projection;
    // recovery must come from the encrypted Prepared parent on disk.
    let backend = restart_test_backend(&state, backend, &dir, &crypto).await;

    let first = commit(
        &state,
        2,
        Some(CALLER),
        txn_id,
        key,
        Some(Nonce::from_bytes([2; 32])),
        tenant,
    )
    .await;
    assert_keyed_commit(&first, false);
    assert!(
        backend
            .read_node(graph, "recovery-node")
            .await
            .expect("read recovered child")
            .is_some(),
        "prepared-before-child retry must commit the recovered child"
    );
    let committed_version = core.version();

    let exact = commit(
        &state,
        3,
        Some(CALLER),
        txn_id,
        key,
        Some(Nonce::from_bytes([1; 32])),
        tenant,
    )
    .await;
    assert_nonce_rejected(&exact);

    let replay = commit(
        &state,
        4,
        Some(CALLER),
        txn_id,
        key,
        Some(Nonce::from_bytes([3; 32])),
        tenant,
    )
    .await;
    assert_keyed_commit(&replay, true);
    assert_eq!(
        core.version(),
        committed_version,
        "terminal retry must not apply twice"
    );

    close_test_state(state, backend, dir).await;
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.1
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keyed_child_before_parent_finish_reconciles_one_child() {
    let crypto = recovery_posture();
    let graph = "child-before-parent-finish-graph";
    let dir = test_dir("txn-child-before-parent");
    let (state, backend, core) = test_state(graph, &dir, &crypto);
    let txn = staged_cross_modal_txn(&core, graph);
    let txn_id = "child-before-parent-finish-txn";
    let tenant = Some(TENANT);
    let key = Some(KEY);

    let (receipt, replayed) = begin_txn_receipt(
        Some(backend.clone()),
        10,
        Some(CALLER),
        txn_id,
        &txn,
        key,
        Some(Nonce::from_bytes([11; 32])),
    )
    .expect("prepare keyed parent receipt");
    assert!(replayed.is_none());
    let coordinator_id = receipt_coordinator_id(&receipt);

    // Model the crash after the graph/vector child fsync and before the
    // control-plane parent is terminalized.  Production threads one
    // verified request nonce through both parent and child scopes, so the
    // child consumes the same attempt nonce in its own kernel scope.  The
    // retry must find this child through its opaque parent coordinator and
    // finish the same receipt.
    assert!(commit_cross_modal_txn_with_nonce(
        &state,
        11,
        Some(CALLER),
        &coordinator_id,
        txn,
        Some(Nonce::from_bytes([11; 32])),
    )
    .await
    .expect("commit durable child"));
    drop(receipt);
    let committed_version = core.version();

    // Reopen after the child fsync but before the parent finish.  This is
    // the acknowledgement-loss window: reconciliation must recover the
    // child and terminalize the same parent receipt exactly once.
    let backend = restart_test_backend(&state, backend, &dir, &crypto).await;

    let recovered = commit(
        &state,
        12,
        Some(CALLER),
        txn_id,
        key,
        Some(Nonce::from_bytes([13; 32])),
        tenant,
    )
    .await;
    assert_keyed_commit(&recovered, true);
    assert_eq!(
        core.version(),
        committed_version,
        "reconcile must not apply child twice"
    );
    assert!(
        backend
            .read_node(graph, "recovery-node")
            .await
            .expect("read reconciled child")
            .is_some(),
        "child-before-parent retry must preserve the durable child"
    );

    let exact = commit(
        &state,
        13,
        Some(CALLER),
        txn_id,
        key,
        Some(Nonce::from_bytes([11; 32])),
        tenant,
    )
    .await;
    assert_nonce_rejected(&exact);

    let terminal_retry = commit(
        &state,
        14,
        Some(CALLER),
        txn_id,
        key,
        Some(Nonce::from_bytes([14; 32])),
        tenant,
    )
    .await;
    assert_keyed_commit(&terminal_retry, true);
    assert_eq!(
        core.version(),
        committed_version,
        "terminal parent retry must not duplicate the child"
    );

    close_test_state(state, backend, dir).await;
}

/// The committed child of a transaction is recognised by the tenant and the actor of its own
/// authority. The scope header of its outbox row names the shard on a terminal batch, so it
/// decides nothing.
// spec: MEDULLA-DURABLE-KERNEL-R068.5
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_committed_child_is_recognised_by_its_authority() {
    let (state, backend, ledger, dir) = two_graphs("txn-child-authority").await;
    open_txn(&state, &ledger, "child", vec![node("account", 2)], vec![]).await;
    assert!(committed(&commit_txn(&state, "child").await));
    let batch_id = medulla_server_api::batch_compile::opaque_coordinator_key(
        "txn",
        LEDGER,
        &commit_receipt_id("child", None, Some(TENANT)),
    );
    let mut record = backend
        .read_mutation_batch(LEDGER, &batch_id)
        .await
        .expect("read the ledger")
        .expect("the committed child");
    for intent in &mut record.batch.outbox {
        intent
            .headers
            .insert("scope_sha256".to_string(), "00".repeat(32));
    }
    let actor = record.committing_actor().expect("an actor").to_string();
    let classify = |tenant: &str, actor: &str| {
        reconcile::reconcile_candidate_mismatch(&record, &batch_id, LEDGER, Some(tenant), actor)
    };
    use reconcile::ReconcileCandidateMatch::{ForeignAuthority, Match};
    assert!(matches!(classify(TENANT, &actor), Match));
    assert!(matches!(
        classify("tenant-other", &actor),
        ForeignAuthority("tenant")
    ));
    assert!(matches!(
        classify(TENANT, "somebody"),
        ForeignAuthority("principal")
    ));
    close_test_state(state, backend, dir).await;
}
