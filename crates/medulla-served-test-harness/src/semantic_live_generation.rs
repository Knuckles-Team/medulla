//! The served live-generation helper (MEDULLA-MEDIA-VOCAB-R001.102.2): it drives a binding's
//! generation from completed S1 to a live generation through `Method::SemanticIndex` ops, as a
//! stage worker does, and lets the engine's own S6 worker activate it.
//!
//! The caller admits the source and completes S1 for every entity of the generation first. The
//! helper then completes S2 for each entity, S3 as one generation-level lexical checkpoint that
//! each entity's completion advances, S4 as one vector coverage checkpoint (a deterministic unit
//! vector per entity, [`entity_vector`]), and S5 as one ANN checkpoint. The completion that makes
//! a checkpoint cover the whole entity set is the one that publishes the next stage; the store
//! publishes the other entities' successors (MEDULLA-UNIFIED-DATA-PLANE-R040.3). The S5
//! completion carries the S6 intent, and the engine's S6 worker (subscribed at `AdmitBinding`)
//! activates the generation inside that same request, so the live generation is read back once
//! the last completion returns.
//!
//! It is shared by the bookmark proofs and every served proof that needs a live semantic index.

use crate::connector_pack_harness::{next_id, ok, Served, TENANT};
use medulla_identity_core_types::acl::RequestContextClaims;
use medulla_index_types::semantic_index::{
    SemanticAnnIndexManifest, SemanticBinding, SemanticBindingState, SemanticDigest,
    SemanticExpectedEntity, SemanticGenerationAggregate, SemanticGenerationArtifact,
    SemanticGenerationCheckpoint, SemanticGenerationCheckpointDraft,
    SemanticGenerationCheckpointUpdate, SemanticGenerationDependency, SemanticGenerationMember,
    SemanticGraphProjectionManifest, SemanticGraphProjectionManifestDraft, SemanticIndexOp,
    SemanticLexicalIndexManifest, SemanticStage, SemanticStageArtifact, SemanticStageIntent,
    SemanticStageIntentDraft, SemanticStageLeaseEntry, SemanticStageLeasePage,
    SemanticStageOutcome, SemanticStagePredecessor, SemanticStageReceipt, SemanticStageScope,
    SemanticStageTransition, SemanticVector,
};
use medulla_mutation_types::mutation_scope::MutationOutboxRecord;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_server_auth::auth::{compute_verified_envelope_token, VerifiedEnvelopeParams};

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

fn digest_for(tag: u8, key: &str) -> SemanticDigest {
    let mut bytes = [tag; 32];
    for (at, byte) in key.bytes().enumerate() {
        bytes[at % 32] = bytes[at % 32].wrapping_mul(31).wrapping_add(byte);
    }
    SemanticDigest::from_bytes(bytes)
}

fn completed_at(second: usize) -> String {
    format!(
        "2026-09-10T00:{:02}:{:02}Z",
        (second / 60) % 60,
        second % 60
    )
}

/// The generation-level checkpoint one stage advances entity by entity.
struct Cumulative {
    stage: SemanticStage,
    expected: Vec<SemanticExpectedEntity>,
    members: Vec<SemanticGenerationMember>,
    previous: Option<SemanticGenerationCheckpoint>,
}

impl Cumulative {
    fn new(stage: SemanticStage, expected: &[SemanticExpectedEntity]) -> Self {
        Self {
            stage,
            expected: expected.to_vec(),
            members: Vec::new(),
            previous: None,
        }
    }

    /// Append `transition`'s entity and return the compare-and-swap update that advances the
    /// checkpoint from the previous head to the one covering every member so far.
    fn advance(
        &mut self,
        transition: &SemanticStageTransition,
        dependency: SemanticGenerationDependency,
    ) -> SemanticGenerationCheckpointUpdate {
        let intent = &transition.intent;
        let member = SemanticGenerationMember {
            source_entity_id: intent
                .scope
                .source_entity_id()
                .expect("an entity-scoped stage")
                .to_string(),
            source_revision: intent.source_revision.clone(),
            receipt_digest: transition.receipt.receipt_digest(),
            artifact_digest: transition.receipt.output_digest,
        };
        let expected_previous_completed_count = self.members.len() as u64;
        let expected_previous_checkpoint_digest =
            self.previous.as_ref().map(|head| head.checkpoint_digest);
        self.members.push(member.clone());
        let aggregate = SemanticGenerationAggregate::create(
            &intent.binding_id,
            intent.binding_digest,
            intent.generation,
            &intent.source_revision,
            self.stage,
            self.expected.clone(),
            self.members.clone(),
        )
        .expect("the cumulative aggregate");
        let successor = SemanticGenerationCheckpoint::create(SemanticGenerationCheckpointDraft {
            binding_id: intent.binding_id.clone(),
            binding_digest: intent.binding_digest,
            generation: intent.generation,
            source_revision: intent.source_revision.clone(),
            stage: self.stage,
            artifact_digest: aggregate.aggregate_artifact_digest,
            aggregate,
            dependency,
            completed_at: transition.receipt.completed_at.clone(),
        })
        .expect("the cumulative checkpoint");
        self.previous = Some(successor.clone());
        SemanticGenerationCheckpointUpdate {
            expected_previous_checkpoint_digest,
            expected_previous_completed_count,
            member,
            successor,
        }
    }

    fn head(&self) -> &SemanticGenerationCheckpoint {
        self.previous.as_ref().expect("at least one completion")
    }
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
        let response = match self.target {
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
        };
        ok(label, response)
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

    async fn complete(
        &self,
        entry: &SemanticStageLeaseEntry,
        transition: SemanticStageTransition,
        artifact: SemanticStageArtifact,
        successor: Option<SemanticStageIntent>,
    ) {
        let _: serde_json::Value = self
            .dispatch(
                "CompleteStage",
                SemanticIndexOp::CompleteStage {
                    tenant_id: TENANT.to_string(),
                    binding_id: self.binding_id.to_string(),
                    lease: Box::new(entry.lease.clone()),
                    transition: Box::new(transition),
                    artifact: Box::new(artifact),
                    successor: successor.map(Box::new),
                },
            )
            .await;
    }

    async fn complete_generation(
        &self,
        entry: &SemanticStageLeaseEntry,
        transition: SemanticStageTransition,
        artifact: SemanticGenerationArtifact,
        successor: Option<SemanticStageIntent>,
    ) {
        let _: serde_json::Value = self
            .dispatch(
                "CompleteGenerationStage",
                SemanticIndexOp::CompleteGenerationStage {
                    tenant_id: TENANT.to_string(),
                    binding_id: self.binding_id.to_string(),
                    lease: Box::new(entry.lease.clone()),
                    transition: Box::new(transition),
                    artifact: Box::new(artifact),
                    successor: successor.map(Box::new),
                },
            )
            .await;
    }
}

fn transition_of(
    intent: &SemanticStageIntent,
    output_digest: SemanticDigest,
    second: usize,
) -> SemanticStageTransition {
    SemanticStageTransition {
        intent: intent.clone(),
        receipt: SemanticStageReceipt {
            intent_digest: intent.intent_digest,
            output_digest,
            cursor: format!("cursor:{second}"),
            completed_at: completed_at(second),
            outcome: SemanticStageOutcome::Completed,
        },
        generation_checkpoint: None,
    }
}

fn successor_of(
    intent: &SemanticStageIntent,
    stage: SemanticStage,
    scope: SemanticStageScope,
    predecessor: SemanticStagePredecessor,
    input_digest: SemanticDigest,
) -> SemanticStageIntent {
    SemanticStageIntent::create(SemanticStageIntentDraft {
        binding_id: intent.binding_id.clone(),
        binding_digest: intent.binding_digest,
        generation: intent.generation,
        scope,
        source_revision: intent.source_revision.clone(),
        stage,
        predecessor,
        input_digest,
    })
    .expect("the successor intent")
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
    let binding = driver.binding().await;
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
    for (at, entry) in driver
        .claim(SemanticStage::SourceCommit)
        .await
        .iter()
        .enumerate()
    {
        let intent = &entry.intent;
        let mut transition = transition_of(intent, intent.input_digest, at + 1);
        transition.receipt.completed_at = completed_at.clone();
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
    let mut second = 0usize;
    let mut tick = || {
        second += 1;
        second
    };

    // S2: one graph projection per entity; the entity set of the generation is fixed here.
    let mut expected = Vec::new();
    for entry in driver.claim(SemanticStage::GraphProjection).await {
        let intent = &entry.intent;
        let entity = intent
            .scope
            .source_entity_id()
            .expect("entity scope")
            .to_string();
        expected.push(SemanticExpectedEntity {
            source_entity_id: entity.clone(),
            source_revision: intent.source_revision.clone(),
        });
        let completed = transition_of(intent, digest_for(13, &entity), tick());
        let manifest =
            SemanticGraphProjectionManifest::create(SemanticGraphProjectionManifestDraft {
                binding_id: intent.binding_id.clone(),
                binding_digest: intent.binding_digest,
                generation: intent.generation,
                source_entity_id: entity.clone(),
                source_revision: intent.source_revision.clone(),
                source_manifest_digest: intent.input_digest,
                projection_entity_digest: digest_for(14, &entity),
                projection_content_digest: completed.receipt.output_digest,
                completed_receipt_digest: completed.receipt.receipt_digest(),
                completed_at: completed.receipt.completed_at.clone(),
            })
            .expect("the graph projection manifest");
        driver
            .complete(
                &entry,
                completed,
                SemanticStageArtifact::GraphProjectionManifest {
                    manifest: Box::new(manifest),
                },
                None,
            )
            .await;
    }

    // S3: every entity appends to the one lexical checkpoint; the last one covers the set and
    // makes the store derive the S4 intents.
    let mut lexical = Cumulative::new(SemanticStage::LexicalIndex, &expected);
    for entry in driver.claim(SemanticStage::LexicalIndex).await {
        let intent = &entry.intent;
        let entity = intent
            .scope
            .source_entity_id()
            .expect("entity scope")
            .to_string();
        let mut completed = transition_of(intent, digest_for(15, &entity), tick());
        let update = lexical.advance(&completed, SemanticGenerationDependency::None);
        let checkpoint = &update.successor;
        let manifest = SemanticLexicalIndexManifest {
            binding_id: intent.binding_id.clone(),
            binding_digest: intent.binding_digest,
            generation: intent.generation,
            source_revision: intent.source_revision.clone(),
            identity: binding.lexical_index_identity.clone(),
            artifact_digest: checkpoint.artifact_digest,
            row_count: checkpoint.aggregate.completed_entity_count as _,
            completed_receipt_digest: checkpoint.aggregate.aggregate_receipt_digest,
            completed_at: checkpoint.completed_at.clone(),
        };
        completed.generation_checkpoint = Some(Box::new(update));
        driver
            .complete_generation(
                &entry,
                completed,
                SemanticGenerationArtifact::LexicalIndexManifest {
                    manifest: Box::new(manifest),
                },
                None,
            )
            .await;
    }
    let lexical_digest = lexical.head().checkpoint_digest;

    // S4: one deterministic vector per entity into the vector coverage checkpoint; the
    // completion that covers the set carries the S5 intent naming that checkpoint.
    let mut coverage = Cumulative::new(SemanticStage::Vector, &expected);
    let entries = driver.claim(SemanticStage::Vector).await;
    let last = entries.len() - 1;
    for (at, entry) in entries.iter().enumerate() {
        let intent = &entry.intent;
        let entity = intent
            .scope
            .source_entity_id()
            .expect("entity scope")
            .to_string();
        let vector = SemanticVector::create(
            &binding,
            entity.clone(),
            intent.source_revision.clone(),
            entity_vector(binding.dimension as usize, &entity),
        )
        .expect("the entity vector");
        let completed = transition_of(intent, vector.values_digest, tick());
        let checkpoint = coverage
            .advance(
                &completed,
                SemanticGenerationDependency::Checkpoint {
                    stage: SemanticStage::LexicalIndex,
                    checkpoint_digest: lexical_digest,
                },
            )
            .successor;
        let successor = (at == last).then(|| {
            successor_of(
                intent,
                SemanticStage::AnnIndex,
                SemanticStageScope::Entity {
                    source_entity_id: entity.clone(),
                },
                SemanticStagePredecessor::GenerationCoverage {
                    checkpoint: Box::new(checkpoint),
                },
                completed.receipt.output_digest,
            )
        });
        driver
            .complete(
                entry,
                completed,
                SemanticStageArtifact::Vector {
                    vector: Box::new(vector),
                },
                successor,
            )
            .await;
    }
    let coverage_digest = coverage.head().checkpoint_digest;

    // S5: every entity appends to the one ANN checkpoint; the last carries the S6 intent, and
    // the engine's S6 worker activates the generation inside that request.
    let mut ann = Cumulative::new(SemanticStage::AnnIndex, &expected);
    let entries = driver.claim(SemanticStage::AnnIndex).await;
    let last = entries.len() - 1;
    for (at, entry) in entries.iter().enumerate() {
        let intent = &entry.intent;
        let entity = intent
            .scope
            .source_entity_id()
            .expect("entity scope")
            .to_string();
        let mut completed = transition_of(intent, digest_for(17, &entity), tick());
        let update = ann.advance(
            &completed,
            SemanticGenerationDependency::Checkpoint {
                stage: SemanticStage::Vector,
                checkpoint_digest: coverage_digest,
            },
        );
        let checkpoint = update.successor.clone();
        let manifest = SemanticAnnIndexManifest {
            binding_id: intent.binding_id.clone(),
            binding_digest: intent.binding_digest,
            generation: intent.generation,
            source_revision: intent.source_revision.clone(),
            identity: binding.ann_index_identity.clone(),
            artifact_digest: checkpoint.artifact_digest,
            vector_count: checkpoint.aggregate.completed_entity_count as _,
            completed_receipt_digest: checkpoint.aggregate.aggregate_receipt_digest,
            completed_at: checkpoint.completed_at.clone(),
        };
        let successor = (at == last).then(|| {
            successor_of(
                intent,
                SemanticStage::ReconcileAndActivate,
                SemanticStageScope::Generation,
                SemanticStagePredecessor::Activation {
                    lexical_checkpoint_digest: lexical_digest,
                    ann_checkpoint_digest: checkpoint.checkpoint_digest,
                },
                completed.receipt.output_digest,
            )
        });
        completed.generation_checkpoint = Some(Box::new(update));
        driver
            .complete_generation(
                entry,
                completed,
                SemanticGenerationArtifact::AnnIndexManifest {
                    manifest: Box::new(manifest),
                },
                successor,
            )
            .await;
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
