//! The served program-optimization journey shared by the program job L3 tests
//! (MEDULLA-DECISION-ENGINE-R810.3, MEDULLA-DECISION-ENGINE-R810.7).
//!
//! The colocated job executor is one process-wide pool bound to the first state
//! that submits a job, so each test binary that includes this module runs
//! exactly one journey.
#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use medulla_decision_policy_types::decision::held_out::GraderKind;
use medulla_modality::{
    ArtifactId, Classification, DerivationId, EvidenceAddress, EvidenceLocus, EvidenceLocusId,
    OpaqueRef, PolicyEnvelope, PrivacyAttestation, ResourceId,
};
use medulla_persistence::redb_backend::RedbBackend;
use medulla_program::{
    AdapterKind, EvaluationSummary, EvidenceBinding, ExampleOutcome, ExampleSplit, FieldRole,
    FieldSpec, ModuleKind, OptimizationBudget, OptimizationRequest, OptimizerKind, ProgramModality,
    ProgramRevision, PromotionPolicy, SignatureSpec, TrainingCorpus, TrainingExample,
    PROGRAM_SCHEMA_VERSION,
};
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_work_types::{jobs::JobKind, jobs::JobOp, jobs::SubmitJobSpec};
use sha2::{Digest, Sha256};

pub const SECRET: &str = "program-job-served-secret";
pub const GRAPH: &str = "__commons__";
/// Test-split examples of the fixture corpus.
pub const TEST_EXAMPLES: u64 = 2;

fn token(label: &str) -> String {
    hex::encode(Sha256::digest(label.as_bytes()))
}

fn opaque(namespace: &str, label: &str) -> OpaqueRef {
    OpaqueRef::scoped(namespace, &token(label)).expect("test opaque reference")
}

fn policy() -> PolicyEnvelope {
    PolicyEnvelope {
        tenant_ref: opaque("tenant", "t"),
        access_policy_ref: opaque("policy", "a"),
        classification: Classification::Internal,
        retention_policy_ref: opaque("retention", "r"),
        deletion_policy_ref: opaque("deletion", "d"),
        legal_hold_ref: None,
        purpose_refs: vec![opaque("purpose", "p")],
    }
}

/// The refs of the test-split examples of the fixture corpus, sorted.
pub fn test_example_refs() -> Vec<String> {
    let mut refs: Vec<String> = (6..(6 + TEST_EXAMPLES as usize))
        .map(|index| {
            opaque("example", &format!("example:{index}"))
                .as_str()
                .to_owned()
        })
        .collect();
    refs.sort();
    refs
}

/// Train examples of the fixture corpus.
pub const TRAIN_EXAMPLES: usize = 6;

/// One graph-modality example: the first `train` indices are train examples and
/// the rest test examples.
fn example(index: usize, train: usize, policy: &PolicyEnvelope) -> TrainingExample {
    let artifact = ArtifactId::from_token(&token(&format!("artifact:{index}"))).expect("artifact");
    TrainingExample {
        example_ref: opaque("example", &format!("example:{index}")),
        input_refs: vec![opaque("content", &format!("input:{index}"))],
        expected_output_ref: Some(opaque("content", &format!("expected:{index}"))),
        observed_output_ref: Some(opaque("content", &format!("observed:{index}"))),
        feedback_ref: Some(opaque("feedback", &format!("feedback:{index}"))),
        trace_ref: Some(opaque("trace", &format!("example-trace:{index}"))),
        split: if index < train {
            ExampleSplit::Train
        } else {
            ExampleSplit::Test
        },
        grader_kind: GraderKind::Annotation,
        score_ref: None,
        author: None,
        outcome: ExampleOutcome::Success,
        score: 0.7 + ((index % 20) as f64 / 100.0),
        weight: 1.0,
        evidence: vec![EvidenceBinding {
            modality: ProgramModality::Graph,
            locus: EvidenceLocus {
                id: EvidenceLocusId::from_token(&token(&format!("locus:{index}"))).expect("locus"),
                subject: ResourceId::Artifact(artifact),
                address: EvidenceAddress::RowVersion {
                    row_ref: opaque("row", &format!("row:{index}")),
                    version: 1,
                },
                policy_ref: policy.access_policy_ref.clone(),
                derivation_ref: DerivationId::from_token(&token(&format!("derivation:{index}")))
                    .expect("derivation"),
            },
            policy: policy.clone(),
        }],
    }
}

/// A request over the fixture corpus. `evaluations` are the candidate evaluations
/// the caller read back from an earlier job's result.
pub fn program_request(label: &str, evaluations: Vec<EvaluationSummary>) -> OptimizationRequest {
    sized_program_request(
        label,
        evaluations,
        (TRAIN_EXAMPLES, TEST_EXAMPLES as usize),
        OptimizerKind::LabeledFewShot,
    )
}

/// A request over a corpus of `train` train and `test` test examples under
/// `optimizer` (MEDULLA-DECISION-ENGINE-R810.6 runs 200 examples through the
/// bootstrap random search).
pub fn sized_program_request(
    label: &str,
    evaluations: Vec<EvaluationSummary>,
    (train, test): (usize, usize),
    optimizer: OptimizerKind,
) -> OptimizationRequest {
    let policy = policy();
    let program_ref = opaque("program", "program");
    let field = |name: &str, role| FieldSpec {
        name: name.to_string(),
        role,
        schema_ref: opaque("schema", name),
        description_ref: None,
        required: true,
    };
    OptimizationRequest {
        schema_version: PROGRAM_SCHEMA_VERSION,
        request_ref: opaque("optimization", label),
        program: ProgramRevision {
            schema_version: PROGRAM_SCHEMA_VERSION,
            program_ref: program_ref.clone(),
            revision: 1,
            parent_ref: None,
            signature: SignatureSpec {
                signature_ref: opaque("signature", "signature"),
                instruction_ref: opaque("instruction", "instruction"),
                fields: vec![
                    field("input", FieldRole::Input),
                    field("output", FieldRole::Output),
                ],
            },
            module: ModuleKind::Predict,
            adapter: AdapterKind::Chat,
            tool_refs: Vec::new(),
            policy: policy.clone(),
        },
        corpus: TrainingCorpus {
            corpus_ref: opaque("corpus", "corpus"),
            snapshot_version: 7,
            privacy: PrivacyAttestation {
                scanner_ref: opaque("scanner", "s"),
                policy_version_ref: opaque("privacy_policy", "pp"),
                raw_pii_persisted: false,
                local_identifiers_persisted: false,
            },
            examples: (0..(train + test))
                .map(|index| example(index, train, &policy))
                .collect(),
        },
        optimizer,
        budget: OptimizationBudget {
            max_candidates: 8,
            max_demonstrations: ProgramModality::ALL.len(),
            // An optimizer that plans model calls (or training) must budget them: the budget
            // has to match the optimizer's execution, and the native kernel makes none.
            max_model_calls: u64::from(matches!(
                optimizer.execution(),
                medulla_program::OptimizerExecution::ModelTransportPlan
                    | medulla_program::OptimizerExecution::CompositePlan
            )),
            max_evaluator_calls: 0,
            max_training_steps: u64::from(matches!(
                optimizer.execution(),
                medulla_program::OptimizerExecution::TrainerPlan
                    | medulla_program::OptimizerExecution::CompositePlan
            )),
            seed: 42,
        },
        promotion: PromotionPolicy::default(),
        baseline: EvaluationSummary {
            benchmark_score: None,
            cost_micro_usd: 0,
            subject_ref: program_ref,
            aggregate_score: 0.5,
            modality_scores: [(ProgramModality::Graph, 0.5)].into_iter().collect(),
            evidence_refs: vec![opaque("evaluation", "baseline-evidence")],
        },
        optimizer_artifacts: Vec::new(),
        candidate_evaluations: evaluations,
        score_source: None,
    }
}

/// Test-split examples of a reflective request: the default of
/// `knob front.min_eval_examples` (MEDULLA-DECISION-ENGINE-R800.4).
pub const FRONT_TEST_EXAMPLES: usize = 30;

/// Candidates of a reflective request: one reflection artifact each, as many
/// as the hot-path proof evaluates (MEDULLA-DECISION-ENGINE-R800.6).
pub const REFLECTIVE_CANDIDATES: usize = 64;

/// A reflective (`Gepa`) request over a corpus whose test split holds
/// [`FRONT_TEST_EXAMPLES`] examples: it names [`REFLECTIVE_CANDIDATES`]
/// reflection artifacts, so the optimizer materializes one candidate from each
/// (MEDULLA-DECISION-ENGINE-R800.3).
pub fn reflective_request(label: &str, evaluations: Vec<EvaluationSummary>) -> OptimizationRequest {
    let mut request = sized_program_request(
        label,
        evaluations,
        (TRAIN_EXAMPLES, FRONT_TEST_EXAMPLES),
        OptimizerKind::Gepa,
    );
    request.budget.max_candidates = REFLECTIVE_CANDIDATES;
    for index in 0..REFLECTIVE_CANDIDATES {
        request
            .optimizer_artifacts
            .push(medulla_program::OptimizerArtifact {
                artifact_ref: opaque("reflection", &format!("gepa-reflection-{index}")),
                kind: medulla_program::OptimizerArtifactKind::Reflection,
                source_ref: request.program.program_ref.clone(),
                // The fixture corpus's evidence is graph evidence only, and an artifact may name
                // only modalities the corpus observes.
                modalities: [ProgramModality::Graph].into_iter().collect(),
                score: 0.5 + index as f64 / 200.0,
                evidence_refs: vec![opaque("evidence", &format!("gepa-reflection-{index}"))],
                access_policy_ref: request.program.policy.access_policy_ref.clone(),
            });
    }
    request
}

/// The evaluation of one candidate with its benchmark score and cost, so the
/// front trades accuracy against both.
pub fn front_evaluation_of(
    candidate_ref: &str,
    score: f64,
    benchmark_score: f64,
    cost_micro_usd: u64,
) -> EvaluationSummary {
    EvaluationSummary {
        benchmark_score: Some(benchmark_score),
        cost_micro_usd,
        subject_ref: OpaqueRef::new(candidate_ref.to_string()).expect("candidate ref"),
        aggregate_score: score,
        modality_scores: ProgramModality::ALL
            .into_iter()
            .map(|modality| (modality, score))
            .collect(),
        evidence_refs: vec![opaque("evaluation", &format!("front-{candidate_ref}"))],
    }
}

/// Every distinct string under `value` that starts with `prefix`, sorted.
pub fn strings_with_prefix(value: &serde_json::Value, prefix: &str) -> Vec<String> {
    fn walk(
        value: &serde_json::Value,
        prefix: &str,
        found: &mut std::collections::BTreeSet<String>,
    ) {
        match value {
            serde_json::Value::String(text) if text.starts_with(prefix) => {
                found.insert(text.clone());
            }
            serde_json::Value::Array(items) => {
                items.iter().for_each(|item| walk(item, prefix, found))
            }
            serde_json::Value::Object(map) => {
                map.values().for_each(|item| walk(item, prefix, found))
            }
            _ => {}
        }
    }
    let mut found = std::collections::BTreeSet::new();
    walk(value, prefix, &mut found);
    found.into_iter().collect()
}

/// The result rows of a job status, in stored order.
pub fn result_rows(status: &serde_json::Value) -> Vec<serde_json::Value> {
    status["output"]["rows"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The program the fixture optimizes.
pub fn program_ref() -> OpaqueRef {
    opaque("program", "program")
}

pub fn evaluation_of(candidate_ref: &str, score: f64) -> EvaluationSummary {
    EvaluationSummary {
        benchmark_score: None,
        cost_micro_usd: 0,
        subject_ref: OpaqueRef::new(candidate_ref.to_string()).expect("candidate ref"),
        aggregate_score: score,
        modality_scores: [(ProgramModality::Graph, score)].into_iter().collect(),
        evidence_refs: vec![opaque("evaluation", "candidate-evidence")],
    }
}

/// A server state over a private Redb persistence directory, the durable path
/// every job store and graph write of the journey uses.
pub fn redb_state(dir: &std::path::Path) -> super::test_support::SharedState {
    redb_state_with(dir, super::common::current_isolation())
}

/// The agent whose rows and jobs are another owner's to the fixture caller. The engine serves one
/// tenant, so a foreign party is another agent under the deployment binding; a request claiming
/// another tenant is refused at the claims binding and never reaches a row.
pub const FOREIGN_AGENT: &str = "foreign-owner";

/// The store role the fixture provisions for both of its agents (MEDULLA-IDENTITY-R761.1.4):
/// the runner's re-check reads an ordinary agent's hold from the store roles its `idm:` names
/// point at, so the fixture bootstraps the identity store, upserts this role with [`JOB_SCOPES`],
/// and names it on the agents it registers.
const STORE_ROLE: &str = "program-agent";

/// The scopes the fixture submits jobs under: exactly the scopes [`STORE_ROLE`] confers, so the
/// job's authority record is a hold the runner can read back. The shared `*` claim is a hold no
/// store role can confer — it is not a registered scope — and a job recorded under it ends
/// `JOB_AUTHORITY_REVOKED` for any originator but a `System` identity.
const JOB_SCOPES: [&str; 2] = ["kg:read", "kg:write"];

/// [`redb_state`] with the fixture caller and [`FOREIGN_AGENT`] both ordinary agents granted read
/// and write on [`GRAPH`]: a `System` caller sees every row, so row ownership only separates the
/// two agents when neither is one. The originator's hold is provisioned the way the runner's
/// re-check reads it (MEDULLA-IDENTITY-R761.1.4): a bootstrapped identity store holds the
/// [`STORE_ROLE`] role, and both agents carry it under its ACL name and its RBAC name.
pub fn redb_state_with_foreign_owner(dir: &std::path::Path) -> super::test_support::SharedState {
    use medulla_identity_core_types::acl::{
        AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector, Role,
    };
    use medulla_identity_core_types::identity::stamp::{IdentityActor, IdentityStamp, Secret};
    use medulla_identity_core_types::identity::{
        AccessOp, AuthMode, ConfigOp, IdentityOp, InitializeRequest, RoleUpsert, ScopeClass,
        ScopeClassifier, ELEVATION_APPROVERS_GROUP, IDENTITY_ADMIN_SCOPE,
        IDENTITY_AUTHENTICATE_SCOPE, LIVE_ORDER_APPROVERS_GROUP, SCHEMA_APPROVERS_GROUP,
        SOURCE_AUTHORITY_APPROVERS_GROUP,
    };
    use std::collections::BTreeSet;

    /// The classifier the store's apply asks: the same scope image the
    /// engine's real registry gives (medulla-capabilities), so every scope
    /// the seed and this fixture write is registered and the store's
    /// invariants hold. The runner's re-check reads the hold through the
    /// engine's own registry; this one only serves the store writes below,
    /// so a fixture-local classifier keeps the module free of a dependency
    /// its feature gate does not carry.
    struct FixtureScopeClassifier;
    impl ScopeClassifier for FixtureScopeClassifier {
        fn class_of(&self, scope: &str) -> Option<ScopeClass> {
            match scope {
                "kg:read" | "kg:write" | "identity:self" | "governance:read" => {
                    Some(ScopeClass::User)
                }
                "kg:admin" | "webui:admin" | IDENTITY_ADMIN_SCOPE | "identity:read" => {
                    Some(ScopeClass::Admin)
                }
                "rbac:approve-elevation"
                | "finance:approve-live-order"
                | "governance:approve-schema-repair"
                | "governance:approve-source-authority" => Some(ScopeClass::Approver),
                _ => None,
            }
        }

        fn approver_group_of(&self, scope: &str) -> Option<&'static str> {
            match scope {
                "rbac:approve-elevation" => Some(ELEVATION_APPROVERS_GROUP),
                "finance:approve-live-order" => Some(LIVE_ORDER_APPROVERS_GROUP),
                "governance:approve-schema-repair" => Some(SCHEMA_APPROVERS_GROUP),
                "governance:approve-source-authority" => Some(SOURCE_AUTHORITY_APPROVERS_GROUP),
                _ => None,
            }
        }
    }

    let mut isolation = medulla_isolation::isolation::IsolationLayer::new();
    // The one-time System bootstrap: until the engine's System identity bootstrapped, the
    // identity store holds only its seed, so every store write below waits for it.
    isolation
        .try_bootstrap_system_identity(AgentIdentity {
            agent_id: "engine-root".to_string(),
            role: AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        })
        .expect("bootstrap the engine System identity");
    let registry = FixtureScopeClassifier;
    // The store recipe's two stamps (identity_store_tests `seeded()`): the
    // one-time Initialize rides the authenticate scope, the role writes ride
    // the admin scope.
    let init_stamp = IdentityStamp::for_actor(IdentityActor {
        principal_id: "usr:fixture-admin".to_string(),
        delegated: false,
        scopes: BTreeSet::from([IDENTITY_AUTHENTICATE_SCOPE.to_string()]),
    });
    let admin_stamp = IdentityStamp::for_actor(IdentityActor {
        principal_id: "usr:fixture-admin".to_string(),
        delegated: false,
        scopes: BTreeSet::from([IDENTITY_ADMIN_SCOPE.to_string()]),
    });
    let now_ms = 1_800_000_000_000;
    isolation
        .try_apply_identity(
            &IdentityOp::Config(ConfigOp::Initialize {
                request: InitializeRequest {
                    mode: AuthMode::None,
                    admin_username: None,
                    admin_password: Secret::default(),
                },
            }),
            &init_stamp,
            now_ms,
            &registry,
        )
        .expect("initialize the identity store");
    isolation
        .try_apply_identity(
            &IdentityOp::Access(AccessOp::UpsertRole {
                request: RoleUpsert {
                    role_id: STORE_ROLE.to_string(),
                    name: STORE_ROLE.to_string(),
                    description: None,
                    scopes: JOB_SCOPES.iter().map(|scope| scope.to_string()).collect(),
                    graph_grants: Vec::new(),
                },
            }),
            &admin_stamp,
            now_ms,
            &registry,
        )
        .expect("upsert the fixture store role");
    // The row-level ACL image the graph-access chokepoint reads: the role both agents carry
    // under its ACL name, granted read and write on GRAPH. The store role above is a separate
    // plane — the job re-check reads it through the `idm:` name, the row check through the ACL
    // name — so each agent carries both.
    isolation.add_role(Role::new(STORE_ROLE));
    for action in [RbacAction::Read, RbacAction::Write] {
        isolation.add_grant(Grant {
            role: STORE_ROLE.to_string(),
            resource: ResourceSelector::Graph(GRAPH.to_string()),
            action,
            effect: GrantEffect::Allow,
        });
    }
    for agent in [super::common::TEST_AGENT, FOREIGN_AGENT] {
        isolation.register_agent(AgentIdentity {
            agent_id: agent.to_string(),
            role: AgentRole::Agent,
            teams: Vec::new(),
            roles: vec![STORE_ROLE.to_string(), format!("idm:{STORE_ROLE}")],
        });
    }
    redb_state_with(dir, isolation)
}

fn redb_state_with(
    dir: &std::path::Path,
    isolation: medulla_isolation::isolation::IsolationLayer,
) -> super::test_support::SharedState {
    let dir = dir.to_string_lossy().into_owned();
    let persistence: Arc<dyn PersistenceBackend> =
        Arc::new(RedbBackend::open(dir.clone(), 64).expect("open persistence"));
    super::test_support::state_with(SECRET, isolation, Some(dir), Some(persistence))
}

fn submit_request(id: u64, request: &OptimizationRequest) -> Request {
    submit_request_bytes(
        id,
        rmp_serde::to_vec_named(request).expect("encode request"),
    )
}

fn submit_request_bytes(id: u64, request_msgpack: Vec<u8>) -> Request {
    // The submit records its verified context's scopes on the job's authority record
    // (MEDULLA-PLACEMENT-R790.1), and the runner's re-check reads them back from the
    // originator's store roles (MEDULLA-IDENTITY-R761.1.4): the fixture submits under the
    // scopes its store role confers, never the shared `*` claim, which is a hold no store
    // role can confer.
    super::common::signed_request_with_context(
        SECRET,
        id,
        GRAPH,
        super::common::context_with_scopes(
            super::common::TEST_AGENT,
            JOB_SCOPES.iter().map(|scope| scope.to_string()).collect(),
        ),
        Method::AnalyticsJob {
            op: JobOp::Submit(SubmitJobSpec {
                graph: GRAPH.to_string(),
                tenant: String::new(),
                actor: String::new(),
                purpose: "program-job-served".to_string(),
                priority: 0,
                deadline_unix_ms: None,
                quota_cpu_ms: None,
                memory_bytes: None,
                io_bytes: None,
                output_bytes: None,
                worker_pool: String::new(),
                worker_region: String::new(),
                required_capabilities: Vec::new(),
                max_attempts: 1,
                backoff_ms: 0,
                kind: JobKind::ProgramOptimize {
                    request_msgpack,
                    agent: String::new(),
                },
            }),
        },
    )
}

/// Submit one program job whose request the server must refuse and return the
/// refusal text (`<CODE>: <detail>`). A refused submit stores no job.
pub async fn refused_submit(
    state: &super::test_support::SharedState,
    id: u64,
    request: &OptimizationRequest,
) -> String {
    let response = Box::pin(super::test_support::dispatch(
        state,
        submit_request(id, request),
    ))
    .await;
    response
        .refusal_text()
        .unwrap_or_else(|| panic!("the submit must be refused: {response:?}"))
}

/// As [`refused_submit`] for a request the test encoded itself, such as one
/// naming an optimizer the typed request cannot express.
pub async fn refused_submit_bytes(
    state: &super::test_support::SharedState,
    id: u64,
    request_msgpack: Vec<u8>,
) -> String {
    let response = Box::pin(super::test_support::dispatch(
        state,
        submit_request_bytes(id, request_msgpack),
    ))
    .await;
    response
        .refusal_text()
        .unwrap_or_else(|| panic!("the submit must be refused: {response:?}"))
}

fn json_of(response: Response) -> serde_json::Value {
    assert!(
        response.error.is_none(),
        "dispatch failed: {:?}",
        response.refusal_text()
    );
    match response.result {
        Some(ResultPayload::Json(value)) => value,
        other => panic!("expected JSON response, received {other:?}"),
    }
}

/// Submit one program job, wait until the colocated executor claims, runs and
/// publishes it, and return its status. `id` seeds this job's request ids.
pub async fn run_program_job(
    state: &super::test_support::SharedState,
    id: u64,
    request: &OptimizationRequest,
) -> serde_json::Value {
    let submitted = json_of(
        Box::pin(super::test_support::dispatch(
            state,
            submit_request(id, request),
        ))
        .await,
    );
    let job_id = submitted
        .get("job_id")
        .and_then(serde_json::Value::as_str)
        .expect("submitted job id")
        .to_string();
    for attempt in 1..=400 {
        let status = json_of(
            Box::pin(super::test_support::dispatch(
                state,
                super::test_support::request(
                    SECRET,
                    id + attempt,
                    GRAPH,
                    Method::AnalyticsJob {
                        op: JobOp::Status {
                            job_id: job_id.clone(),
                        },
                    },
                ),
            ))
            .await,
        );
        let job_state = status.get("state").expect("job state");
        if job_state.get("Succeeded").is_some() {
            return status;
        }
        assert!(
            job_state.get("Failed").is_none() && job_state.get("Cancelled").is_none(),
            "the program job terminated unsuccessfully: {status}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the program job did not publish before the timeout");
}

/// The first string under `value` that starts with `prefix`.
pub fn first_string_with_prefix(value: &serde_json::Value, prefix: &str) -> Option<String> {
    match value {
        serde_json::Value::String(text) if text.starts_with(prefix) => Some(text.clone()),
        serde_json::Value::Array(items) => items
            .iter()
            .find_map(|item| first_string_with_prefix(item, prefix)),
        serde_json::Value::Object(map) => map
            .values()
            .find_map(|item| first_string_with_prefix(item, prefix)),
        _ => None,
    }
}

/// The champion revision of the fixture program in the test tenant: the
/// target of its governed pointer, absent until a `MovePointer` activates one
/// (MEDULLA-DECISION-ENGINE-R805.8).
pub async fn champion_target(state: &super::test_support::SharedState) -> Option<String> {
    let store = medulla_persistence_records::agent_library::shared_agent_library(state)
        .await
        .expect("the agent library opens");
    let subject = medulla_decision_policy_types::decision::held_out::RevisionSubject::Program {
        program_ref: program_ref().as_str().to_string(),
    };
    let (_, pointer) = medulla_persistence_records::decision_jobs::read_pointer(
        &store,
        super::common::TEST_TENANT,
        &subject.pointer_key(),
    )
    .expect("read the champion pointer");
    pointer.target().map(str::to_owned)
}

pub async fn node_properties(
    state: &super::test_support::SharedState,
    id: u64,
    node_id: &str,
) -> Option<serde_json::Value> {
    node_properties_as(state, id, None, node_id).await
}

/// [`node_properties`] read as the agent `reader` (`None` is the fixture caller).
pub async fn node_properties_as(
    state: &super::test_support::SharedState,
    id: u64,
    reader: Option<&str>,
    node_id: &str,
) -> Option<serde_json::Value> {
    let response = Box::pin(super::test_support::dispatch(
        state,
        scoped_request(
            SECRET,
            id,
            reader,
            Method::GetNodeProperties {
                node_id: node_id.to_string(),
            },
        ),
    ))
    .await;
    assert!(response.error.is_none(), "read refused: {response:?}");
    match response.result.as_ref() {
        Some(ResultPayload::Raw(bytes)) => {
            rmp_serde::from_slice::<Option<serde_json::Value>>(bytes).expect("decode node")
        }
        Some(ResultPayload::Json(value)) if !value.is_null() => Some(value.clone()),
        _ => None,
    }
}

/// What the journey leaves on the graph.
pub struct Journey {
    /// The revision node the promotion committed.
    pub revision: serde_json::Value,
    /// The id of that node.
    pub revision_ref: String,
    /// The evaluated job's id.
    pub job_id: String,
}

/// Two jobs over one corpus. The first has no evaluation and stays a draft; its
/// result names the candidate the server derived under the caller's policy. The
/// second carries that candidate's evaluation, reaches `Evaluated` and commits
/// its revision. No champion pointer moves (MEDULLA-DECISION-ENGINE-R805.8).
/// Returns the committed revision node.
pub async fn evaluated_journey(state: &super::test_support::SharedState) -> Journey {
    let draft = run_program_job(state, 100, &program_request("draft", Vec::new())).await;
    let candidate = first_string_with_prefix(&draft, "eg:program_candidate:")
        .expect("the draft result names its candidate");
    assert!(
        first_string_with_prefix(&draft, "eg:program_revision:").is_none(),
        "a draft publishes no revision"
    );

    let evaluated = program_request("evaluated", vec![evaluation_of(&candidate, 0.8)]);
    let status = run_program_job(state, 1_000, &evaluated).await;
    let job_id = status
        .get("job_id")
        .and_then(serde_json::Value::as_str)
        .expect("the status names its job")
        .to_string();
    let revision_ref = first_string_with_prefix(&status, "eg:program_revision:")
        .expect("the evaluated job's result names the revision it published");
    let revision = node_properties(state, 2_001, &revision_ref)
        .await
        .expect("the revision node is stored");
    Journey {
        revision,
        revision_ref,
        job_id,
    }
}

/// Read `job_id`'s status as [`FOREIGN_AGENT`], another owner under the same deployment.
pub async fn foreign_status(
    state: &super::test_support::SharedState,
    id: u64,
    job_id: &str,
) -> Response {
    Box::pin(super::test_support::dispatch(
        state,
        super::common::signed_request_as(
            SECRET,
            id,
            GRAPH,
            FOREIGN_AGENT,
            Method::AnalyticsJob {
                op: JobOp::Status {
                    job_id: job_id.to_string(),
                },
            },
        ),
    ))
    .await
}

/// A request whose corpus the server builds from the `:Score` nodes of
/// [`GRAPH`] the caller can see: the fixture program and budget with no client
/// examples and a score source (MEDULLA-DECISION-ENGINE-R813.3).
pub fn score_source_request(label: &str) -> OptimizationRequest {
    let mut request = program_request(label, Vec::new());
    request.corpus.examples.clear();
    // A score row carries an observed output and no expected output, so the corpus built from
    // scores trains the bootstrap optimizer, whose eligible examples are the successes with an
    // observed output (the labeled optimizer needs an expected output a score never holds).
    request.optimizer = OptimizerKind::BootstrapFewShot;
    request.score_source = Some(medulla_program::ScoreSource {
        graph: GRAPH.to_string(),
        skipped_without_run: 0,
    });
    request
}

fn scoped_request(state_secret: &str, id: u64, owner: Option<&str>, method: Method) -> Request {
    match owner {
        None => super::test_support::request(state_secret, id, GRAPH, method),
        Some(agent) => super::common::signed_request_as(state_secret, id, GRAPH, agent, method),
    }
}

/// Write one node as the fixture caller (`owner` `None`) or as the agent `owner`.
pub async fn put_node_as(
    state: &super::test_support::SharedState,
    id: u64,
    owner: Option<&str>,
    node: &str,
    props: serde_json::Value,
) {
    let response = Box::pin(super::test_support::dispatch(
        state,
        scoped_request(
            SECRET,
            id,
            owner,
            Method::AddNode {
                node_id: node.to_string(),
                properties_msgpack: rmp_serde::to_vec_named(&props).expect("encode node"),
            },
        ),
    ))
    .await;
    assert!(
        response.error.is_none(),
        "seed node failed: {:?}",
        response.error
    );
}

/// Link `score` to the run it evaluates, as [`put_node_as`] writes.
pub async fn link_score_run_as(
    state: &super::test_support::SharedState,
    id: u64,
    owner: Option<&str>,
    score: &str,
    run: &str,
) {
    let response = Box::pin(super::test_support::dispatch(
        state,
        scoped_request(
            SECRET,
            id,
            owner,
            Method::AddEdge {
                source_id: score.to_string(),
                target_id: run.to_string(),
                properties_msgpack: rmp_serde::to_vec_named(
                    &serde_json::json!({"relationship": "scoresRun"}),
                )
                .expect("encode edge"),
            },
        ),
    ))
    .await;
    assert!(
        response.error.is_none(),
        "seed edge failed: {:?}",
        response.error
    );
}

/// One stored score and the run it evaluates: a `:Score` node valued `value` on
/// a 1 to 5 range, graded by `grader` ("human", "model_judge", ...) in `split`
/// ("train", "validation" or "test").
pub async fn seed_score(
    state: &super::test_support::SharedState,
    id: u64,
    owner: Option<&str>,
    name: &str,
    value: f64,
    grader: &str,
    split: &str,
) {
    let run = format!("run-{name}");
    // Another owner's rows carry that owner and stay private to it (row-level security reads the
    // owner from the row itself).
    let own = |mut props: serde_json::Value| {
        if let Some(agent) = owner {
            props["_owner"] = serde_json::json!(agent);
            props["_visibility"] = serde_json::json!("private");
        }
        props
    };
    put_node_as(
        state,
        id,
        owner,
        &run,
        own(serde_json::json!({"type": "ExperimentRun"})),
    )
    .await;
    put_node_as(
        state,
        id + 1,
        owner,
        name,
        own(serde_json::json!({
            "type": "Score", "value": value, "range_min": 1.0, "range_max": 5.0,
            "grader_kind": grader, "split": split,
        })),
    )
    .await;
    link_score_run_as(state, id + 2, owner, name, &run).await;
}
