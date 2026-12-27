//! Shared fixtures for the served statistical-decision tests. The in-crate stat tests and the
//! facade tests that go through the full dispatcher both use them.

#[cfg(all(
    any(test, feature = "test-support"),
    feature = "blob",
    feature = "redb"
))]
use medulla_server_blob::blob::BlobStateExt;
use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_agent_types::agent_component::DecisionPolicyRef;
use medulla_agent_types::{
    agent_component::AgentComponentKind, agent_component::AgentComponentPublishRequest,
    agent_component::ComponentDependency,
};
use medulla_decision_program_types::decision::statistical::body::encode_body;
use medulla_decision_types::decision::request::LibraryCandidateScope;
use medulla_persistence_records::agent_component::test_component_draft;
use medulla_persistence_records::agent_fixtures::mutation_context;
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::state::ServerState;
use medulla_types_contract::contract::BoundedVec;
use {
    medulla_decision_program_types::decision::statistical::features::FeatureKind,
    medulla_decision_program_types::decision::statistical::features::FeatureSchemaBody,
    medulla_decision_program_types::decision::statistical::features::FeatureSpec,
    medulla_decision_program_types::decision::statistical::features::MissingValue,
    medulla_decision_program_types::decision::statistical::features::FEATURE_SCHEMA_VERSION,
};
use {
    medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind,
    medulla_decision_types::decision::statistical::CandidateSource,
    medulla_decision_types::decision::statistical::DecideRequest,
    medulla_decision_types::decision::statistical::QuestionSafety,
    medulla_decision_types::decision::statistical::StatisticalQuestion,
    medulla_decision_types::decision::statistical::TypedParam,
    medulla_decision_types::decision::statistical::TypedValue,
};

pub const TENANT: &str = "tenant-shared";

/// A provisioned isolation policy in which `agent` is an ordinary (non-system)
/// principal that may read exactly `graphs`. Row-level security then admits
/// only the rows it owns, public rows and rows granted to it, so a test can
/// prove another owner's private row stays hidden on a served read.
pub fn reader_isolation(
    agent: &str,
    graphs: &[&str],
) -> medulla_isolation::isolation::IsolationLayer {
    let mut isolation = medulla_isolation::isolation::IsolationLayer::new();
    let role = format!("{agent}-reader");
    #[cfg(feature = "security")]
    {
        use {
            medulla_identity_core_types::acl::Grant, medulla_identity_core_types::acl::GrantEffect,
            medulla_identity_core_types::acl::RbacAction,
            medulla_identity_core_types::acl::ResourceSelector,
            medulla_identity_core_types::acl::Role,
        };
        isolation.add_role(Role::new(role.clone()));
        for graph in graphs {
            isolation.add_grant(Grant {
                role: role.clone(),
                resource: ResourceSelector::Graph((*graph).to_string()),
                action: RbacAction::Read,
                effect: GrantEffect::Allow,
            });
        }
    }
    isolation.register_agent(medulla_identity_core_types::acl::AgentIdentity {
        agent_id: agent.into(),
        role: medulla_identity_core_types::acl::AgentRole::Agent,
        teams: graphs.iter().map(|graph| (*graph).to_string()).collect(),
        roles: vec![role],
    });
    isolation
}

pub struct Harness {
    pub _dir: tempfile::TempDir,
    pub state: Arc<RwLock<ServerState>>,
    pub store: Arc<AgentLibraryStore>,
    pub nonce: std::cell::Cell<u8>,
}

impl Harness {
    pub async fn new() -> Self {
        Self::with_isolation(medulla_isolation::isolation::IsolationLayer::new()).await
    }

    pub async fn with_isolation(isolation: medulla_isolation::isolation::IsolationLayer) -> Self {
        Self::open(tempfile::tempdir().unwrap(), isolation).await
    }

    /// Close this harness and open a fresh one over the same persisted store,
    /// as a restarted server would see it.
    pub async fn reopened(self) -> Self {
        let Self {
            _dir, state, store, ..
        } = self;
        drop(store);
        drop(state);
        Self::open(_dir, medulla_isolation::isolation::IsolationLayer::new()).await
    }

    async fn open(
        dir: tempfile::TempDir,
        isolation: medulla_isolation::isolation::IsolationLayer,
    ) -> Self {
        let mut server = ServerState::new_for_test("decide-stat-test-secret", isolation);
        server.persist_dir = Some(dir.path().to_string_lossy().into_owned());
        #[cfg(feature = "blob")]
        {
            let cas = medulla_server_blob::blob::store::RedbChunkStore::open(
                dir.path().to_str().unwrap(),
            )
            .unwrap();
            server.set_blob_cursors(Some(Arc::new(medulla_server_blob::blob::BlobCursors::new(
                Arc::new(cas),
            ))));
        }
        // The request graph every served family reads (MEDULLA-DECISION-ENGINE-R652.9): a
        // harness opens with it registered, as a served engine does.
        if server.registry.get("default").is_none() {
            server
                .registry
                .create_graph(
                    "default",
                    medulla_protocol_types_result_contract::support_04::GraphType::Global,
                    None,
                )
                .unwrap();
        }
        // Every graph write is an authoritative MutationBatch commit, which refuses without a
        // persistence backend (`authoritative MutationBatch commit requires a persistence
        // backend`): the harness opens one beside its agent library, as a served engine does.
        #[cfg(feature = "redb")]
        {
            let graph_dir = dir.path().join("graph-store");
            std::fs::create_dir_all(&graph_dir).unwrap();
            server.persistence = Some(Arc::new(
                medulla_persistence::redb_backend::RedbBackend::open(
                    graph_dir.to_string_lossy().into_owned(),
                    16,
                )
                .unwrap(),
            ));
        }
        let state = Arc::new(RwLock::new(server));
        let store = state.write().await.ensure_agent_library().unwrap();
        Self {
            _dir: dir,
            state,
            store,
            nonce: std::cell::Cell::new(1),
        }
    }

    pub fn commit(
        &self,
        draft: medulla_agent_types::agent_component::AgentComponentDraft,
        receipt: Option<String>,
    ) -> Result<ComponentDependency, String> {
        self.commit_in(TENANT, draft, receipt)
    }

    /// Publish `draft` into `tenant`'s library.
    pub fn commit_in(
        &self,
        tenant: &str,
        draft: medulla_agent_types::agent_component::AgentComponentDraft,
        receipt: Option<String>,
    ) -> Result<ComponentDependency, String> {
        let nonce = self.nonce.get();
        self.nonce.set(nonce + 1);
        let (id, kind) = (draft.component_id.clone(), draft.kind);
        // A publish is a compare-and-set on the component's head: name the
        // current head revision (0 for a new id), so republishing an id the
        // test already published files the next revision instead of refusing.
        let head = self
            .store
            .current_component(tenant, &id)?
            .map_or(0, |current| current.entry_revision);
        let request = AgentComponentPublishRequest {
            context: mutation_context(
                &self.store,
                tenant,
                &format!("publish-{id}-{nonce}"),
                nonce,
                head,
                "agent-component:publish",
            ),
            component: draft,
            evaluation_receipt_digest: receipt,
            body: None,
        };
        let committed = self.store.publish_component(request, None)?;
        Ok(ComponentDependency {
            component_id: id,
            kind,
            definition_digest: committed.result.component.definition_digest,
        })
    }

    /// Retire component `id` of `tenant` at its current entry revision
    /// `expected_revision`, leaving a durable tombstone.
    pub fn retire_in(&self, tenant: &str, id: &str, expected_revision: u64) -> Result<(), String> {
        let nonce = self.nonce.get();
        self.nonce.set(nonce + 1);
        self.store
            .retire_component(
                medulla_agent_types::agent_component::AgentComponentRetireRequest {
                    context: mutation_context(
                        &self.store,
                        tenant,
                        &format!("retire-{id}-{nonce}"),
                        nonce,
                        expected_revision,
                        "agent-component:retire",
                    ),
                    component_id: id.to_string(),
                },
            )
            .map(|_| ())
    }

    pub fn publish_test_component(
        &self,
        id: &str,
        kind: AgentComponentKind,
        summary: &str,
        body: Option<&impl serde::Serialize>,
        receipt: Option<String>,
    ) -> Result<ComponentDependency, String> {
        let mut draft = test_component_draft(TENANT, id);
        draft.kind = kind;
        draft.summary = summary.to_string();
        draft.classification = vec!["eg:capability/retrieval/web-search".to_string()];
        if let Some(body) = body {
            let encoded = encode_body(body).unwrap();
            draft.content_digest = encoded.content_digest;
            draft.attributes = encoded.attributes;
        }
        self.commit(draft, receipt)
    }

    /// Publish a `ModelProfile` for `tenant` with the measured harness facts
    /// the caller names; an absent fact stays absent.
    pub fn publish_model_profile(
        &self,
        tenant: &str,
        id: &str,
        window: u32,
        shell: Option<
            medulla_agent_types::agent_component::MeasuredFact<
                medulla_agent_types::agent_component::ShellProficiency,
            >,
        >,
        stopping: Option<
            medulla_agent_types::agent_component::MeasuredFact<
                medulla_agent_types::agent_component::StoppingBehaviour,
            >,
        >,
    ) -> Result<ComponentDependency, String> {
        use medulla_agent_types::agent_component::{AgentComponentFacts, ModalityFacts};
        let mut draft = test_component_draft(tenant, id);
        draft.kind = AgentComponentKind::ModelProfile;
        draft.facts = AgentComponentFacts::ModelProfile {
            provider: "test".into(),
            model_identity: id.into(),
            context_window_tokens: window,
            max_output_tokens: 1024,
            supports_tools: true,
            supports_structured_output: true,
            supports_vision: false,
            input_capabilities: None,
            reasoning_controls: None,
            modalities: ModalityFacts::default(),
            cost: None,
            latency_declared: None,
            latency_observed_ref: None,
            shell_proficiency: shell,
            stopping_behaviour: stopping,
        };
        let nonce = self.nonce.get();
        self.nonce.set(nonce + 1);
        let kind = draft.kind;
        let request = AgentComponentPublishRequest {
            context: mutation_context(
                &self.store,
                tenant,
                &format!("publish-{id}-{nonce}"),
                nonce,
                0,
                "agent-component:publish",
            ),
            component: draft,
            evaluation_receipt_digest: None,
            body: None,
        };
        let committed = self.store.publish_component(request, None)?;
        Ok(ComponentDependency {
            component_id: id.to_string(),
            kind,
            definition_digest: committed.result.component.definition_digest,
        })
    }

    /// Commit one node with JSON properties into a registered graph through the durable graph
    /// commit, so the serving projection stays at its authority's version. The node is written
    /// as engine work: it carries exactly `props`, with no owner or tenant stamp.
    pub async fn seed_node(&self, graph: &str, node_id: &str, props: serde_json::Value) {
        self.seed_nodes(graph, vec![(node_id.to_string(), props)])
            .await
    }

    /// [`Self::seed_node`] for several nodes, in one commit.
    pub async fn seed_nodes(&self, graph: &str, nodes: Vec<(String, serde_json::Value)>) {
        let core = self
            .state
            .read()
            .await
            .registry
            .get(graph)
            .expect("graph exists")
            .core
            .clone();
        static SEEDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let writer = medulla_h_decide_base::decide::stat_log::LinkWriter {
            request_id: SEEDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            principal: "engine:decide-harness",
            tenant: medulla_mutation_types::mutation_scope::RESERVED_SYSTEM_TENANT,
        };
        let link = medulla_h_decide_base::decide::run_record::StagedLink {
            graph: graph.to_string(),
            core,
            methods: nodes
                .into_iter()
                .map(
                    |(node_id, props)| medulla_protocol_types::protocol::Method::AddNode {
                        node_id,
                        properties_msgpack: rmp_serde::to_vec_named(&props)
                            .expect("node properties"),
                    },
                )
                .collect(),
        };
        medulla_h_decide_base::decide::stat_log::commit_link_as(
            &self.state,
            &writer,
            link,
            "harness-seed",
        )
        .await
        .expect("the seeded nodes commit");
    }

    /// Publish a policy the way the assembly lane serves it: canonical JSON in
    /// one attribute, `content_digest` = the policy digest.
    pub fn publish_policy(
        &self,
        id: &str,
        policy: &medulla_decision_statistical_types::decision::DecisionPolicy,
    ) -> ComponentDependency {
        let mut draft = test_component_draft(TENANT, id);
        draft.kind = AgentComponentKind::DecisionPolicy;
        draft.content_digest =
            medulla_decision_statistical_types::decision::digest::policy_part::policy_digest(
                policy,
            );
        draft.attributes.insert(
            medulla_decision_statistical_types::decision::policy::DECISION_POLICY_ATTRIBUTE
                .to_string(),
            serde_json::to_string(policy).unwrap(),
        );
        self.commit(draft, None).unwrap()
    }
}

pub fn decode<T: serde::de::DeserializeOwned>(
    response: medulla_protocol_types_result_contract::support_04::Response,
) -> Result<T, String> {
    if let Some(error) = response.refusal_text() {
        return Err(error);
    }
    match response.result {
        Some(ResultPayload::Raw(bytes)) => Ok(rmp_serde::from_slice(&bytes).unwrap()),
        // A handler that answers a free-form document (the statechart ops) carries it as JSON.
        Some(ResultPayload::Json(value)) => Ok(serde_json::from_value(value).unwrap()),
        other => panic!("unexpected payload {other:?}"),
    }
}

pub fn schema() -> FeatureSchemaBody {
    FeatureSchemaBody {
        schema_version: FEATURE_SCHEMA_VERSION,
        features: BoundedVec::new(vec![
            medulla_decision_run_types::decision_fixtures::decision::summary_text_feature(),
            FeatureSpec {
                name: "coverage".to_string(),
                kind: FeatureKind::CoverageFraction {
                    param: "needs".to_string(),
                },
                missing: MissingValue::Abstain,
            },
        ])
        .unwrap(),
    }
}

pub fn publish_route_schema(h: &Harness) -> (ComponentDependency, String) {
    let body = schema();
    let pin = h
        .publish_test_component(
            "schema-route",
            AgentComponentKind::FeatureSchema,
            "route features",
            Some(&body),
            None,
        )
        .unwrap();
    let digest = encode_body(&body).unwrap().content_digest;
    (pin, digest)
}

/// The parameter that names the tools an asker may use, by the ids of their components.
pub fn tool_set(tools: &[&str]) -> TypedParam {
    use medulla_decision_statistical_types::decision::tool_set::{AskedTools, TOOL_SET_PARAM};
    let tools = tools.iter().map(|tool| tool.to_string()).collect();
    TypedParam {
        name: TOOL_SET_PARAM.to_string(),
        value: TypedValue::ToolSet(Box::new(AskedTools {
            servers: None,
            tools: Some(BoundedVec::new(tools).unwrap()),
        })),
    }
}

/// The tools the tests of the route question publish.
pub const ROUTE_TOOLS: &[&str] = &[
    "open",
    "retained-tool",
    "search",
    "tool-a",
    "tool-a-search",
    "tool-b",
    "tool-b-files",
    "tool-c",
    "tool-c-mail",
    "tool-connector-candidate",
    "tool-connector-event",
    "tool-connector-write-target",
    "tool-risky",
    "tool-search",
    "tool-unpriced-a",
    "tool-unpriced-b",
];

pub fn request(
    schema: &ComponentDependency,
    head: Option<ComponentDependency>,
    policy: DecisionPolicyRef,
    safety: QuestionSafety,
) -> DecideRequest {
    DecideRequest {
        tenant_id: TENANT.to_string(),
        question: StatisticalQuestion {
            question_id: "route.tools".to_string(),
            kind: QuestionKind::Route,
            safety,
        },
        candidates: CandidateSource::AgentLibrary {
            scope: LibraryCandidateScope {
                kinds: BoundedVec::new(vec![AgentComponentKind::Tool]).unwrap(),
                classification_under: None,
            },
        },
        feature_schema: schema.clone(),
        head,
        policy,
        params: BoundedVec::new(vec![
            TypedParam {
                name: "needs".to_string(),
                value: TypedValue::IriList(
                    BoundedVec::new(vec!["eg:capability/retrieval".to_string()]).unwrap(),
                ),
            },
            TypedParam {
                name: "query".to_string(),
                value: TypedValue::Text("web search engine".to_string()),
            },
            tool_set(ROUTE_TOOLS),
        ])
        .unwrap(),
        max_records: None,
        belief_as_of: BoundedVec::default(),
        evidence_streams: Default::default(),
    }
}

/// A declared option with no features.
pub fn declared_option(
    id: &str,
) -> medulla_decision_statistical_types::decision::statistical::declared::DeclaredOption {
    medulla_decision_statistical_types::decision::statistical::declared::DeclaredOption {
        option_id: id.to_string(),
        classification: BoundedVec::default(),
        numbers: BoundedVec::default(),
        texts: BoundedVec::default(),
    }
}

/// The route feature schema, published into `tenant`'s library.
pub fn publish_route_schema_in(h: &Harness, tenant: &str) -> ComponentDependency {
    let body = schema();
    let encoded = encode_body(&body).unwrap();
    let mut draft = test_component_draft(tenant, &format!("schema-route-{tenant}"));
    draft.kind = AgentComponentKind::FeatureSchema;
    draft.summary = "route features".to_string();
    draft.classification = vec!["eg:capability/retrieval/web-search".to_string()];
    draft.content_digest = encoded.content_digest;
    draft.attributes = encoded.attributes;
    h.commit_in(tenant, draft, None).unwrap()
}

/// A request for `kind` over one declared option and the given parameters.
pub fn declared_request(
    schema: &ComponentDependency,
    tenant: &str,
    kind: QuestionKind,
    option: &str,
    policy: DecisionPolicyRef,
    mut params: Vec<TypedParam>,
) -> DecideRequest {
    params.sort_by(|a, b| a.name.cmp(&b.name));
    DecideRequest {
        tenant_id: tenant.to_string(),
        question: StatisticalQuestion {
            question_id: format!("{kind:?}.test"),
            kind,
            safety: QuestionSafety::Ordinary,
        },
        candidates: CandidateSource::Declared {
            options: BoundedVec::new(vec![declared_option(option)]).unwrap(),
        },
        feature_schema: schema.clone(),
        head: None,
        policy,
        params: BoundedVec::new(params).unwrap(),
        max_records: None,
        belief_as_of: BoundedVec::default(),
        evidence_streams: Default::default(),
    }
}

/// The capacity cell the generation-cycle fixture leases from.
pub const CYCLE_CELL: &str = "cell-embed";
/// The graph the cycle fixture's logical graph resolves to before its first generation.
pub const CYCLE_ACTIVE: &str = "kg-bench-cycle";
/// The shadow graph the cycle fixture re-embeds.
pub const CYCLE_SHADOW: &str = "kg-bench-cycle-2";
/// Width of the cycle fixture's embedding model.
pub const CYCLE_DIMS: usize = 384;

/// The digest of the fixture model's space at `revision`.
fn cycle_space(revision: &str) -> String {
    medulla_index_types::embedding::EmbeddingSpaceRef::pinned(
        "m", revision, "sha256:w", "sha256:p", CYCLE_DIMS, false,
    )
    .unwrap()
    .digest
}

/// A first generation request (R174.6 bench): the logical graph has no active
/// generation, so the cycle bootstraps; `nodes` Doc nodes sit unembedded in the
/// shadow graph and a durable capacity ledger with one embedding cell is
/// installed in the served state under `ledger`.
pub async fn generation_cycle_fixture(
    h: &Harness,
    ledger: &std::path::Path,
    nodes: usize,
) -> medulla_decision_types::decision::statistical::retrieval_generation::GenerationCycleRequest {
    use medulla_decision_types::decision::statistical::retrieval_generation::{
        GenerationCycleRequest, GenerationEvalRequest, ModelRef,
    };
    use medulla_mutation_types::capacity_lease::{CapacityCell, CapacityResourceClass};
    use medulla_protocol_types::protocol::Method;
    use medulla_server_api::api::persistence::PersistenceBackend;
    use medulla_work_types_orchestration::native_control::{
        CapacityCellUpdateRequest, NativeControlSchemaVersion,
    };

    let backend = Arc::new(
        medulla_persistence::redb_backend::RedbBackend::open_with_shards(
            ledger.to_str().unwrap().to_string(),
            16,
            1,
        )
        .unwrap(),
    );
    backend
        .commit_capacity_lease(
            &medulla_kernel::persist::sanitize(CYCLE_ACTIVE),
            Method::UpdateCapacityCell {
                request: CapacityCellUpdateRequest {
                    schema_version: NativeControlSchemaVersion::V1,
                    cell: CapacityCell {
                        cell_id: CYCLE_CELL.into(),
                        parent_id: None,
                        resource_class: CapacityResourceClass::LlmEmbedding,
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
    let mut guard = h.state.write().await;
    guard.persistence = Some(backend);
    for name in [CYCLE_ACTIVE, CYCLE_SHADOW] {
        guard
            .registry
            .create_graph(
                name,
                medulla_protocol_types_result_contract::support_04::GraphType::Team,
                None,
            )
            .unwrap();
    }
    let core = guard.registry.get(CYCLE_SHADOW).unwrap().core.clone();
    drop(guard);
    core.semantic_store
        .write()
        .declare_space(
            medulla_index_types::embedding::EmbeddingSpaceRef::pinned(
                "m", "2", "sha256:w", "sha256:p", CYCLE_DIMS, false,
            )
            .unwrap(),
        )
        .unwrap();
    for index in 0..nodes {
        let id = format!("doc-{index}");
        let props = serde_json::json!({"type": "Doc", "text": id});
        core.add_node(id, rmp_serde::to_vec_named(&props).unwrap());
    }
    GenerationCycleRequest {
        model_ref: ModelRef {
            id: "m".to_string(),
            revision: "2".to_string(),
            dimension: CYCLE_DIMS as u32,
        },
        evaluation: GenerationEvalRequest {
            logical: CYCLE_ACTIVE.to_string(),
            active_graph: CYCLE_ACTIVE.to_string(),
            active_space: "none".to_string(),
            shadow_graph: CYCLE_SHADOW.to_string(),
            shadow_space: cycle_space("2"),
            items: BoundedVec::default(),
            top_k: 5,
            min_eval_items: 5,
            max_score_psi_q16: 64 << 16,
        },
        capacity_cell: CYCLE_CELL.to_string(),
        max_batches: Some(1),
        index_adapter: None,
    }
}

/// One served submission of a generation cycle through `DecisionLog` (`Learn`):
/// the state and node checkpoint it reports, as `(state, reembedded_nodes)`.
pub async fn submit_generation_cycle(
    h: &Harness,
    request: &medulla_decision_types::decision::statistical::retrieval_generation::GenerationCycleRequest,
) -> Result<(String, u64), String> {
    use medulla_decision_run_types::decision::statistical::log::DecisionLogOp;
    use medulla_decision_run_types::decision::statistical::retrieval::{
        LearningRecorded, LearningWrite,
    };
    let verified =
        medulla_server_api_knob_config::authority_context::VerifiedRequestContext::verified_for_test_in_tenant(
            "decider", TENANT,
        );
    let op = DecisionLogOp::Learn {
        tenant_id: TENANT.to_string(),
        write: LearningWrite::RunGenerationCycle {
            request: Box::new(request.clone()),
        },
    };
    let response = super::log::handle_decision_log(&h.state, 9, &verified, op).await;
    match decode::<LearningRecorded>(response)? {
        LearningRecorded::Cycle(job) => {
            Ok((format!("{:?}", job.cycle.state()), job.reembedded_nodes))
        }
        other => Err(format!("a cycle answers with its job, not {other:?}")),
    }
}

/// Store the receipts that admit changing `record_id` (stored head `head_revision`)
/// to content whose digest is `candidate_digest`, in `tenant`'s decision artifacts
/// (MEDULLA-DURABLE-KERNEL-R863). A rewrite needs an admitting benchmark receipt
/// and an admitting rewrite receipt; every other kind needs the benchmark receipt
/// only. Answers the digests to name in `SyncRequest.admit_receipt_digests`.
/// The receipts are real: the rewrite one is evaluated under the default policy.
pub fn store_admit_receipts(
    store: &AgentLibraryStore,
    tenant: &str,
    graph: &str,
    record_id: &str,
    head_revision: u64,
    candidate_digest: &str,
    kind: medulla_decision_statistical_types::decision::memory_benchmark::ChangeKind,
) -> Result<Vec<String>, String> {
    use {
        medulla_decision_statistical_types::decision::memory_benchmark::BenchmarkVerdictKind,
        medulla_decision_statistical_types::decision::memory_benchmark::ChangeKind,
        medulla_decision_statistical_types::decision::memory_benchmark::MemoryBenchmarkReceipt,
        medulla_decision_statistical_types::decision::memory_benchmark::RevisionRef as BenchRevision,
        medulla_decision_statistical_types::decision::memory_benchmark::RunMetricsReceipt,
        medulla_decision_statistical_types::decision::memory_benchmark::MEMORY_BENCHMARK_SCHEMA_VERSION,
    };
    use {
        medulla_decision_statistical_types::decision::memory_rewrite::HistoryEntry,
        medulla_decision_statistical_types::decision::memory_rewrite::MemoryRewriteKnobs,
        medulla_decision_statistical_types::decision::memory_rewrite::MemoryRewriteProposal,
        medulla_decision_statistical_types::decision::memory_rewrite::RevisionRef,
        medulla_decision_statistical_types::decision::memory_rewrite::RewriteHistory,
        medulla_decision_statistical_types::decision::memory_rewrite::MEMORY_REWRITE_SCHEMA_VERSION,
    };
    let resolved = medulla_h_decide_base::decide::stat_support::resolve_policy(
        store,
        tenant,
        &DecisionPolicyRef::Default,
    )?;
    let metrics = RunMetricsReceipt {
        recall_ppm_sum: 1_000_000,
        correct: 1,
        queries: 1,
        recall_at_k_ppm: 1_000_000,
        answer_accuracy_ppm: 1_000_000,
    };
    let mut benchmark = MemoryBenchmarkReceipt {
        schema_version: MEMORY_BENCHMARK_SCHEMA_VERSION,
        tenant_id: tenant.to_string(),
        record_id: record_id.to_string(),
        change_kind: kind,
        baseline: BenchRevision {
            revision: head_revision,
            digest: "sha256:base".to_string(),
        },
        candidate: BenchRevision {
            revision: head_revision + 1,
            digest: candidate_digest.to_string(),
        },
        dataset_id: "dataset".to_string(),
        dataset_revision: 1,
        dataset_digest: "sha256:data".to_string(),
        k: 5,
        evaluator_revision: "e1".to_string(),
        policy_digest: resolved.digest.trim_start_matches("sha256:").to_string(),
        baseline_metrics: metrics.clone(),
        candidate_metrics: metrics,
        verdict: BenchmarkVerdictKind::Admit,
        reason_codes: Vec::new(),
        premises: Vec::new(),
        receipt_digest: String::new(),
    };
    benchmark.receipt_digest = benchmark.compute_receipt_digest();
    let mut rows = vec![
        medulla_h_decide_learning::decide::stat_memory_change::benchmark_receipt_row(&benchmark)?,
    ];
    let mut digests = vec![benchmark.receipt_digest.clone()];
    if kind == ChangeKind::Rewrite {
        let signals = |count: usize| -> Vec<String> {
            (0..count).map(|i| format!("signal number {i}")).collect()
        };
        let proposal = MemoryRewriteProposal {
            schema_version: MEMORY_REWRITE_SCHEMA_VERSION,
            tenant_id: tenant.to_string(),
            idempotency_key: format!("rewrite-receipt:{record_id}:{candidate_digest}"),
            graph: graph.to_string(),
            record_id: record_id.to_string(),
            record_owner: None,
            active: RevisionRef {
                revision: head_revision,
                digest: "a".repeat(64),
            },
            candidate: RevisionRef {
                revision: head_revision + 1,
                digest: candidate_digest.trim_start_matches("sha256:").to_string(),
            },
            active_signals: signals(20),
            candidate_signals: signals(20),
            token_count: 40,
            metric_id: "memory_fidelity_set_overlap".to_string(),
            policy: resolved.digest.trim_start_matches("sha256:").to_string(),
            policy_ref: DecisionPolicyRef::Default,
            history: RewriteHistory::sealed(Vec::<HistoryEntry>::new())?,
        };
        let evaluation =
            medulla_decision_stats_records::decision::memory_rewrite::evaluate_rewrite(
                &proposal,
                &MemoryRewriteKnobs::from_policy(&resolved.policy),
                head_revision,
            )
            .map_err(|code| format!("the rewrite receipt was refused: {code:?}"))?;
        rows.push(
            medulla_h_decide_learning::decide::stat_memory_change::rewrite_receipt_row(
                &evaluation,
            )?,
        );
        digests.push(evaluation.receipt_digest);
    }
    store.put_decision_artifacts(tenant, &rows)?;
    Ok(digests)
}
