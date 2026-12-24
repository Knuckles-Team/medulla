//! White-box tests of `medulla_graph_core::index::lifecycle`.

mod tests {
    use medulla_index_types::managed_index::{
        IndexBlock, IndexBlockReason, ManagedIndexState, MAX_BLOCK_DETAIL_BYTES,
    };

    #[test]
    fn the_lifecycle_rule_is_requested_backfilling_active_or_blocked() {
        let block = IndexBlock::new(IndexBlockReason::BuildFailed, "boom");
        assert_eq!(
            ManagedIndexState::of(false, false, None),
            ManagedIndexState::Requested
        );
        assert_eq!(
            ManagedIndexState::of(false, true, None),
            ManagedIndexState::Backfilling
        );
        assert_eq!(
            ManagedIndexState::of(false, true, Some(&block)),
            ManagedIndexState::Blocked
        );
        assert_eq!(
            ManagedIndexState::of(true, true, Some(&block)),
            ManagedIndexState::Active,
            "a live generation serves whatever the last attempt did"
        );
    }

    #[test]
    fn a_diagnostic_is_bounded_on_a_character_boundary() {
        let long = "é".repeat(MAX_BLOCK_DETAIL_BYTES);
        let block = IndexBlock::new(IndexBlockReason::BuildBound, &long);
        assert!(block.detail.len() <= MAX_BLOCK_DETAIL_BYTES);
        assert!(long.starts_with(&block.detail));
    }
}
