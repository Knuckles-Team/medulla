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

use crate::owner::graph_shard::RESOURCE_RESERVATIONS;
use medulla_result_types::epistemic_operations::ResourceReservationRecordState;
use medulla_storage_recovery::physical::integrity::StoredRowCipher;
use redb::{ReadableTable, WriteTransaction};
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

/// Convert one stored row. `Ok(None)` is a row already in the current shape (no `tombstone`
/// field), which is left untouched. With a `cipher` the stored value is a sealed blob: it is
/// opened through the cipher and the converted row is sealed again before it is written.
pub(crate) fn convert_row(
    graph: &str,
    reservation_id: &str,
    stored: &[u8],
    cipher: Option<&dyn StoredRowCipher>,
) -> Result<Option<Vec<u8>>, String> {
    let opened;
    let plain: &[u8] = match cipher {
        Some(cipher) => {
            opened = cipher
                .unseal(stored)
                .map_err(|_| unreadable(graph, reservation_id))?;
            &opened
        }
        None => stored,
    };
    let mut row: Value =
        rmp_serde::from_slice(plain).map_err(|_| unreadable(graph, reservation_id))?;
    let record = row
        .get_mut("record")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| unreadable(graph, reservation_id))?;
    if !record.contains_key("tombstone") {
        return Ok(None);
    }
    let facts: OldRecordFacts = serde_json::from_value(Value::Object(record.clone()))
        .map_err(|_| unreadable(graph, reservation_id))?;
    if facts.tombstone != TERMINAL_STATES.contains(&facts.state.as_str()) {
        return Err(disagrees(graph, reservation_id));
    }
    record.remove("tombstone");
    let rewritten = rmp_serde::to_vec_named(&row).map_err(|_| unreadable(graph, reservation_id))?;
    Ok(Some(match cipher {
        Some(cipher) => cipher.seal(&rewritten),
        None => rewritten,
    }))
}

/// Rewrite every row of `resource_reservations` in the current shape. Any row that disagrees or
/// cannot be read fails the call, and the caller's transaction is not committed.
pub(crate) fn convert(
    write: &WriteTransaction,
    cipher: Option<&dyn StoredRowCipher>,
) -> Result<(), String> {
    let mut table = write
        .open_table(RESOURCE_RESERVATIONS)
        .map_err(|error| error.to_string())?;
    let mut converted: Vec<(String, String, Vec<u8>)> = Vec::new();
    for row in table.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let (graph, reservation_id) = key.value();
        if let Some(bytes) = convert_row(graph, reservation_id, value.value(), cipher)? {
            converted.push((graph.to_string(), reservation_id.to_string(), bytes));
        }
    }
    for (graph, reservation_id, bytes) in &converted {
        table
            .insert((graph.as_str(), reservation_id.as_str()), bytes.as_slice())
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}
