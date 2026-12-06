//! The durable progress of one generation stage (MEDULLA-FEDERATED-QUERY-R756.2).
//!
//! A stage worker that completes one entity at a time must build the cumulative checkpoint the
//! store will accept for that entity. The store derives the checkpoint from its own rows, so the
//! worker reads the same rows: the entity set, the members already completed at the stage and
//! the current checkpoint heads. This read proves nothing and writes nothing; the completion
//! re-proves every field inside the admitted write.

use super::checkpoint::{
    current_checkpoint_from_tables, generation_stage_progress, GenerationCoordinates,
};
use super::{kernel_error, refused, SemanticCodeError, SemanticCodeStore};
use medulla_index_types::semantic_index::{
    SemanticExpectedEntity, SemanticGenerationCheckpoint, SemanticGenerationMember, SemanticStage,
    SemanticStageIntent,
};
use medulla_storage::{
    SEMANTIC_CHECKPOINTS, SEMANTIC_CHECKPOINT_HEADS, SEMANTIC_SOURCE_PROGRESS, SEMANTIC_STAGES,
};

/// What the store holds for the generation of a leased stage intent.
#[derive(Debug, Clone)]
pub struct StageProgress {
    /// Every entity the generation expects, ordered by entity id.
    pub expected: Vec<SemanticExpectedEntity>,
    /// The members already completed at the intent's stage, ordered by entity id.
    pub members: Vec<SemanticGenerationMember>,
    /// The current S3 lexical checkpoint head.
    pub lexical: Option<SemanticGenerationCheckpoint>,
    /// The current S4 vector coverage checkpoint head.
    pub vector: Option<SemanticGenerationCheckpoint>,
    /// The current S5 ANN checkpoint head.
    pub ann: Option<SemanticGenerationCheckpoint>,
}

impl SemanticCodeStore {
    /// Read the durable progress of the generation `intent` belongs to, at `intent.stage`.
    pub fn read_stage_progress(
        &self,
        intent: &SemanticStageIntent,
    ) -> Result<StageProgress, SemanticCodeError> {
        let (tenant, binding_id) = (self.tenant.as_str(), self.binding.as_str());
        let read = self.door.serving_read()?;
        let at = GenerationCoordinates::of_intent(tenant, binding_id, intent);
        let (expected, members) = generation_stage_progress(
            &read
                .open_owner_table(SEMANTIC_SOURCE_PROGRESS)
                .map_err(kernel_error)?,
            &read
                .open_owner_table(SEMANTIC_STAGES)
                .map_err(kernel_error)?,
            at,
            intent.stage,
        )?;
        if expected.is_empty() {
            return Err(refused("the generation has no source progress"));
        }
        let checkpoints = read
            .open_owner_table(SEMANTIC_CHECKPOINTS)
            .map_err(kernel_error)?;
        let heads = read
            .open_owner_table(SEMANTIC_CHECKPOINT_HEADS)
            .map_err(kernel_error)?;
        let head =
            |stage: SemanticStage| current_checkpoint_from_tables(&checkpoints, &heads, at, stage);
        Ok(StageProgress {
            expected,
            members,
            lexical: head(SemanticStage::LexicalIndex)?,
            vector: head(SemanticStage::Vector)?,
            ann: head(SemanticStage::AnnIndex)?,
        })
    }
}
