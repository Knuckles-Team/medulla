//! MEDULLA-DECISION-ENGINE-R135.3, R135.4: a successful run is committed
//! through `DecisionLog` (`DecisionLogOp::RunRecord`) and looked up through
//! `Decide` (`QuestionKind::ProgramLookup`). `Decide` writes nothing; every
//! refusal stores nothing; another tenant's program is never read.

use super::*;
use medulla_decision_program_types::decision::program_store::own_signature;
#[cfg(test)]
use medulla_decision_program_types::decision::program_store::program_key;
#[cfg(test)]
use medulla_decision_program_types::decision::program_store::program_node_id;
#[cfg(test)]
use medulla_decision_program_types::decision::program_store::CompiledProgram;
#[cfg(test)]
use medulla_decision_program_types::decision::program_store::RunRecord;
use medulla_decision_program_types::decision::program_store::RunRecordStored;
#[cfg(test)]
use medulla_decision_program_types::decision::program_store::StoredRun;
#[cfg(test)]
use medulla_decision_program_types::decision::program_store::TraceSource;
#[cfg(test)]
use medulla_decision_program_types::decision::program_store::COMPILED_FROM;
#[cfg(test)]
use medulla_decision_statistical_types::decision::record::premise::PremiseClass;
#[cfg(test)]
use medulla_decision_types::decision::record::ResolutionKind;
#[cfg(test)]
use medulla_persistence_records::decision_jobs::encode_artifact;
use medulla_server_api::api::persistence::PersistenceBackend;
#[cfg(test)]
use medulla_types::evidence_class::EvidenceClass;
use {
    medulla_decision_statistical_types::decision::run_governance::RunOutcome,
    medulla_decision_statistical_types::decision::run_governance::RunTraceRecord,
    medulla_decision_statistical_types::decision::run_governance::StepKind,
    medulla_decision_statistical_types::decision::run_governance::StepOutcome,
    medulla_decision_statistical_types::decision::run_governance::TraceArgument,
    medulla_decision_statistical_types::decision::run_governance::TraceScalar,
    medulla_decision_statistical_types::decision::run_governance::TraceStep,
};

#[cfg(test)]
const FOREIGN: &str = "tenant-foreign";
const SIGNATURE: &str = "summarize-report";

pub fn trace(run_id: &str, outcome: RunOutcome, steps: usize, title: &str) -> RunTraceRecord {
    let make = |index: usize| TraceStep {
        index: index as u32,
        kind: StepKind::ToolCall,
        action_ref: format!("tools/t{index}"),
        outcome: StepOutcome::Ok,
        arguments: BoundedVec::new(vec![
            TraceArgument {
                name: "title".into(),
                value: TraceScalar::Text(title.into()),
            },
            TraceArgument {
                name: "limit".into(),
                value: TraceScalar::Int(10),
            },
        ])
        .unwrap(),
    };
    RunTraceRecord {
        schema_version: 1,
        run_id: run_id.into(),
        task_signature: SIGNATURE.into(),
        model_id: "model-1".into(),
        steps: BoundedVec::new((0..steps).map(make).collect()).unwrap(),
        outcome,
        started_at_ms: 1,
    }
}

/// The graph the source `RunTrace` nodes and workflows live in.
pub const GRAPH: &str = "run-graph";

pub(super) fn trace_node_id(run_id: &str) -> String {
    format!("trace:{run_id}")
}

/// A served harness whose principals are provisioned, with one graph and a
/// durable MutationBatch backend: a run record's program node and its link are
/// graph facts, committed through the durable path.
pub struct Fixture {
    pub h: Harness,
    pub core: Arc<medulla_graph_core::graph::GraphCore>,
    backend: Arc<medulla_persistence::redb_backend::RedbBackend>,
}

/// A lexical stand-in for a semantic embedder: one hashed bag-of-words vector per text, so two
/// phrasings that share words are near and unrelated ones are not. The production hash embedder
/// is pure text-hash noise, which cannot rank phrasings; a composition that needs a semantic
/// answer injects its own embedder, and this is the test composition's.
pub struct LexicalEmbedder {
    space: medulla_index_types::embedding::EmbeddingSpaceRef,
}

impl Default for LexicalEmbedder {
    fn default() -> Self {
        Self::new()
    }
}

impl LexicalEmbedder {
    const DIMS: usize = 128;

    pub fn new() -> Self {
        let space = medulla_index_types::embedding::EmbeddingSpaceRef::pinned(
            "test-lexical",
            "configured",
            medulla_query_types::solve_scalar::digest_text("test/lexical-model/v1", &"bag"),
            medulla_query_types::solve_scalar::digest_text("test/lexical-prep/v1", &"words"),
            Self::DIMS,
            true,
        )
        .expect("a pinned test space");
        Self { space }
    }
}

impl medulla_semantic_index::semantic::EmbeddingProvider for LexicalEmbedder {
    fn space(&self) -> &medulla_index_types::embedding::EmbeddingSpaceRef {
        &self.space
    }

    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        Ok(texts
            .iter()
            .map(|text| {
                let mut vector = vec![0.0_f32; Self::DIMS];
                for word in text
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|word| !word.is_empty())
                {
                    let hash = word
                        .to_lowercase()
                        .bytes()
                        .fold(0xcbf29ce484222325_u64, |h, b| {
                            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
                        });
                    vector[(hash % Self::DIMS as u64) as usize] += 1.0;
                }
                let norm = vector.iter().map(|v| v * v).sum::<f32>().sqrt().max(1.0);
                vector.iter().map(|v| v / norm).collect()
            })
            .collect())
    }
}

impl Fixture {
    pub async fn new() -> Self {
        let mut isolation = ServerState::test_isolation("recorder");
        isolation.register_agent(medulla_identity_core_types::acl::AgentIdentity {
            agent_id: "decider".into(),
            role: medulla_identity_core_types::acl::AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        });
        let h = Harness::with_isolation(isolation).await;
        let dir = h._dir.path().join("durable");
        let backend = Arc::new(
            medulla_persistence::redb_backend::RedbBackend::open_with_shards(
                dir.to_str().unwrap().to_string(),
                16,
                1,
            )
            .unwrap(),
        );
        let core = {
            let mut guard = h.state.write().await;
            guard.persistence = Some(backend.clone());
            // The composition's embedder of program text is injected, not read from the process.
            let _ = guard
                .seams
                .program_embedder
                .set(Arc::new(LexicalEmbedder::new()));
            guard
                .registry
                .create_graph(
                    GRAPH,
                    medulla_protocol_types_result_contract::support_04::GraphType::Team,
                    None,
                )
                .unwrap();
            guard.registry.get(GRAPH).unwrap().core.clone()
        };
        Self { h, core, backend }
    }

    /// Commit the `RunTrace` receipt node of `trace`, owned by `owner`, through
    /// the durable graph path, as the run's terminal commit leaves it: the
    /// program's `compiled_from` edge needs a durable endpoint.
    pub async fn add_trace_node(&self, trace: &RunTraceRecord, owner: &str) -> String {
        static BATCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = trace_node_id(&trace.run_id);
        let props = serde_json::json!({
            "type": "RunTrace",
            "kind": "run_trace",
            "run_trace": serde_json::to_value(trace).unwrap(),
            "_owner": owner,
            "_visibility": "private",
        });
        let persistence: Arc<dyn PersistenceBackend> = self.backend.clone();
        let sequence = BATCH.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let batch_id = format!("test-trace-node:{id}:{sequence}");
        medulla_server_mutation::mutation_batch::commit_internal_graph_methods_with_nonce(
            medulla_server_mutation::mutation_batch::InternalGraphCommitRequest::new(
                Some(&persistence),
                &self.core,
                medulla_server_mutation::mutation_batch::CommitOrigin {
                    request_id: sequence,
                    principal: Some(owner),
                },
                medulla_server_mutation::mutation_batch::CommitScope {
                    tenant: medulla_mutation_types::mutation_scope::RESERVED_SYSTEM_TENANT,
                    graph: GRAPH,
                },
                &batch_id,
                vec![medulla_protocol_types::protocol::Method::AddNode {
                    node_id: id.clone(),
                    properties_msgpack: rmp_serde::to_vec_named(&props).unwrap(),
                }],
                &medulla_protocol_types_result_contract::support_04::ResultPayload::Bool(true),
            ),
        )
        .await
        .expect("the trace node commits durably");
        id
    }

    #[cfg(test)]
    fn props(&self, id: &str) -> serde_json::Value {
        rmp_serde::from_slice(&self.core.get_node_properties(id).expect("node exists")).unwrap()
    }

    /// The nodes and edges the durable backend holds for `GRAPH`.
    #[cfg(test)]
    async fn durable(&self) -> (Vec<String>, Vec<(String, String)>) {
        let (snapshot, _) = self
            .backend
            .read_authoritative_graph_snapshot(&medulla_kernel::persist::sanitize(GRAPH))
            .await
            .unwrap()
            .expect("the run record committed a durable image");
        (
            snapshot.nodes.iter().map(|(id, _)| id.clone()).collect(),
            snapshot
                .edges
                .iter()
                .map(|(a, b, _)| (a.clone(), b.clone()))
                .collect(),
        )
    }
}

impl std::ops::Deref for Fixture {
    type Target = Harness;

    fn deref(&self) -> &Harness {
        &self.h
    }
}

#[cfg(test)]
pub(super) fn run_record_op(trace: RunTraceRecord) -> DecisionLogOp {
    let source = TraceSource {
        graph: GRAPH.to_string(),
        node_id: trace_node_id(&trace.run_id),
    };
    run_record_op_from(trace, source)
}

#[cfg(test)]
fn run_record_op_from(trace: RunTraceRecord, source: TraceSource) -> DecisionLogOp {
    DecisionLogOp::RunRecord {
        tenant_id: TENANT.to_string(),
        record: RunRecord::CompiledProgram {
            trace,
            policy: DecisionPolicyRef::Default,
            source,
            reusable: false,
            plan_binding: None,
            preplan_receipt: None,
            phrasings: Default::default(),
            match_threshold_micros: None,
        },
    }
}

/// The compiled program a committed run record stored.
#[cfg(test)]
fn program_of(stored: &RunRecordStored) -> CompiledProgram {
    match &stored.stored {
        StoredRun::CompiledProgram { program, .. } => program.clone(),
        other => panic!("a program record, got {other:?}"),
    }
}

/// `signature` as the programs of the test caller of `tenant` are kept.
pub fn own_of(tenant: &str, signature: &str) -> String {
    own_signature(&caller_of(tenant), signature)
}

fn caller_of(tenant: &str) -> String {
    medulla_server_api_knob_config::authority_context::VerifiedRequestContext::verified_for_test_in_tenant(
        "decider", tenant,
    )
    .principal_persistence_id()
}

pub async fn commit_op(f: &Fixture, op: DecisionLogOp) -> Result<RunRecordStored, String> {
    decode(
        medulla_h_decide_execution_answer_tests::decide::stat_tests::log_tests::log_op(
            &f.h, "decider", op,
        )
        .await,
    )
}

/// Commit `trace` after its receipt node is in the graph, as the terminal
/// commit leaves it.
#[cfg(test)]
async fn commit_run(f: &Fixture, trace: RunTraceRecord) -> Result<RunRecordStored, String> {
    f.add_trace_node(&trace, "recorder").await;
    commit_op(f, run_record_op(trace)).await
}

pub fn lookup_request(h: &Harness, signature: Option<&str>) -> DecideRequest {
    let (schema, _) = publish_route_schema(h);
    let params = signature
        .map(|text| {
            vec![TypedParam {
                name: "task_signature".to_string(),
                value: TypedValue::Text(text.to_string()),
            }]
        })
        .unwrap_or_default();
    declared_request(
        &schema,
        TENANT,
        QuestionKind::ProgramLookup,
        "program",
        DecisionPolicyRef::Default,
        params,
    )
}

/// The program the answer carries, or the abstain codes it names.
#[cfg(test)]
fn answered(record: &StatisticalDecisionRecord) -> Result<CompiledProgram, Vec<String>> {
    match &record.outcome {
        StatisticalOutcome::Advisory { scores, .. } => {
            let id = &scores.as_slice()[0].option_id;
            let body = id.strip_prefix("program:").expect("a program answer");
            Ok(serde_json::from_str(body).expect("the answer carries the program"))
        }
        StatisticalOutcome::Abstained { reasons } => Err(reasons
            .iter()
            .map(|reason| match reason {
                medulla_decision_types::decision::record::AbstainReason::Family {
                    code, ..
                } => code.as_str().to_string(),
                other => panic!("unexpected abstain reason {other:?}"),
            })
            .collect()),
        other => panic!("unexpected outcome {other:?}"),
    }
}

#[cfg(test)]
fn stored_rows(h: &Harness, tenant: &str) -> usize {
    h.store
        .decision_rows(tenant, "run_record/")
        .collect::<Result<Vec<_>, String>>()
        .unwrap()
        .len()
}

#[cfg(test)]
fn lookup_in(
    h: &Harness,
    tenant: &str,
    signature: &str,
) -> Result<StatisticalDecisionRecord, String> {
    let schema = publish_route_schema_in(h, tenant);
    let request = declared_request(
        &schema,
        tenant,
        QuestionKind::ProgramLookup,
        "program",
        DecisionPolicyRef::Default,
        vec![TypedParam {
            name: "task_signature".to_string(),
            value: TypedValue::Text(signature.to_string()),
        }],
    );
    let ctx = medulla_h_decide_base::decide::stat_executor::ExecutionContext {
        store: h.store.as_ref(),
        tenant_id: tenant,
        now_ms: 1_000,
        server_secret: b"decide-stat-test-secret",
        matched: &[],
        designation: None,
        reader: None,
        assistant_profile: None,
        observation_windows: None,
        type_digest: None,
        recommend_catalog: None,
        defect_triage: None,
    };
    medulla_h_decide::decide::stat_decide::decide_blocking(
        &ctx,
        &request,
        None,
        0,
        caller_of(tenant),
        std::time::Instant::now(),
    )
    .map(|batch| batch.records.as_slice()[0].clone())
}

// spec: MEDULLA-DECISION-ENGINE-R135.3
#[tokio::test]
async fn decide_routes_program_lookup() {
    let h = Fixture::new().await;

    // Nothing is committed: the lookup abstains and `Decide` stored nothing.
    let batch = decide(&h, lookup_request(&h, Some(SIGNATURE)))
        .await
        .unwrap();
    assert_eq!(
        answered(&batch.records.as_slice()[0]),
        Err(vec!["NO_PROGRAM".to_string()])
    );
    assert_eq!(stored_rows(&h, TENANT), 0);

    // The commit goes through `DecisionLog` and is the only write.
    let stored = commit_run(&h, trace("run-1", RunOutcome::Succeeded, 3, "weekly"))
        .await
        .unwrap();
    assert!(!stored.replayed);
    assert_eq!(stored.key, program_key(&own_of(TENANT, SIGNATURE)));
    assert_eq!(stored_rows(&h, TENANT), 2); // the program and its match index (R135.16.3)

    // The served lookup returns the committed program, equal field for field.
    let batch = decide(&h, lookup_request(&h, Some(SIGNATURE)))
        .await
        .unwrap();
    let record = &batch.records.as_slice()[0];
    assert_eq!(answered(record), Ok(program_of(&stored).clone()));
    assert_eq!(record.question.kind, QuestionKind::ProgramLookup);
    assert_eq!(record.resolution_kind, ResolutionKind::Constraint);
    assert_eq!(record.evidence_class, EvidenceClass::Observation);
    assert_eq!(stored_rows(&h, TENANT), 2, "Decide wrote nothing");

    // The premises (R135.5) name the signature, the counts and the source run.
    let premise = |fact: &str| record.premises.iter().find(|p| p.fact == fact);
    for fact in [
        "program.task_signature=summarize-report",
        "program.step_count=3",
        "program.parameter_count=2",
        "program.source_run_id=run-1",
    ] {
        let found = premise(fact).unwrap_or_else(|| panic!("premise {fact} is missing"));
        assert_eq!(found.class, PremiseClass::Claim);
    }
    assert!(record
        .premises
        .iter()
        .any(|p| p.fact.starts_with("knob:program.max_steps=")));

    // A retry with equal content answers the stored row; other content under
    // the key refuses IDEMPOTENCY_CONFLICT and leaves the row as it was.
    let again = commit_run(&h, trace("run-1", RunOutcome::Succeeded, 3, "weekly"))
        .await
        .unwrap();
    assert!(again.replayed);
    assert_eq!(program_of(&again), program_of(&stored));
    let conflict = commit_run(&h, trace("run-2", RunOutcome::Succeeded, 3, "weekly"))
        .await
        .unwrap_err();
    assert!(conflict.starts_with("IDEMPOTENCY_CONFLICT"), "{conflict}");
    assert_eq!(stored_rows(&h, TENANT), 2);

    // Another tenant's program is never returned: the same signature stored
    // under a foreign tenant is invisible here, and visible to its own tenant.
    let foreign = CompiledProgram {
        source_run_id: Some("run-foreign".into()),
        ..program_of(&stored).clone()
    }
    .sealed();
    h.store
        .put_decision_artifacts(
            FOREIGN,
            &[(
                program_key(&own_of(FOREIGN, SIGNATURE)),
                encode_artifact(&foreign).unwrap(),
            )],
        )
        .unwrap();
    assert_eq!(
        answered(&lookup_in(&h, TENANT, SIGNATURE).unwrap()),
        Ok(program_of(&stored))
    );
    assert_eq!(
        answered(&lookup_in(&h, FOREIGN, SIGNATURE).unwrap()),
        Ok(foreign)
    );
    assert_eq!(
        answered(&lookup_in(&h, FOREIGN, "never-compiled").unwrap()),
        Err(vec!["NO_PROGRAM".to_string()])
    );
}

// spec: MEDULLA-DECISION-ENGINE-R135.5
#[tokio::test]
async fn program_links_source_trace() {
    let f = Fixture::new().await;
    let h = &f.h;
    let source = trace("run-1", RunOutcome::Succeeded, 3, "weekly");
    let stored = commit_run(&f, source.clone()).await.unwrap();
    let node = match &stored.stored {
        StoredRun::CompiledProgram { program_node, .. } => program_node.clone(),
        other => panic!("a program record, got {other:?}"),
    };
    assert_eq!(node, program_node_id(&own_of(TENANT, SIGNATURE)));

    // A graph query from the program returns its source trace node.
    assert_eq!(
        f.core.get_successors(&node).unwrap(),
        vec![trace_node_id("run-1")]
    );
    let edge = f
        .core
        .get_edges()
        .into_iter()
        .find(|(from, to, _)| *from == node && *to == trace_node_id("run-1"))
        .expect("the compiled_from edge exists");
    let edge_props: serde_json::Value = rmp_serde::from_slice(&edge.2).unwrap();
    assert_eq!(edge_props["relationship"], COMPILED_FROM);
    assert_eq!(edge_props["tenant"], TENANT);

    // The node carries its ontology class as its typed label and the program's
    // identity, and the engine-recorded trace node is untouched.
    let props = f.props(&node);
    assert_eq!(props["type"], "CompiledProgram");
    assert_eq!(
        props["program_digest"],
        program_of(&stored).program_digest.as_str()
    );
    assert_eq!(props["source_run_id"], "run-1");
    assert_eq!(f.props(&trace_node_id("run-1"))["type"], "RunTrace");

    // The link is a durable graph fact: the backend holds the node and edge.
    let (nodes, edges) = f.durable().await;
    assert!(nodes.contains(&node), "{nodes:?}");
    assert!(
        edges.contains(&(node.clone(), trace_node_id("run-1"))),
        "{edges:?}"
    );

    // A replay converges: still one node, one edge from it.
    let again = commit_run(&f, source).await.unwrap();
    assert!(again.replayed);
    assert_eq!(f.core.get_successors(&node).unwrap().len(), 1);

    // The stored program's premises state its signature, counts and source run
    // as claims, and the answer is an engine-recorded observation.
    let batch = decide(h, lookup_request(h, Some(SIGNATURE))).await.unwrap();
    let record = &batch.records.as_slice()[0];
    assert_eq!(record.evidence_class, EvidenceClass::Observation);
    for fact in [
        "program.task_signature=summarize-report",
        "program.step_count=3",
        "program.parameter_count=2",
        "program.source_run_id=run-1",
    ] {
        let found = record
            .premises
            .iter()
            .find(|p| p.fact == fact)
            .unwrap_or_else(|| panic!("premise {fact} is missing"));
        assert_eq!(found.class, PremiseClass::Claim);
    }

    // A trace node the caller cannot see is as unknown as one that does not
    // exist: a private node owned by another principal is invisible to a
    // stranger's graph query, and a commit naming an absent node refuses.
    let isolation = h.state.read().await.isolation.clone();
    let stranger = medulla_h_decide_base::decide::stat_vectors::GraphVectors::from_parts(
        f.core.clone(),
        medulla_server_api_knob_config::carrier::GraphReadAuthority::from_verified(&medulla_server_api_knob_config::authority_context::VerifiedRequestContext::verified_for_test_in_tenant("stranger", TENANT), &isolation).unwrap(),
    );
    assert!(stranger
        .visible_properties(&trace_node_id("run-1"))
        .is_none());
    let owner = medulla_h_decide_base::decide::stat_vectors::GraphVectors::from_parts(
        f.core.clone(),
        medulla_server_api_knob_config::carrier::GraphReadAuthority::from_verified(&medulla_server_api_knob_config::authority_context::VerifiedRequestContext::verified_for_test_in_tenant("recorder", TENANT), &isolation).unwrap(),
    );
    assert!(owner.visible_properties(&trace_node_id("run-1")).is_some());
    let before = stored_rows(h, TENANT);
    let mut other = trace("run-other", RunOutcome::Succeeded, 2, "weekly");
    other.task_signature = "other-task".into();
    let missing = commit_op(&f, run_record_op(other.clone()))
        .await
        .unwrap_err();
    assert!(missing.contains("PROGRAM_TRACE_UNKNOWN"), "{missing}");
    // A node that is not a run trace, or records another run, is refused too.
    f.core.add_node(
        "not-a-trace".to_string(),
        rmp_serde::to_vec_named(&serde_json::json!({"type": "Doc"})).unwrap(),
    );
    let wrong = commit_op(
        &f,
        run_record_op_from(
            other.clone(),
            TraceSource {
                graph: GRAPH.into(),
                node_id: "not-a-trace".into(),
            },
        ),
    )
    .await
    .unwrap_err();
    assert!(wrong.contains("PROGRAM_TRACE_UNKNOWN"), "{wrong}");
    f.add_trace_node(&trace("run-1", RunOutcome::Succeeded, 1, "x"), "recorder")
        .await;
    let mismatch = commit_op(
        &f,
        run_record_op_from(
            other,
            TraceSource {
                graph: GRAPH.into(),
                node_id: trace_node_id("run-1"),
            },
        ),
    )
    .await
    .unwrap_err();
    assert!(mismatch.contains("records another run"), "{mismatch}");
    assert_eq!(stored_rows(h, TENANT), before, "a refusal stores nothing");
    assert!(f
        .core
        .get_node_properties(&program_node_id(&own_of(TENANT, "other-task")))
        .is_none());
}

// spec: MEDULLA-DECISION-ENGINE-R135.4
#[tokio::test]
async fn overlong_trace_is_refused() {
    let h = Fixture::new().await;

    let long = commit_run(&h, trace("run-long", RunOutcome::Succeeded, 41, "weekly"))
        .await
        .unwrap_err();
    assert!(long.contains("PROGRAM_TOO_LONG"), "{long}");
    assert!(long.contains("41 steps"), "{long}");
    assert_eq!(stored_rows(&h, TENANT), 0);

    for outcome in [RunOutcome::Failed, RunOutcome::Cancelled] {
        let failed = commit_run(&h, trace("run-failed", outcome, 2, "weekly"))
            .await
            .unwrap_err();
        assert!(failed.contains("RUN_NOT_SUCCESSFUL"), "{failed}");
        assert_eq!(stored_rows(&h, TENANT), 0);
    }

    // A lookup with no stored program abstains with NO_PROGRAM and stores nothing.
    let batch = decide(&h, lookup_request(&h, Some("unknown")))
        .await
        .unwrap();
    assert_eq!(
        answered(&batch.records.as_slice()[0]),
        Err(vec!["NO_PROGRAM".to_string()])
    );
    assert_eq!(stored_rows(&h, TENANT), 0);

    // A program stored for another tenant never answers this tenant's lookup.
    let ok = commit_run(&h, trace("run-ok", RunOutcome::Succeeded, 2, "weekly"))
        .await
        .unwrap();
    let foreign_key = program_key(&own_of(FOREIGN, "foreign-only"));
    h.store
        .put_decision_artifacts(
            FOREIGN,
            &[(foreign_key, encode_artifact(&program_of(&ok)).unwrap())],
        )
        .unwrap();
    let batch = decide(&h, lookup_request(&h, Some("foreign-only")))
        .await
        .unwrap();
    assert_eq!(
        answered(&batch.records.as_slice()[0]),
        Err(vec!["NO_PROGRAM".to_string()])
    );

    // The lookup requires a signature.
    let missing = decide(&h, lookup_request(&h, None)).await.unwrap_err();
    assert!(missing.starts_with("PARAMETER_INVALID"), "{missing}");
}

/// The pre-plan receipt tests (MEDULLA-DECISION-ENGINE-R135.7) need the engine's Blob CAS.
#[cfg(feature = "blob")]
#[cfg(test)]
mod preplan {
    use super::*;
    use medulla_server_blob::blob::engine_bodies::EngineBody;
    use medulla_server_blob::blob::BlobStateExt;
    use sha2::{Digest, Sha256};
    use {
        medulla_decision_program_types::decision::program_store::preplan::pattern_key,
        medulla_decision_program_types::decision::program_store::preplan::PlanBinding,
        medulla_decision_program_types::decision::program_store::preplan::PrePlanTestReceipt,
        medulla_decision_program_types::decision::program_store::preplan::ReusablePattern,
    };

    fn hex64(c: char) -> String {
        std::iter::repeat_n(c, 64).collect()
    }

    /// Store `body` in `tenant`'s Blob CAS, as the harness does through the
    /// blob-put port before the commit; the manifest digest it answers.
    async fn put_manifest(h: &Harness, tenant: &str, body: &[u8]) -> String {
        let cursors = h.state.read().await.blob_cursors().cloned().unwrap();
        let sha256 =
            medulla_types_contract::contract::Digest256::from_bytes(Sha256::digest(body).into());
        let stored = cursors
            .store
            .put_engine_bodies(
                tenant,
                &[EngineBody {
                    sha256,
                    body: body.to_vec(),
                }],
                5,
            )
            .unwrap();
        stored[0].manifest_digest.clone()
    }

    fn binding() -> PlanBinding {
        PlanBinding {
            repository_revision: "rev-1".into(),
            command_digest: hex64('a'),
            planned_at_ms: 10_000,
        }
    }

    fn receipt(manifest: &str) -> PrePlanTestReceipt {
        PrePlanTestReceipt {
            tenant_id: TENANT.into(),
            run_id: "run-1".into(),
            repository_id: "repo".into(),
            repository_revision: "rev-1".into(),
            command_id: "cargo-test".into(),
            command_digest: hex64('a'),
            started_at_ms: 1_000,
            completed_at_ms: 2_000,
            exit_code: 0,
            artifact_manifest_digest: manifest.into(),
            artifact_count: 2,
            result_digest: hex64('c'),
        }
    }

    async fn promote(
        h: &Fixture,
        binding: Option<PlanBinding>,
        receipt: Option<PrePlanTestReceipt>,
    ) -> Result<RunRecordStored, String> {
        let run = trace("run-1", RunOutcome::Succeeded, 3, "weekly");
        h.add_trace_node(&run, "recorder").await;
        let op = DecisionLogOp::RunRecord {
            tenant_id: TENANT.to_string(),
            record: RunRecord::CompiledProgram {
                trace: run,
                policy: DecisionPolicyRef::Default,
                source: TraceSource {
                    graph: GRAPH.to_string(),
                    node_id: trace_node_id("run-1"),
                },
                reusable: true,
                plan_binding: binding,
                preplan_receipt: receipt.map(Box::new),
                phrasings: Default::default(),
                match_threshold_micros: None,
            },
        };
        decode(
            medulla_h_decide_execution_answer_tests::decide::stat_tests::log_tests::log_op(
                h, "decider", op,
            )
            .await,
        )
    }

    // spec: MEDULLA-DECISION-ENGINE-R135.7
    #[tokio::test]
    async fn reusable_pattern_requires_a_verified_preplan_receipt() {
        let h = Fixture::new().await;
        let manifest = put_manifest(&h, TENANT, b"junit.xml\ncoverage.json").await;
        let foreign_manifest = put_manifest(&h, FOREIGN, b"other tenant artifacts").await;
        let ok = receipt(&manifest);

        // Each blocking case refuses with its code and leaves the library empty.
        let edit = |f: &dyn Fn(&mut PrePlanTestReceipt)| {
            let mut r = ok.clone();
            f(&mut r);
            Some(r)
        };
        let cases: Vec<(&str, Option<PlanBinding>, Option<PrePlanTestReceipt>)> = vec![
            ("PREPLAN_RECEIPT_MISSING", Some(binding()), None),
            ("PREPLAN_RECEIPT_MISSING", None, Some(ok.clone())),
            (
                "PREPLAN_COMMAND_MISMATCH",
                Some(binding()),
                edit(&|r| r.command_digest = hex64('d')),
            ),
            (
                "PREPLAN_COMMAND_MISMATCH",
                Some(binding()),
                edit(&|r| r.repository_revision = "rev-2".into()),
            ),
            (
                "PREPLAN_RECEIPT_STALE",
                Some(binding()),
                edit(&|r| r.completed_at_ms = 10_000),
            ),
            (
                "PREPLAN_RECEIPT_STALE",
                Some(PlanBinding {
                    planned_at_ms: 2_000 + 24 * 3_600_000 + 1,
                    ..binding()
                }),
                Some(ok.clone()),
            ),
            (
                "PREPLAN_TESTS_FAILED",
                Some(binding()),
                edit(&|r| r.exit_code = 2),
            ),
            (
                "PREPLAN_ARTIFACTS_EMPTY",
                Some(binding()),
                edit(&|r| r.artifact_count = 0),
            ),
            (
                "PREPLAN_ARTIFACTS_UNREADABLE",
                Some(binding()),
                edit(&|r| r.artifact_manifest_digest = hex64('e')),
            ),
            // Another tenant's manifest reads as unreadable here.
            (
                "PREPLAN_ARTIFACTS_UNREADABLE",
                Some(binding()),
                edit(&|r| r.artifact_manifest_digest = foreign_manifest.clone()),
            ),
        ];
        for (code, bind, rec) in cases {
            let refused = promote(&h, bind, rec).await.unwrap_err();
            assert!(refused.starts_with(code), "{code}: {refused}");
            assert_eq!(stored_rows(&h, TENANT), 0, "{code} stored nothing");
        }

        // An empty manifest body is the empty-manifest refusal.
        let empty = put_manifest(&h, TENANT, b"").await;
        let refused = promote(&h, Some(binding()), Some(receipt(&empty)))
            .await
            .unwrap_err();
        assert!(refused.starts_with("PREPLAN_ARTIFACTS_EMPTY"), "{refused}");
        assert_eq!(stored_rows(&h, TENANT), 0);

        // Valid evidence promotes the pattern.
        let stored = promote(&h, Some(binding()), Some(ok.clone()))
            .await
            .unwrap();
        let StoredRun::CompiledProgram {
            program, pattern, ..
        } = &stored.stored
        else {
            panic!("a program record");
        };
        let pattern = pattern
            .as_deref()
            .cloned()
            .expect("the pattern was promoted");
        assert!(pattern.verdict.tests_ran && pattern.verdict.artifacts_exist);
        assert_eq!(pattern.receipt, ok);
        assert_eq!(pattern.plan, binding());
        assert_eq!(pattern.program_digest, program.program_digest);

        // Independent readback of receipt, pattern and the source trace refs.
        let read: ReusablePattern =
            decode_artifact_of(&h, &pattern_key(&own_of(TENANT, SIGNATURE)));
        assert_eq!(read, pattern);
        assert_eq!(read.receipt.run_id, read.source_run_id);
        assert_eq!(read.verdict.policy_digest.len(), 64);
        assert_eq!(read.verdict.evidence_refs.len(), 3);
        assert_eq!(
            stored_rows(&h, TENANT),
            3,
            "the program, its pattern and its match index (R135.16.3)"
        );

        // The pattern is indexed through ProgramLookup.
        let batch = decide(&h, lookup_request(&h, Some(SIGNATURE)))
            .await
            .unwrap();
        let record = &batch.records.as_slice()[0];
        assert_eq!(answered(record), Ok(program.clone()));
        for fact in [
            "program.reusable=true".to_string(),
            format!("program.preplan_manifest_digest={manifest}"),
            format!("program.preplan_result_digest={}", hex64('c')),
        ] {
            let found = record.premises.iter().find(|p| p.fact == fact);
            assert_eq!(found.map(|p| p.class), Some(PremiseClass::Claim), "{fact}");
        }

        // A retry with equal content answers the stored rows.
        let again = promote(&h, Some(binding()), Some(ok)).await.unwrap();
        assert!(again.replayed);
        assert_eq!(stored_rows(&h, TENANT), 3);
    }

    fn decode_artifact_of<T: serde::de::DeserializeOwned>(h: &Harness, key: &str) -> T {
        let bytes = h.store.decision_artifact(TENANT, key).unwrap().unwrap();
        medulla_persistence_records::decision_jobs::decode_artifact(&bytes, "pattern").unwrap()
    }
}
