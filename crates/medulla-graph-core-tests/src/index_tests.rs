use medulla_graph_core::graph::{GraphCore, IndexPolicy};
use medulla_graph_core::index::*;
use serde_json::json;

fn props(v: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&v).unwrap()
}

fn graph() -> GraphCore {
    let g = GraphCore::new();
    g.add_node("a".into(), props(json!({"type": "Task", "team": "blue"})));
    g.add_node("b".into(), props(json!({"type": "Task", "team": "red"})));
    g.add_node("c".into(), props(json!({"type": "Person", "team": "blue"})));
    g
}

/// A manifest is authoritative only when its validity, snapshot version,
/// and both source row counts agree exactly with the graph being served.
/// This fixture locks the fail-closed boundary that the catalog/recovery
/// path and served adapters share.
#[test]
fn manifest_source_coverage_requires_the_exact_source_tuple() {
    let valid = IndexManifest::valid(7, 3, 2);
    assert!(valid.covers_source(7, 3, 2));
    assert!(
        !valid.covers_source(8, 3, 2),
        "future snapshot is not current"
    );
    assert!(!valid.covers_source(6, 3, 2), "older snapshot is stale");
    assert!(
        !valid.covers_source(7, 4, 2),
        "node cursor mismatch fails closed"
    );
    assert!(
        !valid.covers_source(7, 3, 1),
        "edge cursor mismatch fails closed"
    );

    let mut incomplete = valid;
    incomplete.completeness.complete = false;
    assert!(!incomplete.covers_source(7, 3, 2));
}

struct ManifestProbe {
    manifest: std::sync::Mutex<IndexManifest>,
    /// Both `apply_delta` and `full_rebuild` fail.
    fails: bool,
}

fn manifest_probe(manifest: IndexManifest, fails: bool) -> Box<ManifestProbe> {
    Box::new(ManifestProbe {
        manifest: std::sync::Mutex::new(manifest),
        fails,
    })
}

impl SecondaryIndex for ManifestProbe {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn descriptor(&self) -> IndexDescriptor {
        IndexDescriptor::discoverable_only(IndexKind::Text)
    }

    fn manifest(&self) -> IndexManifest {
        *self.manifest.lock().unwrap()
    }

    fn publish_manifest(&self, manifest: IndexManifest) {
        *self.manifest.lock().unwrap() = manifest;
    }

    fn maintains_manifest(&self) -> bool {
        true
    }

    fn apply_delta(&self, _core: &GraphCore, _change: &ChangeSet) -> Result<(), IndexError> {
        self.outcome()
    }

    fn full_rebuild(&self, _core: &GraphCore) -> Result<(), IndexError> {
        self.outcome()
    }
}

impl ManifestProbe {
    fn outcome(&self) -> Result<(), IndexError> {
        if self.fails {
            return Err(IndexError::Failed("probe".to_string()));
        }
        Ok(())
    }
}

/// A mismatched source cursor must block even a vector-only/no-op delta;
/// the manager must not bless stale metadata by publishing a new version.
#[test]
fn stale_manifest_cursor_blocks_noop_maintenance() {
    let g = GraphCore::new();
    g.register_index(manifest_probe(IndexManifest::valid(0, 1, 0), false));

    let tally = g.indexes().commit_batch_at(&g, &ChangeSet::new(), 1, 0, 0);
    assert_eq!(tally.deltas_applied, 0);
    assert_eq!(tally.failures, 1);
    let manifest = g.indexes().server_manifests()[0].1;
    assert_eq!(manifest.validity, IndexValidity::Stale);
    assert!(!manifest.completeness.complete);
}

/// A no-op batch over an exactly covering manifest carries coverage forward to
/// the target version without applying a delta.
#[test]
fn covering_manifest_carries_forward_on_a_noop_batch() {
    let g = GraphCore::new();
    g.register_index(manifest_probe(IndexManifest::valid(0, 0, 0), true));

    let tally = g.indexes().commit_batch_at(&g, &ChangeSet::new(), 9, 0, 0);
    assert_eq!(tally, BatchMaintenance::default());
    assert_eq!(
        g.indexes().server_manifests()[0].1,
        IndexManifest::valid(9, 0, 0)
    );
}

/// Versions that go by without the index leave it behind: a read and the next write give it the
/// rows it missed, and an index that is not complete takes none.
// spec: MEDULLA-FEDERATED-QUERY-R769.1
#[test]
fn an_index_takes_the_rows_of_the_versions_that_passed_it_by() {
    let kind = || manifest_probe(IndexManifest::valid(0, 0, 0), false).kind();
    let passed_by = |manifest: IndexManifest| {
        let g = GraphCore::new();
        g.register_index(manifest_probe(manifest, false));
        g.add_node("late".into(), rmp_serde::to_vec(&()).unwrap());
        g.mark_dirty();
        g
    };
    let manifest = |g: &GraphCore| g.indexes().server_manifests()[0].1;

    let g = passed_by(IndexManifest::valid(0, 0, 0));
    assert!(!manifest(&g).covers_version(g.version()));
    assert!(g.indexes().catch_up(&g, kind()));
    assert_eq!(manifest(&g), IndexManifest::valid(g.version(), 1, 0));

    let g = passed_by(IndexManifest::valid(0, 0, 0));
    let mut change = ChangeSet::new();
    change.record_remove_node("gone".into());
    let next = g.version() + 1;
    g.indexes().commit_batch_at(&g, &change, next, 1, 0);
    assert_eq!(manifest(&g), IndexManifest::valid(next, 1, 0));

    let stale = IndexManifest::valid(0, 0, 0).marked_incomplete(IndexValidity::Stale);
    let g = passed_by(stale);
    assert!(!g.indexes().catch_up(&g, kind()));
    assert_eq!(manifest(&g).validity, IndexValidity::Stale);
}

/// A real delta over a version-current manifest publishes `Valid` at the target
/// version when the index applies it, and `Stale` when it fails; a manifest
/// built for another version is marked stale without attempting the delta.
#[test]
fn server_delta_outcome_decides_the_published_manifest() {
    let mut change = ChangeSet::new();
    change.record_remove_node("gone".into());
    let run = |manifest: IndexManifest, fails: bool| {
        let g = GraphCore::new();
        g.register_index(manifest_probe(manifest, fails));
        let tally = g.indexes().commit_batch_at(&g, &change, 5, 2, 1);
        (tally, g.indexes().server_manifests()[0].1)
    };

    let (applied, published) = run(IndexManifest::valid(0, 7, 7), false);
    assert_eq!(published, IndexManifest::valid(5, 2, 1));

    let (failed, stale) = run(IndexManifest::valid(0, 7, 7), true);
    assert_eq!(stale.validity, IndexValidity::Stale);
    assert!(!stale.completeness.complete);
    assert_eq!(stale.source_snapshot_version, 0);
    assert_eq!(failed.failures, applied.failures + 1);
    assert_eq!(failed.deltas_applied + 1, applied.deltas_applied);

    let (behind, fenced) = run(IndexManifest::valid(3, 7, 7), false);
    assert_eq!(fenced.validity, IndexValidity::Stale);
    assert_eq!(fenced.source_snapshot_version, 3);
    assert_eq!(behind.failures, applied.failures + 1);
    assert_eq!(behind.deltas_applied + 1, applied.deltas_applied);
}

/// A full rebuild publishes `Valid` over the current source when it succeeds; a
/// failed one leaves the index `Failed` and incomplete, with the `building`
/// manifest's source version and cursor.
#[test]
fn rebuild_outcome_decides_the_published_manifest() {
    let rebuilt = |fails: bool| {
        let g = graph();
        g.register_index(manifest_probe(IndexManifest::default(), fails));
        g.indexes().rebuild_server_indexes(&g);
        (g.version(), g.indexes().server_manifests()[0].1)
    };
    let (version, valid) = rebuilt(false);
    assert_eq!(valid, IndexManifest::valid(version, 3, 0));
    let (version, failed) = rebuilt(true);
    assert_eq!(failed.validity, IndexValidity::Failed);
    assert!(!failed.completeness.complete);
    assert_eq!(failed.source_snapshot_version, version);
    assert_eq!(
        (failed.completeness.nodes, failed.completeness.edges),
        (0, 0)
    );
}

/// `index_for` routes a label predicate to the LABEL index and a property
/// predicate to the PROPERTY index — the one-registry pushdown question.
#[test]
fn index_for_routes_predicate_to_the_right_index() {
    let g = graph();
    let mgr = g.indexes();
    assert_eq!(
        mgr.index_for(&Predicate::LabelEq("Task".into()))
            .map(|i| i.kind()),
        Some(IndexKind::Label)
    );
    assert_eq!(
        mgr.index_for(&Predicate::PropertyEq {
            key: "team".into(),
            value: "blue".into()
        })
        .map(|i| i.kind()),
        Some(IndexKind::Property)
    );
}

/// `lookup` through the manager resolves to the SAME ids the direct
/// `GraphCore` methods return — the registry is a pure routing seam.
#[test]
fn lookup_matches_direct_graphcore_methods() {
    let g = graph();
    let mgr = g.indexes();

    let mut via_mgr = mgr
        .lookup(&g, &Predicate::LabelEq("Task".into()))
        .expect("label index always resolves");
    via_mgr.sort();
    let mut direct: Vec<String> = g
        .get_nodes_by_label("Task", 0)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    direct.sort();
    assert_eq!(via_mgr, direct);
    assert_eq!(via_mgr, vec!["a".to_string(), "b".to_string()]);

    let via_mgr = mgr.lookup(
        &g,
        &Predicate::PropertyEq {
            key: "team".into(),
            value: "blue".into(),
        },
    );
    assert_eq!(via_mgr, g.nodes_by_property("team", "blue"));
}

/// The bounded property cap surfaces THROUGH the manager: a cap-overflowing key
/// returns `None` (caller full-scans), exactly as the direct path does.
#[test]
fn lookup_propagates_bounded_cap_refusal() {
    let g = graph().with_index_policy(IndexPolicy {
        max_properties: 1,
        ..Default::default()
    });
    let mgr = g.indexes();
    assert!(mgr
        .lookup(
            &g,
            &Predicate::PropertyEq {
                key: "team".into(),
                value: "blue".into()
            }
        )
        .is_some());
    assert!(
        mgr.lookup(
            &g,
            &Predicate::PropertyEq {
                key: "type".into(),
                value: "Task".into()
            }
        )
        .is_none(),
        "cap=1 must refuse a second key through the manager (full-scan fallback)"
    );
}

/// Discovery: "what indexes cover column X?". The label virtual column is
/// covered by the LABEL index; an arbitrary property column is covered by the
/// demand-driven PROPERTY index; the vector + ontology indexes are discoverable
/// but non-columnar (never match a column query).
#[test]
fn descriptors_for_column_answers_discovery() {
    let g = graph();
    let mgr = g.indexes();

    let label_cov = mgr.descriptors_for_column(LABEL_COLUMN);
    assert!(label_cov.iter().any(|d| d.kind == IndexKind::Label));
    // The property index is demand-driven over any scalar column, so it also
    // "covers" the label virtual column name in the discovery sense.
    assert!(label_cov.iter().any(|d| d.kind == IndexKind::Property));

    let team_cov = mgr.descriptors_for_column("team");
    assert!(team_cov.iter().any(|d| d.kind == IndexKind::Property));
    // Vector / ontology are non-columnar — never returned for a column query.
    assert!(team_cov
        .iter()
        .all(|d| d.kind != IndexKind::Vector && d.kind != IndexKind::Ontology));

    // …but they ARE enumerable through the full descriptor list (discovery).
    let kinds: Vec<IndexKind> = mgr.descriptors().into_iter().map(|d| d.kind).collect();
    assert!(kinds.contains(&IndexKind::Vector));
    assert!(kinds.contains(&IndexKind::Ontology));
}

/// The discoverable-only indexes never serve a lookup (kNN / lexical surfaces),
/// so `index_for` never routes an equality predicate to them.
#[test]
fn discoverable_only_indexes_do_not_serve_lookup() {
    let g = graph();
    let mgr = g.indexes();
    for d in mgr.descriptors() {
        match d.kind {
            IndexKind::Label | IndexKind::Property => assert!(d.serves_lookup),
            // Non-lookup surfaces (kNN / lexical / range / on-demand reason / bbox).
            IndexKind::Vector
            | IndexKind::Ontology
            | IndexKind::Text
            | IndexKind::Temporal
            | IndexKind::DerivedOwl
            | IndexKind::Spatial
            | IndexKind::EdgeSearch => assert!(!d.serves_lookup),
        }
    }
}

// ── Write-path maintenance seam (CONCEPT:MEDULLA-KG.storage.write-changeset / .index-manager-seam) ──

use medulla_semantic_index::semantic::SemanticStore;

fn v3(x: f32, y: f32, z: f32) -> Vec<f32> {
    vec![x, y, z]
}

/// The `ChangeSet` records each op shape distinctly and reports emptiness/length.
#[test]
fn changeset_records_each_op_shape() {
    let mut cs = ChangeSet::new();
    assert!(cs.is_empty());
    cs.record_add_node("a".into());
    cs.record_update_node("b".into());
    cs.record_remove_node("c".into());
    cs.record_add_edge("a".into(), "b".into());
    cs.record_remove_edge("b".into(), "a".into());
    assert!(!cs.is_empty());
    assert_eq!(cs.len(), 5);
    assert_eq!(cs.added_nodes.len(), 1);
    assert_eq!(cs.updated_nodes[0].id, "b");
    assert_eq!(cs.removed_nodes, vec!["c".to_string()]);
    assert_eq!(cs.added_edges[0].source, "a");
    assert_eq!(cs.removed_edges[0].target, "a");
}

/// `commit_batch` invokes the one current incremental behavior on every
/// registered index; the vector index removes the embedding in-place.
#[test]
fn commit_batch_invokes_apply_delta_and_removes_embedding() {
    let g = GraphCore::new();
    {
        let mut s = g.semantic_store.write();
        s.add_embedding("a".into(), v3(1.0, 0.0, 0.0)).unwrap();
        s.add_embedding("b".into(), v3(0.0, 1.0, 0.0)).unwrap();
        s.add_embedding("c".into(), v3(0.0, 0.0, 1.0)).unwrap();
    }
    let mut cs = ChangeSet::new();
    cs.record_remove_node("b".into());

    let tally = g.indexes().commit_batch(&g, &cs);
    assert!(
        tally.deltas_applied >= 1,
        "vector apply_delta must run: {tally:?}"
    );
    assert_eq!(
        tally.failures, 0,
        "all current deltas must succeed: {tally:?}"
    );

    let s = g.semantic_store.read();
    assert!(
        s.get_embedding("b").is_none(),
        "removed node's embedding must be gone"
    );
    assert!(s.get_embedding("a").is_some());
    assert!(s.get_embedding("c").is_some());
}

/// A test server index that records the ids it saw, keyed off the ChangeSet's
/// captured content blob — the shape the text/temporal adapters use.
#[derive(Default)]
struct RecordingServerIndex {
    seen_content: std::sync::Mutex<Vec<String>>,
    needs: bool,
}
impl SecondaryIndex for RecordingServerIndex {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn descriptor(&self) -> IndexDescriptor {
        IndexDescriptor::discoverable_only(IndexKind::Text)
    }
    fn needs_content(&self) -> bool {
        self.needs
    }
    fn apply_delta(&self, _c: &GraphCore, change: &ChangeSet) -> Result<(), IndexError> {
        let mut seen = self.seen_content.lock().unwrap();
        for nc in change.added_nodes.iter().chain(change.updated_nodes.iter()) {
            if let Some(blob) = &nc.properties_msgpack {
                let v: serde_json::Value = rmp_serde::from_slice(blob).unwrap();
                seen.push(format!("{}={}", nc.id, v["text"].as_str().unwrap_or("")));
            }
        }
        Ok(())
    }
}

/// Registering a `needs_content` server index flips `wants_change_content`, and a
/// committed batch drives its `apply_delta` through the manager (the server-index
/// registration seam — CONCEPT:MEDULLA-KG.storage.incremental-text).
#[test]
fn server_index_registration_drives_apply_delta_and_content_flag() {
    let g = GraphCore::new();
    assert!(
        !g.wants_change_content(),
        "no content index registered yet ⇒ hot path stays zero-clone"
    );
    let rec = std::sync::Arc::new(RecordingServerIndex {
        needs: true,
        ..Default::default()
    });
    // Register a cloneable handle so the test can inspect what the index saw.
    struct Shared(std::sync::Arc<RecordingServerIndex>);
    impl SecondaryIndex for Shared {
        fn kind(&self) -> IndexKind {
            self.0.kind()
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn descriptor(&self) -> IndexDescriptor {
            self.0.descriptor()
        }
        fn covers(&self, p: &Predicate) -> bool {
            self.0.covers(p)
        }
        fn lookup(&self, c: &GraphCore, p: &Predicate) -> Option<Vec<String>> {
            self.0.lookup(c, p)
        }
        fn needs_content(&self) -> bool {
            self.0.needs_content()
        }
        fn apply_delta(&self, c: &GraphCore, ch: &ChangeSet) -> Result<(), IndexError> {
            self.0.apply_delta(c, ch)
        }
    }
    g.register_index(Box::new(Shared(rec.clone())));
    assert!(
        g.wants_change_content(),
        "a needs_content server index flips the capture flag"
    );

    // Drive a batch carrying a captured content blob.
    let mut cs = ChangeSet::new();
    cs.added_nodes.push(NodeChange::with_properties(
        "a".into(),
        props(json!({"text": "hello world"})),
    ));
    let tally = g.maintain_indexes(&cs);
    assert!(tally.deltas_applied >= 1, "server index applied: {tally:?}");
    assert_eq!(
        rec.seen_content.lock().unwrap().as_slice(),
        ["a=hello world"]
    );
}

/// An empty change short-circuits and touches nothing.
#[test]
fn commit_batch_empty_is_noop() {
    let g = GraphCore::new();
    g.semantic_store
        .write()
        .add_embedding("a".into(), v3(1.0, 0.0, 0.0))
        .unwrap();
    let tally = g.indexes().commit_batch(&g, &ChangeSet::new());
    assert_eq!(tally, BatchMaintenance::default());
    assert!(g.semantic_store.read().get_embedding("a").is_some());
}

/// EQUIVALENCE (CONCEPT:MEDULLA-KG.storage.incremental-ann): incremental removal through the seam
/// yields the SAME kNN result set as a store rebuilt from only the surviving
/// embeddings. Exact brute-force regime (N well below the ANN build threshold)
/// so the comparison is deterministic.
#[test]
fn incremental_removal_equals_full_rebuild_baseline() {
    let g = GraphCore::new();
    let vectors: Vec<(String, Vec<f32>)> = (0..64)
        .map(|i| {
            (
                format!("n{i}"),
                v3(i as f32, (i % 7) as f32 * 0.1, (i % 3) as f32 * 0.1),
            )
        })
        .collect();
    {
        let mut s = g.semantic_store.write();
        for (id, v) in &vectors {
            s.add_embedding(id.clone(), v.clone()).unwrap();
        }
    }

    // Remove every 5th node through the maintenance seam; keep the survivors.
    let mut cs = ChangeSet::new();
    let mut survivors: Vec<(String, Vec<f32>)> = Vec::new();
    for (i, (id, v)) in vectors.iter().enumerate() {
        if i % 5 == 0 {
            cs.record_remove_node(id.clone());
        } else {
            survivors.push((id.clone(), v.clone()));
        }
    }
    g.maintain_indexes(&cs);

    let query = v3(41.0, 0.3, 0.1);
    let mut inc: Vec<String> = g
        .semantic_store
        .read()
        .semantic_search(&query, 8)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    inc.sort();

    // No removed id may surface.
    for i in (0..64).step_by(5) {
        assert!(
            !inc.contains(&format!("n{i}")),
            "removed node n{i} must not appear: {inc:?}"
        );
    }

    // Baseline: a store rebuilt from ONLY the survivors.
    let mut base = SemanticStore::new();
    for (id, v) in &survivors {
        base.add_embedding(id.clone(), v.clone()).unwrap();
    }
    let mut baseline: Vec<String> = base
        .semantic_search(&query, 8)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    baseline.sort();

    assert_eq!(
        inc, baseline,
        "incremental delete result set must equal a full rebuild baseline"
    );
}

// ── `with_server_index` downcast seam (CONCEPT:MEDULLA-KG.query.served-text-index-binding) ────────────

/// A tiny concrete server-layer index the downcast test recovers by type.
#[derive(Default)]
struct ProbeIndex {
    tag: std::sync::Mutex<String>,
}
impl SecondaryIndex for ProbeIndex {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn descriptor(&self) -> IndexDescriptor {
        IndexDescriptor::discoverable_only(IndexKind::Text)
    }
    fn apply_delta(&self, _c: &GraphCore, _change: &ChangeSet) -> Result<(), IndexError> {
        Ok(())
    }
}

/// `with_server_index` finds a registered server-layer index by [`IndexKind`] and
/// hands it to the closure as `&dyn SecondaryIndex`, which downcasts it back to its
/// CONCRETE type via `as_any` — the exact seam the planner pushdown uses to reach a
/// server-layer text/vector/spatial index instead of rebuilding an equivalent one
/// from a snapshot per query.
#[test]
fn with_server_index_finds_and_downcasts_a_registered_index() {
    let g = GraphCore::new();
    g.register_index(Box::new(ProbeIndex {
        tag: std::sync::Mutex::new("hello".to_string()),
    }));

    let seen = g.indexes().with_server_index(IndexKind::Text, |idx| {
        idx.as_any()
            .downcast_ref::<ProbeIndex>()
            .map(|p| p.tag.lock().unwrap().clone())
    });
    assert_eq!(
        seen,
        Some(Some("hello".to_string())),
        "with_server_index must find the registered Text index and downcast it back \
         to ProbeIndex"
    );
}

/// No registered server index of that kind ⇒ `None` (the caller falls back to its
/// own snapshot-derived equivalent).
#[test]
fn with_server_index_is_none_when_nothing_registered() {
    let g = GraphCore::new();
    let seen = g
        .indexes()
        .with_server_index(IndexKind::Text, |_idx| "unreachable");
    assert!(seen.is_none());
}

/// A registered index of the WRONG kind is never matched — `with_server_index` is
/// keyed by `kind()`, not just "any server index".
#[test]
fn with_server_index_does_not_match_the_wrong_kind() {
    let g = GraphCore::new();
    g.register_index(Box::new(ProbeIndex::default())); // kind() == Text
    let seen = g
        .indexes()
        .with_server_index(IndexKind::Temporal, |_idx| "unreachable");
    assert!(
        seen.is_none(),
        "Temporal lookup must not match a Text index"
    );
}
