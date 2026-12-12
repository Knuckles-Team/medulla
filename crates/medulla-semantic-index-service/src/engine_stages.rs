//! The engine's stage builders for S2 to S5 (MEDULLA-FEDERATED-QUERY-R756.2).
//!
//! A stage worker completes one entity of a generation at a time. S3 and S5 advance one
//! generation-level checkpoint entity by entity, S4 advances the vector coverage the store
//! derives, and the completion that makes a checkpoint cover the whole entity set publishes the
//! next stage. [`SemanticIndexService::build_engine_stage`] builds the transition, the artifact
//! and the checkpoint update the store accepts for one leased intent. It reads the durable
//! progress of the generation (one serving read), writes nothing and holds no lock.
//!
//! Both the engine's stage worker and the served test harness call this one builder, so one
//! implementation of the cumulative checkpoint exists.

use super::*;
use medulla_ann_codes::semantic_ann_codes::RefusalCause;
use medulla_index_types::semantic_index::{
    SemanticAnnIndexManifest, SemanticExpectedEntity, SemanticGenerationAggregate,
    SemanticGenerationCheckpoint, SemanticGenerationCheckpointDraft,
    SemanticGenerationCheckpointUpdate, SemanticGenerationDependency, SemanticGenerationMember,
    SemanticGraphProjectionManifest, SemanticGraphProjectionManifestDraft,
    SemanticLexicalIndexManifest, SemanticStageIntentDraft, SemanticStageOutcome,
    SemanticStagePredecessor, SemanticStageReceipt, SemanticVector,
};

/// The refusal code of a stage builder that cannot build (MEDULLA-FEDERATED-QUERY-R756.1).
pub const STAGE_FAILED: &str = "SEMANTIC_WORKER_STAGE_FAILED";

/// What the worker supplies for one stage; the builder derives everything else.
#[derive(Debug, Clone, PartialEq)]
pub enum EngineStageInput {
    /// S2: the digest of the source text the entity was read at.
    Projection {
        /// The digest of the source text the entity was read at.
        source_text_digest: SemanticDigest,
    },
    /// S3: nothing beyond the leased intent.
    Lexical,
    /// S4: the embedder's vector for the entity's text, in the binding's pinned space.
    Vector {
        /// The embedding, in the binding's pinned space.
        values: Vec<f32>,
    },
    /// S5: nothing beyond the leased intent.
    Ann,
}

/// The artifact one built stage completes with.
#[derive(Debug, Clone, PartialEq)]
pub enum EngineStageArtifact {
    /// The per-entity artifact of S2 (`complete_stage`) and S4.
    Stage(SemanticStageArtifact),
    /// The generation manifest of S3 and S5 (`complete_generation_stage`).
    Generation(SemanticGenerationArtifact),
}

/// One built stage completion. For S3 and S5 the checkpoint update is carried in
/// `transition.generation_checkpoint`; S2 and S4 carry none.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineStageBuild {
    /// The stage transition this build completes.
    pub transition: SemanticStageTransition,
    /// The artifact the stage produced.
    pub artifact: EngineStageArtifact,
    /// The intent of the next stage, if the pipeline continues.
    pub successor: Option<SemanticStageIntent>,
}

/// The generation-level checkpoint one stage advances entity by entity.
#[derive(Debug, Clone)]
pub struct CumulativeCheckpoint {
    stage: SemanticStage,
    expected: Vec<SemanticExpectedEntity>,
    members: Vec<SemanticGenerationMember>,
    previous: Option<SemanticGenerationCheckpoint>,
}

impl CumulativeCheckpoint {
    /// A checkpoint of `stage` over `expected` that holds the already completed `members` and
    /// the durable head they produced (none when nothing completed yet).
    pub fn resume(
        stage: SemanticStage,
        expected: Vec<SemanticExpectedEntity>,
        members: Vec<SemanticGenerationMember>,
        previous: Option<SemanticGenerationCheckpoint>,
    ) -> Self {
        Self {
            stage,
            expected,
            members,
            previous,
        }
    }

    /// The member `transition` completes.
    pub fn member_of(
        transition: &SemanticStageTransition,
    ) -> Result<SemanticGenerationMember, SemanticCodeError> {
        let intent = &transition.intent;
        Ok(SemanticGenerationMember {
            source_entity_id: intent
                .scope
                .source_entity_id()
                .ok_or_else(|| failed("the stage is not entity-scoped"))?
                .to_string(),
            source_revision: intent.source_revision.clone(),
            receipt_digest: transition.receipt.receipt_digest(),
            artifact_digest: transition.receipt.output_digest,
        })
    }

    /// Append `transition`'s entity and return the compare-and-swap update that advances the
    /// checkpoint from the previous head to the one covering every member so far.
    pub fn advance(
        &mut self,
        transition: &SemanticStageTransition,
        dependency: SemanticGenerationDependency,
    ) -> Result<SemanticGenerationCheckpointUpdate, SemanticCodeError> {
        let member = Self::member_of(transition)?;
        let expected_previous_completed_count = self
            .previous
            .as_ref()
            .map_or(0, |head| head.aggregate.completed_entity_count);
        let expected_previous_checkpoint_digest =
            self.previous.as_ref().map(|head| head.checkpoint_digest);
        let successor = self.successor_with(&member, transition, dependency)?;
        self.members.push(member.clone());
        self.previous = Some(successor.clone());
        Ok(SemanticGenerationCheckpointUpdate {
            expected_previous_checkpoint_digest,
            expected_previous_completed_count,
            member,
            successor,
        })
    }

    /// The checkpoint covering the members so far and `member`, without advancing.
    pub fn successor_with(
        &self,
        member: &SemanticGenerationMember,
        transition: &SemanticStageTransition,
        dependency: SemanticGenerationDependency,
    ) -> Result<SemanticGenerationCheckpoint, SemanticCodeError> {
        let intent = &transition.intent;
        let mut members = self.members.clone();
        members.push(member.clone());
        let aggregate = SemanticGenerationAggregate::create(
            &intent.binding_id,
            intent.binding_digest,
            intent.generation,
            &intent.source_revision,
            self.stage,
            self.expected.clone(),
            members,
        )
        .map_err(|error| failed(format!("the cumulative aggregate: {error:?}")))?;
        SemanticGenerationCheckpoint::create(SemanticGenerationCheckpointDraft {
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
        .map_err(|error| failed(format!("the cumulative checkpoint: {error:?}")))
    }
}

fn failed(detail: impl std::fmt::Display) -> SemanticCodeError {
    SemanticCodeError::refusal(
        RefusalCause::StageFailed,
        format!("{STAGE_FAILED}: {detail}"),
    )
}

fn digest_of(domain: &str, parts: &[&[u8]]) -> SemanticDigest {
    let mut hasher = Sha256::new();
    hasher.update((domain.len() as u64).to_be_bytes());
    hasher.update(domain.as_bytes());
    for part in parts {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part);
    }
    SemanticDigest::from_bytes(hasher.finalize().into())
}

fn transition_of(
    intent: &SemanticStageIntent,
    output_digest: SemanticDigest,
    completed_at_ms: u64,
) -> SemanticStageTransition {
    SemanticStageTransition {
        intent: intent.clone(),
        receipt: SemanticStageReceipt {
            intent_digest: intent.intent_digest,
            output_digest,
            cursor: format!("cursor:engine:{}", intent.stage.as_str()),
            completed_at: format!("unix-ms:{completed_at_ms}"),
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
) -> Result<SemanticStageIntent, SemanticCodeError> {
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
    .map_err(|error| failed(format!("the successor intent: {error:?}")))
}

/// `values` scaled to unit length; a vector that is not finite or has no length is refused.
fn unit_vector(values: Vec<f32>, dimension: u32) -> Result<Vec<f32>, SemanticCodeError> {
    if values.len() != dimension as usize {
        return Err(failed(format!(
            "the embedder returned {} values for a {dimension}-dimension binding",
            values.len()
        )));
    }
    if values.iter().any(|value| !value.is_finite()) {
        return Err(failed("the embedder returned a non-finite value"));
    }
    let norm = values.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm <= f32::EPSILON {
        return Err(failed("the embedder returned a zero vector"));
    }
    Ok(values.into_iter().map(|value| value / norm).collect())
}

impl SemanticIndexService {
    /// Acknowledge a stage lease the engine does not run itself (the S6 copy its consumer is
    /// given), through the shared outbox cursor.
    pub fn ack_stage_lease(
        &self,
        lease: &MutationOutboxLease,
        now_ms: u64,
    ) -> Result<(), SemanticCodeError> {
        self.store.ack_stage_lease(lease, now_ms)
    }

    /// Build the completion of one leased S2, S3, S4 or S5 `intent` from `input`.
    ///
    /// Refuses `SEMANTIC_WORKER_STAGE_FAILED` for a stage the engine does not build, an input of
    /// the wrong stage, a vector of the wrong width and any contract the store would refuse.
    pub fn build_engine_stage(
        &self,
        intent: &SemanticStageIntent,
        input: EngineStageInput,
        completed_at_ms: u64,
    ) -> Result<EngineStageBuild, SemanticCodeError> {
        let binding = self
            .store
            .read_binding()?
            .ok_or_else(|| failed("the binding is not admitted"))?;
        let entity = intent
            .scope
            .source_entity_id()
            .ok_or_else(|| failed("the stage is not entity-scoped"))?
            .to_string();
        match (intent.stage, input) {
            (
                SemanticStage::GraphProjection,
                EngineStageInput::Projection { source_text_digest },
            ) => build_projection(intent, &entity, source_text_digest, completed_at_ms),
            (SemanticStage::LexicalIndex, EngineStageInput::Lexical) => {
                let progress = self.store.read_stage_progress(intent)?;
                build_lexical(&binding, intent, &entity, progress, completed_at_ms)
            }
            (SemanticStage::Vector, EngineStageInput::Vector { values }) => {
                let progress = self.store.read_stage_progress(intent)?;
                build_vector(&binding, intent, &entity, values, progress, completed_at_ms)
            }
            (SemanticStage::AnnIndex, EngineStageInput::Ann) => {
                let progress = self.store.read_stage_progress(intent)?;
                build_ann(&binding, intent, &entity, progress, completed_at_ms)
            }
            (stage, _) => Err(failed(format!(
                "the engine builds no {} completion from this input",
                stage.as_str()
            ))),
        }
    }
}

fn build_projection(
    intent: &SemanticStageIntent,
    entity: &str,
    source_text_digest: SemanticDigest,
    completed_at_ms: u64,
) -> Result<EngineStageBuild, SemanticCodeError> {
    let completed = transition_of(
        intent,
        digest_of(
            "engine-s2-projection-content",
            &[entity.as_bytes(), source_text_digest.to_string().as_bytes()],
        ),
        completed_at_ms,
    );
    let manifest = SemanticGraphProjectionManifest::create(SemanticGraphProjectionManifestDraft {
        binding_id: intent.binding_id.clone(),
        binding_digest: intent.binding_digest,
        generation: intent.generation,
        source_entity_id: entity.to_string(),
        source_revision: intent.source_revision.clone(),
        source_manifest_digest: intent.input_digest,
        projection_entity_digest: digest_of("engine-s2-projection-entity", &[entity.as_bytes()]),
        projection_content_digest: completed.receipt.output_digest,
        completed_receipt_digest: completed.receipt.receipt_digest(),
        completed_at: completed.receipt.completed_at.clone(),
    })
    .map_err(|error| failed(format!("the graph projection manifest: {error:?}")))?;
    Ok(EngineStageBuild {
        transition: completed,
        artifact: EngineStageArtifact::Stage(SemanticStageArtifact::GraphProjectionManifest {
            manifest: Box::new(manifest),
        }),
        successor: None,
    })
}

fn build_lexical(
    binding: &SemanticBinding,
    intent: &SemanticStageIntent,
    entity: &str,
    progress: medulla_ann_codes::semantic_ann_codes::StageProgress,
    completed_at_ms: u64,
) -> Result<EngineStageBuild, SemanticCodeError> {
    let mut completed = transition_of(
        intent,
        digest_of(
            "engine-s3-lexical",
            &[
                entity.as_bytes(),
                intent.input_digest.to_string().as_bytes(),
            ],
        ),
        completed_at_ms,
    );
    let mut lexical = CumulativeCheckpoint::resume(
        SemanticStage::LexicalIndex,
        progress.expected,
        progress.members,
        progress.lexical,
    );
    let update = lexical.advance(&completed, SemanticGenerationDependency::None)?;
    let checkpoint = &update.successor;
    // The index identity is the binding's, so the manifest carries the binding's source
    // revision, the admit-time one, never the revision an entity was read at.
    let manifest = SemanticLexicalIndexManifest {
        binding_id: intent.binding_id.clone(),
        binding_digest: intent.binding_digest,
        generation: intent.generation,
        source_revision: binding.source_revision.clone(),
        identity: binding.lexical_index_identity.clone(),
        artifact_digest: checkpoint.artifact_digest,
        row_count: checkpoint.aggregate.completed_entity_count as _,
        completed_receipt_digest: checkpoint.aggregate.aggregate_receipt_digest,
        completed_at: checkpoint.completed_at.clone(),
    };
    completed.generation_checkpoint = Some(Box::new(update));
    Ok(EngineStageBuild {
        transition: completed,
        artifact: EngineStageArtifact::Generation(
            SemanticGenerationArtifact::LexicalIndexManifest {
                manifest: Box::new(manifest),
            },
        ),
        successor: None,
    })
}

fn build_vector(
    binding: &SemanticBinding,
    intent: &SemanticStageIntent,
    entity: &str,
    values: Vec<f32>,
    progress: medulla_ann_codes::semantic_ann_codes::StageProgress,
    completed_at_ms: u64,
) -> Result<EngineStageBuild, SemanticCodeError> {
    let lexical = progress
        .lexical
        .ok_or_else(|| failed("S4 has no lexical checkpoint to depend on"))?;
    let vector = SemanticVector::create(
        binding,
        entity.to_string(),
        intent.source_revision.clone(),
        unit_vector(values, binding.dimension)?,
    )
    .map_err(|error| failed(format!("the entity vector: {error:?}")))?;
    let completed = transition_of(intent, vector.values_digest, completed_at_ms);
    let coverage = CumulativeCheckpoint::resume(
        SemanticStage::Vector,
        progress.expected,
        progress.members,
        progress.vector,
    )
    .successor_with(
        &CumulativeCheckpoint::member_of(&completed)?,
        &completed,
        SemanticGenerationDependency::Checkpoint {
            stage: SemanticStage::LexicalIndex,
            checkpoint_digest: lexical.checkpoint_digest,
        },
    )?;
    // The coverage reaches the S5 successor only once it covers every entity of the generation.
    let successor = if coverage.aggregate.is_complete() {
        Some(successor_of(
            intent,
            SemanticStage::AnnIndex,
            SemanticStageScope::Entity {
                source_entity_id: entity.to_string(),
            },
            SemanticStagePredecessor::GenerationCoverage {
                checkpoint: Box::new(coverage),
            },
            completed.receipt.output_digest,
        )?)
    } else {
        None
    };
    Ok(EngineStageBuild {
        transition: completed,
        artifact: EngineStageArtifact::Stage(SemanticStageArtifact::Vector {
            vector: Box::new(vector),
        }),
        successor,
    })
}

fn build_ann(
    binding: &SemanticBinding,
    intent: &SemanticStageIntent,
    entity: &str,
    progress: medulla_ann_codes::semantic_ann_codes::StageProgress,
    completed_at_ms: u64,
) -> Result<EngineStageBuild, SemanticCodeError> {
    let lexical = progress
        .lexical
        .ok_or_else(|| failed("S5 has no lexical checkpoint to activate"))?;
    let coverage = progress
        .vector
        .ok_or_else(|| failed("S5 has no vector coverage checkpoint to depend on"))?;
    let mut completed = transition_of(
        intent,
        digest_of(
            "engine-s5-ann",
            &[
                entity.as_bytes(),
                intent.input_digest.to_string().as_bytes(),
            ],
        ),
        completed_at_ms,
    );
    let mut ann = CumulativeCheckpoint::resume(
        SemanticStage::AnnIndex,
        progress.expected,
        progress.members,
        progress.ann,
    );
    let update = ann.advance(
        &completed,
        SemanticGenerationDependency::Checkpoint {
            stage: SemanticStage::Vector,
            checkpoint_digest: coverage.checkpoint_digest,
        },
    )?;
    let checkpoint = update.successor.clone();
    let manifest = SemanticAnnIndexManifest {
        binding_id: intent.binding_id.clone(),
        binding_digest: intent.binding_digest,
        generation: intent.generation,
        source_revision: binding.source_revision.clone(),
        identity: binding.ann_index_identity.clone(),
        artifact_digest: checkpoint.artifact_digest,
        vector_count: checkpoint.aggregate.completed_entity_count as _,
        completed_receipt_digest: checkpoint.aggregate.aggregate_receipt_digest,
        completed_at: checkpoint.completed_at.clone(),
    };
    let successor = if checkpoint.aggregate.is_complete() {
        Some(successor_of(
            intent,
            SemanticStage::ReconcileAndActivate,
            SemanticStageScope::Generation,
            SemanticStagePredecessor::Activation {
                lexical_checkpoint_digest: lexical.checkpoint_digest,
                ann_checkpoint_digest: checkpoint.checkpoint_digest,
            },
            completed.receipt.output_digest,
        )?)
    } else {
        None
    };
    completed.generation_checkpoint = Some(Box::new(update));
    Ok(EngineStageBuild {
        transition: completed,
        artifact: EngineStageArtifact::Generation(SemanticGenerationArtifact::AnnIndexManifest {
            manifest: Box::new(manifest),
        }),
        successor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R756.2
    #[test]
    fn wrong_dimension_vector_is_refused() {
        let refused = unit_vector(vec![1.0, 0.0], 3).expect_err("a short vector is refused");
        assert!(refused.to_string().contains(STAGE_FAILED), "{refused}");
        let refused = unit_vector(vec![0.0; 3], 3).expect_err("a zero vector is refused");
        assert!(refused.to_string().contains(STAGE_FAILED), "{refused}");
        let refused =
            unit_vector(vec![f32::NAN, 0.0, 1.0], 3).expect_err("a non-finite vector is refused");
        assert!(refused.to_string().contains(STAGE_FAILED), "{refused}");
        let unit = unit_vector(vec![3.0, 4.0], 2).expect("a well-formed vector");
        assert!((unit[0] - 0.6).abs() < 1e-6 && (unit[1] - 0.8).abs() < 1e-6);
    }
}
