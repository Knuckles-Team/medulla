//! The rows of a graph that hold rights, read without a copy of the graph.
//!
//! Tenant links, stewardships, source groups and knowledge units decide what a caller sees of
//! other rows. They are read through the indexes of labels and ids. Those follow the published
//! versions, so a graph with nodes no version covers yet (a staged one) is scanned instead: a
//! right given or taken by an earlier write of the same batch counts for the later ones.

use medulla_graph_core::graph::GraphCore;
#[cfg(feature = "security")]
use medulla_graph_row_rules::rls::{SourceGroups, SOURCE_GROUP_NODE_PREFIX};
#[cfg(feature = "security")]
use medulla_isolation::isolation::steward_rows::stewarded_assets;
#[cfg(feature = "security")]
use std::{cell::OnceCell, collections::BTreeSet, sync::Arc};

type Row = (String, Vec<u8>);

/// What the graph says about the rights of one caller, read when the first row asks for it and
/// kept for the other rows of the same request.
#[derive(Default)]
pub(crate) struct Rights {
    #[cfg(feature = "security")]
    groups: OnceCell<Arc<SourceGroups>>,
    #[cfg(feature = "security")]
    stewarded: OnceCell<BTreeSet<String>>,
}

#[cfg(feature = "security")]
impl Rights {
    /// [`source_groups`], once.
    pub(crate) fn groups(
        &self,
        core: &GraphCore,
        is_system: &dyn Fn(&str) -> bool,
    ) -> Arc<SourceGroups> {
        Arc::clone(
            self.groups
                .get_or_init(|| Arc::new(source_groups(core, is_system))),
        )
    }

    /// Whether `agent` is a steward of the row `id`.
    pub(crate) fn stewards(&self, core: &GraphCore, agent: &str, id: &str) -> bool {
        self.stewarded
            .get_or_init(|| {
                let rows = crate::caller_rows::stored_assignments(core);
                stewarded_assets(agent, rows.iter().map(Vec::as_slice))
            })
            .contains(id)
    }
}

/// The rows that name `label` anywhere the label index looks, or, on a staged graph, anywhere at
/// all; the caller judges the label itself. In the order of their ids.
pub(crate) fn rows_of_label(core: &GraphCore, label: &str) -> Vec<Row> {
    #[cfg(test)]
    tests::READS.with(|reads| reads.set(reads.get() + 1));
    if core.has_unpublished_nodes() {
        let named = |blob: &[u8]| {
            blob.windows(label.len())
                .any(|part| part == label.as_bytes())
        };
        return scan(core, |_, blob| named(blob));
    }
    core.get_nodes_by_label(label, 0)
}

/// The source groups of the graph. `is_system` says whether an identity is one of `System`: a
/// group of `System` counts for every record, any other for those of who brought it in.
#[cfg(feature = "security")]
pub(crate) fn source_groups(core: &GraphCore, is_system: &dyn Fn(&str) -> bool) -> SourceGroups {
    #[cfg(test)]
    tests::READS.with(|reads| reads.set(reads.get() + 1));
    let rows = if core.has_unpublished_nodes() {
        scan(core, |id, _| id.starts_with(SOURCE_GROUP_NODE_PREFIX))
    } else {
        core.rows_with_prefix(SOURCE_GROUP_NODE_PREFIX)
    };
    SourceGroups::from_nodes(rows.iter().map(|(_, blob)| blob.as_slice()), is_system)
}

fn scan(core: &GraphCore, wanted: impl Fn(&str, &[u8]) -> bool) -> Vec<Row> {
    let mut rows: Vec<Row> = core
        .node_properties
        .iter()
        .filter(|row| wanted(row.key(), row.value()))
        .map(|row| (row.key().clone(), (**row.value()).clone()))
        .collect();
    rows.sort_unstable();
    rows
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "security")]
    use {super::*, crate::read_scope::tenant_reach_of};

    thread_local! {
        /// How often this thread read the rows of a label or the source groups.
        pub(super) static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// MEDULLA-IDENTITY-R760.7: the rows that hold rights are read once for all rows of a request,
    /// and each row gets the answer it gets alone.
    #[cfg(feature = "security")]
    #[test]
    fn a_batch_of_hidden_rows_reads_the_rows_of_rights_once() {
        use crate::carrier::GraphReadAuthority;
        use medulla_server_request_identity::authority_context::VerifiedRequestContext;
        let core = GraphCore::new();
        let put = |id: String, row: serde_json::Value| {
            core.add_node(id, rmp_serde::to_vec_named(&row).unwrap());
        };
        for n in 0..50 {
            put(
                format!("private-{n}"),
                serde_json::json!({"type": "Doc", "_owner_id": "bob", "_shared_scope": "private"}),
            );
            put(
                format!("source-{n}"),
                serde_json::json!({"type": "Doc", "source_access_public": false,
                    "source_access_read_roles": ["group:g"]}),
            );
        }
        put(
            "steward".into(),
            serde_json::json!({"type": "cat:StewardshipAssignment", "scope_kind": "asset",
                "scope_id": "private-7", "role": "steward", "principal": "alice"}),
        );
        core.mark_dirty();
        let reader = GraphReadAuthority::from_verified(
            &VerifiedRequestContext::verified_for_test("alice"),
            &medulla_isolation::isolation::IsolationLayer::new(),
        )
        .unwrap();
        let ids = core.node_ids();
        let alone: Vec<bool> = ids.iter().map(|id| reader.row_exists(&core, id)).collect();
        for (id, seen) in ids.iter().zip(&alone).filter(|(id, _)| id.contains('-')) {
            assert_eq!(*seen, id == "private-7", "{id}");
        }
        let before = READS.get();
        let rows = crate::row_sight::RowReads::new(&core, &reader);
        let together: Vec<bool> = ids.iter().map(|id| rows.exists(id)).collect();
        assert_eq!(READS.get() - before, 2, "assignments and groups, once each");
        assert_eq!(together, alone);
    }

    /// MEDULLA-IDENTITY-R760.7: a tenant link and a source group staged after the indexes were
    /// built give their rights, and one removed there gives none.
    #[cfg(feature = "security")]
    #[test]
    fn a_right_staged_after_the_indexes_were_built_counts() {
        let core = GraphCore::new();
        let put = |id: &str, row: serde_json::Value| {
            core.add_node(id.into(), rmp_serde::to_vec_named(&row).unwrap());
        };
        put("row", serde_json::json!({"type": "Doc"}));
        core.mark_dirty();
        let reaches = |core: &GraphCore| tenant_reach_of(core, "acme").contains("parent");
        let member = |core: &GraphCore| {
            source_groups(core, &|agent| agent == "etl").is_member("g", None, "alice")
        };
        assert!(!reaches(&core) && !member(&core));
        put(
            "link",
            serde_json::json!({"node_type": "TenantParent", "tenant": "acme",
                "parent": "parent", "shared": true}),
        );
        put(
            "source_group:g",
            serde_json::json!({"group_id": "g", "members": ["alice"], "_brought_in_by": "etl"}),
        );
        assert!(reaches(&core) && member(&core), "staged");
        core.mark_dirty();
        assert!(!core.has_unpublished_nodes());
        assert!(reaches(&core) && member(&core), "published");
        core.remove_node("link".into());
        core.remove_node("source_group:g".into());
        assert!(!reaches(&core) && !member(&core), "removed");
    }
}
