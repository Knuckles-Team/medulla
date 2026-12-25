//! Test-support seams for the white-box suite in `medulla-transaction-tests`.
//!
//! This module is compiled only under `cfg(test)` or the `test-support`
//! feature. It names the crate-private ledger tables, row codec, graft fence
//! and graft phase stops that the suite plants, reads and stops at. Nothing
//! here exists in a production build, so the crate's write door and its
//! private table handles keep their production visibility there.

use redb::TableDefinition;
use serde::de::DeserializeOwned;
use serde::Serialize;

pub use crate::outbox::arrivals::lose_one as lose_one_arrival;

pub use crate::graft::{graft_copy_for_test, graft_reserve_for_test, grafted_table_names};

/// The fence a graft writes on its source scope (`crate::graft::GRAFT_FENCE`).
pub const GRAFT_FENCE: u64 = crate::graft::GRAFT_FENCE;

/// `ledger_batches`.
pub const BATCHES: TableDefinition<'static, (&str, &str), &[u8]> = crate::tables::BATCHES;
/// `ledger_maintenance`.
pub const MAINTENANCE: TableDefinition<'static, (&str, &str), &str> = crate::tables::MAINTENANCE;
/// `ledger_fences`.
pub const FENCES: TableDefinition<'static, &str, &[u8]> = crate::tables::FENCES;
/// `ledger_outbox`.
pub const OUTBOX: TableDefinition<'static, (&str, &str, u32), &[u8]> = crate::tables::OUTBOX;
/// `ledger_private_payloads`.
pub const PRIVATE_PAYLOADS: TableDefinition<'static, (&str, &str), &[u8]> =
    crate::tables::PRIVATE_PAYLOADS;
/// `mutation_outbox_topic_index`.
pub const OUTBOX_TOPIC_INDEX: TableDefinition<'static, (&str, &str, u64, u64, &str, u32), ()> =
    crate::tables::OUTBOX_TOPIC_INDEX;
/// `mutation_outbox_deliveries`.
pub const OUTBOX_DELIVERIES: TableDefinition<'static, (&str, &str, &str, u32), &[u8]> =
    crate::tables::OUTBOX_DELIVERIES;
/// `mutation_outbox_cursors`.
pub const OUTBOX_CURSORS: TableDefinition<'static, (&str, &str), &[u8]> =
    crate::tables::OUTBOX_CURSORS;
/// `mutation_outbox_claim_cursors`.
pub const OUTBOX_CLAIM_CURSORS: TableDefinition<'static, (&str, &str), &[u8]> =
    crate::tables::OUTBOX_CLAIM_CURSORS;
/// `mutation_outbox_fairness`.
pub const OUTBOX_FAIRNESS: TableDefinition<'static, (&str, &str), &[u8]> =
    crate::tables::OUTBOX_FAIRNESS;
/// `mutation_replay_nonces`.
pub const REPLAY_NONCES: TableDefinition<'static, (&str, &str), &str> =
    crate::tables::REPLAY_NONCES;
/// `mutation_replay_operations`.
pub const REPLAY_OPERATIONS: TableDefinition<'static, (&str, &str), &[u8]> =
    crate::tables::REPLAY_OPERATIONS;

/// Every ledger table name this crate reads or writes.
pub fn ledger_table_names() -> Vec<&'static str> {
    crate::tables::ledger_table_names()
}

/// Encode one outbox protocol row exactly as the kernel does.
pub fn encode_row<T: Serialize>(value: &T, label: &str) -> Result<Vec<u8>, String> {
    crate::outbox::encode_row(value, label)
}

/// Decode one outbox protocol row exactly as the kernel does.
pub fn decode_row<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    crate::outbox::decode_row(bytes)
}
