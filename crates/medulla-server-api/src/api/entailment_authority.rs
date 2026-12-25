//! Entailment-freshness seam (`EntailmentAuthority`, MEDULLA-UNIFIED-DATA-PLANE-R796.1).
//!
//! The materialization status of a graph's entailments lives in the reasoning projection, a
//! layer above the write guard. The server installs the reader on the `entailments` slot of the
//! [`super::registry::SeamRegistry`]; a write path that needs the status reads it through
//! `icv_guard::resolve_entailments` before it asks the guard, and the guard never assumes it.

use std::sync::Arc;

use super::reentry::SeamFuture;
use super::registry::SeamRegistry;

/// Refusal when no entailment authority is installed in this server build.
pub const ENTAILMENT_AUTHORITY_MISSING: &str =
    "UNAVAILABLE: the entailment authority is not installed in this server build";

/// What the reasoning projection says about the entailments of a graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntailmentStatus {
    /// Whether the graph holds a materialization whose status is `Stale`.
    pub stale: bool,
    /// The version of the graph the projection has read; `0` before its first pass.
    pub graph_version: u64,
}

/// Reads the materialization status of a graph's entailments.
pub trait EntailmentAuthority: Send + Sync {
    /// The status the projection holds now. It follows the commits of the graph in the background,
    /// so its version may be behind.
    fn status<'a>(
        &'a self,
        persistence: Option<&'a Arc<dyn super::persistence::PersistenceBackend>>,
        persist_dir: Option<&'a str>,
        graph: &'a str,
    ) -> SeamFuture<'a, Result<EntailmentStatus, String>>;
}

/// Install the entailment authority once; a second install returns the rejected value.
pub fn install_entailment_authority(
    seams: &SeamRegistry,
    authority: Arc<dyn EntailmentAuthority>,
) -> Result<(), Arc<dyn EntailmentAuthority>> {
    seams.entailments.set(authority)
}
