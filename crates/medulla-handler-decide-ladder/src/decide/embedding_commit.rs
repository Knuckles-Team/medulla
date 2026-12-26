//! Embeddings a blocking solve commits before it goes on: each write is durable before the
//! serving graph shows it, in batches the mutation write budget admits
//! (MEDULLA-DECISION-ENGINE-R174.2, R174.8.4).

use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Method;
use medulla_server_request_context::carrier::CarrierAuthority;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;
use sha2::Digest;

use super::run_record::StagedLink;
use super::stat_log::{commit_link_keyed, LinkWriter};
use super::SharedState;

/// The rows one durable batch may hold.
#[derive(Clone, Copy, Debug)]
pub struct BatchLimit {
    pub rows: usize,
    pub bytes: usize,
}

impl Default for BatchLimit {
    /// Half the budget of one mutation write: the rest holds the ids, digests and the other
    /// nodes a caller commits beside the rows.
    fn default() -> Self {
        Self {
            rows: medulla_protocol_types::mutation_batch::MAX_MUTATION_OPERATIONS / 2,
            bytes: medulla_mutation_types::mutation_scope::MAX_MUTATION_WRITE_BYTES / 2,
        }
    }
}

/// One node's new embedding.
pub type EmbeddingRow = (String, Vec<f32>);

/// The encoded size of a row: five bytes per component, its id in the row and in the
/// operation record, and the record's fixed fields.
fn row_bytes((id, vector): &EmbeddingRow) -> usize {
    vector.len() * 5 + id.len() * 2 + 256
}

impl BatchLimit {
    /// How many of the leading `rows` one batch holds; at least one when there is one.
    fn take(&self, rows: &[EmbeddingRow]) -> usize {
        let mut bytes = 0_usize;
        let fitting = rows
            .iter()
            .take(self.rows)
            .take_while(|row| {
                bytes = bytes.saturating_add(row_bytes(row));
                bytes <= self.bytes
            })
            .count();
        fitting.max(1).min(rows.len())
    }
}

/// Commits embeddings from a blocking solve as the verified caller.
pub struct EmbeddingCommits {
    state: SharedState,
    runtime: tokio::runtime::Handle,
    request_id: u64,
    principal: String,
    tenant: String,
    limit: BatchLimit,
    #[cfg(any(test, feature = "test-support"))]
    fault: Option<test_fault::Fault>,
}

impl EmbeddingCommits {
    /// The commits of request `request_id`; called on the runtime that serves it.
    pub fn new(
        state: &SharedState,
        verified: &VerifiedRequestContext,
        request_id: u64,
    ) -> Result<Self, String> {
        #[cfg(any(test, feature = "test-support"))]
        let fault = test_fault::FAULT.try_with(|fault| *fault).ok();
        Ok(Self {
            state: Arc::clone(state),
            runtime: tokio::runtime::Handle::current(),
            request_id,
            principal: verified.agent_id().to_string(),
            tenant: CarrierAuthority::from_verified(verified)?
                .tenant_scope()
                .to_string(),
            #[cfg(any(test, feature = "test-support"))]
            limit: fault.map_or_else(BatchLimit::default, |fault| fault.limit),
            #[cfg(not(any(test, feature = "test-support")))]
            limit: BatchLimit::default(),
            #[cfg(any(test, feature = "test-support"))]
            fault,
        })
    }

    /// Whether one batch holds every row.
    pub fn fits(&self, rows: &[EmbeddingRow]) -> bool {
        self.limit.take(rows) == rows.len()
    }

    /// Commit `rows` into `graph` in order, in as many durable batches as they need. Each batch
    /// is published to the serving graph at the version it committed. A failure leaves the
    /// batches before it committed. Blocks: never called on a runtime worker.
    pub fn commit(
        &self,
        core: &Arc<GraphCore>,
        graph: &str,
        what: &str,
        mut rows: Vec<EmbeddingRow>,
    ) -> Result<(), String> {
        #[cfg(any(test, feature = "test-support"))]
        let mut committed = 0_usize;
        while !rows.is_empty() {
            #[cfg(any(test, feature = "test-support"))]
            {
                if self
                    .fault
                    .and_then(|fault| fault.fail_after)
                    .is_some_and(|after| committed >= after)
                {
                    return Err(format!("ENGINE_UNAVAILABLE: injected {what} failure"));
                }
                committed += 1;
            }
            let rest = rows.split_off(self.limit.take(&rows));
            let batch = std::mem::replace(&mut rows, rest);
            let batch_id = self.batch_id(what, graph, &batch);
            let link = StagedLink {
                graph: graph.to_string(),
                core: Arc::clone(core),
                methods: batch
                    .into_iter()
                    .map(|(node_id, embedding)| Method::AddEmbedding { node_id, embedding })
                    .collect(),
            };
            let writer = LinkWriter {
                request_id: self.request_id,
                principal: &self.principal,
                tenant: &self.tenant,
            };
            self.runtime.block_on(commit_link_keyed(
                &self.state,
                &writer,
                link,
                what,
                &batch_id,
            ))?;
        }
        Ok(())
    }

    /// The batch's identity covers every row, so a resubmission whose vectors differ is a new
    /// batch and never a conflict with the earlier one.
    fn batch_id(&self, what: &str, graph: &str, rows: &[EmbeddingRow]) -> String {
        let mut digest = sha2::Sha256::new();
        for field in [self.tenant.as_str(), self.principal.as_str(), graph] {
            digest.update((field.len() as u64).to_be_bytes());
            digest.update(field.as_bytes());
        }
        digest.update(self.request_id.to_be_bytes());
        for (id, vector) in rows {
            digest.update((id.len() as u64).to_be_bytes());
            digest.update(id.as_bytes());
            digest.update((vector.len() as u64).to_be_bytes());
            for component in vector {
                digest.update(component.to_bits().to_be_bytes());
            }
        }
        format!("{what}:{}", hex::encode(digest.finalize()))
    }
}

/// A smaller batch limit and a failure between batches, for the requests of one test task.
#[cfg(any(test, feature = "test-support"))]
pub mod test_fault {
    /// What the commits of the scoped task do differently.
    #[derive(Clone, Copy, Debug)]
    pub struct Fault {
        pub limit: super::BatchLimit,
        /// Fail every commit once it has committed this many batches.
        pub fail_after: Option<usize>,
    }

    tokio::task_local! {
        pub static FAULT: Fault;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(count: usize, width: usize) -> Vec<EmbeddingRow> {
        (0..count)
            .map(|index| (format!("n{index}"), vec![0.0; width]))
            .collect()
    }

    // spec: MEDULLA-DECISION-ENGINE-R174.8.4
    #[test]
    fn a_batch_holds_the_rows_its_limits_admit() {
        let rows = rows(5, 4);
        let limit = |rows, bytes| BatchLimit { rows, bytes };
        assert_eq!(limit(2, usize::MAX).take(&rows), 2);
        assert_eq!(limit(10, usize::MAX).take(&rows), 5);
        assert_eq!(limit(10, row_bytes(&rows[0]) * 3).take(&rows), 3);
        assert_eq!(limit(10, 1).take(&rows), 1, "one row always makes progress");
        assert_eq!(limit(10, 1).take(&[]), 0);
        // The default admits the embeddings of a batch below the mutation write budget.
        let limit = BatchLimit::default();
        assert!(limit.bytes < medulla_mutation_types::mutation_scope::MAX_MUTATION_WRITE_BYTES);
        assert!(limit.rows < medulla_protocol_types::mutation_batch::MAX_MUTATION_OPERATIONS);
    }
}
