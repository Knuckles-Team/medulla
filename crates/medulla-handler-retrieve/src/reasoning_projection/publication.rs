//! An event is applied after the graph shows the rows its commit wrote
//! (MEDULLA-INCREMENTAL-VIEWS-R018).
//!
//! A commit is durable first and visible in the served graph a moment later. The worker follows
//! the durable stream, so it can hold an event whose rows the graph does not show yet; read then,
//! the graph would answer for the time before the commit and the index would miss the rows.
//!
//! Commit and publication are one step for everybody who takes the write lane of the graph. A
//! worker that got the lane and finds the graph still behind therefore knows that this
//! publication ended without success, and brings the graph up to its durable image itself. The
//! wait ends with the lane, so it needs no time limit. After a crash there is nothing to wait
//! for: a graph is loaded at the version that is durable.

use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_mutation_types::mutation_scope::MutationOutboxLease;
use medulla_server_request_context::routed_write_coalescer::lock_graph;

use super::ProjectionContext;

/// Whether the graph shows the commit of `lease`. `false` leaves the event for a later sweep: the
/// graph has no durable image any more, or it cannot be read.
pub(super) async fn has_ended(
    context: &ProjectionContext,
    graph: &str,
    graph_fname: &str,
    core: &Arc<GraphCore>,
    lease: &MutationOutboxLease,
) -> bool {
    // An event without a graph version is refused where it is applied.
    let Some(target) = lease.record.committed_version.graph_target() else {
        return true;
    };
    if core.version() >= target {
        return true;
    }
    let _lane = lock_graph(graph).await;
    if core.version() >= target {
        return true;
    }
    let installed = install_durable_image(context, graph_fname, core, target).await;
    if let Err(error) = &installed {
        tracing::warn!(
            code = "REASONING_PROJECTION_GRAPH_BEHIND",
            graph = graph_fname,
            target,
            %error,
            "the graph does not show a committed change; its event waits"
        );
    }
    installed.is_ok()
}

async fn install_durable_image(
    context: &ProjectionContext,
    graph_fname: &str,
    core: &GraphCore,
    target: u64,
) -> Result<(), String> {
    let (image, version) = context
        .persistence
        .read_authoritative_graph_snapshot(graph_fname)
        .await?
        .ok_or_else(|| "the graph has no durable image".to_string())?;
    if version < target {
        return Err(format!("the durable image is at version {version}"));
    }
    core.install_committed_snapshot(image, version)
}
