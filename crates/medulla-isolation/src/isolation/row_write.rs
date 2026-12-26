//! The row rule applied to a write (MEDULLA-IDENTITY-R760.5).
//!
//! A write must pass the same row rule as a read of the node it changes. The read rule is
//! [`IsolationLayer::can_see_row`] over the stored row's own visibility keys, widened by the
//! stewardship row rule for the assets a principal owns or stewards. A steward who sees a node
//! only by that widening may write only the approval fields.

#[cfg(feature = "security")]
use super::steward_rows::{stewarded_assets, writes_only_approval_fields};
use super::IsolationLayer;

/// What a write sets on a stored node.
#[derive(Debug, Clone, Copy)]
pub enum WriteShape<'a> {
    /// The write merges these fields over the row.
    Fields(&'a [&'a str]),
    /// The write replaces or removes the whole row.
    Whole,
}

impl IsolationLayer {
    /// Whether `agent_id` may write the stored node `node_id`, whose stored properties are
    /// `stored`. `assignments` yields the stewardship assignment blobs of the graph and is
    /// consulted only when the ordinary row rule hides the node.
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
        #[cfg(feature = "security")]
        {
            let visibility = medulla_graph_row_rules::rls::row_visibility(stored);
            if self.can_see_row(agent_id, &visibility) {
                return true;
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
                return true;
            }
            let assignments: Vec<Vec<u8>> = assignments().into_iter().collect();
            let stewards = stewarded_assets(agent_id, assignments.iter().map(Vec::as_slice));
            stewards.contains(node_id)
                && matches!(shape, WriteShape::Fields(fields) if writes_only_approval_fields(fields.iter().copied()))
        }
        #[cfg(not(feature = "security"))]
        {
            let _ = (agent_id, node_id, stored, shape, assignments);
            true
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
