//! MEDULLA-PLACEMENT-R786.2: the offline upgrade of stored capacity leases that still carry a
//! state the lease machine no longer has.
//!
//! A lease stored as `active` holds its slot, so it becomes `granted`; one stored as `reclaimed`
//! gave its slot back at its deadline, so it becomes `expired`. The step runs in the commit that
//! replaces the shard manifest, so no reader ever meets the earlier words.

use super::stored_rows::{check_rows, rewrite_rows, RowConversion};
use crate::owner::graph_shard::CAPACITY_LEASES;
use medulla_storage_recovery::physical::integrity::StoredRowCipher;
use redb::{ReadTransaction, WriteTransaction};
use serde_json::Value;

fn unreadable(graph: &str, lease_id: &str) -> String {
    format!("CAPACITY_LEASE_ROW_UNREADABLE: {graph}/{lease_id}")
}

fn convert_row(graph: &str, lease_id: &str, row: &mut Value) -> Result<bool, String> {
    let state = row
        .get_mut("state")
        .ok_or_else(|| unreadable(graph, lease_id))?;
    let current = match state.as_str() {
        Some("active") => "granted",
        Some("reclaimed") => "expired",
        Some(_) => return Ok(false),
        None => return Err(unreadable(graph, lease_id)),
    };
    *state = Value::from(current);
    Ok(true)
}

const CONVERSION: RowConversion = RowConversion {
    table: CAPACITY_LEASES,
    convert: convert_row,
    unreadable,
};

/// Rewrite every lease of `capacity_leases` that carries an earlier state word.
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
