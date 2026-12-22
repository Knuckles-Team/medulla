//! Loading durable material into a resident `GraphCore`, and the manifest transitions
//! that record how far that load got (CONCEPT:MEDULLA-KG.sharding.paged-lazy-open, DIST-P2-5).
//!
//! An image arrives either whole ([`load_material`]) or one bounded page at a time
//! ([`apply_material_page`]); both go through the SAME `add_node_no_ledger`/`add_edge_no_ledger`/
//! semantic-store calls, so a paged open is byte-identical to an eager one. Loading a row is no
//! write: it adds no entry to the mutation ledger and moves no usage counter. The manifest is what makes a
//! partial image safe to serve: it stays PARTIAL and not valid until the final page has
//! rebuilt the secondary indexes, and a source snapshot that moves mid-load fails the image
//! rather than letting a mixed snapshot be advertised.

use super::*;

/// Whether `page` comes from a DIFFERENT source snapshot than the manifest already
/// recorded — a mixed snapshot the caller must never advertise. Only decidable when both
/// sides name a version.
pub(super) fn snapshot_changed(
    manifest_ref: &Arc<RwLock<MaterializationManifest>>,
    page: &MaterialPage,
) -> bool {
    let prior = manifest_ref
        .read()
        .ok()
        .and_then(|manifest| manifest.source_snapshot_version);
    prior.is_some()
        && page.source_snapshot_version.is_some()
        && prior != page.source_snapshot_version
}

/// Whether `page` repeats the position the manifest already recorded without
/// carrying a single row: the source returned nothing new yet still claims more
/// remains, and its resume token is the one it was given. Applying it would
/// leave the image exactly as it was and ask for the same page again.
pub(super) fn made_no_progress(
    manifest_ref: &Arc<RwLock<MaterializationManifest>>,
    page: &MaterialPage,
) -> bool {
    if !page.nodes.is_empty() || !page.edges.is_empty() {
        return false;
    }
    let Some(next) = page.next_cursor.as_ref() else {
        return false;
    };
    manifest_ref
        .read()
        .ok()
        .and_then(|manifest| manifest.completeness_cursor.clone())
        .is_some_and(|recorded| &recorded == next)
}

/// Fold one applied page into the manifest. The graph stays PARTIAL and invalid even on
/// the last page: exhausting the source cursor is not availability, because maintained
/// indexes must first rebuild against this exact resident image.
pub(super) fn advance_partial_manifest(
    manifest_ref: &Arc<RwLock<MaterializationManifest>>,
    page: &MaterialPage,
    next_cursor: Option<MaterializeCursor>,
) {
    let Ok(mut manifest) = manifest_ref.write() else {
        return;
    };
    manifest.loaded_nodes = manifest
        .loaded_nodes
        .saturating_add(page.nodes.len() as u64);
    manifest.loaded_edges = manifest
        .loaded_edges
        .saturating_add(page.edges.len() as u64);
    manifest.source_snapshot_version = manifest
        .source_snapshot_version
        .or(page.source_snapshot_version);
    manifest.completeness_cursor = next_cursor;
    manifest.apply_phase(MaterializationEvent::AdvancePartialManifest, false);
}

/// Rebuild the secondary indexes against the now-complete resident image and settle the
/// manifest: COMPLETE and valid when every content-derived index came up valid, FAILED
/// otherwise.
pub(super) fn finish_materialization(
    manifest_ref: &Arc<RwLock<MaterializationManifest>>,
    core: &Arc<GraphCore>,
    graph: &str,
) {
    let step = medulla_observe::startup().step("index_rebuild", graph);
    rebuild_secondary_indexes(core);
    let indexes_valid = secondary_indexes_valid(core);
    if indexes_valid {
        step.ok();
    } else {
        step.failed("SECONDARY_INDEX_INVALID");
    }
    if let Ok(mut manifest) = manifest_ref.write() {
        let event = if indexes_valid {
            MaterializationEvent::FinishMaterialization
        } else {
            MaterializationEvent::Fail
        };
        manifest.apply_phase(event, indexes_valid);
    }
}

/// Read the stored vector store of `graph`. When the bytes can not be read, the graph still
/// opens with a store that refuses every use, the health report names the graph, and the bytes
/// stay as they are (MEDULLA-DURABLE-KERNEL-R895.1).
pub fn load_vectors(graph: &str, bytes: &[u8]) -> medulla_semantic_index::semantic::SemanticStore {
    let limits = medulla_types::msgpack::MsgpackLimits::stored_row(bytes.len());
    if let Ok(store) = medulla_types::msgpack::decode_bounded(bytes, limits) {
        return store;
    }
    tracing::error!(
        graph,
        bytes = bytes.len(),
        "the stored vectors of this graph can not be read; vector reads and writes refuse"
    );
    medulla_semantic_index::unreadable::count_one();
    let name = format!("vectors:{graph}");
    let report = medulla_types_contract::readiness_report::Warmup {
        name: name.clone(),
        state_text: "failed".to_string(),
        since_unix_ms: 0,
        took_ms: None,
        waiting: 0,
        waited_calls: 0,
        waited_ms: 0,
        gave_up: 0,
        reason: Some(medulla_semantic_index::unreadable::REFUSAL.to_string()),
    };
    medulla_observe::warmups().register(&name, Arc::new(move || report.clone()));
    medulla_semantic_index::semantic::SemanticStore::unreadable()
}

/// Replay a FULL durable material into a fresh core: its schema authority, every node and
/// edge, and the encoded semantic store if one was captured. The eager counterpart of
/// [`apply_material_page`].
pub(super) fn load_material(graph: &str, core: &Arc<GraphCore>, material: GraphMaterial) {
    if let Some(sources) = material.schema_sources {
        core.install_schema_sources(sources);
    }
    for (node_id, props) in material.nodes {
        core.add_node_no_ledger(node_id, props);
    }
    for (src, tgt, props) in material.edges {
        let _ = core.add_edge_no_ledger(src, tgt, props);
    }
    if !material.semantic.is_empty() {
        *core.semantic_store.write() = load_vectors(graph, &material.semantic);
    }
}

/// Replay one [`MaterialPage`] into `core` via the SAME row and semantic-store calls [`GraphRegistry::open_lazy`]'s full-material path uses
/// (CONCEPT:MEDULLA-KG.sharding.paged-lazy-open, DIST-P2-5) — shared by
/// [`GraphRegistry::open_lazy_paged`] and [`GraphRegistry::page_in`] so a paged
/// open is byte-identical, one page at a time, to the eager/full-material one.
pub(super) fn apply_material_page(graph: &str, core: &Arc<GraphCore>, page: &MaterialPage) {
    if let Some(sources) = &page.schema_sources {
        core.install_schema_sources(Arc::clone(sources));
    }
    for (node_id, props) in &page.nodes {
        core.add_node_no_ledger(node_id.clone(), props.clone());
    }
    for (src, tgt, props) in &page.edges {
        let _ = core.add_edge_no_ledger(src.clone(), tgt.clone(), props.clone());
    }
    if !page.semantic.is_empty() {
        *core.semantic_store.write() = load_vectors(graph, &page.semantic);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R895.1
    #[test]
    fn a_graph_with_unreadable_vectors_opens_and_the_health_report_names_it() {
        let core = Arc::new(GraphCore::new());
        let material = GraphMaterial {
            nodes: vec![("kept".to_string(), Vec::new())],
            semantic: b"not a vector store".to_vec(),
            ..GraphMaterial::default()
        };
        load_material("damaged", &core, material);
        assert!(core.has_node("kept"));
        assert!(core.semantic_store.read().is_unreadable());
        let report = medulla_observe::warmups().snapshot();
        let named = report.iter().find(|row| row.name == "vectors:damaged");
        assert_eq!(named.map(|row| row.state_text.as_str()), Some("failed"));
        assert!(medulla_semantic_index::unreadable::count() > 0);
    }

    // spec: MEDULLA-DECISION-ENGINE-R154.1
    #[test]
    fn loading_a_graph_is_no_write_of_its_rows() {
        let row = |value: serde_json::Value| rmp_serde::to_vec_named(&value).unwrap();
        let counter = row(serde_json::json!({"bytes": 40}));
        // In the order of the store: the usage counter of a tenant comes before its memories.
        let nodes = vec![
            ("memory-quota:t".to_string(), counter.clone()),
            (
                "memory:t:1".to_string(),
                row(serde_json::json!({"tenant_scope": "t"})),
            ),
        ];
        let edges = vec![(nodes[0].0.clone(), nodes[1].0.clone(), Vec::new())];
        let whole = Arc::new(GraphCore::new());
        load_material(
            "whole",
            &whole,
            GraphMaterial {
                nodes: nodes.clone(),
                edges: edges.clone(),
                ..GraphMaterial::default()
            },
        );
        let paged = Arc::new(GraphCore::new());
        let page = MaterialPage {
            nodes,
            edges,
            ..MaterialPage::default()
        };
        apply_material_page("paged", &paged, &page);
        for core in [whole, paged] {
            assert_eq!((core.node_count(), core.edge_count()), (2, 1));
            assert_eq!(
                core.get_node_properties("memory-quota:t"),
                Some(counter.clone())
            );
            assert_eq!(core.ledger_len(), 0);
        }
    }
}
