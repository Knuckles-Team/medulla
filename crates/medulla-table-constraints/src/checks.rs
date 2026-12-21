//! Row constraint checks on the write path: `NOT NULL`, column and table `CHECK`
//! expressions, the primary-key nullability rule, and the typed row map the checks
//! evaluate over.

use medulla_table_catalog::layout::account_collection;
use medulla_table_catalog::layout::decode_stored;
use medulla_table_catalog::layout::map_err;
use medulla_table_catalog::layout::SqlWrite;
use medulla_table_catalog::layout::ROWS;
use medulla_tables::schema::Cell;
use medulla_tables::schema::ColumnType;
use medulla_tables::schema::TableConstraint;
use medulla_tables::schema::TableSchema;
use redb::ReadableTable;
use serde_json::Value;

use crate::foreign_key::validate_fk_out_for_row_in;

/// CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 — a table-level `PRIMARY KEY (a, b, …)`
/// (and every column-level primary-key flag) implies NOT NULL on every participating
/// column (mirrors Postgres), regardless of how the input `ColumnDef` declared nullability.
pub fn force_pk_not_null(schema: &mut TableSchema) {
    let pk_cols: Vec<String> = schema
        .constraints()
        .iter()
        .filter_map(|c| match c {
            TableConstraint::PrimaryKey { columns, .. } => Some(columns.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    if pk_cols.is_empty() {
        // A caller may construct a schema directly with a column-level PRIMARY
        // KEY flag. Keep that path equivalent to SQL DDL: PK members are always
        // NOT NULL even when the input Column accidentally marked them nullable.
        for col in schema.columns_mut() {
            if col.primary_key {
                col.nullable = false;
            }
        }
        return;
    }
    for col in schema.columns_mut() {
        if col.primary_key || pk_cols.iter().any(|c| c == &col.name) {
            col.nullable = false;
        }
    }
}

/// Evaluate every `Check` constraint in `checks` against one row map (CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001),
/// returning a precise error naming the first violated constraint.
fn eval_table_checks(
    table: &str,
    checks: &[&TableConstraint],
    row: &serde_json::Map<String, Value>,
) -> Result<(), String> {
    for c in checks {
        if let TableConstraint::Check { expr, .. } = c {
            if !expr.holds(row) {
                let name = TableSchema::constraint_display_name(table, c);
                return Err(format!(
                    "CHECK_VIOLATION: new row for table `{table}` violates check constraint `{name}`"
                ));
            }
        }
    }
    Ok(())
}

/// Compare two persisted cells through their declared schema type. UUID and
/// NUMERIC deliberately have legacy Cell representations from before NE-002;
/// comparing the raw enum would make an old row fail a new FK/UNIQUE lookup even
/// though the logical value is identical.
pub fn typed_cells_equal(left: &Cell, right: &Cell, ty: ColumnType) -> bool {
    left.to_typed_json(ty) == right.to_typed_json(ty)
}

/// The combined per-row write-path check (CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001): table-level CHECK
/// constraints, then outgoing FOREIGN KEY constraints. Called for every row an
/// INSERT/ON CONFLICT DO UPDATE/UPDATE stages, right after its cells are built.
pub fn validate_row_constraints_in(
    wtx: &SqlWrite<'_>,
    schema: &TableSchema,
    cells: &[Cell],
) -> Result<(), String> {
    validate_column_checks_in(schema, cells)?;
    let checks: Vec<&TableConstraint> = schema
        .constraints()
        .iter()
        .filter(|c| matches!(c, TableConstraint::Check { .. }))
        .collect();
    if !checks.is_empty() {
        eval_table_checks(&schema.name, &checks, &row_map(schema, cells))?;
    }
    validate_fk_out_for_row_in(wtx, schema, cells, true)
}

/// The per-row check of an internal copy (the served-read projection): the same
/// column-level and table-level checks, without the outgoing FOREIGN KEY
/// verification. The copy's rows were validated by the tenant store that owns
/// the constraint, and the projection may hold a child whose parent is not part
/// of the copy at all — copied in name order after it, or not visible to the
/// caller — so a read-only copy enforces no foreign key.
/// (MEDULLA-ENGINE-PARITY-R008.2)
pub fn validate_row_constraints_copy_in(
    schema: &TableSchema,
    cells: &[Cell],
) -> Result<(), String> {
    validate_column_checks_in(schema, cells)?;
    let checks: Vec<&TableConstraint> = schema
        .constraints()
        .iter()
        .filter(|c| matches!(c, TableConstraint::Check { .. }))
        .collect();
    if !checks.is_empty() {
        eval_table_checks(&schema.name, &checks, &row_map(schema, cells))?;
    }
    Ok(())
}

/// Check every column-level `CHECK` constraint against one row.
pub fn validate_column_checks_in(schema: &TableSchema, cells: &[Cell]) -> Result<(), String> {
    for (ci, column) in schema.columns().iter().enumerate() {
        if let Some(check) = &column.check {
            let value = cells
                .get(ci)
                .cloned()
                .unwrap_or(Cell::Null)
                .to_typed_json(column.ty);
            if !check.holds(&value) {
                return Err(format!(
                    "CHECK_VIOLATION: new row violates CHECK constraint on column `{}`",
                    column.name
                ));
            }
        }
    }
    Ok(())
}

/// Existing rows must not already violate a NEWLY added NOT NULL requirement (CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001,
/// `ADD CONSTRAINT` adding a PK that forces NOT NULL on a previously-nullable
/// column) — mirrors Postgres's refusal to add such a constraint over violating data.
pub fn validate_not_null_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    schema: &TableSchema,
) -> Result<(), String> {
    let not_null_cols: Vec<usize> = schema
        .columns()
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.nullable)
        .map(|(i, _)| i)
        .collect();
    if not_null_cols.is_empty() {
        return Ok(());
    }
    let width = schema.columns().len();
    let rows_t = wtx.open_table(ROWS)?;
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
        for &ci in &not_null_cols {
            if matches!(cells[ci], Cell::Null) {
                return Err(format!(
                    "column `{}` of table `{table}` has existing NULL values; cannot add a NOT NULL/PRIMARY KEY constraint",
                    schema.columns()[ci].name
                ));
            }
        }
    }
    Ok(())
}

/// Every EXISTING row of `table` must already satisfy every `Check` constraint in
/// `checks` (CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001, `ADD CONSTRAINT`) — mirrors Postgres's refusal
/// to add a CHECK the current data already violates.
pub fn validate_table_checks_over_existing_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    schema: &TableSchema,
    checks: &[&TableConstraint],
) -> Result<(), String> {
    if checks.is_empty() {
        return Ok(());
    }
    let width = schema.columns().len();
    let rows_t = wtx.open_table(ROWS)?;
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
        eval_table_checks(table, checks, &row_map(schema, &cells))?;
    }
    Ok(())
}

/// Build a `col -> json` row map for predicate evaluation (CONCEPT:MEDULLA-KG.query.compound-predicate-decode): one
/// entry per schema column, the cell decoded to its JSON value. A column the
/// predicate references that is NOT in the schema is simply absent (reads as NULL).
pub fn row_map(schema: &TableSchema, cells: &[Cell]) -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::with_capacity(schema.columns().len());
    for (ci, col) in schema.columns().iter().enumerate() {
        let cell = cells.get(ci).cloned().unwrap_or(Cell::Null);
        map.insert(col.name.clone(), cell.to_typed_json(col.ty));
    }
    map
}
