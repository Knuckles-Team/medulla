//! The generation cycle (MEDULLA-DECISION-ENGINE-R174), served: a model is
//! published, the shadow graph is re-embedded in checkpointed batches under a
//! background capacity lease, the result is evaluated against the active
//! generation and the logical graph's pointer moves with the passing receipt.

#[cfg(test)]
use std::sync::atomic::AtomicUsize;
#[cfg(test)]
use std::sync::atomic::Ordering;

use super::*;
#[cfg(test)]
use medulla_decision_run_types::decision::statistical::log::DecisionLogOp;
#[cfg(test)]
use medulla_decision_run_types::decision::statistical::retrieval::LearningRecorded;
#[cfg(test)]
use medulla_decision_run_types::decision::statistical::retrieval::LearningWrite;
#[cfg(test)]
use medulla_decision_types::decision::statistical::retrieval_generation::GenerationCycleJob;
#[cfg(test)]
use medulla_decision_types::decision::statistical::retrieval_generation::GenerationCycleRequest;
#[cfg(test)]
use medulla_decision_types::decision::statistical::retrieval_generation::GenerationCycleState;
#[cfg(test)]
use medulla_decision_types::decision::statistical::retrieval_generation::GenerationEvalItem;
#[cfg(test)]
use medulla_decision_types::decision::statistical::retrieval_generation::GenerationEvalRequest;
#[cfg(test)]
use medulla_decision_types::decision::statistical::retrieval_generation::ModelRef;
#[cfg(test)]
use medulla_exec_incremental::exec::TextEmbedder;
#[cfg(test)]
use medulla_handler_decide_execution_answer_tests::decide::stat_tests::learning_tests::axis;
#[cfg(test)]
use medulla_handler_decide_execution_answer_tests::decide::stat_tests::learning_tests::graph_with;
#[cfg(test)]
use medulla_handler_decide_execution_answer_tests::decide::stat_tests::learning_tests::plus;
#[cfg(test)]
use medulla_handler_decide_execution_answer_tests::decide::stat_tests::learning_tests::q16;
#[cfg(test)]
use medulla_handler_decide_execution_answer_tests::decide::stat_tests::learning_tests::space_of;
#[cfg(test)]
use medulla_handler_decide_execution_answer_tests::decide::stat_tests::retrieval_tests::attest;
#[cfg(test)]
use medulla_handler_decide_execution_answer_tests::decide::stat_tests::retrieval_tests::clone_executed;
#[cfg(test)]
use medulla_handler_decide_execution_answer_tests::decide::stat_tests::retrieval_tests::evaluate_by;
#[cfg(test)]
use medulla_handler_decide_execution_answer_tests::decide::stat_tests::retrieval_tests::executed_template;
#[cfg(test)]
use medulla_handler_decide_execution_answer_tests::decide::stat_tests::retrieval_tests::learn;
#[cfg(test)]
use medulla_handler_decide_execution_answer_tests::decide::stat_tests::retrieval_tests::outcome;
#[cfg(test)]
use medulla_handler_decide_execution_answer_tests::decide::stat_tests::retrieval_tests::sql;
use medulla_mutation_types::{capacity_lease::CapacityCell, capacity_lease::CapacityResourceClass};
use medulla_persistence::redb_backend::RedbBackend;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::api::persistence::PersistenceBackend;
#[cfg(test)]
use medulla_work_types_orchestration::native_control::CapacityStatusRequest;
#[cfg(test)]
use serde_json::json;
use {
    medulla_work_types_orchestration::native_control::CapacityCellUpdateRequest,
    medulla_work_types_orchestration::native_control::NativeControlSchemaVersion,
};

#[cfg(test)]
use medulla_handler_decide_ladder::decide::embedding_commit::EmbeddingCommits;
#[cfg(test)]
use medulla_handler_decide_ladder::decide::stat_executor::ExecutionContext;
#[cfg(test)]
use medulla_handler_decide_ladder::decide::stat_generation::Generations;
#[cfg(test)]
use medulla_handler_decide_ladder::decide::stat_log_reader::LogReader;
#[cfg(test)]
use medulla_handler_decide_ladder::decide::stat_vectors::graph_vectors;
#[cfg(test)]
use medulla_handler_decide_policy::decide::stat_generation_cycle::run_cycle;
#[cfg(test)]
use medulla_handler_decide_policy::decide::stat_generation_cycle::CycleRun;
#[cfg(test)]
use medulla_handler_decide_policy::decide::stat_generation_cycle::Reembedder;

#[cfg(test)]
const ACTIVE: &str = "kg-cycle";
#[cfg(test)]
const SHADOW: &str = "kg-cycle-2";
pub const CELL: &str = "cell-embed";
/// Judged runs, and the shadow nodes they cite or reject.
#[cfg(test)]
const JUDGED: usize = 6;
/// Shadow nodes: the judged ones plus fillers; two default batches of 256.
#[cfg(test)]
const SHADOW_NODES: usize = 300;
#[cfg(test)]
const SHADOW_DIMS: usize = 384;

/// A deterministic embedder that counts how many texts it embedded.
#[cfg(test)]
struct Counting(AtomicUsize);

#[cfg(test)]
impl Reembedder for Counting {
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        self.0.fetch_add(texts.len(), Ordering::SeqCst);
        let hash = medulla_exec::exec::HashEmbedder::new(SHADOW_DIMS);
        texts.iter().map(|text| hash.embed(text)).collect()
    }
}

#[cfg(test)]
fn text_of(index: usize) -> String {
    match index {
        i if i < JUDGED => format!("p{i}"),
        i if i < 2 * JUDGED => format!("n{}", i - JUDGED),
        i => format!("filler-{i}"),
    }
}

/// The active generation (8 dimensions, embedded) and the shadow generation
/// (384 dimensions, its nodes present and not yet embedded).
#[cfg(test)]
async fn two_graphs(h: &Harness) {
    let rows = (0..JUDGED).flat_map(|i| {
        [
            (format!("p{i}"), axis(8, i, 1.0)),
            (format!("n{i}"), plus(axis(8, 6, 1.0), &axis(8, i, 0.1))),
        ]
    });
    graph_with(h, ACTIVE, "1", 8, rows.collect()).await;
    shadow_graph(h).await;
}

/// The shadow generation: its nodes durable, and not yet embedded.
#[cfg(test)]
async fn shadow_graph(h: &Harness) {
    graph_with(h, SHADOW, "2", SHADOW_DIMS, Vec::new()).await;
    let nodes = (0..SHADOW_NODES).map(|index| {
        let id = text_of(index);
        let props = json!({"type": "Doc", "text": id});
        (id, props)
    });
    h.seed_nodes(SHADOW, nodes.collect()).await;
}

/// The judged runs the receipt replays, each query embedded in both spaces.
#[cfg(test)]
async fn judged_items(h: &Harness) -> Vec<GenerationEvalItem> {
    let template = executed_template(h).await;
    let hash = medulla_exec::exec::HashEmbedder::new(SHADOW_DIMS);
    let mut items = Vec::new();
    for i in 0..JUDGED {
        let record_id = format!("cycle-{i}");
        clone_executed(h, &template, &record_id);
        let (n, p) = (format!("n{i}"), format!("p{i}"));
        let recorded = learn(h, "decider", attest(outcome(&record_id, &[&n, &p], &[&p]))).await;
        assert!(recorded.is_ok(), "{recorded:?}");
        evaluate_by(h, "evaluator", &record_id, true).await;
        let active = plus(axis(8, 6, 1.0), &axis(8, i, 0.5));
        let shadow = hash.embed(&p).unwrap();
        let to_q16 = |v: Vec<f32>| q16(&v.into_iter().map(f64::from).collect::<Vec<_>>());
        items.push(GenerationEvalItem {
            record_id,
            active_q16: to_q16(active),
            shadow_q16: to_q16(shadow),
        });
    }
    items
}

#[cfg(test)]
fn request(items: Vec<GenerationEvalItem>, max_batches: Option<u32>) -> GenerationCycleRequest {
    GenerationCycleRequest {
        model_ref: ModelRef {
            id: "m".to_string(),
            revision: "2".to_string(),
            dimension: SHADOW_DIMS as u32,
        },
        evaluation: GenerationEvalRequest {
            logical: ACTIVE.to_string(),
            active_graph: ACTIVE.to_string(),
            active_space: space_of("1", 8),
            shadow_graph: SHADOW.to_string(),
            shadow_space: space_of("2", SHADOW_DIMS),
            items: BoundedVec::new(items).unwrap(),
            top_k: 5,
            min_eval_items: 5,
            max_score_psi_q16: 64 << 16,
        },
        capacity_cell: CELL.to_string(),
        max_batches,
        index_adapter: None,
    }
}

/// The verified carrier's tenant scope of `TENANT`: the partition a served
/// cycle keeps its job, its lease, its receipts and its pointer in, and the one
/// the `decision_pointers` view reads.
#[cfg(test)]
fn served_scope() -> String {
    medulla_types::tenant_identity::tenant_scope_of(TENANT)
}

#[cfg(test)]
async fn cycle(
    h: &Harness,
    request: &GenerationCycleRequest,
) -> Result<Box<GenerationCycleJob>, String> {
    let write = LearningWrite::RunGenerationCycle {
        request: Box::new(request.clone()),
    };
    match learn(h, "decider", write).await? {
        LearningRecorded::Cycle(job) => Ok(job),
        other => panic!("cycle: {other:?}"),
    }
}

/// A durable capacity ledger with one embedding cell, installed in the served
/// state. The returned backend is the ledger the lease is read from.
#[cfg(test)]
async fn with_ledger(h: &Harness, dir: &std::path::Path) -> std::sync::Arc<RedbBackend> {
    with_ledger_class(h, dir, ACTIVE, CapacityResourceClass::LlmEmbedding).await
}

/// A durable capacity ledger whose one cell is of `class`, held in the
/// partition of `logical`: the logical graph a cycle leases under.
pub async fn with_ledger_class(
    h: &Harness,
    dir: &std::path::Path,
    logical: &str,
    class: CapacityResourceClass,
) -> std::sync::Arc<RedbBackend> {
    let backend = std::sync::Arc::new(
        RedbBackend::open_with_shards(dir.to_str().unwrap().to_string(), 16, 1).unwrap(),
    );
    backend
        .commit_capacity_lease(
            &medulla_kernel::persist::sanitize(logical),
            Method::UpdateCapacityCell {
                request: CapacityCellUpdateRequest {
                    schema_version: NativeControlSchemaVersion::V1,
                    cell: CapacityCell {
                        cell_id: CELL.into(),
                        parent_id: None,
                        resource_class: class,
                        capacity: 8,
                        reserved_floor: 0,
                        epoch: 1,
                        policy_digest: "d".repeat(64),
                        updated_at_ms: 0,
                        throttle: None,
                    },
                    expected_epoch: None,
                    now_ms: 1,
                },
            },
        )
        .await
        .unwrap();
    h.state.write().await.persistence = Some(backend.clone());
    backend
}

#[cfg(test)]
async fn pointer_rows(h: &Harness) -> Vec<Vec<serde_json::Value>> {
    sql(
        h,
        "decider",
        "SELECT transition, active FROM decision_pointers ORDER BY seq",
    )
    .await
}

/// Verifies MEDULLA-DECISION-ENGINE-R174.1 and R174.2: a cycle publishes,
/// re-embeds in checkpointed batches, evaluates and activates exactly once.
// spec: MEDULLA-DECISION-ENGINE-R174.1
// spec: MEDULLA-DECISION-ENGINE-R174.2
// spec: MEDULLA-DECISION-ENGINE-R174.6
#[tokio::test]
async fn cycle_publishes_reembeds_evaluates_and_activates() {
    #[cfg(any(feature = "security", feature = "raft"))]
    let _env_guard = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let ledger = tempfile::tempdir().unwrap();
    with_ledger(&h, ledger.path()).await;
    two_graphs(&h).await;
    let items = judged_items(&h).await;

    let first = cycle(&h, &request(items.clone(), Some(1))).await.unwrap();
    assert_eq!(first.cycle.state(), GenerationCycleState::Reembedding);
    assert_eq!(
        (first.batches, first.reembedded_nodes, first.next_node),
        (1, 256, 256)
    );
    assert!(first.receipt.is_none());
    assert!(pointer_rows(&h).await.is_empty(), "nothing is served yet");

    let done = cycle(&h, &request(items.clone(), None)).await.unwrap();
    assert_eq!(done.cycle.state(), GenerationCycleState::Activated);
    assert_eq!(
        (done.batches, done.reembedded_nodes),
        (2, SHADOW_NODES as u64)
    );
    assert_eq!(
        done.job_id, first.job_id,
        "one job per graph and model revision"
    );
    assert_eq!(
        pointer_rows(&h).await,
        vec![vec![json!("activated"), json!(true)]]
    );

    let replay = cycle(&h, &request(items, None)).await.unwrap();
    assert_eq!(*replay, *done, "a finished cycle is a replay");
    assert_eq!(pointer_rows(&h).await.len(), 1, "the pointer moved once");
}

/// Verifies MEDULLA-DECISION-ENGINE-R174.2: a resumed cycle embeds each node
/// once and activates once.
// spec: MEDULLA-DECISION-ENGINE-R174.2
#[tokio::test(flavor = "multi_thread")]
async fn resume_activates_once() {
    #[cfg(any(feature = "security", feature = "raft"))]
    let _env_guard = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let ledger = tempfile::tempdir().unwrap();
    with_ledger(&h, ledger.path()).await;
    two_graphs(&h).await;
    let items = judged_items(&h).await;
    let verified = VerifiedRequestContext::verified_for_test_in_tenant("decider", TENANT);
    let reader = LogReader::of(&verified);
    let active = graph_vectors(&h.state, &verified, ACTIVE).await.unwrap();
    let shadow = graph_vectors(&h.state, &verified, SHADOW).await.unwrap();
    let gens = Generations {
        active: &active,
        shadow: &shadow,
    };
    let ctx = ExecutionContext {
        store: &h.store,
        tenant_id: TENANT,
        now_ms: 1_000,
        server_secret: b"cycle-test-secret",
        matched: &[],
        designation: None,
        reader: None,
        assistant_profile: None,
        observation_windows: None,
        type_digest: None,
        recommend_catalog: None,
        defect_triage: None,
    };
    let embedder = Counting(AtomicUsize::new(0));
    let commits = EmbeddingCommits::new(&h.state, &verified, 1).unwrap();
    let run = CycleRun {
        ctx: &ctx,
        reader: &reader,
        gens: &gens,
        embedder: &embedder,
        commits: &commits,
        index: None,
        tenant: &served_scope(),
        lease_id: None,
        batch_nodes: 100,
    };
    let request = request(items, Some(1));
    let mut states = Vec::new();
    for _ in 0..6 {
        let LearningRecorded::Cycle(job) =
            tokio::task::block_in_place(|| run_cycle(&run, &request)).unwrap()
        else {
            panic!("a cycle answers with its job");
        };
        states.push(job.cycle.state());
    }
    assert_eq!(
        states,
        vec![
            GenerationCycleState::Reembedding,
            GenerationCycleState::Reembedding,
            GenerationCycleState::Activated,
            GenerationCycleState::Activated,
            GenerationCycleState::Activated,
            GenerationCycleState::Activated,
        ],
        "100 + 100 + 100 nodes, then evaluation and activation on the third resume"
    );
    assert_eq!(
        embedder.0.load(Ordering::SeqCst),
        SHADOW_NODES,
        "a resume continues from the checkpoint and never re-embeds a node"
    );
    assert_eq!(
        pointer_rows(&h).await,
        vec![vec![json!("activated"), json!(true)]]
    );
}

/// Verifies MEDULLA-DECISION-ENGINE-R174.2: the embeddings of a cycle are in the durable
/// graph. A store reopened from its directory holds every one, at the version the serving
/// graph stood at.
// spec: MEDULLA-DECISION-ENGINE-R174.2
#[tokio::test]
async fn reembedded_vectors_survive_a_reopen() {
    #[cfg(any(feature = "security", feature = "raft"))]
    let _env_guard = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let ledger = tempfile::tempdir().unwrap();
    let backend = with_ledger(&h, ledger.path()).await;
    two_graphs(&h).await;
    let items = judged_items(&h).await;
    let served = h
        .state
        .read()
        .await
        .registry
        .get(SHADOW)
        .unwrap()
        .core
        .clone();

    // One batch: the checkpoint names 256 nodes, and exactly those are durable.
    let first = cycle(&h, &request(items.clone(), Some(1))).await.unwrap();
    assert_eq!(first.next_node, 256);
    let shadow = medulla_kernel::persist::sanitize(SHADOW);
    let (durable, version) = backend
        .read_authoritative_graph_snapshot(&shadow)
        .await
        .unwrap()
        .expect("the shadow graph is durable");
    assert_eq!(durable.semantic_store.len(), 256);
    assert_eq!(served.version(), version);

    let done = cycle(&h, &request(items, None)).await.unwrap();
    assert_eq!(done.cycle.state(), GenerationCycleState::Activated);
    let served_version = served.version();

    // The store is closed with its last reference and opened again from its directory.
    drop(h);
    drop(backend);
    let reopened =
        RedbBackend::open_with_shards(ledger.path().to_str().unwrap().to_string(), 16, 1).unwrap();
    let (durable, version) = reopened
        .read_authoritative_graph_snapshot(&shadow)
        .await
        .unwrap()
        .expect("the shadow graph is durable");
    assert_eq!(version, served_version);
    assert_eq!(durable.semantic_store.len(), SHADOW_NODES);
    for index in [0, 255, 256, SHADOW_NODES - 1] {
        let id = text_of(index);
        let stored = durable.semantic_store.get_embedding(&id);
        assert!(stored.is_some(), "{id} has no durable embedding");
        assert_eq!(stored, served.semantic_store.read().get_embedding(&id));
    }
}

/// Verifies MEDULLA-DECISION-ENGINE-R174.3: a submitted cycle creates its job
/// and holds a background capacity lease from before its first batch, and
/// another tenant sees neither.
// spec: MEDULLA-DECISION-ENGINE-R174.3
#[tokio::test]
async fn submit_creates_a_job_and_holds_a_lease() {
    #[cfg(any(feature = "security", feature = "raft"))]
    let _env_guard = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let ledger = tempfile::tempdir().unwrap();
    let backend = with_ledger(&h, ledger.path()).await;
    two_graphs(&h).await;
    let items = judged_items(&h).await;

    let job = cycle(&h, &request(items.clone(), Some(1))).await.unwrap();
    assert_eq!(job.cycle.state(), GenerationCycleState::Reembedding);
    let lease = job.lease_id.clone().expect("the job holds a lease");
    let status = backend
        .read_capacity_status(
            &medulla_kernel::persist::sanitize(ACTIVE),
            &CapacityStatusRequest {
                cells_cursor: None,
                schema_version: NativeControlSchemaVersion::V1,
                tenant_ref: served_scope(),
                cell_id: Some(CELL.into()),
                lease_id: None,
                max_count: 10,
                cursor: None,
            },
        )
        .await
        .unwrap();
    assert!(
        format!("{status:?}").contains(&lease),
        "the ledger holds the job's lease: {status:?}"
    );
    let key = medulla_handler_decide_policy::decide::stat_generation_cycle::job_key(&job.job_id);
    assert!(h
        .store
        .decision_artifact(&served_scope(), &key)
        .unwrap()
        .is_some());
    assert!(
        h.store
            .decision_artifact("other-tenant", &key)
            .unwrap()
            .is_none(),
        "another tenant has no such job"
    );

    let foreign = DecisionLogOp::Learn {
        tenant_id: "other-tenant".to_string(),
        write: LearningWrite::RunGenerationCycle {
            request: Box::new(request(items, Some(1))),
        },
    };
    let refused = decode::<LearningRecorded>(
        medulla_handler_decide_execution_answer_tests::decide::stat_tests::log_tests::log_op(
            &h, "decider", foreign,
        )
        .await,
    );
    assert!(refused.unwrap_err().starts_with("ACCESS_DENIED"));
}

/// Verifies MEDULLA-DECISION-ENGINE-R174.5: the receipt of an activated cycle
/// holds the model revision, the re-embedded node count, the comparison
/// metrics and the pointer before and after.
// spec: MEDULLA-DECISION-ENGINE-R174.5
#[tokio::test]
async fn receipt_holds_model_counts_metrics_and_pointers() {
    #[cfg(any(feature = "security", feature = "raft"))]
    let _env_guard = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let ledger = tempfile::tempdir().unwrap();
    with_ledger(&h, ledger.path()).await;
    two_graphs(&h).await;
    let items = judged_items(&h).await;

    let job = cycle(&h, &request(items, None)).await.unwrap();
    let receipt = job.receipt.expect("an activated cycle holds its receipt");
    assert_eq!(receipt.model_ref.revision, "2");
    assert_eq!(receipt.reembedded_nodes, SHADOW_NODES as u64);
    let metrics = &receipt.evaluation.receipt;
    assert!(metrics.passed, "{metrics:?}");
    assert_eq!(
        (metrics.n_eval, metrics.wins),
        (JUDGED as u64, JUDGED as u64)
    );
    assert!(metrics.shadow_mrr_q16 > metrics.active_mrr_q16);
    assert_eq!(metrics.shadow_embedded, SHADOW_NODES as u64);
    assert_eq!(
        job.cycle.receipt_digest.as_deref(),
        Some(receipt.evaluation.receipt_digest.as_str())
    );
    assert_eq!(receipt.pointer_before, None);
    assert_eq!(receipt.pointer_after.as_deref(), Some(SHADOW));
}

/// Moves the logical graph's pointer to another generation while the cycle
/// re-embeds, as a concurrent operator would.
#[cfg(test)]
struct MovesPointer<'a>(&'a medulla_persistence_records::agent_library::AgentLibraryStore);

#[cfg(test)]
impl Reembedder for MovesPointer<'_> {
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        use medulla_handler_decide_ladder::decide::stat_generation::generation_pointer;
        use {
            medulla_handler_decide_ladder::decide::stat_pointer::activate,
            medulla_handler_decide_ladder::decide::stat_pointer::PointerMove,
            medulla_handler_decide_ladder::decide::stat_pointer::Qualified,
        };
        let at = PointerMove {
            tenant: &served_scope(),
            key: generation_pointer(ACTIVE),
            principal: "operator",
            now_ms: 5,
        };
        let other = Qualified {
            target: "kg-other".to_string(),
            receipt_digest: "sha256:other".to_string(),
        };
        activate(self.0, &at, &other)?;
        let hash = medulla_exec::exec::HashEmbedder::new(SHADOW_DIMS);
        texts.iter().map(|text| hash.embed(text)).collect()
    }
}

/// Verifies MEDULLA-DECISION-ENGINE-R174.4: each refusal returns its code and
/// leaves the active pointer unchanged.
// spec: MEDULLA-DECISION-ENGINE-R174.4
#[tokio::test(flavor = "multi_thread")]
async fn refusal_codes() {
    #[cfg(any(feature = "security", feature = "raft"))]
    let _env_guard = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let ledger = tempfile::tempdir().unwrap();
    with_ledger(&h, ledger.path()).await;
    two_graphs(&h).await;
    let items = judged_items(&h).await;
    let declared = medulla_protocol_contracts::error_registry::declared_error_code;

    // A caller without admin:decision-head.
    let stranger = DecisionLogOp::Learn {
        tenant_id: TENANT.to_string(),
        write: LearningWrite::RunGenerationCycle {
            request: Box::new(request(items.clone(), None)),
        },
    };
    let refused = decode::<LearningRecorded>(
        medulla_handler_decide_execution_answer_tests::decide::stat_tests::log_tests::log_op(
            &h, "stranger", stranger,
        )
        .await,
    );
    assert!(refused.unwrap_err().starts_with("ACCESS_DENIED"));

    // A model of another dimension than the shadow generation.
    let mut wrong = request(items.clone(), None);
    wrong.model_ref.dimension = 8;
    let refused = cycle(&h, &wrong).await.unwrap_err();
    assert!(
        refused.starts_with("GENERATION_DIMENSION_MISMATCH"),
        "{refused}"
    );
    assert!(declared("GENERATION_DIMENSION_MISMATCH"));

    // A failing receipt ends the cycle `rejected`, with its code recorded.
    let mut failing = request(items.clone(), None);
    failing.evaluation.min_eval_items = 100;
    let rejected = cycle(&h, &failing).await.unwrap();
    assert_eq!(rejected.cycle.state(), GenerationCycleState::Rejected);
    assert_eq!(
        rejected.rejection.as_deref(),
        Some("GENERATION_RECEIPT_FAILED")
    );
    assert!(rejected.receipt.is_none());
    assert!(declared("GENERATION_RECEIPT_FAILED"));
    assert!(
        pointer_rows(&h).await.is_empty(),
        "no refusal moved the pointer"
    );

    // A pointer that moved during the cycle is a conflict, never overwritten.
    let verified = VerifiedRequestContext::verified_for_test_in_tenant("decider", TENANT);
    let reader = LogReader::of(&verified);
    let active = graph_vectors(&h.state, &verified, ACTIVE).await.unwrap();
    let shadow = graph_vectors(&h.state, &verified, SHADOW).await.unwrap();
    let gens = Generations {
        active: &active,
        shadow: &shadow,
    };
    let ctx = ExecutionContext {
        store: &h.store,
        tenant_id: TENANT,
        now_ms: 1_000,
        server_secret: b"cycle-test-secret",
        matched: &[],
        designation: None,
        reader: None,
        assistant_profile: None,
        observation_windows: None,
        type_digest: None,
        recommend_catalog: None,
        defect_triage: None,
    };
    let embedder = MovesPointer(&h.store);
    let commits = EmbeddingCommits::new(&h.state, &verified, 1).unwrap();
    let run = CycleRun {
        ctx: &ctx,
        reader: &reader,
        gens: &gens,
        embedder: &embedder,
        commits: &commits,
        index: None,
        tenant: &served_scope(),
        lease_id: None,
        batch_nodes: 512,
    };
    let mut racing = request(items, None);
    racing.model_ref.revision = "3".to_string();
    let conflict = match tokio::task::block_in_place(|| run_cycle(&run, &racing)) {
        Err(error) => error,
        Ok(_) => panic!("a moved pointer is refused"),
    };
    assert!(
        conflict.starts_with("GENERATION_POINTER_CONFLICT"),
        "{conflict}"
    );
    assert!(declared("GENERATION_POINTER_CONFLICT"));
    assert_eq!(
        pointer_rows(&h).await,
        vec![vec![json!("activated"), json!(true)]],
        "only the operator's move is recorded"
    );
    let (_, pointer) = medulla_persistence_records::decision_jobs::read_pointer(
        &h.store,
        &served_scope(),
        &medulla_handler_decide_ladder::decide::stat_generation::generation_pointer(ACTIVE),
    )
    .unwrap();
    assert_eq!(pointer.target(), Some("kg-other"));
}

/// Verifies DECISIONS GEN-BOOTSTRAP: a logical graph with no incumbent
/// generation takes the bootstrap edge. The first generation activates without
/// an evaluation, the receipt records verdict `bootstrap` with the model, the
/// space digest and the item count, and a request that asks for an evaluation
/// is not refused.
// spec: MEDULLA-DECISION-ENGINE-R174.1
// spec: MEDULLA-DECISION-ENGINE-R174.10
#[tokio::test]
async fn first_generation_bootstraps_without_an_evaluation() {
    #[cfg(any(feature = "security", feature = "raft"))]
    let _env_guard = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;
    let ledger = tempfile::tempdir().unwrap();
    with_ledger(&h, ledger.path()).await;
    h.state
        .write()
        .await
        .registry
        .create_graph(
            ACTIVE,
            medulla_protocol_contracts::support_04::GraphType::Team,
            None,
        )
        .unwrap();
    shadow_graph(&h).await;
    // The request still asks for an evaluation (`min_eval_items` of 5, no items).
    let done = cycle(&h, &request(Vec::new(), None)).await.unwrap();
    assert_eq!(done.cycle.state(), GenerationCycleState::Activated);
    assert_eq!(done.reembedded_nodes, SHADOW_NODES as u64);
    assert!(
        done.receipt.is_none(),
        "no comparison ran, so no evaluation is held"
    );
    let digest = done.cycle.receipt_digest.clone().unwrap();
    let bytes = h
        .store
        .decision_artifact(&served_scope(), &format!("generation-bootstrap:{digest}"))
        .unwrap()
        .expect("the bootstrap receipt is stored under its digest");
    let receipt: medulla_decision_types::decision::statistical::retrieval_generation::GenerationBootstrapReceipt =
        medulla_persistence_records::decision_jobs::decode_artifact(&bytes, "bootstrap").unwrap();
    assert_eq!(receipt.verdict, "bootstrap");
    assert_eq!(receipt.items, SHADOW_NODES as u64);
    assert_eq!(receipt.model_ref.revision, "2");
    assert_eq!(receipt.space_digest, space_of("2", SHADOW_DIMS));
    assert_eq!(
        pointer_rows(&h).await,
        vec![vec![json!("activated"), json!(true)]]
    );
    let (_, pointer) = medulla_persistence_records::decision_jobs::read_pointer(
        &h.store,
        &served_scope(),
        &medulla_handler_decide_ladder::decide::stat_generation::generation_pointer(ACTIVE),
    )
    .unwrap();
    assert_eq!(pointer.target(), Some(SHADOW));
}
