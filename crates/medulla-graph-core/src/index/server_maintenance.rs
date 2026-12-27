//! Per-batch maintenance of the SERVER-LAYER secondary indexes (text / temporal /
//! derived-OWL) driven by [`super::IndexManager::commit_batch_at`]: whether a batch
//! delta may be applied over an index's current manifest, what is published, and how a
//! manifest is marked planner-ineligible.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use super::{
    BatchMaintenance, ChangeSet, IndexKind, IndexManager, IndexManifest, IndexValidity,
    SecondaryIndex,
};
use crate::graph::GraphCore;

impl IndexManifest {
    /// This manifest marked `validity` and incomplete, so no planner selects the
    /// index until recovery rebuilds it (`Stale` after a failed or unsafe delta,
    /// `Failed` after a failed rebuild).
    pub fn marked_incomplete(mut self, validity: IndexValidity) -> Self {
        self.validity = validity;
        self.completeness.complete = false;
        self
    }
}

/// What maintaining one server-layer index did for a committed batch.
pub(super) enum ServerIndexStep {
    /// The batch delta was applied and `Valid` coverage published at the target version.
    Applied,
    /// A no-op batch over covered source: coverage carried forward, no delta applied.
    CarriedForward,
    /// The index could not safely take the delta (or failed it) and was marked stale.
    MarkedStale,
}

pub(super) fn record_server_index_step(tally: &mut BatchMaintenance, step: ServerIndexStep) {
    match step {
        ServerIndexStep::Applied => tally.deltas_applied += 1,
        ServerIndexStep::CarriedForward => {}
        ServerIndexStep::MarkedStale => tally.failures += 1,
    }
}

/// Maintain one server-layer index for a batch, publishing its manifest; `target` is
/// the `Valid` manifest for the post-batch source.
pub(super) fn maintain_server_index(
    idx: &dyn SecondaryIndex,
    core: &GraphCore,
    change: &ChangeSet,
    target: IndexManifest,
) -> ServerIndexStep {
    let prior = idx.manifest();
    // A delta is safe only over an index that completely covers the
    // pre-mutation source. Never let one later delta bless a stale or
    // partially materialized index as complete.
    let source_coverage_valid = delta_base_is_covered(&prior, core, change, &target);
    if idx.maintains_manifest() && !source_coverage_valid {
        // Versions that nobody maintained the index for went by: it takes their rows as well.
        if let Some(missed) = missed_rows(&prior, core) {
            let applied = idx.apply_delta(core, change);
            if applied
                .and_then(|()| idx.apply_delta(core, &missed))
                .is_ok()
            {
                idx.publish_manifest(target);
                return ServerIndexStep::Applied;
            }
        }
        idx.publish_manifest(prior.marked_incomplete(IndexValidity::Stale));
        return ServerIndexStep::MarkedStale;
    }
    if change.is_empty() {
        // Vector-only batches leave server-derived content unchanged but
        // still advance the graph version. Carry forward known-complete
        // coverage without rebuilding or applying a phantom delta.
        idx.publish_manifest(target);
        return ServerIndexStep::CarriedForward;
    }
    match idx.apply_delta(core, change) {
        Ok(()) => {
            idx.publish_manifest(target);
            ServerIndexStep::Applied
        }
        Err(_) => {
            idx.publish_manifest(idx.manifest().marked_incomplete(IndexValidity::Stale));
            ServerIndexStep::MarkedStale
        }
    }
}

/// Whether `prior` covers the source the batch delta applies to.
fn delta_base_is_covered(
    prior: &IndexManifest,
    core: &GraphCore,
    change: &ChangeSet,
    target: &IndexManifest,
) -> bool {
    if change.is_empty() {
        // With no topology delta, the supplied post-mutation counts
        // are also the pre-mutation source counts, so the exact
        // reconciliation predicate is available even under the held
        // topology guard.
        prior.covers_source(
            core.version(),
            target.completeness.nodes,
            target.completeness.edges,
        )
    } else {
        // Structural callers currently provide post-mutation counts;
        // retain the version gate for the pre-mutation delta base and
        // let the registry/read surfaces perform the exact tuple check.
        prior.covers_version(core.version())
    }
}

/// The rows written since the version that a complete index stands at; `None` when it is not
/// complete, does not lag, or the rows are not known.
fn missed_rows(prior: &IndexManifest, core: &GraphCore) -> Option<ChangeSet> {
    let at = prior.source_snapshot_version;
    (at < core.version() && prior.covers_version(at))
        .then(|| core.node_changes_since(at))
        .flatten()
}

impl IndexManager {
    /// Bring the server index `kind` up to the rows of `core` when it only lags behind them, and
    /// say whether it stands there now. The writers of the graph wait for as long as the missed
    /// rows take. An index that needs all rows again gets them from [`Self::rebuild_lagging`]
    /// (MEDULLA-FEDERATED-QUERY-R769.1).
    pub fn catch_up(&self, core: &GraphCore, kind: IndexKind) -> bool {
        let _one = self.healing.lock();
        let topo = core.topo.read();
        let (nodes, edges) = (topo.graph.node_count(), topo.graph.edge_count());
        let target = IndexManifest::valid(core.version(), nodes as u64, edges as u64);
        self.with_server_index(kind, |index| {
            let prior = index.manifest();
            if stands(&prior, &target) {
                return true;
            }
            let missed = missed_rows(&prior, core);
            let done = missed.is_some_and(|missed| index.apply_delta(core, &missed).is_ok());
            if done {
                index.publish_manifest(target);
            }
            done
        })
        .unwrap_or(false)
    }

    /// Build the server indexes of `core` again that are not complete, on a thread of its own
    /// and once at a time. What is written meanwhile they take up as in [`Self::catch_up`].
    pub fn rebuild_lagging(core: &Arc<GraphCore>) {
        if core.indexes().rebuilding.swap(true, Ordering::AcqRel) {
            return;
        }
        let graph = Arc::clone(core);
        let started = std::thread::Builder::new()
            .name("index-rebuild".to_string())
            .spawn(move || {
                let indexes = graph.indexes();
                let target = IndexManifest::valid(
                    graph.version(),
                    graph.node_count() as u64,
                    graph.edge_count() as u64,
                );
                // One that is being built belongs to who builds it, as while a graph is loaded.
                indexes.rebuild_server_indexes_where(&graph, |manifest| {
                    manifest.validity != IndexValidity::Building && !stands(manifest, &target)
                });
                indexes.rebuilding.store(false, Ordering::Release);
            });
        if let Err(error) = started {
            tracing::error!("an index is not built again: {error}");
            core.indexes().rebuilding.store(false, Ordering::Release);
        }
    }
}

fn stands(manifest: &IndexManifest, target: &IndexManifest) -> bool {
    manifest.answers_from(
        target.source_snapshot_version,
        target.completeness.nodes,
        target.completeness.edges,
    )
}
