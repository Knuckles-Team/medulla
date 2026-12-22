//! The rewrite of the MessagePack rows of one `(graph, id)` table inside an offline upgrade.

use medulla_storage_recovery::physical::integrity::StoredRowCipher;
use redb::{ReadableTable, TableDefinition, WriteTransaction};
use serde_json::Value;

/// Run `convert` over every row of `definition` and store the rows it changed (`Ok(true)`). With
/// a `cipher` a stored value is a sealed blob: it is opened through the cipher, and the converted
/// row is sealed again. A row that can not be read fails the call with `unreadable`, and the
/// caller's transaction is not committed.
pub(super) fn rewrite_rows(
    write: &WriteTransaction,
    definition: TableDefinition<'static, (&'static str, &'static str), &'static [u8]>,
    cipher: Option<&dyn StoredRowCipher>,
    convert: fn(&str, &str, &mut Value) -> Result<bool, String>,
    unreadable: fn(&str, &str) -> String,
) -> Result<(), String> {
    let mut table = write
        .open_table(definition)
        .map_err(|error| error.to_string())?;
    let mut converted: Vec<(String, String, Vec<u8>)> = Vec::new();
    for row in table.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let (graph, id) = key.value();
        let opened = cipher
            .map(|cipher| cipher.unseal(value.value()))
            .transpose()
            .map_err(|_| unreadable(graph, id))?;
        let plain = opened.as_deref().unwrap_or(value.value());
        let mut row: Value = rmp_serde::from_slice(plain).map_err(|_| unreadable(graph, id))?;
        if !convert(graph, id, &mut row)? {
            continue;
        }
        let rewritten = rmp_serde::to_vec_named(&row).map_err(|_| unreadable(graph, id))?;
        let stored = cipher.map_or_else(|| rewritten.clone(), |cipher| cipher.seal(&rewritten));
        converted.push((graph.to_string(), id.to_string(), stored));
    }
    for (graph, id, bytes) in &converted {
        table
            .insert((graph.as_str(), id.as_str()), bytes.as_slice())
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}
