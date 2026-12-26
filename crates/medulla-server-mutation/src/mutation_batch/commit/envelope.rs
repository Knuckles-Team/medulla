use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use medulla_graph_core::graph::GraphCore;
use medulla_kernel::graph_delta::GraphRowDelta;
use medulla_protocol_types::change_envelope::ChangeEnvelope;
use medulla_protocol_types::protocol::Method;

/// Vectors and node removals an envelope carries. Vectors live in the
/// semantic store beside the snapshot, so they are published after the
/// snapshot swap (MEDULLA-UNIFIED-DATA-PLANE-R651.7.3).
#[derive(Default)]
struct StagedVectors<'a> {
    added: Vec<(&'a str, &'a [f32])>,
    removed: Vec<&'a str>,
    /// Embedding-space declarations, published before the vectors so a vector is checked
    /// against the space it was written under (MEDULLA-FEDERATED-QUERY-R039.1.7).
    declared: Vec<&'a medulla_index_types::embedding::EmbeddingSpaceRef>,
}

/// A projection slower than this names its phases in the log, so a slow envelope says
/// whether the rows or the vector publication spent the time.
const SLOW_PROJECTION: Duration = Duration::from_secs(1);

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Publish the graph-row projection of a durably committed ChangeEnvelope.
/// Durable redb state remains authoritative; a failure here is repaired from the
/// transactional `engine.projection.rebuild` outbox rather than rolling back or
/// pretending the envelope did not commit.
///
/// `shard` is the durable shard that stores the envelope's graph: the drift monitors key
/// the vectors the envelope carries by it (MEDULLA-DECISION-ENGINE-R174.8.3).
pub fn publish_change_envelope_projection(
    core: &Arc<GraphCore>,
    envelope: &ChangeEnvelope,
    shard: u32,
) -> Result<(), String> {
    // Project into an isolated copy first. A late CAS failure or missing edge
    // endpoint must never leave the live cache with only the earlier operations
    // applied after the authoritative redb transaction committed atomically.
    let started = Instant::now();
    // The version this commit made authoritative: the envelope committed against the
    // graph version it expected, so its commit is the next one. The serving counter is
    // published at exactly that version, never counted from wherever it stands now: a
    // reader that accounted the durable commit before this publication (the counter is
    // already at the target) must not make the same commit count twice.
    let medulla_protocol_types::mutation_batch::VersionExpectation::Graph(expected) =
        envelope.mutation.version_expectation
    else {
        return Err("ChangeEnvelope projection requires a graph version expectation".to_string());
    };
    let target_graph_version = expected
        .checked_add(1)
        .ok_or_else(|| "authoritative graph version overflow".to_string())?;
    let source_version = core.version();
    if source_version != expected && source_version != target_graph_version {
        return Err(format!(
            "ChangeEnvelope projection raced another write: expected version {expected}, current {source_version}"
        ));
    }
    let mut vectors = StagedVectors::default();
    if !publish_named_rows(
        core,
        envelope,
        source_version,
        target_graph_version,
        &mut vectors,
    )? {
        vectors = StagedVectors::default();
        publish_whole_image(
            core,
            envelope,
            source_version,
            target_graph_version,
            &mut vectors,
        )?;
    }
    let installed = started.elapsed();
    let published = publish_vectors(core, vectors, envelope, shard);
    let total = started.elapsed();
    medulla_kernel::commit_clock::note(medulla_kernel::commit_clock::Stage::Publish, total);
    if total >= SLOW_PROJECTION {
        tracing::warn!(
            target: "medulla::projection",
            operations = envelope.mutation.operations.len(),
            graph_version = source_version,
            rows_ms = millis(installed),
            vectors_ms = millis(total.saturating_sub(installed)),
            total_ms = millis(total),
            "slow change-envelope projection"
        );
    }
    published
}

/// The rows `operations` name, when they name every row they can read or change; `None` when
/// the graph has to be staged whole. A node that is removed and written again in one envelope
/// loses its edges to rows the envelope does not name, which a copy of the named rows cannot show.
fn named_rows(
    operations: &[medulla_protocol_types::mutation_batch::MutationOperation],
) -> Option<BTreeSet<&str>> {
    let mut rows = BTreeSet::new();
    let mut removed = BTreeSet::new();
    for operation in operations {
        match &operation.method {
            Method::AddNode { node_id, .. } | Method::CreateNodeIfAbsent { node_id, .. } => {
                if removed.contains(node_id.as_str()) {
                    return None;
                }
                rows.insert(node_id.as_str());
            }
            Method::CompareAndSetNodeFields { node_id, .. } => {
                rows.insert(node_id);
            }
            Method::RemoveNode { node_id } => {
                rows.insert(node_id);
                removed.insert(node_id.as_str());
            }
            Method::AddEdge {
                source_id,
                target_id,
                ..
            }
            | Method::RemoveEdge {
                source_id,
                target_id,
                ..
            } => {
                rows.insert(source_id);
                rows.insert(target_id);
            }
            Method::AddEmbedding { .. } | Method::DeclareEmbeddingSpace { .. } => {}
            _ => return None,
        }
    }
    Some(rows)
}

/// Stage the operations on a copy of the rows they name and publish the row difference, so the
/// cost follows the envelope and not the graph (MEDULLA-DURABLE-KERNEL-R064.4). A refused
/// operation leaves the live graph as it was. `false`, with the live graph unchanged, when only
/// the whole image is certain.
fn publish_named_rows<'a>(
    core: &GraphCore,
    envelope: &'a ChangeEnvelope,
    source_version: u64,
    target_version: u64,
    vectors: &mut StagedVectors<'a>,
) -> Result<bool, String> {
    let operations = &envelope.mutation.operations;
    let Some(rows) = named_rows(operations) else {
        return Ok(false);
    };
    let Ok((before, version)) = core.rows_image(rows) else {
        return Ok(false);
    };
    if version != source_version {
        return Ok(false);
    }
    let staged = GraphCore::from_snapshot(before.clone(), version)?;
    for operation in operations {
        stage_operation(&staged, operation, vectors)?;
    }
    let delta = GraphRowDelta::between(&before, &staged.snapshot())?;
    if core.version() != source_version || delta.publish_to(core, target_version).is_err() {
        return Ok(false);
    }
    if !core.mark_dirty_at(target_version) {
        // The commit was accounted before its rows were here: an answer kept since then holds
        // this version with the rows of the one before.
        core.note_unversioned_change();
    }
    Ok(true)
}

/// Stage the operations on a copy of the whole graph and install the copy.
fn publish_whole_image<'a>(
    core: &GraphCore,
    envelope: &'a ChangeEnvelope,
    source_version: u64,
    target_version: u64,
    vectors: &mut StagedVectors<'a>,
) -> Result<(), String> {
    let staged = GraphCore::new();
    let (live, complete) = core.snapshot_to_install();
    staged.install_committed_snapshot(live, source_version)?;
    for operation in &envelope.mutation.operations {
        stage_operation(&staged, operation, vectors)?;
    }
    if core.version() != source_version {
        return Err(format!(
            "ChangeEnvelope projection raced another write: expected version {source_version}, current {}",
            core.version()
        ));
    }
    if !complete {
        core.note_eviction();
    }
    core.install_committed_snapshot(staged.snapshot(), target_version)
}

/// Apply one committed operation to the staged copy.
fn stage_operation<'a>(
    staged: &GraphCore,
    operation: &'a medulla_protocol_types::mutation_batch::MutationOperation,
    vectors: &mut StagedVectors<'a>,
) -> Result<(), String> {
    match &operation.method {
        Method::AddNode {
            node_id,
            properties_msgpack,
        } => staged.add_node(node_id.clone(), properties_msgpack.clone()),
        Method::CreateNodeIfAbsent {
            node_id,
            properties_msgpack,
        } => {
            let _ = staged.create_node_if_absent(node_id.clone(), properties_msgpack.clone());
        }
        Method::RemoveNode { node_id } => {
            staged.remove_node(node_id.clone());
            vectors.removed.push(node_id);
        }
        Method::AddEmbedding { node_id, embedding } => stage_vector(node_id, embedding, vectors)?,
        Method::DeclareEmbeddingSpace { space } => vectors.declared.push(space),
        Method::CompareAndSetNodeFields {
            node_id,
            conditions_msgpack,
            updates_msgpack,
        } => stage_cas(staged, node_id, conditions_msgpack, updates_msgpack)?,
        Method::AddEdge {
            source_id,
            target_id,
            properties_msgpack,
        } => staged.add_edge(
            source_id.clone(),
            target_id.clone(),
            properties_msgpack.clone(),
        )?,
        Method::RemoveEdge {
            source_id,
            target_id,
            relationship,
        } => staged.remove_edge_scoped(
            source_id.clone(),
            target_id.clone(),
            relationship.as_deref(),
        ),
        Method::ClearGraph => staged.clear(),
        other => {
            return Err(format!(
                "ChangeEnvelope contains a non-projectable operation in domain {:?}",
                medulla_server_api_knob_config::batch_compile::canonical::domain_for(
                    other,
                    operation.surface
                )
            ));
        }
    }
    Ok(())
}

fn stage_vector<'a>(
    node_id: &'a str,
    embedding: &'a [f32],
    vectors: &mut StagedVectors<'a>,
) -> Result<(), String> {
    if embedding.is_empty() || embedding.iter().any(|x| !x.is_finite()) {
        return Err(format!(
            "committed embedding for '{node_id}' is not a finite vector"
        ));
    }
    vectors.added.push((node_id, embedding));
    Ok(())
}

fn stage_cas(
    staged: &GraphCore,
    node_id: &str,
    conditions_msgpack: &[u8],
    updates_msgpack: &[u8],
) -> Result<(), String> {
    let conditions = medulla_types::msgpack::decode_property_object(conditions_msgpack)
        .map_err(|_| "invalid committed CAS conditions".to_string())?;
    let updates = medulla_types::msgpack::decode_property_object(updates_msgpack)
        .map_err(|_| "invalid committed CAS updates".to_string())?;
    if !staged.compare_and_set_fields(node_id, &conditions, &updates) {
        return Err(format!(
            "committed CAS projection for '{}' no longer matches RAM",
            node_id
        ));
    }
    Ok(())
}

/// Publish staged vectors after the snapshot swap; a removed node loses its vector.
fn publish_vectors(
    core: &GraphCore,
    vectors: StagedVectors<'_>,
    envelope: &ChangeEnvelope,
    shard: u32,
) -> Result<(), String> {
    if vectors.added.is_empty() && vectors.removed.is_empty() && vectors.declared.is_empty() {
        return Ok(());
    }
    let mut semantic = core.semantic_store.write();
    for space in vectors.declared {
        semantic
            .declare_space(space.clone())
            .map_err(|error| format!("committed embedding space `{}`: {error}", space.digest))?;
    }
    // The frontier the Discover verdict measures staleness against.
    semantic.record_embedded_through(core.version());
    for node_id in vectors.removed {
        semantic.remove_embedding(node_id);
    }
    for (node_id, embedding) in &vectors.added {
        semantic
            .add_embedding(node_id.to_string(), embedding.to_vec())
            .map_err(|error| format!("committed embedding for '{node_id}': {error}"))?;
    }
    drop(semantic);
    report_vectors(core, &vectors.added, envelope, shard);
    Ok(())
}

/// Report the vectors an envelope added to the one point the single `AddEmbedding` commit
/// reports through, so the drift monitors see a batch the same as a single write.
fn report_vectors(
    core: &GraphCore,
    added: &[(&str, &[f32])],
    envelope: &ChangeEnvelope,
    shard: u32,
) {
    if added.is_empty() {
        return;
    }
    let identity = &envelope.mutation.identity;
    let Some(graph) = identity.scope().graph_name() else {
        return;
    };
    let tenant = medulla_types::tenant_identity::tenant_scope_of(identity.tenant().as_str());
    let scope = medulla_retrieval::discover_signals::EmbeddingScope {
        tenant: &tenant,
        graph: graph.as_str(),
        shard,
    };
    let version = core.version();
    for (node_id, embedding) in added {
        medulla_retrieval::discover_signals::report_embedding_write(
            core, &scope, node_id, embedding, version,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_mutation_types::mutation_scope::MutationSurface;
    use medulla_protocol_types::change_envelope::{MaterialClass, CHANGE_ENVELOPE_VERSION};
    use medulla_protocol_types_result_contract::change_envelope::{
        ContentVersion, ContentVersionPosition, PrivacyAttestation,
    };
    use medulla_server_api::batch_compile::{compile_methods, CompileBatch};

    fn row(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    fn envelope(expected: u64, methods: Vec<Method>) -> ChangeEnvelope {
        let mutation = compile_methods(
            CompileBatch {
                status_writer: medulla_types::edit_machine::StatusWriter::Caller,
                batch_id: "rows",
                request_id: 1,
                attempt_nonce: None,
                principal: Some("test-principal"),
                tenant: "tenant-a",
                graph: "graph-a",
                placement_epoch: 0,
                idempotency_key: "rows",
                expected_graph_version: Some(expected),
                fencing_token: None,
                created_at_ms: 1,
                default_surface: MutationSurface::Graph,
                authoritative_state: None,
            },
            methods,
        )
        .unwrap();
        ChangeEnvelope {
            schema_version: CHANGE_ENVELOPE_VERSION,
            envelope_id: "rows".into(),
            mutation,
            content_version: ContentVersion {
                object_id: "rows".into(),
                digest_algorithm: "sha256".into(),
                digest: "a".repeat(64),
                previous_digest: None,
                source_version: ContentVersionPosition::Sequence(1),
            },
            cursor: None,
            blobs: Vec::new(),
            features: Vec::new(),
            evidence: Vec::new(),
            policies: Vec::new(),
            lineage: Vec::new(),
            privacy: PrivacyAttestation {
                policy_version: "privacy-v1".into(),
                sanitizer_version: "sanitizer-v1".into(),
                sanitized_payload_digest: "b".repeat(64),
            },
            material_class: MaterialClass::Attested,
            commit_seq: None,
            commit_descriptor_ref: None,
        }
    }

    fn graph() -> GraphCore {
        let core = GraphCore::new();
        for id in ["a", "b", "c", "gone"] {
            core.add_node(id.into(), row(serde_json::json!({"type": "Thing", "n": 0})));
        }
        for (source, target, kind) in [
            ("a", "b", "one"),
            ("a", "b", "two"),
            ("c", "gone", "one"),
            ("gone", "a", "one"),
        ] {
            let properties = row(serde_json::json!({"relationship": kind}));
            core.add_edge(source.into(), target.into(), properties)
                .unwrap();
        }
        core.mark_dirty();
        core
    }

    type Rows = (Vec<(String, Vec<u8>)>, Vec<(String, String, Vec<u8>)>);

    fn rows_of(core: &GraphCore) -> Rows {
        let image = core.snapshot();
        let mut nodes: Vec<_> = image
            .nodes
            .iter()
            .map(|(id, row)| (id.clone(), row.to_vec()))
            .collect();
        let mut edges: Vec<_> = image
            .edges
            .iter()
            .map(|(source, target, row)| (source.clone(), target.clone(), row.to_vec()))
            .collect();
        nodes.sort();
        edges.sort();
        (nodes, edges)
    }

    fn every_row_operation() -> Vec<Method> {
        let object = |value: serde_json::Value| row(value);
        vec![
            Method::AddNode {
                node_id: "new".into(),
                properties_msgpack: row(serde_json::json!({"type": "Other"})),
            },
            Method::CreateNodeIfAbsent {
                node_id: "b".into(),
                properties_msgpack: row(serde_json::json!({"type": "Ignored"})),
            },
            Method::CompareAndSetNodeFields {
                node_id: "a".into(),
                conditions_msgpack: object(serde_json::json!({"n": 0})),
                updates_msgpack: object(serde_json::json!({"n": 1})),
            },
            Method::AddEdge {
                source_id: "new".into(),
                target_id: "b".into(),
                properties_msgpack: row(serde_json::json!({"relationship": "one"})),
            },
            Method::RemoveEdge {
                source_id: "a".into(),
                target_id: "b".into(),
                relationship: Some("one".into()),
            },
            // Its edge to `c` is named by no operation.
            Method::RemoveNode {
                node_id: "gone".into(),
            },
        ]
    }

    /// The rows, the version and the label index equal those of the whole image, and no whole
    /// copy of the graph is made.
    // spec: MEDULLA-DURABLE-KERNEL-R064.7
    #[test]
    fn an_envelope_publishes_its_rows_without_a_copy_of_the_graph() {
        let (by_rows, by_image) = (Arc::new(graph()), graph());
        assert_eq!(by_rows.get_nodes_by_label("Thing", 10).len(), 4);
        let version = by_rows.version();
        let envelope = envelope(version, every_row_operation());

        let copies = by_rows.whole_copies();
        publish_change_envelope_projection(&by_rows, &envelope, 0).unwrap();
        assert_eq!(by_rows.whole_copies(), copies);
        let mut vectors = StagedVectors::default();
        publish_whole_image(&by_image, &envelope, version, version + 1, &mut vectors).unwrap();

        assert_eq!(rows_of(&by_rows), rows_of(&by_image));
        assert_eq!(by_rows.version(), version + 1);
        for label in ["Thing", "Other", "Ignored"] {
            let ids = |core: &GraphCore| {
                let mut ids: Vec<_> = core
                    .get_nodes_by_label(label, 10)
                    .into_iter()
                    .map(|(id, _)| id)
                    .collect();
                ids.sort();
                ids
            };
            assert_eq!(ids(&by_rows), ids(&by_image), "{label}");
        }
    }

    /// The counter can reach the version of the commit before its rows are published.
    // spec: MEDULLA-DURABLE-KERNEL-R064.7
    #[test]
    fn a_commit_that_was_already_accounted_counts_once() {
        let core = Arc::new(graph());
        let version = core.version();
        let envelope = envelope(version, every_row_operation());
        assert!(core.account_durable_version(version + 1));
        assert_eq!(core.get_nodes_by_label("Other", 10).len(), 0);
        publish_change_envelope_projection(&core, &envelope, 0).unwrap();
        assert_eq!(core.version(), version + 1);
        assert_eq!(core.get_nodes_by_label("Other", 10).len(), 1);
    }

    /// A node removed and written again loses the edges no operation names, which only the
    /// whole image shows.
    // spec: MEDULLA-DURABLE-KERNEL-R064.7
    #[test]
    fn a_node_written_again_after_its_removal_takes_the_whole_image() {
        let core = Arc::new(graph());
        let envelope = envelope(
            core.version(),
            vec![
                Method::RemoveNode {
                    node_id: "gone".into(),
                },
                Method::AddNode {
                    node_id: "gone".into(),
                    properties_msgpack: row(serde_json::json!({"type": "Thing"})),
                },
            ],
        );
        assert!(named_rows(&envelope.mutation.operations).is_none());
        publish_change_envelope_projection(&core, &envelope, 0).unwrap();
        assert!(core.has_node("gone"));
        assert!(rows_of(&core)
            .1
            .iter()
            .all(|(source, target, _)| source != "gone" && target != "gone"));
    }
}
