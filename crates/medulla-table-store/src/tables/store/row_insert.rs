//! The shared native row-insertion pipeline for SQL literal inserts and typed
//! source cells.

use super::*;

/// The table a row insertion writes.
pub(super) struct InsertTarget<'a> {
    pub tenant_scope: &'a str,
    pub table: &'a str,
    pub schema: TableSchema,
}

/// The one native row-insertion pipeline. Inputs are already bounded and their
/// builder returns schema-aligned cells; allocation, encoding, indexes and all
/// post-write constraints are shared by SQL literals and typed source cells.
pub(super) fn insert_rows_in<T, F, E>(
    wtx: &SqlWrite<'_>,
    target: InsertTarget<'_>,
    rows: &[T],
    mut build: F,
    mut encode: E,
) -> Result<Vec<Vec<Cell>>, String>
where
    F: FnMut(&TableSchema, &T, &RowAlloc) -> Result<Vec<Cell>, String>,
    E: FnMut(&Vec<Cell>) -> Result<Vec<u8>, String>,
{
    let InsertTarget {
        tenant_scope,
        table,
        schema,
    } = target;
    // Allocate the rowid block and every SERIAL column's sequence values up front
    // so the ids are stable and contiguous.
    let allocs = alloc_rows(wtx, tenant_scope, table, &schema, rows.len() as u64)?;
    let first_rowid = allocs.first().map(|a| a.rowid).unwrap_or(0);

    // Build each row's typed cells BEFORE writing so a coercion/constraint error never
    // leaves a half-applied INSERT (the txn is dropped on Err).
    let mut inserted: Vec<Vec<Cell>> = Vec::with_capacity(rows.len());
    let mut encoded: Vec<(u64, Vec<u8>)> = Vec::with_capacity(rows.len());
    for (row, alloc) in rows.iter().zip(allocs.iter()) {
        let rowid = alloc.rowid;
        let cells = build(&schema, row, alloc)?;
        let blob = encode(&cells)?;
        if blob.len() > MAX_SQL_STORED_VALUE_BYTES {
            return Err("encoded SQL row exceeds storage value limit".to_string());
        }
        encoded.push((rowid, blob));
        inserted.push(cells);
    }

    {
        let mut rows_t = wtx.open_table(ROWS)?;
        for (rowid, blob) in &encoded {
            rows_t
                .insert((table, *rowid), blob.as_slice())
                .map_err(map_err)?;
        }
    }
    let indexes = TableIndexes::read_in(wtx, tenant_scope, table)?;
    for (offset, cells) in inserted.iter().enumerate() {
        maintain_indexed_row_in(
            wtx,
            &indexes,
            table,
            &schema,
            first_rowid + offset as u64,
            None,
            Some(cells),
        )?;
    }
    // Uniqueness over the post-insert state: one key-directory probe per key written.
    unique_keys::check_rows_in(
        wtx,
        table,
        &schema,
        inserted
            .iter()
            .enumerate()
            .map(|(offset, cells)| (first_rowid + offset as u64, cells.as_slice())),
    )?;
    // CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001 — table-level CHECK + outgoing FOREIGN KEY per inserted row.
    for cells in &inserted {
        validate_row_constraints_in(wtx, &schema, cells)?;
    }
    Ok(inserted)
}

/// The keys of a table whose values an `INSERT` gives itself. A second write of the same rows
/// meets such a key; a value the engine allocates is new each time (MEDULLA-IDENTITY-R760.29).
pub(super) struct GivenKeys {
    keys: Vec<Vec<usize>>,
}

impl GivenKeys {
    pub(super) fn read_in(
        wtx: &SqlWrite<'_>,
        tenant_scope: &str,
        schema: &TableSchema,
        targets: &[usize],
    ) -> Result<Self, String> {
        let table = schema.name.as_str();
        let constraints = medulla_table_constraints::unique::unique_check_groups(table, schema)
            .into_iter()
            .map(|(columns, _)| columns);
        let indexes = TableIndexes::read_in(wtx, tenant_scope, table)?.secondary;
        let unique = indexes
            .iter()
            .filter(|index| index.unique && index.predicate.is_none())
            .filter_map(|index| {
                let columns = index.columns.iter();
                columns.map(|c| schema.column_index(&c.name)).collect()
            });
        let given = |column: &usize| targets.contains(column) || !schema.columns()[*column].serial;
        Ok(Self {
            keys: constraints
                .chain(unique)
                .filter(|columns: &Vec<usize>| columns.iter().all(given))
                .collect(),
        })
    }

    /// Note a write that holds a row without such a key.
    pub(super) fn note_doubles(&self, rows: &[Vec<Cell>]) {
        let keyed = |row: &Vec<Cell>| {
            let given = |column: &usize| !matches!(row[*column], Cell::Null);
            self.keys.iter().any(|key| key.iter().all(given))
        };
        if !rows.iter().all(keyed) {
            medulla_semantic_index::unreadable::note_doubles(authority::SQL_STEP);
        }
    }
}
