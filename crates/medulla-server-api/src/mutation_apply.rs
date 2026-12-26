//! Canonical durable mutation classification and application — facade-specific
//! remainder.
//!
//! Socket, embedded, and Raft execution share this deterministic implementation, so
//! a committed Method produces the same graph state on every path.
//!
//! **Hoisted (`plans/pyengine/MEDULLA-PYENGINE-PLAN.md` §4.2, `docs/architecture/
//! unified-inprocess-engine.md` §11 item 1):** the base graph-mutation set and the
//! `broker` family now live in `medulla_core::durable_apply` — see that module's doc
//! comment for the full rationale. `crates/medulla-pyengine` depends on `medulla-core`
//! directly (below this facade in the workspace DAG, to avoid a cycle) and calls
//! that module, not this one.
//!
//! **What stayed here, and why:** four `Method` families genuinely cannot move
//! below the facade — `BatchUpdate`'s application calls `medulla_graph_algos::algorithms::
//! batch_update` (`medulla-compute` depends on `medulla-core`, not the reverse); `AddTriples`/
//! `RemoveTriples`/`DropNamedGraph` call `medulla_rdf::mapping`/`medulla_rdf_update::update` (same
//! direction); the mining/graphlearn write-back replay arms call
//! `medulla_server::handlers::{mining,graphlearn}::replay` (`src/server` IS this
//! facade). Their matching `is_durable_mutation` classifier blocks
//! (`modality-serving`/`rdf`/`mining`×4/`graphlearn`) stay here too, since this
//! crate's own Cargo features (not `medulla-core`'s) are what root `Cargo.toml` forwards
//! those facade feature flags into.
//!
//! `is_durable_mutation` checks these DAG-forced families first, then delegates the
//! base+`broker` set to `medulla_core::durable_apply::is_durable_mutation`. `apply`
//! handles these same DAG-forced families explicitly, then delegates everything
//! else (its `_` arm) to `medulla_core::durable_apply::apply`.

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Method;
use medulla_server_request_context::mutation_batch::node_transaction_time::stamp_node_transaction_time;

/// True for the methods whose effect must survive a crash in the authoritative store.
///
/// EH-323 (same root cause as EH-316/EH-319, `write_classification.rs`'s module
/// doc has the full mechanism): `medulla-capabilities` forces `medulla-types`'s `rdf`,
/// `mining` and `graphlearn` features on unconditionally whenever this root
/// crate's `server` feature links it, so `AddTriples`/`RemoveTriples`/
/// `DropNamedGraph` and every `Mine*`/`GraphLearn*` `Method` variant are
/// wire-unconditional in ANY `server` build, regardless of whether this root
/// crate's OWN same-named facade feature is enabled. Gating a CLASSIFICATION
/// arm below behind that facade feature was therefore wrong the same way it
/// was in `write_classification.rs`: a durable write could be silently
/// misclassified non-durable (acknowledged, then lost on crash — MEDULLA-P0-3, the
/// exact defect class this file's own `MineSequence`/`MineForecast` comment
/// already names) under a build where the facade feature happens to be off
/// even though the variant, and the `Method` value carrying it, both exist.
/// `modality-serving` is NOT in `medulla-capabilities`'s forced list (it has its
/// own separate mirrored lockstep feature there instead), so
/// `Method::ServedModality` genuinely does not exist without this crate's own
/// `modality-serving` feature; that arm keeps its cfg gate.
///
/// `apply`, below, is different on purpose: its matching arms call INTO
/// `medulla_rdf`/`medulla_server::handlers::{mining,graphlearn}`, dependencies that
/// truly do not link without this crate's own facade feature, so those arms
/// correctly stay gated — a replay that cannot run without the dependency
/// falls through to `medulla_core::durable_apply::apply`'s `_` catch-all rather
/// than pretending to replay it. Making the classifier accurate is still the
/// right fix: it means a caller cannot end up with a genuinely durable write
/// that this function denies logging, on ANY build that can construct the
/// method at all — the separate, pre-existing question of replaying it back
/// across a feature-set change is unaffected either way.
pub fn is_durable_mutation(m: &Method) -> bool {
    // Served modality mutations use the stronger state-backed MutationBatch path;
    // raw source bytes are replaced by the state-backed receipt before this
    // classifier is consulted. It still reports the durable effect for policy and
    // placement accounting. `modality-serving` genuinely does not exist without
    // this crate's own feature (see the function doc); this is the one arm here
    // that keeps its cfg gate.
    #[cfg(feature = "modality-serving")]
    if let Method::ServedModality { op } = m {
        return op.mutates();
    }
    // Triple edits and mining / graph-learning write-backs are durable: the
    // dispatch shell records the Method and `apply` below re-derives and
    // re-writes deterministically on replay. Their variants are gated by
    // medulla-types' own features (enabled by whichever crate needs them), so the
    // classification lives there, under the same gates (MEDULLA-P0-3).
    if m.is_writeback_mutation() {
        return true;
    }
    medulla_core::durable_apply::is_durable_mutation(m)
}

/// MEDULLA-DURABLE-KERNEL-R078, R078.1: stamp transaction time on a served node or edge
/// mutation before it is logged, and check an edge's valid interval.
///
/// A node a write creates or replaces gets `tx_from` = `tx_now`
/// ([`stamp_node_transaction_time`]), judged against the rows of `core`.
///
/// `tx_now` is the engine clock, never the caller's: it overwrites the `tx_now`
/// field of `InvalidateEdge` / `SupersedeEdge` and becomes `tx_from` of every added
/// edge blob (`AddEdge`, and the successor of `SupersedeEdge`). A caller's
/// `valid_from` is kept; it defaults to `tx_now` (to `valid_at` for the successor of
/// a supersession, which is contiguous with the closed prior). A blob whose
/// `valid_until` precedes its `valid_from` refuses with `VALIDITY_INVERTED`.
///
/// Returns `Ok(None)` for every other method, and for a blob that is not a property
/// map (other validation owns that refusal). Replay applies the logged, stamped
/// method and never calls this.
pub fn stamp_transaction_time(
    core: &GraphCore,
    m: &Method,
    tx_now: u64,
) -> Result<Option<Method>, String> {
    match m {
        Method::AddNode { .. }
        | Method::CreateNodeIfAbsent { .. }
        | Method::BatchUpdate { .. }
        | Method::Batch { .. } => stamp_node_transaction_time(core, m, tx_now),
        Method::AddEdge {
            source_id,
            target_id,
            properties_msgpack,
        } => Ok(
            stamp_edge_blob(properties_msgpack, tx_now, tx_now)?.map(|properties_msgpack| {
                Method::AddEdge {
                    source_id: source_id.clone(),
                    target_id: target_id.clone(),
                    properties_msgpack,
                }
            }),
        ),
        Method::InvalidateEdge {
            source_id,
            target_id,
            relationship,
            invalid_at,
            ..
        } => Ok(Some(Method::InvalidateEdge {
            source_id: source_id.clone(),
            target_id: target_id.clone(),
            relationship: relationship.clone(),
            invalid_at: *invalid_at,
            tx_now,
        })),
        Method::SupersedeEdge {
            source_id,
            target_id,
            properties_msgpack,
            prior_source,
            prior_target,
            prior_relationship,
            valid_at,
            ..
        } => {
            let properties_msgpack = stamp_edge_blob(properties_msgpack, tx_now, *valid_at)?
                .unwrap_or_else(|| properties_msgpack.clone());
            Ok(Some(Method::SupersedeEdge {
                source_id: source_id.clone(),
                target_id: target_id.clone(),
                properties_msgpack,
                prior_source: prior_source.clone(),
                prior_target: prior_target.clone(),
                prior_relationship: prior_relationship.clone(),
                valid_at: *valid_at,
                tx_now,
            }))
        }
        _ => Ok(None),
    }
}

fn stamp_edge_blob(
    blob: &[u8],
    tx_now: u64,
    default_valid_from: u64,
) -> Result<Option<Vec<u8>>, String> {
    let Ok(mut value) = medulla_types::msgpack::decode_property_value(blob) else {
        return Ok(None);
    };
    let Some(object) = value.as_object_mut() else {
        return Ok(None);
    };
    let valid_from = object
        .get("valid_from")
        .and_then(|v| v.as_u64())
        .unwrap_or(default_valid_from);
    if let Some(valid_until) = object.get("valid_until").and_then(|v| v.as_u64()) {
        if valid_until < valid_from {
            return Err(format!(
                "{}: valid_until {valid_until} precedes valid_from {valid_from}",
                medulla_method_contract::contract::ServerErrorCode::ValidityInverted
            ));
        }
    }
    object.insert("valid_from".into(), serde_json::json!(valid_from));
    object.insert("tx_from".into(), serde_json::json!(tx_now));
    rmp_serde::to_vec_named(&value)
        .map(Some)
        .map_err(|error| format!("INVALID_ARGUMENT: edge properties re-encode failed: {error}"))
}

/// Apply one durable mutation to a graph core. Mirrors the dispatch mutation
/// handlers for exactly the `is_durable_mutation` set.
///
/// This is the single canonical "durable Method → GraphCore mutation" path: durable log
/// replay (below) and the Raft state machine (CONCEPT:AU-KG.ingest.source-sync-canonical, `src/raft`) both
/// call it, so a committed Raft log entry applies BYTE-IDENTICALLY to how a
/// replayed durable mutation does. Deterministic (replaying the same Method over the
/// same pre-image yields the same state), which is the Raft state-machine contract.
///
/// The base+`broker` set is handled by `medulla_core::durable_apply::apply` (this
/// function's `_` arm) — see this module's doc comment for why the arms below
/// (needing `medulla-compute`/`medulla-rdf`/`src/server`) could not move with it.
pub fn apply(
    core: &GraphCore,
    m: &Method,
) -> Result<(), medulla_core::durable_apply::ReplayDivergence> {
    match m {
        Method::BatchUpdate { operations_msgpack } => {
            let _ = medulla_graph_algos::algorithms::batch_update(core, operations_msgpack);
        }
        // A replacing load reads the old values here again: the image at this position of the
        // log is the one every replica holds, so each removes the same values.
        // `AddTriples` (feature `rdf`): deterministic replay = re-parse the SAME
        // source text and re-apply the complete property-graph projection. The
        // multi-valued literal extras are embedded in the node blob, so this one
        // replay reconstructs the lossless dataset without a second authority.
        #[cfg(feature = "rdf")]
        Method::AddTriples {
            turtle,
            ntriples,
            nquads,
            trig,
            replace_named,
        } => {
            if let Ok(triples) = parse_replayed_dataset(turtle, ntriples, nquads, trig) {
                if *replace_named {
                    let replaced =
                        medulla_rdf_update::update::triples::replaced_triples(core, &triples)
                            .map_err(|detail| medulla_core::durable_apply::ReplayDivergence {
                                method: "AddTriples",
                                detail,
                            })?;
                    medulla_rdf_update::update::triples::remove_replaced(core, &replaced);
                }
                let mut iris = medulla_rdf::mapping::IriStore::default();
                // Rebuild the canonical property-graph RDF projection.
                let _ = medulla_rdf::mapping::load_triples(core, &mut iris, "", triples);
            }
        }
        // `RemoveTriples` (feature `rdf`, CONCEPT:MEDULLA-KG.query.named-graph-support): deterministic replay =
        // re-parse the SAME source and re-retract. Idempotent — re-removing an absent
        // triple is a no-op. The lossless quad store is durable on its own file.
        #[cfg(feature = "rdf")]
        Method::RemoveTriples { turtle, ntriples } => {
            if let Ok(triples) = parse_replayed_triples(turtle, ntriples) {
                let _ = medulla_rdf_update::update::triples::remove_triples(core, &triples);
            }
        }
        // `DropNamedGraph` (feature `rdf`, CONCEPT:MEDULLA-KG.query.named-graph-support): the named graph IS this
        // registry graph, so dropping it clears the whole core. The quad-store rows are
        // dropped durably on their own redb file at original execution, so replay only
        // needs to rebuild the empty in-graph state.
        #[cfg(feature = "rdf")]
        Method::DropNamedGraph => core.clear(),
        // Data-mining write-back (CONCEPT:MEDULLA-KG.mining.frequent-itemset-mining /
        // dbscan-density / isolation-forest): re-run the mining op + re-materialize
        // the `:AssociationRule` / `:Cluster` / `:Anomaly` nodes. The node ids are a
        // deterministic digest of the mined content, so replay is idempotent.
        #[cfg(all(feature = "mining", feature = "server"))]
        Method::MineAssociate { .. }
        | Method::MineCluster { .. }
        | Method::MineAnomaly { .. }
        | Method::MineClassifyPredict { .. }
        | Method::MineReduce { .. }
        | Method::MineSequence { .. }
        | Method::MineForecast { .. }
        | Method::MineText { .. }
        | Method::MineSubgraph { .. }
        | Method::MineEntityResolve { .. }
        | Method::MineCausalImpact { .. }
        | Method::MineProcess { .. }
        | Method::MineRootCause { .. }
        | Method::MineRiskPropagation { .. }
        | Method::MineOntologyGap { .. }
        | Method::MineRetrievalQuality { .. }
        | Method::MineCommunity { .. } => {
            medulla_kernel::kernel::persistence::replay_mining(core, m)?;
        }
        // Graph-learning write-back (CONCEPT:MEDULLA-KG.graphlearn.link-predictor): re-run the
        // fit/predict + re-materialize the `:EdgeFunction` / `:PredictedEdge` nodes.
        // The node ids are a deterministic digest, so replay is idempotent.
        #[cfg(all(feature = "graphlearn", feature = "server"))]
        Method::GraphLearnFit { .. } | Method::GraphLearnPredict { .. } => {
            crate::handlers::graphlearn::replay(core, m)
        }
        _ => return medulla_core::durable_apply::apply(core, m),
    }
    Ok(())
}

/// Re-parse a recorded `AddTriples`/`RemoveTriples` source for replay.
///
/// Replay is lenient where admission is strict: Turtle wins when both sources
/// are present, and an empty source replays as no triples. The committed Method
/// already passed admission, so replay must reproduce its effect, not re-judge it.
#[cfg(feature = "rdf")]
fn parse_replayed_triples(
    turtle: &str,
    ntriples: &str,
) -> Result<Vec<medulla_rdf::oxrdf::Triple>, String> {
    if !turtle.trim().is_empty() {
        medulla_rdf::mapping::parse_turtle(turtle)
    } else if !ntriples.trim().is_empty() {
        medulla_rdf::mapping::parse_ntriples(ntriples)
    } else {
        Ok(Vec::new())
    }
}

/// The replayed triples of an `AddTriples`: the Turtle or N-Triples text, or the triples of the
/// N-Quads or TriG text (the live handler admitted only quads of the request graph, so
/// replay reads each quad as a triple of that graph).
#[cfg(feature = "rdf")]
fn parse_replayed_dataset(
    turtle: &str,
    ntriples: &str,
    nquads: &str,
    trig: &str,
) -> Result<Vec<medulla_rdf::oxrdf::Triple>, String> {
    let quads = if !nquads.trim().is_empty() {
        medulla_rdf::mapping::parse_nquads(nquads)?
    } else if !trig.trim().is_empty() {
        medulla_rdf::mapping::parse_trig(trig)?
    } else {
        return parse_replayed_triples(turtle, ntriples);
    };
    Ok(quads
        .into_iter()
        .map(|quad| medulla_rdf::oxrdf::Triple {
            subject: quad.subject,
            predicate: quad.predicate,
            object: quad.object,
        })
        .collect())
}

/// EH-323 regression coverage: `DropNamedGraph` is a zero-field, wire-unconditional
/// `Method` variant (see `is_durable_mutation`'s module doc), so this test compiles
/// and runs under `--no-default-features --features server` with no `#[cfg]` gate
/// of its own needed for the variant to exist. Before the fix, `is_durable_mutation`
/// classified it non-durable under any build lacking this crate's own `rdf` facade
/// feature, even though the variant (and thus a request carrying it) exists —
/// exactly the "acknowledged, then silently lost on crash" defect class MEDULLA-P0-3
/// names elsewhere in this file. `AddTriples`/`RemoveTriples`/`MineText`/
/// `GraphLearnFit`/etc. got the identical mechanical fix (see the diff) but are not
/// independently re-tested here: several `Mine*` variants carry their OWN
/// wire-unconditional-but-facade-gated fields (`#[cfg(feature = "query")] plan`,
/// `#[cfg(feature = "epistemic")] as_claim`), which is the SAME defect class one
/// level down and is flagged, not chased, to keep this fix's diff reviewable.
#[cfg(test)]
mod eh323_slim_profile_tests {
    use super::is_durable_mutation;
    use medulla_protocol_types::protocol::Method;

    // spec: MEDULLA-DURABLE-KERNEL-R056
    #[test]
    fn drop_named_graph_is_durable_regardless_of_this_crates_own_rdf_feature() {
        assert!(
            is_durable_mutation(&Method::DropNamedGraph),
            "DropNamedGraph must classify durable regardless of this crate's own \
             `rdf` feature -- the variant is wire-unconditional"
        );
    }
}

#[cfg(test)]
mod node_transaction_time_tests {
    use super::*;
    use medulla_server_request_context::mutation_batch::node_transaction_time::refuse_caller_transaction_time;
    use serde_json::{json, Value};

    fn blob(value: Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    fn add(id: &str, properties: Value) -> Method {
        Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(properties),
        }
    }

    fn upsert(id: &str, properties: Value) -> Method {
        Method::BatchUpdate {
            operations_msgpack: blob(json!([
                {"op": "upsert_node", "id": id, "properties": properties}
            ])),
        }
    }

    fn row(core: &GraphCore, id: &str) -> Value {
        let blob = core.get_node_properties(id).unwrap();
        medulla_types::msgpack::decode_property_value(&blob).unwrap()
    }

    fn write(core: &GraphCore, method: &Method, tx_now: u64) {
        let stamped = stamp_transaction_time(core, method, tx_now).unwrap();
        apply(core, stamped.as_ref().unwrap_or(method)).unwrap();
    }

    // spec: MEDULLA-DURABLE-KERNEL-R078.1
    #[test]
    fn every_node_write_takes_the_commit_transaction_time() {
        let core = GraphCore::new();
        write(&core, &add("a", json!({"type": "Doc"})), 10);
        assert_eq!(row(&core, "a"), json!({"type": "Doc", "tx_from": 10}));
        write(&core, &add("a", json!({"type": "Doc", "v": 2})), 20);
        assert_eq!(
            row(&core, "a"),
            json!({"type": "Doc", "v": 2, "tx_from": 20})
        );
        write(&core, &upsert("a", json!({"v": 3})), 30);
        assert_eq!(
            row(&core, "a"),
            json!({"type": "Doc", "v": 3, "tx_from": 30})
        );
    }

    /// The engine's own admission records the time first; the chokepoint keeps it.
    // spec: MEDULLA-DURABLE-KERNEL-R078.1
    #[test]
    fn a_time_the_engine_already_recorded_is_kept() {
        let core = GraphCore::new();
        write(&core, &add("a", json!({"type": "Doc", "tx_from": 7})), 10);
        assert_eq!(row(&core, "a")["tx_from"], 7);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R078.1
    #[test]
    fn an_identical_sealed_rewrite_leaves_the_row_as_it_is() {
        let record = json!({"type": "Release", "release_seal": "abc", "version": "1"});
        let core = GraphCore::new();
        write(&core, &add("r", record.clone()), 10);
        let stored = core.get_node_properties("r").unwrap();
        write(&core, &add("r", record.clone()), 20);
        write(&core, &upsert("r", record), 30);
        assert_eq!(row(&core, "r")["tx_from"], 10);
        assert_eq!(
            medulla_types::msgpack::decode_property_value(&stored).unwrap(),
            row(&core, "r")
        );
        let changed = add(
            "r",
            json!({"type": "Release", "release_seal": "abc", "version": "2"}),
        );
        let stamped = stamp_transaction_time(&core, &changed, 40)
            .unwrap()
            .unwrap();
        let Method::AddNode {
            properties_msgpack, ..
        } = stamped
        else {
            panic!("an AddNode stays an AddNode");
        };
        let written = medulla_types::msgpack::decode_property_value(&properties_msgpack).unwrap();
        assert_eq!(written["tx_from"], 40, "a changed record is a new write");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R078.1
    #[test]
    fn a_callers_own_transaction_time_is_refused() {
        for (key, properties) in [
            ("tx_from", json!({"type": "Doc", "tx_from": 1})),
            ("tx_to", json!({"type": "Doc", "tx_to": 1})),
        ] {
            assert_eq!(
                refuse_caller_transaction_time(&add("a", properties)).unwrap_err(),
                format!(
                    "PARAMETER_INVALID: node properties name {key}, because transaction time is \
                     assigned by the engine"
                )
            );
        }
        refuse_caller_transaction_time(&add("a", json!({"type": "Doc", "valid_from": 1}))).unwrap();
    }
}

#[cfg(all(test, feature = "rdf"))]
mod tests {
    use super::parse_replayed_triples;

    const TURTLE: &str = "<urn:a> <urn:p> <urn:b> .";
    const NTRIPLES: &str = "<urn:c> <urn:p> <urn:d> .\n<urn:e> <urn:p> <urn:f> .\n";

    #[test]
    fn replay_parse_prefers_turtle_then_ntriples_then_nothing() {
        assert_eq!(parse_replayed_triples(TURTLE, NTRIPLES).unwrap().len(), 1);
        assert_eq!(parse_replayed_triples("  ", NTRIPLES).unwrap().len(), 2);
        assert!(parse_replayed_triples(" ", "\n").unwrap().is_empty());
        assert!(parse_replayed_triples("not turtle <", NTRIPLES).is_err());
    }
}
