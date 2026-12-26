//! medulla-handler-retrieve: Discover, semantic index and reasoning projection handlers.
//!
//! Layer F9 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 15,000 lines of Rust. Specs that land here: none yet.

// `deny`, not `forbid`: the Windows snapshot swap in `reasoning_projection` is a
// scoped, documented `#[allow(unsafe_code)]` FFI call, which `forbid` cannot admit.
#![deny(unsafe_code)]
#![deny(missing_docs)]

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(all(feature = "ann-redb", feature = "query"))]
pub mod bookmark;
#[cfg(all(feature = "ann-redb", feature = "query"))]
pub mod bookmark_binding;
pub mod code_explanation;
pub mod design_read;
pub mod reasoning_pause;
/// Remove the files this crate keeps beside the store for a graph that has been deleted
/// (MEDULLA-INCREMENTAL-VIEWS-R018). They name the incarnation they were made for, so what a crash
/// leaves behind is read by nobody.
pub async fn forget_graph_files(persist_dir: Option<&str>, graph: &str) {
    #[cfg(feature = "epistemic-tms")]
    reasoning_projection::forget_graph(persist_dir, graph).await;
    #[cfg(not(feature = "epistemic-tms"))]
    let _ = (persist_dir, graph);
}

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "epistemic-tms")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod reasoning_projection;
/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(any(feature = "text", feature = "tsdb", feature = "owl", feature = "geo"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod secondary_indexes;
#[cfg(feature = "ann-redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod semantic_index;
/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "ann-redb")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod semantic_index_runtime;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
