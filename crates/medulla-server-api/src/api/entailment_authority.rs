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

/// Reads whether any materialization of a graph is `Stale`.
pub trait EntailmentAuthority: Send + Sync {
    /// Whether the graph holds a materialization whose status is `Stale`. A graph with no
    /// reasoning projection has no materialization, so none is stale.
    fn is_stale<'a>(
        &'a self,
        persist_dir: Option<&'a str>,
        graph: &'a str,
    ) -> SeamFuture<'a, Result<bool, String>>;
}

/// Install the entailment authority once; a second install returns the rejected value.
pub fn install_entailment_authority(
    seams: &SeamRegistry,
    authority: Arc<dyn EntailmentAuthority>,
) -> Result<(), Arc<dyn EntailmentAuthority>> {
    seams.entailments.set(authority)
}
