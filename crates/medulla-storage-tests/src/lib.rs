//! Layer: tests.
//! White-box tests of medulla-storage: the owner-table registry and its table
//! contracts, the graph-shard census, the persisted-layout lineage and its
//! recorded fixtures, the offline upgrades (agent library, graph shard, jobs,
//! SQL checkpoint, reservation tombstones) and their crash boundaries, the
//! physical store, shared blob access, graph-row export and recovery
//! validation and evidence.
//!
//! They moved here from `src/` of the origin crate to keep it under the crate
//! size cap. They reach the origin's internals through its `test-support`
//! feature, which makes the internal modules public and adds the
//! `test_access` forwarders; a production build of the origin is unchanged.

#![forbid(unsafe_code)]
#![cfg(test)]

mod agent_library_upgrade_tests;
mod blob_shared_tests;
mod bounded_preview_tests;
mod evidence_census_tests;
mod fault_latch_tests;
mod graph_rows_tests;
mod jobs_upgrade_tests;
mod lineage_fixture_tests;
mod lineage_fixtures;
mod lineage_tests;
mod offline_upgrade_tests;
mod owner_tests;
mod persisted_layout_tests;
mod physical_tests;
mod reservation_tombstone_tests;
mod semantic_merge_tests;
mod sql_checkpoint_upgrade_tests;
mod stored_query_owner_tests;
mod validate_replacement_parent_tests;
