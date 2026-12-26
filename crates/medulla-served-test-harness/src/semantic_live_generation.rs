//! The served live-generation helper (MEDULLA-MEDIA-VOCAB-R001.102.2): it drives a binding's
//! generation from completed S1 to a live generation through `Method::SemanticIndex` ops, as a
//! stage worker does, and lets the engine's own S6 worker activate it.
//!
//! The caller admits the source and completes S1 for every entity of the generation first. The
//! helper then completes S2 to S5 for each entity through the engine's own stage builder
//! (`SemanticIndexService::build_engine_stage`, MEDULLA-FEDERATED-QUERY-R756.2), so it keeps no
//! copy of the cumulative checkpoint: S4 embeds a deterministic unit vector per entity
//! ([`entity_vector`]). The completion that makes a checkpoint cover the whole entity set is the
//! one that publishes the next stage; the store publishes the other entities' successors
//! (MEDULLA-UNIFIED-DATA-PLANE-R040.3). The S5 completion carries the S6 intent, and the
//! engine's S6 worker (subscribed at `AdmitBinding`) activates the generation inside that same
//! request, so the live generation is read back once the last completion returns.
//!
//! It is shared by the bookmark proofs and every served proof that needs a live semantic index.

use crate::connector_pack_harness::{next_id, ok, Served, TENANT};
use medulla_identity_core_types::acl::RequestContextClaims;
use medulla_index_types::semantic_index::{
    SemanticBinding, SemanticBindingState, SemanticIndexOp, SemanticStage, SemanticStageIntent,
    SemanticStageLeaseEntry, SemanticStageLeasePage, SemanticStageOutcome, SemanticStageReceipt,
    SemanticStageTransition,
};
use medulla_mutation_types::mutation_scope::MutationOutboxRecord;
use medulla_protocol_contracts::support_04::Response;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_semantic_index_service::{
    EngineStageArtifact, EngineStageBuild, EngineStageInput, SemanticIndexService,
};
use medulla_server_authentication::auth::{
    compute_verified_envelope_token, VerifiedEnvelopeParams,
};

/// The consumer the helper claims its leases as.
pub const DRIVER: &str = "live-generation-driver";

/// The deterministic unit vector the helper embeds for `source_entity_id`, so a proof can build
/// the query embedding that ranks an entity first.
pub fn entity_vector(dimension: usize, source_entity_id: &str) -> Vec<f32> {
    let mut values: Vec<f32> = (0..dimension)
        .map(|axis| {
            let byte =
                source_entity_id
                    .bytes()
                    .enumerate()
                    .fold(axis as u32 + 1, |acc, (at, byte)| {
                        acc.wrapping_mul(31)
                            .wrapping_add(u32::from(byte))
                            .wrapping_add(at as u32)
                    });
            (byte % 997) as f32 + 1.0
        })
        .collect();
    let norm = values.iter().map(|value| value * value).sum::<f32>().sqrt();
    for value in &mut values {
        *value /= norm;
    }
    values
}

/// Where the helper's dispatches go: the harness's own signing path, `Served::call_on`, the one
/// the connector-pack proofs sign with, or a state of its own that a test signs requests for
/// with the dispatch-pipeline signer. The helper holds no signer of its own.
#[derive(Clone, Copy)]
enum Target<'a> {
    Served(&'a Served),
    Signed(&'a std::sync::Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>),
}

struct Driver<'a> {
    target: Target<'a>,
    binding_id: &'a str,
}

impl<'a> Driver<'a> {
    fn served(served: &'a Served, binding_id: &'a str) -> Self {
        Self {
            target: Target::Served(served),
            binding_id,
        }
    }

    async fn dispatch<T: serde::de::DeserializeOwned>(
        &self,
        label: &str,
        op: SemanticIndexOp,
    ) -> T {
        ok(label, self.respond(label, op).await)
    }

    /// One op's response, refused or not.
    async fn respond(&self, label: &str, op: SemanticIndexOp) -> Response {
        match self.target {
            Target::Served(served) => {
                served
                    .call_on(
                        served.graph(),
                        &format!("live-generation:{label}:{}", next_id()),
                        Method::SemanticIndex { op: Box::new(op) },
                    )
                    .await
            }
            Target::Signed(state) => {
                medulla_server_router::dispatch::request_boundary::dispatch(
                    state,
                    signed(next_id(), op),
                )
                .await
            }
        }
    }

    async fn binding(&self) -> SemanticBinding {
        self.dispatch::<Option<SemanticBinding>>(
            "Binding",
            SemanticIndexOp::Binding {
                tenant_id: TENANT.to_string(),
                binding_id: self.binding_id.to_string(),
            },
        )
        .await
        .expect("the binding is admitted")
    }

    /// Every lease of `stage` the helper's consumer can take, in the order the outbox handed
    /// them out. They are never reordered: a consumer acknowledges its outbox rows in that
    /// order, and an acknowledgement that skips an undelivered predecessor is refused
    /// `OUTBOX_ORDER_GAP`.
    async fn claim(&self, stage: SemanticStage) -> Vec<SemanticStageLeaseEntry> {
        let page: SemanticStageLeasePage = self
            .dispatch(
                "ClaimStageLeases",
                SemanticIndexOp::ClaimStageLeases {
                    tenant_id: TENANT.to_string(),
                    binding_id: self.binding_id.to_string(),
                    consumer: DRIVER.to_string(),
                    queue_class: stage.queue_class(),
                    limit: 256,
                    lease_ms: 60_000,
                },
            )
            .await;
        let entries: Vec<_> = page
            .entries
            .into_iter()
            .filter(|entry| entry.intent.stage == stage)
            .collect();
        assert!(!entries.is_empty(), "no {stage:?} lease is claimable");
        entries
    }

    /// Complete one built stage through the op its artifact names.
    async fn complete_built(&self, entry: &SemanticStageLeaseEntry, built: EngineStageBuild) {
        let EngineStageBuild {
            transition,
            artifact,
            successor,
        } = built;
        let tenant_id = TENANT.to_string();
        let binding_id = self.binding_id.to_string();
        let lease = Box::new(entry.lease.clone());
        let transition = Box::new(transition);
        let successor = successor.map(Box::new);
        let (label, op) = match artifact {
            EngineStageArtifact::Stage(artifact) => (
                "CompleteStage",
                SemanticIndexOp::CompleteStage {
                    tenant_id,
                    binding_id,
                    lease,
                    transition,
                    artifact: Box::new(artifact),
                    successor,
                },
            ),
            EngineStageArtifact::Generation(artifact) => (
                "CompleteGenerationStage",
                SemanticIndexOp::CompleteGenerationStage {
                    tenant_id,
                    binding_id,
                    lease,
                    transition,
                    artifact: Box::new(artifact),
                    successor,
                },
            ),
        };
        let _: serde_json::Value = self.dispatch(label, op).await;
    }

    /// The semantic owner of the binding, the one the engine's own worker builds stages from.
    async fn service(&self) -> std::sync::Arc<SemanticIndexService> {
        let binding = self.binding().await;
        let persist_dir = match self.target {
            Target::Served(served) => served.state().read().await.persist_dir.clone(),
            Target::Signed(state) => state.read().await.persist_dir.clone(),
        }
        .expect("the served state has a persistence root");
        medulla_handler_retrieve::semantic_index_runtime::open_semantic_service(
            std::path::Path::new(&persist_dir),
            &binding.tenant_id,
            self.binding_id,
        )
        .expect("the binding's semantic owner")
    }
}

/// The S1 transition the harness completes a graph source with.
fn s1_transition(intent: &SemanticStageIntent, completed_at: &str) -> SemanticStageTransition {
    SemanticStageTransition {
        intent: intent.clone(),
        receipt: SemanticStageReceipt {
            intent_digest: intent.intent_digest,
            output_digest: intent.input_digest,
            cursor: "cursor:s1".to_string(),
            completed_at: completed_at.to_string(),
            outcome: SemanticStageOutcome::Completed,
        },
        generation_checkpoint: None,
    }
}

/// The admitted binding `binding_id`.
pub async fn binding_of(served: &Served, binding_id: &str) -> SemanticBinding {
    Driver::served(served, binding_id).binding().await
}

/// Complete S1 for every entity of a graph-sourced binding: move the binding to building, admit
/// the source-dirty wakeup `dirty` of its graph (one page: the snapshot of the bound nodes),
/// claim each admitted S1 and complete it over the source content it names.
pub async fn complete_graph_source_s1(
    served: &Served,
    binding_id: &str,
    dirty: &MutationOutboxRecord,
) {
    let driver = Driver::served(served, binding_id);
    let mut binding = driver.binding().await;
    // The generation is pinned to the revision observed at S1 admission
    // (MEDULLA-FEDERATED-QUERY-R756.2), by the production helper the engine worker calls.
    let epoch = served
        .state()
        .read()
        .await
        .registry
        .get(served.graph())
        .map_or(1, |entry| entry.core.version())
        .max(1);
    let service = driver.service().await;
    let pending = binding.clone();
    if let Some(head) = tokio::task::spawn_blocking(move || {
        medulla_handler_retrieve::semantic_index_runtime::graph_source::pin_pending_graph_binding(
            &service,
            &pending,
            epoch,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock")
                .as_millis() as u64,
        )
    })
    .await
    .expect("the pin task runs")
    .expect("the pending binding is pinned to the observed revision")
    {
        binding = head;
    }
    let _: serde_json::Value = driver
        .dispatch(
            "TransitionBinding",
            SemanticIndexOp::TransitionBinding {
                tenant_id: TENANT.to_string(),
                binding_id: binding_id.to_string(),
                expected_generation: binding.generation,
                next_state: SemanticBindingState::Building,
                idempotency_key: format!("live-generation-build:{binding_id}"),
            },
        )
        .await;
    let _: serde_json::Value = driver
        .dispatch(
            "SubscribeStageConsumer",
            SemanticIndexOp::SubscribeStageConsumer {
                tenant_id: TENANT.to_string(),
                binding_id: binding_id.to_string(),
                consumer: DRIVER.to_string(),
            },
        )
        .await;
    let _: serde_json::Value = driver
        .dispatch(
            "AdmitSourcePage",
            SemanticIndexOp::AdmitSourcePage {
                tenant_id: TENANT.to_string(),
                binding_id: binding_id.to_string(),
                record: Box::new(dirty.clone()),
                cursor: None,
            },
        )
        .await;
    // The handler samples its clock inside the call, so a completion stamped a minute ahead is
    // never earlier than the decision it completes.
    let completed_at = format!(
        "unix-ms:{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_millis() as u64
            + 60_000
    );
    for entry in driver.claim(SemanticStage::SourceCommit).await.iter() {
        let transition = s1_transition(&entry.intent, &completed_at);
        let _: serde_json::Value = driver
            .dispatch(
                "CompleteSqlSourceStage",
                SemanticIndexOp::CompleteSqlSourceStage {
                    tenant_id: TENANT.to_string(),
                    binding_id: binding_id.to_string(),
                    lease: Box::new(entry.lease.clone()),
                    transition: Box::new(transition),
                    successor: None,
                    page_cursor: None,
                },
            )
            .await;
    }
}

/// Drive the binding's generation from completed S1 to live and return the live generation.
pub async fn drive_generation_to_live(served: &Served, binding_id: &str) -> u64 {
    drive_stages_to_live(Driver::served(served, binding_id)).await
}

/// As [`drive_generation_to_live`], for a state a test signs its own requests for.
pub async fn drive_signed_generation_to_live(
    state: &std::sync::Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    binding_id: &str,
) -> u64 {
    drive_stages_to_live(Driver {
        target: Target::Signed(state),
        binding_id,
    })
    .await
}

async fn drive_stages_to_live(driver: Driver<'_>) -> u64 {
    let binding_id = driver.binding_id;
    let _: serde_json::Value = driver
        .dispatch(
            "SubscribeStageConsumer",
            SemanticIndexOp::SubscribeStageConsumer {
                tenant_id: TENANT.to_string(),
                binding_id: binding_id.to_string(),
                consumer: DRIVER.to_string(),
            },
        )
        .await;
    let binding = driver.binding().await;
    let service = driver.service().await;
    let now_ms = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_millis() as u64
    };
    // Each stage is claimed whole and completed in claim order: the engine's builder reads what
    // the store holds before every completion, so each one extends the checkpoint before it.
    for (stage, label) in [
        (SemanticStage::GraphProjection, "S2"),
        (SemanticStage::LexicalIndex, "S3"),
        (SemanticStage::Vector, "S4"),
        (SemanticStage::AnnIndex, "S5"),
    ] {
        for entry in driver.claim(stage).await {
            let entity = entry
                .intent
                .scope
                .source_entity_id()
                .expect("entity scope")
                .to_string();
            let input = match stage {
                SemanticStage::GraphProjection => EngineStageInput::Projection {
                    source_text_digest: entry.intent.input_digest,
                },
                SemanticStage::LexicalIndex => EngineStageInput::Lexical,
                SemanticStage::Vector => EngineStageInput::Vector {
                    values: entity_vector(binding.dimension as usize, &entity),
                },
                _ => EngineStageInput::Ann,
            };
            let built = service
                .build_engine_stage(&entry.intent, input, now_ms())
                .unwrap_or_else(|error| panic!("{label} build for {entity}: {error}"));
            driver.complete_built(&entry, built).await;
        }
    }

    driver
        .dispatch::<Option<u64>>(
            "LiveGeneration",
            SemanticIndexOp::LiveGeneration {
                tenant_id: TENANT.to_string(),
                binding_id: binding_id.to_string(),
            },
        )
        .await
        .expect("the engine S6 worker activated the generation")
}

/// Synthetic HMAC fixture for `ServerState::new_for_test`: it authenticates
/// nothing outside this process and is never a live credential.
pub const SECRET: &str = "semantic-index-dispatch-fixture-secret"; // sanitizer:ignore
pub const WORKER: &str = "semantic-dispatch-worker";

pub fn claims(principal: &str) -> RequestContextClaims {
    RequestContextClaims {
        principal: principal.to_string(),
        tenant: TENANT.to_string(),
        audience: "medulla-test".to_string(),
        agent_id: principal.to_string(),
        scopes: vec!["*".to_string()],
        // Empty: this is a NON-delegated context (the principal IS the
        // agent), and auth refuses a non-delegated context that still
        // carries a chain.
        delegation: Vec::new(),
        policy_version: "policy-test".to_string(),
        ..RequestContextClaims::default()
    }
}

/// One signed `Method::SemanticIndex` request, exactly as a connector mints
/// it. The attempt nonce and idempotency key the handler uses are derived
/// from THIS envelope, not from the op body.
pub fn signed(id: u64, op: SemanticIndexOp) -> Request {
    signed_method(id, Method::SemanticIndex { op: Box::new(op) })
}

/// One signed request of any method, as the worker principal signs it.
pub fn signed_method(id: u64, method: Method) -> Request {
    let context = claims(WORKER);
    let mut request = Request {
        id,
        graph: TENANT.to_string(),
        auth_token: String::new(),
        agent_id: Some(WORKER.to_string()),
        method,
        trace_id: None,
    };
    request.auth_token = compute_verified_envelope_token(
        SECRET,
        &request,
        &VerifiedEnvelopeParams {
            context: &context,
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock")
                .as_secs(),
            nonce: &format!("semantic-dispatch-nonce-{id}"),
            idempotency_key: &format!("semantic-dispatch-key-{id}"),
        },
    );
    request
}

/// Pin a pending binding of a signed dispatch state to `observed_revision`, with the production
/// helper the engine's stage worker calls (MEDULLA-FEDERATED-QUERY-R756.2).
pub async fn pin_signed_binding(
    state: &std::sync::Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    binding_id: &str,
    observed_revision: &str,
) -> u64 {
    let driver = Driver {
        target: Target::Signed(state),
        binding_id,
    };
    let binding = driver.binding().await;
    let service = driver.service().await;
    let observed = observed_revision.to_string();
    let current = binding.generation;
    let pinned = tokio::task::spawn_blocking(move || {
        medulla_handler_retrieve::semantic_index_runtime::graph_source::pin_pending_binding(
            &service,
            &binding,
            &observed,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock")
                .as_millis() as u64,
        )
    })
    .await
    .expect("the pin task runs")
    .expect("the pending binding is pinned to the observed revision");
    pinned.map_or(current, |head| head.generation)
}

/// Subscribe `consumer` to the binding's stage queues and claim every lease of `stage` it can
/// take, for `lease_ms`, as an external worker calls the wire op `ClaimStageLeases`. The leases
/// come back in the order the outbox handed them out.
pub async fn claim_stage_leases_as(
    served: &Served,
    binding_id: &str,
    consumer: &str,
    stage: SemanticStage,
    lease_ms: u64,
) -> Vec<SemanticStageLeaseEntry> {
    let driver = Driver::served(served, binding_id);
    let _: serde_json::Value = driver
        .dispatch(
            "SubscribeStageConsumer",
            SemanticIndexOp::SubscribeStageConsumer {
                tenant_id: TENANT.to_string(),
                binding_id: binding_id.to_string(),
                consumer: consumer.to_string(),
            },
        )
        .await;
    let page: SemanticStageLeasePage = driver
        .dispatch(
            "ClaimStageLeases",
            SemanticIndexOp::ClaimStageLeases {
                tenant_id: TENANT.to_string(),
                binding_id: binding_id.to_string(),
                consumer: consumer.to_string(),
                queue_class: stage.queue_class(),
                limit: 256,
                lease_ms,
            },
        )
        .await;
    page.entries
        .into_iter()
        .filter(|entry| entry.intent.stage == stage)
        .collect()
}

/// Complete the S2 stage of `entry` through the wire op `CompleteStage`, as an external worker
/// does, and return the response whether it succeeded or was refused.
pub async fn complete_projection_as(
    served: &Served,
    binding_id: &str,
    entry: &SemanticStageLeaseEntry,
) -> Response {
    let driver = Driver::served(served, binding_id);
    let service = driver.service().await;
    let intent = entry.intent.clone();
    let built = tokio::task::spawn_blocking(move || {
        service.build_engine_stage(
            &intent,
            EngineStageInput::Projection {
                source_text_digest: intent.input_digest,
            },
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock")
                .as_millis() as u64,
        )
    })
    .await
    .expect("the build task runs")
    .expect("the S2 stage builds");
    let EngineStageArtifact::Stage(artifact) = built.artifact else {
        panic!("S2 completes with a stage artifact");
    };
    driver
        .respond(
            "CompleteStage",
            SemanticIndexOp::CompleteStage {
                tenant_id: TENANT.to_string(),
                binding_id: binding_id.to_string(),
                lease: Box::new(entry.lease.clone()),
                transition: Box::new(built.transition),
                artifact: Box::new(artifact),
                successor: built.successor.map(Box::new),
            },
        )
        .await
}
