//! The rows of a graph that hold rights, read without a copy of the graph.
//!
//! Tenant links, stewardships, source groups and knowledge units decide what a caller sees of
//! other rows. They are read through the indexes of labels and ids. Those follow the published
//! versions, so a graph with nodes no version covers yet (a staged one) is scanned instead: a
//! right given or taken by an earlier write of the same batch counts for the later ones.

use medulla_graph_core::graph::GraphCore;
#[cfg(feature = "security")]
use medulla_graph_core::rls::{SourceGroups, SOURCE_GROUP_NODE_PREFIX};

type Row = (String, Vec<u8>);

/// The rows that name `label` anywhere the label index looks, or, on a staged graph, anywhere at
/// all; the caller judges the label itself. In the order of their ids.
pub(crate) fn rows_of_label(core: &GraphCore, label: &str) -> Vec<Row> {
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

#[cfg(all(test, feature = "security"))]
mod tests {
    use super::*;
    use crate::read_scope::tenant_reach_of;

    /// MEDULLA-IDENTITY-R760.7: a tenant link and a source group staged after the indexes were
    /// built give their rights, and one removed there gives none.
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
