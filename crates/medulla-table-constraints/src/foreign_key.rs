//! Foreign-key validation on the write path: the referenced target of a new
//! `FOREIGN KEY`, the outbound references of one row, and the existing children a
//! newly added constraint must already satisfy.

use medulla_table_catalog::entries::get_schema_in;
use medulla_table_catalog::layout::account_collection;
use medulla_table_catalog::layout::decode_stored;
use medulla_table_catalog::layout::map_err;
use medulla_table_catalog::layout::SqlWrite;
use medulla_table_catalog::layout::ROWS;
use medulla_tables::schema::Cell;
use medulla_tables::schema::RefAction;
use medulla_tables::schema::TableConstraint;
use medulla_tables::schema::TableSchema;
use redb::ReadableTable;

use crate::checks::typed_cells_equal;
use crate::unique::schema_has_unique_over;

/// CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 — validate ONE `FOREIGN KEY` constraint's cross-table
/// requirements: the referenced table exists (a self-reference resolves against
/// `schema` itself, since the table being created is not yet in the catalog), its
/// `ref_columns` exist, each local/referenced column pair's TYPE matches, and the
/// referenced column set is backed by a PK/UNIQUE constraint. Fails closed with a
/// precise error — a `REFERENCES` naming a table/column that does not exist is
/// otherwise the "silently ignored, which is worse" bug this track exists to fix.
pub fn validate_fk_target_in(
    wtx: &SqlWrite<'_>,
    schema: &TableSchema,
    columns: &[String],
    ref_table: &str,
    ref_columns: &[String],
    on_delete: RefAction,
    on_update: RefAction,
) -> Result<(), String> {
    let ref_schema = if ref_table == schema.name {
        schema.clone()
    } else {
        get_schema_in(wtx, ref_table)?.ok_or_else(|| {
            format!(
                "FOREIGN KEY on table `{}`: referenced table `{ref_table}` does not exist",
                schema.name
            )
        })?
    };
    for (local_col, ref_col) in columns.iter().zip(ref_columns) {
        let local = schema.column(local_col).ok_or_else(|| {
            format!(
                "FOREIGN KEY on table `{}`: column `{local_col}` does not exist",
                schema.name
            )
        })?;
        let referenced = ref_schema.column(ref_col).ok_or_else(|| {
            format!(
                "FOREIGN KEY on table `{}`: referenced column `{ref_table}.{ref_col}` does not exist",
                schema.name
            )
        })?;
        if local.ty != referenced.ty {
            return Err(format!(
                "FOREIGN KEY on table `{}`: column `{local_col}` type does not match referenced column `{ref_table}.{ref_col}`",
                schema.name
            ));
        }
        if (matches!(on_delete, RefAction::SetNull) || matches!(on_update, RefAction::SetNull))
            && !local.nullable
        {
            return Err(format!(
                "FOREIGN KEY on table `{}`: SET NULL requires nullable column `{local_col}`",
                schema.name
            ));
        }
    }
    if !schema_has_unique_over(&ref_schema, ref_columns) {
        return Err(format!(
            "FOREIGN KEY on table `{}`: referenced column(s) ({}) on `{ref_table}` are not covered by a PRIMARY KEY or UNIQUE constraint",
            schema.name,
            ref_columns.join(", ")
        ));
    }
    Ok(())
}

/// Does a row with the given `columns`' values equal to `key` already exist in
/// `table` (CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001)? Reads through `wtx` (staged-write-aware).
pub fn row_exists_with_key_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    schema: &TableSchema,
    columns: &[String],
    key: &[Cell],
) -> Result<bool, String> {
    let idxs: Vec<usize> = columns
        .iter()
        .map(|c| {
            schema
                .column_index(c)
                .expect("FK column existence validated at DDL time")
        })
        .collect();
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
        if idxs.iter().zip(key).all(|(&i, k)| {
            cells
                .get(i)
                .is_some_and(|cell| typed_cells_equal(cell, k, schema.columns()[i].ty))
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 — verify every OUTGOING `FOREIGN KEY` on `schema` for ONE
/// row's cells. MATCH SIMPLE semantics (Postgres's default): a FK with ANY NULL
/// participating column is exempt. Reads the referenced table through `wtx`, so a
/// parent inserted earlier in the SAME transaction already satisfies a child
/// inserted later in it.
pub(crate) fn validate_fk_out_for_row_in(
    wtx: &SqlWrite<'_>,
    schema: &TableSchema,
    cells: &[Cell],
    skip_deferred: bool,
) -> Result<(), String> {
    for c in schema.constraints() {
        if skip_deferred && c.is_deferred_foreign_key() {
            continue;
        }
        let TableConstraint::ForeignKey {
            columns,
            ref_table,
            ref_columns,
            ..
        } = c
        else {
            continue;
        };
        let mut key: Vec<Cell> = Vec::with_capacity(columns.len());
        let mut any_null = false;
        for col in columns {
            let idx = schema
                .column_index(col)
                .expect("FK column existence validated at DDL time");
            let cell = cells.get(idx).cloned().unwrap_or(Cell::Null);
            if matches!(cell, Cell::Null) {
                any_null = true;
            }
            key.push(cell);
        }
        if any_null {
            continue;
        }
        let ref_schema = if ref_table == &schema.name {
            schema.clone()
        } else {
            get_schema_in(wtx, ref_table)?.ok_or_else(|| {
                format!(
                    "FOREIGN KEY on table `{}`: referenced table `{ref_table}` does not exist",
                    schema.name
                )
            })?
        };
        if !row_exists_with_key_in(wtx, ref_table, &ref_schema, ref_columns, &key)? {
            let name = TableSchema::constraint_display_name(&schema.name, c);
            return Err(format!(
                "FOREIGN_KEY_VIOLATION: insert or update on table `{}` violates foreign key constraint `{name}`",
                schema.name
            ));
        }
    }
    Ok(())
}

/// Every EXISTING row of `table` must already satisfy the outgoing FOREIGN KEY
/// `constraint` (CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001, `ADD CONSTRAINT`) — mirrors Postgres's
/// refusal to add a FK the current data already violates.
pub fn validate_existing_fk_children_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    schema: &TableSchema,
    constraint: &TableConstraint,
) -> Result<(), String> {
    let width = schema.columns().len();
    let rows_t = wtx.open_table(ROWS)?;
    let mut scanned_rows = 0usize;
    let mut scanned_bytes = 0usize;
    let rows: Vec<Vec<Cell>> = rows_t
        .range((table, 0u64)..=(table, u64::MAX))
        .map_err(map_err)?
        .map(|r| {
            let (_, v) = r.map_err(map_err)?;
            account_collection(&mut scanned_rows, &mut scanned_bytes, v.value().len())?;
            let mut cells: Vec<Cell> = decode_stored(v.value(), "row")?;
            if cells.len() < width {
                cells.resize(width, Cell::Null);
            }
            Ok::<_, String>(cells)
        })
        .collect::<Result<_, _>>()?;
    drop(rows_t);
    let scoped = schema.clone().with_constraints(vec![constraint.clone()]);
    for cells in &rows {
        validate_fk_out_for_row_in(wtx, &scoped, cells, false)?;
    }
    Ok(())
}
