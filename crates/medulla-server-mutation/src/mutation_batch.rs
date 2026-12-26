//! Server-side compiler and serialization lane for canonical MutationBatch.
//!
//! Public mutation surfaces lower their already-validated `Method` values here;
//! persistence owns the atomic commit and handlers publish RAM only afterward.
//!
//! This namespace split is transitional organization around the current
//! implementation. It does not claim the target `MutationKernel` extraction.

mod commit;

#[cfg(any(feature = "jobs", all(feature = "raft", feature = "epistemic-tms")))]
pub use commit::commit_internal_graph_methods;
pub use commit::{
    commit_internal_graph_methods_under_lane, commit_internal_graph_methods_with_nonce,
    commit_internal_graphs, commit_lifecycle, commit_staged_graph_delta, commit_work_item,
    create_private, lifecycle_identity_matches, lifecycle_was_committed, lock_txn_coordinator,
    publish_envelopes, CommitOrigin, CommitScope, GraphsCommitStopped, InternalGraphCommitRequest,
    LifecycleCommitRequest, PreparedEnvelopes, RowOwner, SegmentSpill, SpillReader, StagedBase,
    StagedCommitError, StagedGraphCommitRequest, StagedSegmentSet, WorkItemCommitRequest,
    STAGED_BASE_PAGE_ROWS,
};
#[cfg(feature = "program-optimization")]
pub use commit::{
    commit_program_promotion, resolve_program_promotion_identity, ProgramPromotionRequest,
};
#[cfg(test)]
mod tests;
