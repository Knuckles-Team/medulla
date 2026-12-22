//! The rewrite of the MessagePack rows of one `(graph, id)` table inside an offline upgrade.
//!
//! [`check_rows`] and [`rewrite_rows`] run the same conversion: the first over the scratch copy
//! of an inspection, the second in the upgrade's one write transaction. A row the conversion
//! refuses is therefore known before anything is written.

use super::problems::Problems;
use medulla_storage_recovery::physical::integrity::StoredRowCipher;
use redb::{ReadTransaction, ReadableTable, TableDefinition, WriteTransaction};
use serde_json::Value;

/// How one table's rows become current rows.
pub(super) struct RowConversion {
    pub(super) table: TableDefinition<'static, (&'static str, &'static str), &'static [u8]>,
    /// Change one row in place; `Ok(false)` leaves a row that is already current.
    pub(super) convert: fn(&str, &str, &mut Value) -> Result<bool, String>,
    /// The refusal of a row that can not be read.
    pub(super) unreadable: fn(&str, &str) -> String,
}

/// Every row of the table converts; the error names the ones that do not.
pub(super) fn check_rows(
    read: &ReadTransaction,
    conversion: &RowConversion,
    cipher: Option<&dyn StoredRowCipher>,
) -> Result<(), String> {
    let table = read
        .open_table(conversion.table)
        .map_err(|error| error.to_string())?;
    each_converted(&table, conversion, cipher, |_, _, _| {})
}

/// Convert every row of the table and store the rows that changed. With a `cipher` a stored value
/// is a sealed blob: it is opened through the cipher, and the converted row is sealed again. A row
/// that can not be converted fails the call, and the caller's transaction is not committed.
pub(super) fn rewrite_rows(
    write: &WriteTransaction,
    conversion: &RowConversion,
    cipher: Option<&dyn StoredRowCipher>,
) -> Result<(), String> {
    let mut table = write
        .open_table(conversion.table)
        .map_err(|error| error.to_string())?;
    let mut converted: Vec<(String, String, Vec<u8>)> = Vec::new();
    each_converted(&table, conversion, cipher, |graph, id, row| {
        let stored = cipher.map_or_else(|| row.to_vec(), |cipher| cipher.seal(row));
        converted.push((graph.to_string(), id.to_string(), stored));
    })?;
    for (graph, id, bytes) in &converted {
        table
            .insert((graph.as_str(), id.as_str()), bytes.as_slice())
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn each_converted(
    table: &impl ReadableTable<(&'static str, &'static str), &'static [u8]>,
    conversion: &RowConversion,
    cipher: Option<&dyn StoredRowCipher>,
    mut changed: impl FnMut(&str, &str, &[u8]),
) -> Result<(), String> {
    let mut problems = Problems::default();
    for row in table.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let (graph, id) = key.value();
        match converted_row(graph, id, value.value(), conversion, cipher) {
            Ok(Some(row)) => changed(graph, id, &row),
            Ok(None) => {}
            Err(problem) => problems.add(problem),
        }
    }
    problems.into_result()
}

/// The converted plain bytes of one stored row; `None` when the row is already current.
fn converted_row(
    graph: &str,
    id: &str,
    stored: &[u8],
    conversion: &RowConversion,
    cipher: Option<&dyn StoredRowCipher>,
) -> Result<Option<Vec<u8>>, String> {
    let unreadable = || (conversion.unreadable)(graph, id);
    let opened = cipher
        .map(|cipher| cipher.unseal(stored))
        .transpose()
        .map_err(|_| unreadable())?;
    let plain = opened.as_deref().unwrap_or(stored);
    let mut row: Value = rmp_serde::from_slice(plain).map_err(|_| unreadable())?;
    if !(conversion.convert)(graph, id, &mut row)? {
        return Ok(None);
    }
    rmp_serde::to_vec_named(&row)
        .map(Some)
        .map_err(|_| unreadable())
}
