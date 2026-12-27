//! Private, owner-bound run checkpoints committed with the native WorkItem fence.
use medulla_types_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAX_CHECKPOINT_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CheckpointMemoryRef {
    pub document_id: String,
    /// The owner of the document; the engine writes the caller when a publish names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    pub revision: u64,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CheckpointContent {
    pub content: String,
    pub payload_digest: String,
    pub short_term: Vec<CheckpointMemoryRef>,
    pub long_term: Vec<CheckpointMemoryRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CheckpointClaim {
    pub worker_id: String,
    pub lease_epoch: u64,
    pub fencing_token: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PublishRunCheckpointRequest {
    pub tenant: String,
    pub work_item_id: String,
    pub run_id: String,
    pub context_id: String,
    pub worker_id: String,
    pub lease_epoch: u64,
    pub fencing_token: u64,
    pub expected_revision: Option<u64>,
    pub snapshot: CheckpointContent,
    pub idempotency_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GetRunCheckpointRequest {
    pub tenant: String,
    pub work_item_id: String,
    pub run_id: String,
    pub context_id: String,
    #[serde(default)]
    pub current_claim: Option<CheckpointClaim>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RunCheckpointPublished {
    pub changed_work_item_ids: Vec<String>,
    pub replayed: bool,
    pub work_item_id: String,
    pub run_id: String,
    pub context_id: String,
    pub revision: u64,
    pub payload_digest: String,
}

/// Whether the content of a stored checkpoint revision is still there
/// (MEDULLA-DURABLE-KERNEL-R028.1.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum CheckpointState {
    /// The content can be read by the owner of the run.
    Kept,
    /// The content is gone; revision, time and digest stay.
    Deleted,
}

impl MachineState for CheckpointState {
    fn stored(self) -> &'static str {
        match self {
            Self::Kept => "kept",
            Self::Deleted => "deleted",
        }
    }
}

/// The closed event set of the checkpoint content machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckpointEvent {
    /// The run has ended and is not continued, or its owner asks for it.
    Delete,
}

impl MachineEvent for CheckpointEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Delete => "Delete",
        }
    }
}

/// The machine of the content of one stored checkpoint revision.
pub const CHECKPOINT_CONTENT_MACHINE: MachineDef<CheckpointState, CheckpointEvent, &'static str> =
    MachineDef {
        name: "CheckpointContentMachine",
        states: &[CheckpointState::Kept, CheckpointState::Deleted],
        initial: CheckpointState::Kept,
        terminals: &[CheckpointState::Deleted],
        events: &[CheckpointEvent::Delete],
        guards: &[],
        edges: &[Edge {
            id: "E01",
            from: CheckpointState::Kept,
            event: CheckpointEvent::Delete,
            guard: None,
            to: CheckpointState::Deleted,
        }],
    };

impl CheckpointState {
    /// The one transition function: the next state, or the typed refusal.
    pub fn apply(self, event: CheckpointEvent) -> Result<Self, TransitionRefused> {
        transition(&CHECKPOINT_CONTENT_MACHINE, self, event, |_| true).map(|edge| edge.to)
    }
}

/// The answer to `DeleteRunCheckpoints`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RunCheckpointsDeleted {
    pub changed_work_item_ids: Vec<String>,
    pub work_item_id: String,
    pub run_id: String,
    /// The revisions that lost their content by this call; 0 when all had lost it before.
    pub deleted: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RunCheckpointSnapshot {
    pub revision: u64,
    /// `deleted`: the run has ended and `content`, `short_term` and `long_term` are empty.
    pub state: CheckpointState,
    /// The commit time of the revision.
    pub written_at_ms: u64,
    pub content: String,
    pub payload_digest: String,
    pub short_term: Vec<CheckpointMemoryRef>,
    pub long_term: Vec<CheckpointMemoryRef>,
}

impl RunCheckpointSnapshot {
    /// Take the content out; the state, the times and the digest stay
    /// (MEDULLA-DURABLE-KERNEL-R028.1.8). `false` when it is gone already.
    pub fn delete_content(&mut self) -> bool {
        let Ok(next) = self.state.apply(CheckpointEvent::Delete) else {
            return false;
        };
        self.state = next;
        self.content.clear();
        self.short_term.clear();
        self.long_term.clear();
        true
    }
}

impl CheckpointContent {
    pub fn validate(&self) -> Result<(), String> {
        if self.content.is_empty() || self.content.len() > MAX_CHECKPOINT_BYTES {
            return Err("checkpoint content is empty or exceeds one MiB".into());
        }
        if hex::encode(Sha256::digest(self.content.as_bytes())) != self.payload_digest {
            return Err("checkpoint content digest mismatch".into());
        }
        let json: serde_json::Value = serde_json::from_str(&self.content)
            .map_err(|_| "checkpoint content must be UTF-8 JSON".to_string())?;
        if !json.is_object() {
            return Err("checkpoint content must be a JSON object".into());
        }
        for reference in self.short_term.iter().chain(self.long_term.iter()) {
            bounded_id(&reference.document_id)?;
            if reference.digest.len() != 64
                || !reference
                    .digest
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            {
                return Err("checkpoint memory reference digest is invalid".into());
            }
        }
        if serde_json::to_vec(self).map_err(|e| e.to_string())?.len() > MAX_CHECKPOINT_BYTES {
            return Err("checkpoint snapshot exceeds one MiB".into());
        }
        Ok(())
    }
}

impl PublishRunCheckpointRequest {
    pub fn validate(&self) -> Result<(), String> {
        for id in [
            &self.tenant,
            &self.work_item_id,
            &self.run_id,
            &self.context_id,
            &self.worker_id,
            &self.idempotency_key,
        ] {
            bounded_id(id)?;
        }
        self.snapshot.validate()
    }
}

impl GetRunCheckpointRequest {
    pub fn validate(&self) -> Result<(), String> {
        for id in [
            &self.tenant,
            &self.work_item_id,
            &self.run_id,
            &self.context_id,
        ] {
            bounded_id(id)?;
        }
        if let Some(claim) = &self.current_claim {
            bounded_id(&claim.worker_id)?;
        }
        Ok(())
    }
}

fn bounded_id(id: &str) -> Result<(), String> {
    if id.trim().is_empty() || id.len() > 512 {
        return Err("checkpoint identifier is empty or oversized".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;

/// Owner-authorized checkpoint and WorkItem projection from one native read snapshot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RunCheckpointRead {
    pub context_id: String,
    pub work_item: medulla_work_types_orchestration::work_item_read::WorkItemView,
    #[serde(flatten)]
    pub snapshot: RunCheckpointSnapshot,
}
