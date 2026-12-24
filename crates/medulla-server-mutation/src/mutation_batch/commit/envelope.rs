use std::sync::Arc;
use std::time::{Duration, Instant};

use medulla_graph_core::graph::GraphCore;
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
/// whether the staged copy, the staged operations, the live install or the vector
/// publication spent the time.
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
    // The final snapshot swap is the one publication point observed by readers.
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
    let staged = Arc::new(GraphCore::new());
    let (live, complete) = core.snapshot_to_install();
    staged.install_committed_snapshot(live, source_version)?;
    let copied = started.elapsed();
    let mut vectors = StagedVectors::default();
    for operation in &envelope.mutation.operations {
        stage_operation(&staged, operation, &mut vectors)?;
    }
    let staged_operations = started.elapsed();
    if core.version() != source_version {
        return Err(format!(
            "ChangeEnvelope projection raced another write: expected version {source_version}, current {}",
            core.version()
        ));
    }
    if !complete {
        core.note_eviction();
    }
    core.install_committed_snapshot(staged.snapshot(), target_graph_version)?;
    let installed = started.elapsed();
    let published = publish_vectors(core, vectors, envelope, shard);
    let total = started.elapsed();
    if total >= SLOW_PROJECTION {
        tracing::warn!(
            target: "medulla::projection",
            operations = envelope.mutation.operations.len(),
            graph_version = source_version,
            copy_ms = millis(copied),
            stage_ms = millis(staged_operations.saturating_sub(copied)),
            install_ms = millis(installed.saturating_sub(staged_operations)),
            vectors_ms = millis(total.saturating_sub(installed)),
            total_ms = millis(total),
            "slow change-envelope projection"
        );
    }
    published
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
