use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use medulla_graph_core::graph::GraphCore;
use medulla_kernel::graph_delta::{GraphRowDelta, GroupPublication};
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
    declared: Vec<(&'a medulla_index_types::embedding::EmbeddingSpaceRef, bool)>,
}

impl<'a> StagedVectors<'a> {
    /// Stage what `method` says about vectors.
    fn of(&mut self, method: &'a Method) -> Result<(), String> {
        match method {
            Method::RemoveNode { node_id } => self.removed.push(node_id),
            Method::AddEmbedding { node_id, embedding } => stage_vector(node_id, embedding, self)?,
            Method::DeclareEmbeddingSpace {
                space,
                replace_vectors,
            } => self.declared.push((space, *replace_vectors)),
            _ => {}
        }
        Ok(())
    }
}

/// A projection slower than this names its phases in the log, so a slow envelope says
/// whether the rows or the vector publication spent the time.
const SLOW_PROJECTION: Duration = Duration::from_secs(1);

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// The rows and index entries of envelopes that one durable commit writes, made while it writes
/// them (MEDULLA-TYPED-PACKS-R106.36). It is in one state: made by [`Self::prepare`], then shown
/// by [`publish_envelopes`] or thrown away by [`Self::discard`].
pub struct PreparedEnvelopes {
    rows: GroupPublication<'static>,
    /// The version the first envelope expects.
    source_version: u64,
}

impl PreparedEnvelopes {
    /// Stage `envelopes`, which follow each other, on a copy of the rows they name, and write
    /// their index entries beside the readers. `None`, with nothing written, when their
    /// publication can only be made after the commit.
    pub fn prepare(core: &GraphCore, envelopes: &[&ChangeEnvelope]) -> Option<Self> {
        let (source_version, _) = versions(envelopes).ok()?;
        let mut rows = staged_rows(core, envelopes, source_version).ok()??;
        rows.prepare(core);
        Some(Self {
            rows,
            source_version,
        })
    }

    /// The durable commit of the envelopes failed.
    pub fn discard(self, core: &GraphCore) {
        self.rows.settle(core, false);
    }
}

/// Show the rows of `envelopes`, which one durable commit wrote in this order, to the readers of
/// `core` in one step, and then their vectors. There is no other way to publish an envelope.
/// Durable redb state remains authoritative; a failure here is repaired from the
/// transactional `engine.projection.rebuild` outbox rather than rolling back or
/// pretending the envelopes did not commit.
///
/// `shard` is the durable shard that stores the graph: the drift monitors key the vectors the
/// envelopes carry by it (MEDULLA-DECISION-ENGINE-R174.8.3).
pub fn publish_envelopes(
    core: &Arc<GraphCore>,
    envelopes: &[&ChangeEnvelope],
    prepared: Option<PreparedEnvelopes>,
    shard: u32,
) -> Result<(), String> {
    let started = Instant::now();
    let current = core.version();
    // The versions these commits made authoritative follow the one the first of them expected.
    // The serving counter is published at exactly the last, never counted from wherever it
    // stands now: a reader that accounted the durable commit before this publication (the
    // counter is already at the target) must not make the same commit count twice.
    let checked = versions(envelopes).and_then(|(source, target)| {
        if current == source || current == target {
            return Ok((source, target));
        }
        Err(format!(
            "ChangeEnvelope projection raced another write: expected version {source}, current {current}"
        ))
    });
    let (source, target) = match checked {
        Ok(versions) => versions,
        Err(error) => {
            if let Some(prepared) = prepared {
                prepared.discard(core);
            }
            return Err(error);
        }
    };
    let rows = match prepared {
        Some(prepared) if prepared.source_version == source => Some(prepared.rows),
        Some(prepared) => {
            prepared.discard(core);
            staged_rows(core, envelopes, current)?
        }
        None => staged_rows(core, envelopes, current)?,
    };
    let shown = rows.is_some_and(|rows| {
        rows.settle(core, true);
        core.version() == current && rows.publish_to(core, source + 1).is_ok()
    });
    if !shown {
        publish_whole_image(core, envelopes, current, target)?;
    }
    let installed = started.elapsed();
    let published = envelopes.iter().try_for_each(|envelope| {
        let mut vectors = StagedVectors::default();
        for operation in &envelope.mutation.operations {
            vectors.of(&operation.method)?;
        }
        publish_vectors(core, vectors, envelope, shard)
    });
    let total = started.elapsed();
    medulla_kernel::commit_clock::note(medulla_kernel::commit_clock::Stage::Publish, total);
    if total >= SLOW_PROJECTION {
        tracing::warn!(
            target: "medulla::projection",
            envelopes = envelopes.len(),
            graph_version = current,
            rows_ms = millis(installed),
            vectors_ms = millis(total.saturating_sub(installed)),
            total_ms = millis(total),
            "slow change-envelope projection"
        );
    }
    published
}

/// The graph version the first of `envelopes` expects and the one the last of them makes, when
/// each follows the one before.
fn versions(envelopes: &[&ChangeEnvelope]) -> Result<(u64, u64), String> {
    let mut versions: Option<(u64, u64)> = None;
    for envelope in envelopes {
        let medulla_protocol_types::mutation_batch::VersionExpectation::Graph(expected) =
            envelope.mutation.version_expectation
        else {
            return Err(
                "ChangeEnvelope projection requires a graph version expectation".to_string(),
            );
        };
        let target = expected
            .checked_add(1)
            .ok_or_else(|| "authoritative graph version overflow".to_string())?;
        versions = match versions {
            None => Some((expected, target)),
            Some((source, last)) if last == expected => Some((source, target)),
            Some(_) => {
                return Err("the envelopes of one commit do not follow each other".to_string())
            }
        };
    }
    versions.ok_or_else(|| "a commit without an envelope".to_string())
}

/// Stage the operations of `envelopes` on a copy of the rows they name, so the cost follows the
/// envelopes and not the graph (MEDULLA-DURABLE-KERNEL-R064.4). `None` when only the whole image
/// is certain: an envelope does not name all its rows, or rows of the graph are not in memory.
fn staged_rows(
    core: &GraphCore,
    envelopes: &[&ChangeEnvelope],
    version: u64,
) -> Result<Option<GroupPublication<'static>>, String> {
    let named: Option<Vec<BTreeSet<&str>>> = envelopes
        .iter()
        .map(|envelope| named_rows(&envelope.mutation.operations))
        .collect();
    let Some(named) = named else {
        return Ok(None);
    };
    let all: BTreeSet<&str> = named.iter().flatten().copied().collect();
    let Ok((image, found)) = core.rows_image(all) else {
        return Ok(None);
    };
    if found != version {
        return Ok(None);
    }
    let staged = GraphCore::from_snapshot(image, version)?;
    let mut deltas = Vec::with_capacity(envelopes.len());
    for (envelope, rows) in envelopes.iter().zip(named) {
        let Ok((before, _)) = staged.rows_image(rows.iter().copied()) else {
            return Ok(None);
        };
        for operation in &envelope.mutation.operations {
            stage_operation(&staged, operation)?;
        }
        let Ok((after, _)) = staged.rows_image(rows) else {
            return Ok(None);
        };
        deltas.push(Cow::Owned(GraphRowDelta::between(&before, &after)?));
    }
    Ok(Some(GroupPublication::of(core, deltas)))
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

/// Stage the operations on a copy of the whole graph and install the copy.
fn publish_whole_image(
    core: &GraphCore,
    envelopes: &[&ChangeEnvelope],
    source_version: u64,
    target_version: u64,
) -> Result<(), String> {
    let staged = GraphCore::new();
    let since = core.writes_seen();
    let (live, complete) = core.snapshot_to_install();
    staged.install_committed_snapshot(live, source_version)?;
    for operation in envelopes
        .iter()
        .flat_map(|envelope| &envelope.mutation.operations)
    {
        stage_operation(&staged, operation)?;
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
    if core.install_read_snapshot(staged.snapshot(), target_version, &since)? {
        return Ok(());
    }
    Err(format!(
        "ChangeEnvelope projection raced another write: expected version {source_version}, current {}",
        core.version()
    ))
}

/// Apply one committed operation to the staged copy.
fn stage_operation(
    staged: &GraphCore,
    operation: &medulla_protocol_types::mutation_batch::MutationOperation,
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
        Method::RemoveNode { node_id } => staged.remove_node(node_id.clone()),
        Method::AddEmbedding { .. } | Method::DeclareEmbeddingSpace { .. } => {}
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
    for (space, replace_vectors) in vectors.declared {
        semantic
            .declare(space, replace_vectors)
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
    crate::mutation::name_vector_declaration(core, &envelope.mutation);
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
        publish_envelopes(&by_rows, &[&envelope], None, 0).unwrap();
        assert_eq!(by_rows.whole_copies(), copies);
        publish_whole_image(&by_image, &[&envelope], version, version + 1).unwrap();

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

    /// Commits that add rows and edges, replace a row again and take rows out.
    fn group(first: u64) -> Vec<ChangeEnvelope> {
        let node = |id: &str, label: &str| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: row(serde_json::json!({"type": label})),
        };
        let edge = |source: &str, target: &str, kind: &str| Method::AddEdge {
            source_id: source.into(),
            target_id: target.into(),
            properties_msgpack: row(serde_json::json!({"relationship": kind})),
        };
        let changed = Method::CompareAndSetNodeFields {
            node_id: "a".into(),
            conditions_msgpack: row(serde_json::json!({"type": "Thing"})),
            updates_msgpack: row(serde_json::json!({"n": 1})),
        };
        vec![
            envelope(first, vec![node("new", "Other"), node("a", "Other")]),
            envelope(
                first + 1,
                vec![
                    node("b", "Other"),
                    edge("new", "b", "one"),
                    edge("a", "b", "three"),
                ],
            ),
            envelope(
                first + 2,
                vec![
                    node("new", "Third"),
                    node("last", "Third"),
                    edge("last", "new", "one"),
                ],
            ),
            envelope(first + 3, vec![node("a", "Thing"), changed]),
            // One row of the graph and one of this group go, with an edge added before.
            envelope(
                first + 4,
                vec![
                    Method::RemoveNode {
                        node_id: "gone".into(),
                    },
                    Method::RemoveNode {
                        node_id: "last".into(),
                    },
                    node("late", "Third"),
                ],
            ),
        ]
    }

    #[derive(Default)]
    struct Notices(std::sync::Mutex<Vec<u64>>);

    impl medulla_graph_core::graph::ChangeSink for Notices {
        fn on_change(&self, event: &medulla_graph_core::graph::ChangeEvent) {
            self.0.lock().unwrap().push(event.version);
        }
    }

    /// Everything a reader can ask `core` about the versions from `first`.
    fn seen(core: &GraphCore, first: u64) -> (Rows, u64, Vec<String>) {
        let mut answers = Vec::new();
        for label in ["Thing", "Other", "Third"] {
            let found = core.get_nodes_by_label(label, 10);
            let mut ids: Vec<_> = found.into_iter().map(|(id, _)| id).collect();
            ids.sort();
            answers.push(format!("{label} {ids:?}"));
        }
        for version in first..=core.version() {
            for id in ["new", "a", "b", "last", "gone", "late"] {
                answers.push(format!("{id} {:?}", core.node_properties_at(id, version)));
            }
            answers.push(format!("{}", core.committed_at_ms(version).is_some()));
        }
        (rows_of(core), core.version(), answers)
    }

    // spec: MEDULLA-TYPED-PACKS-R106.36
    #[test]
    fn a_group_published_once_is_the_group_published_one_after_the_other() {
        let (together, apart) = (Arc::new(graph()), Arc::new(graph()));
        let first = together.version();
        let group = group(first);
        let group: Vec<_> = group.iter().collect();
        let (notices, others) = (Arc::<Notices>::default(), Arc::<Notices>::default());
        for (core, sink) in [(&together, &notices), (&apart, &others)] {
            assert_eq!(core.get_nodes_by_label("Thing", 10).len(), 4);
            let sink: Arc<dyn medulla_graph_core::graph::ChangeSink> = Arc::clone(sink) as _;
            core.changes().subscribe(&sink);
        }

        let before = seen(&together, first);
        let given_up = PreparedEnvelopes::prepare(&together, &group).unwrap();
        given_up.discard(&together);
        let prepared = PreparedEnvelopes::prepare(&together, &group).unwrap();
        assert_eq!(seen(&together, first), before);
        assert!(notices.0.lock().unwrap().is_empty());
        publish_envelopes(&together, &group, Some(prepared), 0).unwrap();

        for envelope in &group {
            publish_envelopes(&apart, &[envelope], None, 0).unwrap();
        }
        assert_eq!(seen(&together, first), seen(&apart, first));
        assert_eq!(*notices.0.lock().unwrap(), *others.0.lock().unwrap());
    }

    /// What was prepared beside a write that came between is not shown, and a group with a row
    /// that goes and comes again is shown all the same.
    // spec: MEDULLA-TYPED-PACKS-R106.36
    #[test]
    fn a_group_is_shown_as_the_rows_are_when_it_is_published() {
        let core = Arc::new(graph());
        let first = core.version();
        let whole = group(first);
        let mut group: Vec<_> = whole.iter().collect();
        let apart = [group[0], group[2]];
        assert!(PreparedEnvelopes::prepare(&core, &apart).is_none());
        assert!(publish_envelopes(&core, &apart, None, 0).is_err());

        let again = envelope(
            first + 5,
            vec![Method::AddNode {
                node_id: "gone".into(),
                properties_msgpack: row(serde_json::json!({"type": "Third"})),
            }],
        );
        group.push(&again);
        let prepared = PreparedEnvelopes::prepare(&core, &group).unwrap();
        publish_envelopes(&core, &group, Some(prepared), 0).unwrap();
        let mut third: Vec<_> = core.get_nodes_by_label("Third", 10);
        third.sort();
        let third: Vec<_> = third.into_iter().map(|(id, _)| id).collect();
        assert_eq!(third, ["gone", "late", "new"]);
        assert!(rows_of(&core)
            .1
            .iter()
            .all(|(source, target, _)| source != "gone" && target != "gone"));

        let next = envelope(
            first + 6,
            vec![Method::RemoveNode {
                node_id: "late".into(),
            }],
        );
        let prepared = PreparedEnvelopes::prepare(&core, &[&next]).unwrap();
        core.add_node("other".into(), row(serde_json::json!({"type": "Thing"})));
        core.mark_dirty_at(first + 9);
        let before = rows_of(&core);
        assert!(publish_envelopes(&core, &[&next], Some(prepared), 0).is_err());
        assert_eq!(rows_of(&core), before);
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
        publish_envelopes(&core, &[&envelope], None, 0).unwrap();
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
        publish_envelopes(&core, &[&envelope], None, 0).unwrap();
        assert!(core.has_node("gone"));
        assert!(rows_of(&core)
            .1
            .iter()
            .all(|(source, target, _)| source != "gone" && target != "gone"));
    }
}
