//! The PRIMARY KEY / UNIQUE key directory (MEDULLA-ENGINE-PARITY-R011.4).
//!
//! Every row write keeps one directory entry per non-NULL uniqueness group, so a
//! statement checks the keys it wrote with one bounded range probe each instead
//! of decoding the whole table. The entries live in the secondary-index
//! directory table under their own namespace, beside the ordinary secondary
//! indexes, so no new durable table is added.
//!
//! Layout, per table:
//! - `\u{1}unique-built\0{table}` holds the schema digest the entries were built
//!   for. A missing or different digest means the entries are not current; the
//!   next check clears them and rebuilds them from the stored rows.
//! - `\u{1}unique\0{table}\0{group}\0{sha256(key)}\0{rowid:020}`, one per row
//!   and group, where `group` is the position in [`unique_check_groups`] and
//!   `key` is [`composite_unique_key`].
//!
//! The directory is a lookup aid, never the authority: a probe re-reads every
//! other row it names and compares the key again, so an entry left behind by a
//! path that rewrote rows wholesale can never refuse a write on its own. An
//! UPDATE or DELETE that fixes a key finds its rows the same way
//! ([`matching_rows_in`]) and decides each one on its stored cells.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256};

use super::*;
use medulla_result_types::row_predicate::{CmpOp, RowPredicate};
use medulla_table_constraints::unique::{
    composite_unique_key, unique_check_groups, unique_violation,
};

const ENTRY_NAMESPACE: &str = "\u{1}unique\0";
const BUILT_NAMESPACE: &str = "\u{1}unique-built\0";
/// Above every character of a hex digest or a decimal row id.
const RANGE_END: char = '\u{10ffff}';

fn built_key(table: &str) -> String {
    format!("{BUILT_NAMESPACE}{table}")
}

fn table_prefix(table: &str) -> String {
    format!("{ENTRY_NAMESPACE}{table}\0")
}

fn value_prefix(table: &str, group: usize, key: &str) -> String {
    let digest = hex::encode(Sha256::digest(key.as_bytes()));
    format!("{ENTRY_NAMESPACE}{table}\0{group}\0{digest}\0")
}

fn entry_rowid(entry: &str) -> Option<u64> {
    entry.rsplit('\0').next()?.parse().ok()
}

/// Keep the directory in step with one row write: drop the entries of `old`,
/// add those of `new`. A table whose directory has not been built yet is left
/// alone; the next [`check_rows_in`] builds it from the stored rows, which
/// already include this write.
pub(super) fn maintain_row_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    schema: &TableSchema,
    rowid: u64,
    old: Option<&[Cell]>,
    new: Option<&[Cell]>,
) -> Result<(), String> {
    let mut entries = wtx.open_table(SECONDARY_INDEX_ENTRIES)?;
    if entries
        .get(built_key(table).as_str())
        .map_err(map_err)?
        .is_none()
    {
        return Ok(());
    }
    let groups = unique_check_groups(table, schema);
    for (group, (idxs, _)) in groups.iter().enumerate() {
        if let Some(key) = old.and_then(|cells| composite_unique_key(schema, idxs, cells)) {
            let entry = format!("{}{rowid:020}", value_prefix(table, group, &key));
            entries.remove(entry.as_str()).map_err(map_err)?;
        }
        if let Some(key) = new.and_then(|cells| composite_unique_key(schema, idxs, cells)) {
            let entry = format!("{}{rowid:020}", value_prefix(table, group, &key));
            entries.insert(entry.as_str(), &[][..]).map_err(map_err)?;
        }
    }
    Ok(())
}

/// Drop the directory of `table`: its rows were removed or moved wholesale.
pub(super) fn forget_table_in(wtx: &SqlWrite<'_>, table: &str) -> Result<(), String> {
    let mut entries = wtx.open_table(SECONDARY_INDEX_ENTRIES)?;
    entries.remove(built_key(table).as_str()).map_err(map_err)?;
    clear_entries(&mut entries, table)
}

fn clear_entries(
    entries: &mut redb::Table<'_, &'static str, &'static [u8]>,
    table: &str,
) -> Result<(), String> {
    let low = table_prefix(table);
    let high = format!("{low}{RANGE_END}");
    let keys: Vec<String> = entries
        .range(low.as_str()..high.as_str())
        .map_err(map_err)?
        .map(|item| {
            item.map(|(key, _)| key.value().to_string())
                .map_err(map_err)
        })
        .collect::<Result<_, _>>()?;
    for key in keys {
        entries.remove(key.as_str()).map_err(map_err)?;
    }
    Ok(())
}

/// Make the directory of `table` current for `schema`, rebuilding it from the
/// stored rows when it was built for another schema or never built. The rebuild
/// streams the rows and refuses the first duplicate it meets, the same answer the
/// whole-table check gives.
fn ensure_built_in(wtx: &SqlWrite<'_>, table: &str, schema: &TableSchema) -> Result<(), String> {
    let digest = schema.schema_digest()?;
    let mut entries = wtx.open_table(SECONDARY_INDEX_ENTRIES)?;
    let built = entries
        .get(built_key(table).as_str())
        .map_err(map_err)?
        .map(|value| value.value() == digest.as_bytes());
    if built == Some(true) {
        return Ok(());
    }
    clear_entries(&mut entries, table)?;
    let groups = unique_check_groups(table, schema);
    let width = schema.columns().len();
    let rows = wtx.open_table(ROWS)?;
    for item in rows
        .range((table, 0u64)..=(table, u64::MAX))
        .map_err(map_err)?
    {
        let (key, value) = item.map_err(map_err)?;
        let rowid = key.value().1;
        let mut cells: Vec<Cell> = decode_stored(value.value(), "row")?;
        if cells.len() < width {
            cells.resize(width, Cell::Null);
        }
        for (group, (idxs, label)) in groups.iter().enumerate() {
            let Some(unique) = composite_unique_key(schema, idxs, &cells) else {
                continue;
            };
            let prefix = value_prefix(table, group, &unique);
            let high = format!("{prefix}{RANGE_END}");
            if entries
                .range(prefix.as_str()..high.as_str())
                .map_err(map_err)?
                .next()
                .is_some()
            {
                return Err(unique_violation(label));
            }
            let entry = format!("{prefix}{rowid:020}");
            entries.insert(entry.as_str(), &[][..]).map_err(map_err)?;
        }
    }
    entries
        .insert(built_key(table).as_str(), digest.as_bytes())
        .map_err(map_err)?;
    Ok(())
}

/// Refuse when a row this statement wrote shares a non-NULL PRIMARY KEY or
/// UNIQUE key with any other stored row. Called after the statement's rows and
/// directory entries are staged, so the answer is about the statement's end
/// state, as the whole-table check was: two rows that swap keys pass, and NULL
/// keys are exempt. Each key costs one range probe of the directory.
pub(super) fn check_rows_in<'a>(
    wtx: &SqlWrite<'_>,
    table: &str,
    schema: &TableSchema,
    written: impl IntoIterator<Item = (u64, &'a [Cell])>,
) -> Result<(), String> {
    let groups = unique_check_groups(table, schema);
    if groups.is_empty() {
        return Ok(());
    }
    ensure_built_in(wtx, table, schema)?;
    let width = schema.columns().len();
    let entries = wtx.open_table(SECONDARY_INDEX_ENTRIES)?;
    let rows = wtx.open_table(ROWS)?;
    for (rowid, cells) in written {
        for (group, (idxs, label)) in groups.iter().enumerate() {
            let Some(unique) = composite_unique_key(schema, idxs, cells) else {
                continue;
            };
            let prefix = value_prefix(table, group, &unique);
            let high = format!("{prefix}{RANGE_END}");
            for item in entries
                .range(prefix.as_str()..high.as_str())
                .map_err(map_err)?
            {
                let (entry, _) = item.map_err(map_err)?;
                let Some(other) = entry_rowid(entry.value()) else {
                    continue;
                };
                if other == rowid {
                    continue;
                }
                let Some(stored) = rows.get((table, other)).map_err(map_err)? else {
                    continue;
                };
                let mut other_cells: Vec<Cell> = decode_stored(stored.value(), "row")?;
                if other_cells.len() < width {
                    other_cells.resize(width, Cell::Null);
                }
                if composite_unique_key(schema, idxs, &other_cells).as_deref()
                    == Some(unique.as_str())
                {
                    return Err(unique_violation(label));
                }
            }
        }
    }
    Ok(())
}

/// The rows of `table` that `selector` can match, as `(rowid, cells)` in row order: the
/// target set of an UPDATE or DELETE. A selector that fixes a single-column PRIMARY KEY or
/// UNIQUE key reads only the rows the directory names for it; any other selector reads the
/// table. Both ways each row is decided by `selector` on its stored cells.
pub(super) fn matching_rows_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    schema: &TableSchema,
    selector: &RowPredicate,
) -> Result<Vec<(u64, Vec<Cell>)>, String> {
    let named = rows_named_by_key_in(wtx, table, schema, selector)?;
    let rows = wtx.open_table(ROWS)?;
    let width = schema.columns().len();
    let (mut scanned_rows, mut scanned_bytes) = (0usize, 0usize);
    let mut hits = Vec::new();
    let mut consider = |rowid: u64, stored: &[u8]| -> Result<(), String> {
        account_collection(&mut scanned_rows, &mut scanned_bytes, stored.len())?;
        let mut cells: Vec<Cell> = decode_stored(stored, "row")?;
        if cells.len() < width {
            cells.resize(width, Cell::Null);
        }
        if selector.eval(&row_map(schema, &cells)) {
            hits.push((rowid, cells));
        }
        Ok(())
    };
    if let Some(rowids) = named {
        for rowid in rowids {
            if let Some(stored) = rows.get((table, rowid)).map_err(map_err)? {
                consider(rowid, stored.value())?;
            }
        }
    } else {
        for item in rows
            .range((table, 0u64)..=(table, u64::MAX))
            .map_err(map_err)?
        {
            let (key, stored) = item.map_err(map_err)?;
            consider(key.value().1, stored.value())?;
        }
    }
    Ok(hits)
}

/// The row ids the directory names for a key `selector` fixes, or `None` when it fixes no
/// single-column key or the directory is not current for `schema`.
fn rows_named_by_key_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    schema: &TableSchema,
    selector: &RowPredicate,
) -> Result<Option<BTreeSet<u64>>, String> {
    let fixed = unique_check_groups(table, schema)
        .iter()
        .enumerate()
        .find_map(|(group, (idxs, _))| match idxs.as_slice() {
            [only] => fixed_keys(selector, &schema.columns()[*only]).map(|keys| (group, keys)),
            _ => None,
        });
    let Some((group, keys)) = fixed else {
        return Ok(None);
    };
    let entries = wtx.open_table(SECONDARY_INDEX_ENTRIES)?;
    let digest = schema.schema_digest()?;
    let current = entries
        .get(built_key(table).as_str())
        .map_err(map_err)?
        .is_some_and(|value| value.value() == digest.as_bytes());
    if !current {
        return Ok(None);
    }
    let mut rowids = BTreeSet::new();
    for key in keys {
        let prefix = value_prefix(table, group, &key);
        let high = format!("{prefix}{RANGE_END}");
        for item in entries
            .range(prefix.as_str()..high.as_str())
            .map_err(map_err)?
        {
            let (entry, _) = item.map_err(map_err)?;
            rowids.extend(entry_rowid(entry.value()));
        }
    }
    Ok(Some(rowids))
}

/// The directory keys of every value `selector` lets `column` hold, or `None` when it leaves
/// the column open or compares it with a value whose match is wider than one stored key.
fn fixed_keys(selector: &RowPredicate, column: &Column) -> Option<Vec<String>> {
    match selector {
        RowPredicate::And(parts) => parts.iter().find_map(|part| fixed_keys(part, column)),
        RowPredicate::Cmp {
            col,
            op: CmpOp::Eq,
            value,
        } if *col == column.name => Some(vec![exact_key(value, column.ty)?]),
        RowPredicate::In { col, values } if *col == column.name => values
            .iter()
            .map(|value| exact_key(value, column.ty))
            .collect(),
        _ => None,
    }
}

/// The directory key of the one stored value equal to `value` in a column of type `ty`.
/// `None` for the pairs a predicate compares by converting: a number as text, a number
/// outside the integers a double holds exactly, or any type with several stored forms.
fn exact_key(value: &Value, ty: ColumnType) -> Option<String> {
    const EXACT_IN_DOUBLE: u64 = 1 << 53;
    let part = match (ty, value) {
        (ColumnType::Int | ColumnType::BigInt, Value::Number(number)) => number
            .as_i64()
            .filter(|integer| integer.unsigned_abs() < EXACT_IN_DOUBLE)?
            .to_string(),
        (ColumnType::Text, Value::String(_)) => value.to_string(),
        _ => return None,
    };
    serde_json::to_string(&[part]).ok()
}
