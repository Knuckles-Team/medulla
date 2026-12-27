//! Test-only accessors the white-box tests in `medulla-graph-core-tests` read through.
//! Compiled only under `test` or the `test-support` feature, so production
//! visibility of every field and helper below is unchanged.

pub use super::txn_maintenance::{importance_update, ImportanceChange};
use super::*;

impl GraphCore {
    /// Whether the lazy label index is built (warm).
    pub fn label_index_built_for_test(&self) -> bool {
        self.image().label_index.read().is_some()
    }

    /// Whether nobody holds the lock of the durable read seam.
    pub fn read_through_is_unlocked_for_test(&self) -> bool {
        self.read_through.try_write().is_some()
    }

    /// Whether the lazy node-id index is built (warm).
    pub fn node_id_index_built_for_test(&self) -> bool {
        self.image().node_id_index.read().is_some()
    }

    /// Whether the lazy edge-key index is built (warm).
    pub fn edge_key_index_built_for_test(&self) -> bool {
        self.image().edge_key_index.read().is_some()
    }

    /// Whether the lazy secondary property index is built (warm).
    pub fn property_index_built_for_test(&self) -> bool {
        self.image().property_index.read().is_some()
    }

    /// Whether the lazy JSONPath index is built (warm).
    pub fn path_index_built_for_test(&self) -> bool {
        self.image().path_index.read().is_some()
    }

    /// A copy of the warm RLS visibility index; `None` while it is cold.
    #[cfg(feature = "security")]
    pub fn visibility_index_for_test(&self) -> Option<HashMap<String, crate::rls::RowVisibility>> {
        self.image().visibility_index.read().clone()
    }

    /// Whether a `source → target` edge carrying `relationship` exists.
    pub fn edge_has_relationship_for_test(
        &self,
        source_id: &str,
        target_id: &str,
        relationship: &str,
    ) -> bool {
        self.edge_has_relationship(&self.image(), source_id, target_id, relationship)
    }
}

impl GraphTxn<'_> {
    /// Push one ledger entry through the transaction's capped ledger policy.
    pub fn push_ledger_for_test(&self, entry: String) {
        self.push_ledger(entry);
    }
}
