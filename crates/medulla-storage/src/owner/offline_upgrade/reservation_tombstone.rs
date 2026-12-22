//! MEDULLA-PLACEMENT-R781.4 — the offline upgrade of stored reservation rows that still carry the
//! retired `tombstone` field.
//!
//! The reservation record no longer has a `tombstone` field (a finished reservation is recognised
//! from its state). A row in table `resource_reservations` of a shard written before that is a
//! sealed-or-plain MessagePack map `{ record: { ..., state, tombstone, ... }, held_* ... }` and
//! the current record refuses unknown fields. This step rewrites every such row in the current
//! shape in the same commit that replaces the shard manifest. No pass runs at store open and no
//! compatibility reader exists.
//!
//! A row whose `tombstone` disagrees with its `state` (a `reserved` row with `tombstone` true, or
//! a terminal row with it false) fails the upgrade of that file with
//! `RESERVATION_TOMBSTONE_DISAGREES: <graph>/<reservation_id>`; the commit is not made, so the
//! file stays in its predecessor layout and the operator decides. A row that cannot be read as a
//! reservation fails with `RESERVATION_ROW_UNREADABLE: <graph>/<reservation_id>`. A shard written
//! with at-rest encryption holds sealed rows: `store-upgrade` carries the same at-rest key source
//! the engine uses (a `StoredRowCipher` over `DurableCrypto`), the step opens each row through it
//! and seals the converted row again, so an encrypted shard converts like a plain one.
//!
//! Caller chain: operator runs `store-upgrade` (`crates/medulla-persistence-ops/src/store_upgrade.rs`)
//! → `offline_upgrade` for the predecessor → `commit_upgrade` → `reservation_tombstone::convert`.

use super::stored_rows::{check_rows, rewrite_rows, RowConversion};
use crate::owner::graph_shard::RESOURCE_RESERVATIONS;
use medulla_result_types::epistemic_operations::ResourceReservationRecordState;
use medulla_storage_recovery::physical::integrity::StoredRowCipher;
use redb::{ReadTransaction, WriteTransaction};
use serde::Deserialize;
use serde_json::Value;

/// The two fields of the old record shape this step reads: its `state` and the `tombstone` flag
/// it checks against it. Kept only in this file.
#[derive(Deserialize)]
struct OldRecordFacts {
    /// The stored row's state: one word of `ResourceReservationMachine`
    /// (MEDULLA-CONTRACT-R063), typed rather than carried as an open string.
    pub state: ResourceReservationRecordState,
    pub tombstone: bool,
}

/// The states of `ResourceReservationMachine` that leave no edge (`released`, `reclaimed`,
/// `expired`, `superseded`); a `reserved` or `absent` row is not terminal.
const TERMINAL_STATES: [ResourceReservationRecordState; 4] = [
    ResourceReservationRecordState::Released,
    ResourceReservationRecordState::Reclaimed,
    ResourceReservationRecordState::Expired,
    ResourceReservationRecordState::Superseded,
];

fn disagrees(graph: &str, reservation_id: &str) -> String {
    format!("RESERVATION_TOMBSTONE_DISAGREES: {graph}/{reservation_id}")
}

fn unreadable(graph: &str, reservation_id: &str) -> String {
    format!("RESERVATION_ROW_UNREADABLE: {graph}/{reservation_id}")
}

/// Drop `tombstone` from one stored row. `Ok(false)` is a row already in the current shape (no
/// `tombstone` field), which is left untouched.
fn convert_row(graph: &str, reservation_id: &str, row: &mut Value) -> Result<bool, String> {
    let record = row
        .get_mut("record")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| unreadable(graph, reservation_id))?;
    if !record.contains_key("tombstone") {
        return Ok(false);
    }
    let facts: OldRecordFacts = serde_json::from_value(Value::Object(record.clone()))
        .map_err(|_| unreadable(graph, reservation_id))?;
    if facts.tombstone != TERMINAL_STATES.contains(&facts.state) {
        return Err(disagrees(graph, reservation_id));
    }
    record.remove("tombstone");
    Ok(true)
}

const CONVERSION: RowConversion = RowConversion {
    table: RESOURCE_RESERVATIONS,
    convert: convert_row,
    unreadable,
};

/// Rewrite every row of `resource_reservations` in the current shape. Any row that disagrees or
/// cannot be read fails the call, and the caller's transaction is not committed.
pub(crate) fn convert(
    write: &WriteTransaction,
    cipher: Option<&dyn StoredRowCipher>,
) -> Result<(), String> {
    rewrite_rows(write, &CONVERSION, cipher)
}

/// The refusal [`convert`] would give, read from the scratch copy of an inspection.
pub(crate) fn check(
    read: &ReadTransaction,
    cipher: Option<&dyn StoredRowCipher>,
) -> Result<(), String> {
    check_rows(read, &CONVERSION, cipher)
}
