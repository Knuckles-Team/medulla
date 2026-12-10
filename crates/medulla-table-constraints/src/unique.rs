//! `PRIMARY KEY` and `UNIQUE` enforcement: the unique column groups of a schema, the
//! typed key of a row under each group, and the scan that refuses a duplicate.

use redb::ReadableTable;
use std::collections::HashSet;

use medulla_table_catalog::layout::account_collection;
use medulla_table_catalog::layout::decode_stored;
use medulla_table_catalog::layout::map_err;
use medulla_table_catalog::layout::SqlWrite;
use medulla_table_catalog::layout::ROWS;
use medulla_tables::schema::Cell;
use medulla_tables::schema::Column;
use medulla_tables::schema::ColumnType;
use medulla_tables::schema::TableConstraint;
use medulla_tables::schema::TableSchema;

/// Is `cols` covered by exactly one PRIMARY KEY or UNIQUE constraint (column-level
/// flag for a single column, or a table-level constraint over the SAME column set) on
/// `schema`? Postgres requires a FK's REFERENCES side to be backed by a unique
/// constraint — otherwise "the referenced row" is ambiguous under a referential
/// action, so this is a fail-closed DDL-time check, not a runtime nicety.
pub(crate) fn schema_has_unique_over(schema: &TableSchema, cols: &[String]) -> bool {
    if let [only] = cols {
        if schema.column(only).is_some_and(Column::is_unique) {
            return true;
        }
    }
    let set: HashSet<&str> = cols.iter().map(|s| s.as_str()).collect();
    schema.constraints().iter().any(|c| {
        let group: Option<&[String]> = match c {
            TableConstraint::PrimaryKey { columns, .. }
            | TableConstraint::Unique { columns, .. } => Some(columns),
            _ => None,
        };
        group.is_some_and(|g| g.len() == cols.len() && g.iter().all(|x| set.contains(x.as_str())))
    })
}

/// Canonical key used by the existing uniqueness validator, factored so the
/// ON-CONFLICT lookup directory and the final integrity pass cannot drift. SQL
/// NULL is deliberately absent because UNIQUE permits multiple NULL values.
pub fn unique_cell_key(cell: &Cell, ty: ColumnType) -> Option<String> {
    let value = cell.to_typed_json(ty);
    (!value.is_null()).then(|| value.to_string())
}

/// Canonical key for a composite PK/UNIQUE tuple used by the bounded ON CONFLICT
/// directory. JSON tuple encoding keeps tenant-provided delimiters from changing
/// key boundaries; NULL in any member preserves SQL's NULL-exempt uniqueness rule.
pub fn composite_cell_key(
    cells: &[Cell],
    columns: &[usize],
    schema: &TableSchema,
) -> Option<String> {
    let parts = columns
        .iter()
        .map(|&column| unique_cell_key(&cells[column], schema.columns()[column].ty))
        .collect::<Option<Vec<_>>>()?;
    serde_json::to_string(&parts).ok()
}

/// Every uniqueness group to enforce for `table`: one per PK/UNIQUE-flagged
/// column, PLUS one per multi-column PK/UNIQUE table-level constraint
/// (CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001), each paired with the label its violation message
/// uses. Groups are checked independently — a composite key is the JOIN of its
/// columns' individual coerced-value keys. `pub` so the table store's key directory
/// (MEDULLA-ENGINE-PARITY-R011.4) enforces exactly these groups.
pub fn unique_check_groups(table: &str, schema: &TableSchema) -> Vec<(Vec<usize>, String)> {
    let mut groups: Vec<(Vec<usize>, String)> = schema
        .columns()
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_unique())
        .map(|(i, c)| (vec![i], format!("column `{}`", c.name)))
        .collect();
    for c in schema.constraints() {
        let cols = match c {
            TableConstraint::PrimaryKey { columns, .. }
            | TableConstraint::Unique { columns, .. } => columns,
            _ => continue,
        };
        let idxs: Vec<usize> = cols
            .iter()
            .map(|name| {
                schema
                    .column_index(name)
                    .expect("constraint column existence validated at DDL time")
            })
            .collect();
        let name = TableSchema::constraint_display_name(table, c);
        groups.push((idxs, format!("`{name}`")));
    }
    groups
}

/// The structural key for ONE uniqueness group on ONE row, or `None` when any
/// participating cell is NULL — which exempts the row from THAT group, mirroring
/// single-column UNIQUE's NULL exemption and Postgres's multi-column semantics. `pub` so
/// the table store's key directory (MEDULLA-ENGINE-PARITY-R011.4) keys its entries by it.
pub fn composite_unique_key(
    schema: &TableSchema,
    idxs: &[usize],
    cells: &[Cell],
) -> Option<String> {
    let mut parts: Vec<String> = Vec::with_capacity(idxs.len());
    for &ci in idxs {
        parts.push(unique_cell_key(&cells[ci], schema.columns()[ci].ty)?);
    }
    // Encode the tuple boundary structurally; concatenating with a delimiter
    // lets a tenant value containing that delimiter collide with a different
    // composite key.
    Some(serde_json::to_string(&parts).expect("Vec<String> is serializable"))
}

/// The refusal every uniqueness check returns for a duplicate key in `label`.
pub fn unique_violation(label: &str) -> String {
    format!("UNIQUE_VIOLATION: duplicate key value violates unique constraint on {label}")
}

/// Check ONE decoded row against every uniqueness group, recording the keys it
/// occupies in `seen`.
fn check_row_uniqueness(
    schema: &TableSchema,
    groups: &[(Vec<usize>, String)],
    seen: &mut [HashSet<String>],
    cells: &[Cell],
) -> Result<(), String> {
    for (slot, (idxs, label)) in groups.iter().enumerate() {
        let Some(key) = composite_unique_key(schema, idxs, cells) else {
            continue;
        };
        if !seen[slot].insert(key) {
            return Err(unique_violation(label));
        }
    }
    Ok(())
}

/// Enforce PK/UNIQUE uniqueness over the table's CURRENT state (reads staged writes
/// through `wtx`) by reading every row. Used when DDL adds a key to existing rows;
/// row writes check only the keys they wrote (the table store's key directory). A
/// duplicate returns `Err` and the whole transaction rolls back. NULLs are exempt (SQL
/// allows multiple NULLs in a UNIQUE column; a PK column is NOT NULL and so never NULL
/// here).
pub fn validate_uniqueness_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    schema: &TableSchema,
) -> Result<(), String> {
    let groups = unique_check_groups(table, schema);
    if groups.is_empty() {
        return Ok(());
    }
    let width = schema.columns().len();
    let rows_t = wtx.open_table(ROWS)?;
    let mut seen: Vec<HashSet<String>> = vec![HashSet::new(); groups.len()];
    let mut scanned_rows = 0usize;
    let mut scanned_bytes = 0usize;
    for r in rows_t
        .range((table, 0u64)..=(table, u64::MAX))
        .map_err(map_err)?
    {
        let (_, v) = r.map_err(map_err)?;
        account_collection(&mut scanned_rows, &mut scanned_bytes, v.value().len())?;
        let mut cells: Vec<Cell> = decode_stored(v.value(), "row")?;
        if cells.len() < width {
            cells.resize(width, Cell::Null);
        }
        check_row_uniqueness(schema, &groups, &mut seen, &cells)?;
    }
    Ok(())
}
