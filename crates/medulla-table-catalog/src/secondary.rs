//! The scalar secondary-index directory: owner-scoped index definitions, their
//! schema-bound entries, index builds and drops, and the equality, range and order
//! lookups that reduce a scan to candidate rows.

use redb::ReadableTable;
use std::collections::HashSet;

use medulla_tables::index::catalog_key as secondary_catalog_key;
use medulla_tables::index::entry_key as secondary_entry_key;
use medulla_tables::index::entry_prefix as secondary_entry_prefix;
use medulla_tables::index::entry_range as secondary_entry_range;
use medulla_tables::index::rowid_from_entry_key;
use medulla_tables::index::validate_spec as validate_secondary_spec;
use medulla_tables::index::SecondaryIndexLookup;
use medulla_tables::index::SecondaryIndexOrder;
use medulla_tables::index::SecondaryIndexSpec;
use medulla_tables::index::MAX_SECONDARY_INDEXES_PER_TABLE;
use medulla_tables::index::MAX_SECONDARY_INDEX_BUILD_ROWS;
use medulla_tables::index::MAX_SECONDARY_INDEX_CANDIDATES;
use medulla_tables::schema::Cell;

use crate::entries::get_schema_in;
use crate::entries::get_schema_read;
use crate::layout::account_collection;
use crate::layout::decode_stored;
use crate::layout::map_err;
use crate::layout::SqlRead;
use crate::layout::SqlWrite;
use crate::layout::ROWS;
use crate::layout::SECONDARY_INDEXES;
use crate::layout::SECONDARY_INDEX_ENTRIES;

/// List the readable secondary-index definitions of a tenant, optionally for one table, skipping malformed ones.
pub fn list_secondary_indexes_in(
    rtx: &SqlRead<'_>,
    tenant_scope: &str,
    table: Option<&str>,
) -> Result<Vec<SecondaryIndexSpec>, String> {
    let indexes = rtx.open_owner_table(SECONDARY_INDEXES)?;
    let mut out = Vec::new();
    let mut count = 0usize;
    let mut bytes = 0usize;
    for row in indexes.iter().map_err(map_err)? {
        let (key, value) = row.map_err(map_err)?;
        // A malformed optional index definition is never allowed to make the
        // authoritative table unreadable. Skip it here so callers deterministically
        // fall back to a scan; the catalog remains inspectable through redb repair
        // tooling rather than being trusted by the planner.
        let Ok(spec) = decode_stored::<SecondaryIndexSpec>(value.value(), "secondary index") else {
            continue;
        };
        if spec.tenant_scope != tenant_scope
            || table.is_some_and(|requested| requested != spec.table.as_str())
        {
            continue;
        }
        account_collection(
            &mut count,
            &mut bytes,
            key.value().len().saturating_add(value.value().len()),
        )?;
        out.push(spec);
    }
    out.sort_by(|a, b| {
        (&a.table, &a.name, &a.schema_digest).cmp(&(&b.table, &b.name, &b.schema_digest))
    });
    Ok(out)
}

/// List the secondary-index definitions of one table through a write transaction.
pub fn list_secondary_indexes_write(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
) -> Result<Vec<SecondaryIndexSpec>, String> {
    let indexes = wtx.open_table(SECONDARY_INDEXES)?;
    let mut out = Vec::new();
    for row in indexes.iter().map_err(map_err)? {
        let (_, value) = row.map_err(map_err)?;
        let Ok(spec) = decode_stored::<SecondaryIndexSpec>(value.value(), "secondary index") else {
            continue;
        };
        if spec.tenant_scope == tenant_scope && spec.table == table {
            out.push(spec);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Create a secondary index and build its entries from the stored rows; `Ok(false)` when it exists under `IF NOT EXISTS`.
pub fn create_secondary_index_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    spec: &SecondaryIndexSpec,
    if_not_exists: bool,
) -> Result<bool, String> {
    let schema = get_schema_in(wtx, &spec.table)?
        .ok_or_else(|| format!("table `{}` does not exist", spec.table))?;
    if spec.tenant_scope != tenant_scope {
        return Err(format!(
            "secondary index `{}` belongs to a different tenant scope",
            spec.name
        ));
    }
    validate_secondary_spec(spec, &schema)?;
    let key = secondary_catalog_key(spec);
    {
        let indexes = wtx.open_table(SECONDARY_INDEXES)?;
        if indexes.get(key.as_str()).map_err(map_err)?.is_some() {
            if if_not_exists {
                return Ok(false);
            }
            return Err(format!("secondary index `{}` already exists", spec.name));
        }
    }
    let existing = list_secondary_indexes_write(wtx, tenant_scope, &spec.table)?;
    if existing.len() >= MAX_SECONDARY_INDEXES_PER_TABLE {
        return Err(format!(
            "table `{}` exceeds the {} secondary-index bound",
            spec.table, MAX_SECONDARY_INDEXES_PER_TABLE
        ));
    }

    let bytes = rmp_serde::to_vec_named(spec)
        .map_err(|error| format!("encode secondary index: {error}"))?;
    let mut indexes = wtx.open_table(SECONDARY_INDEXES)?;
    indexes
        .insert(key.as_str(), bytes.as_slice())
        .map_err(map_err)?;
    drop(indexes);

    let Some(row_items) = secondary_index_build_rows_in(wtx, spec)? else {
        return Ok(true);
    };
    let mut entries = wtx.open_table(SECONDARY_INDEX_ENTRIES)?;
    let mut seen_keys = HashSet::new();
    for (rowid, cells) in row_items {
        if !spec.covers_row(&schema, &cells) {
            continue;
        }
        let entry = secondary_entry_key(spec, &schema, &cells, rowid)?;
        if spec.unique && !spec.key_has_null(&schema, &cells) {
            let value_prefix = secondary_value_prefix(&entry);
            if !seen_keys.insert(value_prefix) {
                return Err(unique_index_violation(spec));
            }
        }
        entries.insert(entry.as_str(), &[][..]).map_err(map_err)?;
    }
    Ok(true)
}

/// One `(row_id, cells)` pair per row a secondary-index build reads.
///
/// A named alias rather than the bare tuple-in-`Option`-in-`Result`: clippy's
/// `type_complexity` fires on the spelled-out form, and the name says what the
/// pair means, which the tuple did not.
type IndexBuildRows = Vec<(u64, Vec<Cell>)>;

/// Every stored row of `spec.table`, for the initial directory construction.
/// Intentionally bounded and atomic: a large table asks its owner to
/// build/partition it explicitly rather than leaving a silently partial index
/// behind. `Ok(None)` means the rows table is absent, so there is nothing to build.
fn secondary_index_build_rows_in(
    wtx: &SqlWrite<'_>,
    spec: &SecondaryIndexSpec,
) -> Result<Option<IndexBuildRows>, String> {
    let rows = wtx.open_table(ROWS)?;
    let mut row_items = Vec::new();
    let mut row_count = 0usize;
    let mut row_bytes = 0usize;
    for row in rows
        .range((spec.table.as_str(), 0u64)..=(spec.table.as_str(), u64::MAX))
        .map_err(map_err)?
    {
        let (row_key, value) = row.map_err(map_err)?;
        if row_items.len() >= MAX_SECONDARY_INDEX_BUILD_ROWS
            || account_collection(&mut row_count, &mut row_bytes, value.value().len()).is_err()
        {
            return Err(format!(
                "secondary index `{}` build exceeds {} rows",
                spec.name, MAX_SECONDARY_INDEX_BUILD_ROWS
            ));
        }
        row_items.push((
            row_key.value().1,
            decode_stored::<Vec<Cell>>(value.value(), "row")?,
        ));
    }
    Ok(Some(row_items))
}

/// Drop a secondary index and its entries; `Ok(false)` when it is absent under `IF EXISTS`.
pub fn drop_secondary_index_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    name: &str,
    if_exists: bool,
) -> Result<bool, String> {
    let key = format!("{tenant_scope}\0{table}\0{name}");
    let exists = {
        let indexes = wtx.open_table(SECONDARY_INDEXES)?;
        let found = indexes.get(key.as_str()).map_err(map_err)?;
        found.is_some()
    };
    if !exists {
        if if_exists {
            return Ok(false);
        }
        return Err(format!("secondary index `{name}` does not exist"));
    }
    {
        let mut indexes = wtx.open_table(SECONDARY_INDEXES)?;
        indexes.remove(key.as_str()).map_err(map_err)?;
    }
    let prefix = format!("{key}\0");
    let high = format!("{prefix}\u{10ffff}");
    let entry_keys = {
        let entries = wtx.open_table(SECONDARY_INDEX_ENTRIES)?;
        let mut keys = Vec::new();
        for row in entries
            .range(prefix.as_str()..high.as_str())
            .map_err(map_err)?
        {
            let (entry, _) = row.map_err(map_err)?;
            if keys.len() >= MAX_SECONDARY_INDEX_CANDIDATES {
                return Err("secondary index drop exceeds the bounded entry limit".to_string());
            }
            keys.push(entry.value().to_string());
        }
        keys
    };
    let mut entries = wtx.open_table(SECONDARY_INDEX_ENTRIES)?;
    for entry in entry_keys {
        entries.remove(entry.as_str()).map_err(map_err)?;
    }
    Ok(true)
}

/// Remove definitions and physical rows for a table whose schema or name is
/// changing.  A schema digest mismatch would already force a scan, but removing
/// the stale catalog also makes a later CREATE INDEX deterministic and bounds
/// orphan growth across repeated ALTER/DROP operations.
pub fn drop_secondary_indexes_for_table_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
) -> Result<usize, String> {
    let specs = list_secondary_indexes_write(wtx, tenant_scope, table)?;
    if specs.is_empty() {
        return Ok(0);
    }
    let keys: Vec<String> = specs.iter().map(secondary_catalog_key).collect();
    {
        let mut indexes = wtx.open_table(SECONDARY_INDEXES)?;
        for key in &keys {
            indexes.remove(key.as_str()).map_err(map_err)?;
        }
    }
    let prefixes: Vec<String> = specs.iter().map(secondary_entry_prefix).collect();
    let entry_keys = {
        let entries = wtx.open_table(SECONDARY_INDEX_ENTRIES)?;
        let mut keys = Vec::new();
        for prefix in &prefixes {
            let high = format!("{prefix}\u{10ffff}");
            for row in entries
                .range(prefix.as_str()..high.as_str())
                .map_err(map_err)?
            {
                let (entry, _) = row.map_err(map_err)?;
                if keys.len() >= MAX_SECONDARY_INDEX_CANDIDATES {
                    return Err(
                        "secondary table-index drop exceeds the bounded entry limit".to_string()
                    );
                }
                keys.push(entry.value().to_string());
            }
        }
        keys
    };
    let mut entries = wtx.open_table(SECONDARY_INDEX_ENTRIES)?;
    for entry in entry_keys {
        entries.remove(entry.as_str()).map_err(map_err)?;
    }
    Ok(specs.len())
}

/// An entry key without its trailing fixed-width row id: the part two rows with
/// equal index keys share (the trailing `\0{rowid}` separator stays in).
pub fn secondary_value_prefix(entry_key: &str) -> String {
    match entry_key.rfind('\0') {
        Some(at) => entry_key[..=at].to_string(),
        None => entry_key.to_string(),
    }
}

/// The error text of a write that duplicates a key of a unique index.
pub fn unique_index_violation(spec: &SecondaryIndexSpec) -> String {
    format!(
        "UNIQUE_VIOLATION: duplicate key value violates unique index `{}`",
        spec.name
    )
}

/// The rows a secondary-index lookup selects, or `None` when no index serves it.
pub fn secondary_index_rows_in(
    rtx: &SqlRead<'_>,
    tenant_scope: &str,
    table: &str,
    lookup: &SecondaryIndexLookup,
) -> Result<Option<Vec<Vec<Cell>>>, String> {
    let Some(schema) = get_schema_read(rtx, table)? else {
        return Err(format!("table `{table}` does not exist"));
    };
    let specs = list_secondary_indexes_in(rtx, tenant_scope, Some(table))?;
    let Some(spec) = specs.into_iter().find(|spec| {
        spec.serves_plain_lookup(lookup.column()) && validate_secondary_spec(spec, &schema).is_ok()
    }) else {
        return Ok(None);
    };
    let Some((low, high)) = secondary_entry_range(&spec, &schema, lookup)? else {
        return Ok(None);
    };
    let entries = rtx.open_owner_table(SECONDARY_INDEX_ENTRIES)?;
    let rows = rtx.open_owner_table(ROWS)?;
    let mut rowids = Vec::new();
    for item in entries
        .range(low.as_str()..high.as_str())
        .map_err(map_err)?
    {
        let (key, _) = item.map_err(map_err)?;
        let Some(rowid) = rowid_from_entry_key(key.value()) else {
            return Ok(None);
        };
        if rowids.len() >= MAX_SECONDARY_INDEX_CANDIDATES {
            return Ok(None);
        }
        rowids.push(rowid);
    }
    let width = schema.columns().len();
    let mut out = Vec::with_capacity(rowids.len());
    let mut row_count = 0usize;
    let mut row_bytes = 0usize;
    for rowid in rowids {
        let Some(value) = rows.get((table, rowid)).map_err(map_err)? else {
            // An orphaned/missing directory entry is not a reason to return a
            // partial result.  Revert to the authoritative row scan.
            return Ok(None);
        };
        if account_collection(&mut row_count, &mut row_bytes, value.value().len()).is_err() {
            return Ok(None);
        }
        let mut cells = decode_stored::<Vec<Cell>>(value.value(), "row")?;
        if cells.len() < width {
            cells.resize(width, Cell::Null);
        }
        out.push(cells);
    }
    Ok(Some(out))
}

/// The rows of a table in secondary-index order, or `None` when the index is absent.
pub fn secondary_index_ordered_rows_in(
    rtx: &SqlRead<'_>,
    tenant_scope: &str,
    table: &str,
    index_name: &str,
    order: SecondaryIndexOrder,
    offset: usize,
    limit: Option<usize>,
) -> Result<Option<Vec<Vec<Cell>>>, String> {
    let Some(schema) = get_schema_read(rtx, table)? else {
        return Err(format!("table `{table}` does not exist"));
    };
    let Some(spec) = list_secondary_indexes_in(rtx, tenant_scope, Some(table))?
        .into_iter()
        .find(|spec| spec.name == index_name)
    else {
        return Ok(None);
    };
    // A partial index omits rows; an ordered read over it would silently drop them.
    if spec.predicate.is_some() || validate_secondary_spec(&spec, &schema).is_err() {
        return Ok(None);
    }
    let Some(mut rowids) = secondary_index_candidate_rowids_in(rtx, &spec)? else {
        return Ok(None);
    };
    if matches!(order, SecondaryIndexOrder::Desc) {
        rowids.reverse();
    }
    let start = offset.min(rowids.len());
    let end = limit
        .and_then(|count| start.checked_add(count))
        .unwrap_or(rowids.len())
        .min(rowids.len());
    secondary_index_materialize_rows_in(rtx, table, schema.columns().len(), &rowids[start..end])
}

/// The candidate row ids `spec`'s entry range points at, in index order.
/// `Ok(None)` means the caller must fall back to the scan path: the entry table is
/// absent, an entry key does not parse, or the candidate bound was exceeded.
pub fn secondary_index_candidate_rowids_in(
    rtx: &SqlRead<'_>,
    spec: &SecondaryIndexSpec,
) -> Result<Option<Vec<u64>>, String> {
    let entries = rtx.open_owner_table(SECONDARY_INDEX_ENTRIES)?;
    let prefix = secondary_entry_prefix(spec);
    let high = format!("{prefix}\u{10ffff}");
    let mut rowids = Vec::new();
    for item in entries
        .range(prefix.as_str()..high.as_str())
        .map_err(map_err)?
    {
        let (key, _) = item.map_err(map_err)?;
        let Some(rowid) = rowid_from_entry_key(key.value()) else {
            return Ok(None);
        };
        if rowids.len() >= MAX_SECONDARY_INDEX_CANDIDATES {
            return Ok(None);
        }
        rowids.push(rowid);
    }
    Ok(Some(rowids))
}

/// Materialize `rowids` into full, width-padded rows. `Ok(None)` means the caller
/// must fall back to the scan path: the rows table is absent, a row id dangles, or
/// the bounded-collection budget tripped.
pub fn secondary_index_materialize_rows_in(
    rtx: &SqlRead<'_>,
    table: &str,
    width: usize,
    rowids: &[u64],
) -> Result<Option<Vec<Vec<Cell>>>, String> {
    let rows = rtx.open_owner_table(ROWS)?;
    let mut out = Vec::with_capacity(rowids.len());
    let mut row_count = 0usize;
    let mut row_bytes = 0usize;
    for rowid in rowids {
        let Some(value) = rows.get((table, *rowid)).map_err(map_err)? else {
            return Ok(None);
        };
        if account_collection(&mut row_count, &mut row_bytes, value.value().len()).is_err() {
            return Ok(None);
        }
        let mut cells = decode_stored::<Vec<Cell>>(value.value(), "row")?;
        if cells.len() < width {
            cells.resize(width, Cell::Null);
        }
        out.push(cells);
    }
    Ok(Some(out))
}

// ── table-level constraints: FK cross-table validation + write-path enforcement ───
// (CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001)
