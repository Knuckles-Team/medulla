//! The name by which every store of a graph knows one commit
//! (MEDULLA-OBJECT-STORAGE-BACKEND-R003). A store without an object root records it too.

use serde::{Deserialize, Serialize};

/// One commit as every store that has it records it. A client chooses the id of its batch, so two
/// engines can have committed the same id; the time tells them apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitName {
    pub batch_id: String,
    pub committed_at_ms: u64,
}

impl CommitName {
    pub fn of(record: &medulla_protocol_types::mutation_batch::MutationBatchRecord) -> Self {
        Self {
            batch_id: record.batch.batch_id.clone(),
            committed_at_ms: record.committed_at_ms,
        }
    }
}
