//! The row rule applied to a write (MEDULLA-IDENTITY-R760.5).
//!
//! A write must pass the same row rule as a read of the node it changes. The read rule is
//! [`IsolationLayer::can_see_row`] over the stored row's own visibility keys, widened by the
//! stewardship row rule for the assets a principal owns or stewards. A steward who sees a node
//! only by that widening may write only the approval fields.

#[cfg(feature = "security")]
use super::steward_rows::{stewarded_assets, writes_only_approval_fields};
use super::IsolationLayer;
#[cfg(feature = "security")]
use medulla_graph_core::rls::GrantRight;

/// What a write sets on a stored node.
#[derive(Debug, Clone, Copy)]
pub enum WriteShape<'a> {
    /// The write merges these fields over the row.
    Fields(&'a [&'a str]),
    /// The write replaces the whole row.
    Whole,
    /// The write removes the row.
    Removal,
}

/// What a caller may do with one stored row. This is the one judgement of every write
/// (MEDULLA-IDENTITY-R760.35).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowRight {
    /// The caller does not see the row, so it answers as an absent one.
    Hidden,
    /// The row is shared with the caller for reading.
    Reads,
    /// The caller may do what it asks for.
    Writes,
}

impl IsolationLayer {
    /// Whether `agent_id` sees the stored node `node_id` as the writer of `shape`: anything but
    /// [`RowRight::Hidden`].
    pub fn writer_sees_row<I>(
        &self,
        agent_id: &str,
        node_id: &str,
        stored: &[u8],
        shape: WriteShape<'_>,
        assignments: impl FnOnce() -> I,
    ) -> bool
    where
        I: IntoIterator<Item = Vec<u8>>,
    {
        self.row_right(agent_id, node_id, stored, shape, assignments) != RowRight::Hidden
    }

    /// Whether `agent_id` may read the stored node `node_id`.
    pub fn reads_open_row(&self, agent_id: &str, node_id: &str, stored: &[u8]) -> bool {
        let none = Vec::<Vec<u8>>::new;
        self.row_right(agent_id, node_id, stored, WriteShape::Whole, none) != RowRight::Hidden
    }

    /// Whether `agent_id` may change the stored node `node_id`, not only read it.
    pub fn changes_open_row(&self, agent_id: &str, node_id: &str, stored: &[u8]) -> bool {
        let none = Vec::<Vec<u8>>::new;
        self.row_right(agent_id, node_id, stored, WriteShape::Whole, none) == RowRight::Writes
    }

    /// What `agent_id` may do with the stored node `node_id`, whose stored properties are
    /// `stored`, by a write of `shape`. Who sees the row by a share, with a name or with
    /// everybody, may do what the row states for it; nothing stated is reading
    /// (MEDULLA-IDENTITY-R760.35, MEDULLA-IDENTITY-R760.45). `assignments` yields the stewardship assignment blobs of the graph and is
    /// consulted only when the ordinary row rule hides the node.
    pub fn row_right<I>(
        &self,
        agent_id: &str,
        node_id: &str,
        stored: &[u8],
        shape: WriteShape<'_>,
        assignments: impl FnOnce() -> I,
    ) -> RowRight
    where
        I: IntoIterator<Item = Vec<u8>>,
    {
        #[cfg(feature = "security")]
        {
            let visibility = medulla_graph_core::rls::row_visibility(stored);
            let reads = self.can_see_row(agent_id, &visibility);
            if reads {
                let needed = match shape {
                    WriteShape::Removal => GrantRight::WriteAndRemove,
                    WriteShape::Fields(_) | WriteShape::Whole => GrantRight::Write,
                };
                if self.writes_without_share(agent_id, &visibility)
                    || self.shared_right(agent_id, &visibility, stored) >= Some(needed)
                {
                    return RowRight::Writes;
                }
            }
            // MEDULLA-DECISION-ENGINE-R656.2: the envelope-governed record rows
            // (assistant profile, document set) carry their share ACL in the
            // stored record, not as row tags -- when the ordinary row rule hides
            // one, the record's own write rule judges it, so the owner's and an
            // Admin-share holder's resave of their own record passes.
            if matches!(
                crate::profile_access::envelope_admits_write(self, agent_id, stored),
                Some(true)
            ) {
                return RowRight::Writes;
            }
            let assignments: Vec<Vec<u8>> = assignments().into_iter().collect();
            let stewards = stewarded_assets(agent_id, assignments.iter().map(Vec::as_slice));
            let approves = stewards.contains(node_id)
                && matches!(shape, WriteShape::Fields(fields) if writes_only_approval_fields(fields.iter().copied()));
            match (approves, reads) {
                (true, _) => RowRight::Writes,
                (false, true) => RowRight::Reads,
                (false, false) => RowRight::Hidden,
            }
        }
        #[cfg(not(feature = "security"))]
        {
            let _ = (agent_id, node_id, stored, shape, assignments);
            RowRight::Writes
        }
    }
}

#[cfg(all(test, feature = "security"))]
mod tests {
    use super::*;

    fn blob(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_writer_needs_the_read_rule_and_a_steward_only_writes_approval_fields() {
        let layer = IsolationLayer::new();
        let row = blob(serde_json::json!({"_owner_id": "owner", "_shared_scope": "private"}));
        let none = Vec::<Vec<u8>>::new;
        assert!(layer.writer_sees_row("owner", "n", &row, WriteShape::Whole, none));
        assert!(!layer.writer_sees_row("mallory", "n", &row, WriteShape::Whole, none));
        let assignment = blob(serde_json::json!({
            "type": medulla_catalog_source_types::stewardship::ASSIGNMENT_LABEL,
            "scope_kind": "asset", "scope_id": "n", "role": "steward", "principal": "sam",
        }));
        let with = || vec![assignment.clone()];
        assert!(layer.writer_sees_row("sam", "n", &row, WriteShape::Fields(&["_grants"]), with));
        assert!(!layer.writer_sees_row("sam", "n", &row, WriteShape::Fields(&["name"]), with));
        assert!(!layer.writer_sees_row("sam", "n", &row, WriteShape::Whole, with));
        assert!(!layer.writer_sees_row(
            "sam",
            "other",
            &row,
            WriteShape::Fields(&["_grants"]),
            with
        ));
    }
}
