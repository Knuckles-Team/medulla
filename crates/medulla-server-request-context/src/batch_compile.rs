//! Server-side batch compiler: canonical lowering, compile and digest of MutationBatch.
//!
//! Public mutation surfaces lower their already-validated `Method` values here;
//! persistence (see [`crate::mutation_batch`]) owns the atomic commit.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod canonical;
// MEDULLA-CONTRACT-R076.3 (row-19 upward-ref resolution): terminal_outcome is pub
// because the origin's batch_compile::compile calls lower_terminal_outcome_extensions.
pub mod terminal_outcome;
