//! Materialized-view builders that read the store (MEDULLA-INCREMENTAL-VIEWS-R009.5,
//! R013.3): the initial rows of an incremental view and the join-probe index check. The
//! view spec, the transaction builders and the delta arithmetic live in
//! `medulla_table_catalog::matview` and `medulla_table_catalog::matview_incremental`.

use medulla_table_catalog::matview::{
    create_matview_txn, fit_to_schema, incremental_result_schema, pk_columns, MatViewSpec,
};
use medulla_table_catalog::matview_incremental::{IncrementalViewProgram, Row, ViewOutput};
use medulla_table_catalog::TableTxn;
use medulla_tables::schema::{Column, TableSchema};
use serde_json::Value;

use super::store::TableStore;

/// The visible columns of an incremental view under the names its program stores them by. The
/// defining read names an unaliased expression its own way (`count(Int64(1))`, `min(t.amount)`);
/// the delta arithmetic keys the stored row by the program's output names, so the result table
/// carries those, position for position.
fn named_by_program(visible: &TableSchema, program: &IncrementalViewProgram) -> TableSchema {
    let names: Vec<&String> = match &program.output {
        ViewOutput::Rows(columns) | ViewOutput::Distinct(columns) => {
            columns.iter().map(|(name, _)| name).collect()
        }
        ViewOutput::Groups { keys, aggs } => keys
            .iter()
            .map(|(name, _)| name)
            .chain(aggs.iter().map(|(name, _)| name))
            .collect(),
    };
    if names.len() != visible.columns().len() {
        return visible.clone();
    }
    let columns = visible
        .columns()
        .iter()
        .zip(names)
        .map(|(column, name)| {
            Column::new(name.clone(), column.ty, column.nullable, column.primary_key)
        })
        .collect();
    TableSchema::new(visible.name.clone(), columns)
}

/// `CREATE MATERIALIZED VIEW` of an incremental view: the result table with its hidden columns,
/// the initial rows and the spec that carries `program`, in one transaction. The initial rows
/// are the source rows folded through the same delta arithmetic as a commit (R009.5): the
/// defining `SELECT` is not run for them.
pub fn create_incremental_matview_txn(
    store: &TableStore,
    mut spec: MatViewSpec,
    visible: &TableSchema,
    program: IncrementalViewProgram,
) -> Result<TableTxn, String> {
    let source = store
        .get_schema(&program.table)?
        .ok_or_else(|| format!("table `{}` does not exist", program.table))?;
    let source_rows = |table: &str, schema: &TableSchema| -> Result<Vec<(String, Row)>, String> {
        let pk = pk_columns(schema);
        let mut rows = Vec::new();
        for cells in store.scan(table)? {
            let mut row = Row::new();
            for (index, column) in schema.columns().iter().enumerate() {
                let cell = cells
                    .get(index)
                    .cloned()
                    .unwrap_or(medulla_tables::schema::Cell::Null);
                row.insert(column.name.clone(), cell.to_typed_json(column.ty));
            }
            rows.push((
                medulla_table_catalog::matview_incremental::row_key_text(&pk, &row),
                row,
            ));
        }
        Ok(rows)
    };
    let rows = source_rows(&program.table, &source)?;
    let initial = match &program.join {
        None => program.initial_rows(&rows)?,
        Some(join) => {
            let right = store
                .get_schema(&join.right)?
                .ok_or_else(|| format!("table `{}` does not exist", join.right))?;
            program.initial_join_rows(&rows, &source_rows(&join.right, &right)?)?
        }
    };
    let schema = incremental_result_schema(&named_by_program(visible, &program), &program);
    let col_order: Vec<String> = schema.columns().iter().map(|c| c.name.clone()).collect();
    let values = initial
        .into_iter()
        .map(|row| {
            let row = fit_to_schema(row, &schema);
            col_order
                .iter()
                .map(|name| row.get(name).cloned().unwrap_or(Value::Null))
                .collect()
        })
        .collect();
    spec.program = Some(program);
    Ok(create_matview_txn(spec, schema, col_order, values))
}

/// Whether `column` of `table` can serve a join probe: it is the whole primary key, or the
/// first column of a full (not partial) secondary index with no key expression
/// (MEDULLA-INCREMENTAL-VIEWS-R013.3).
pub fn join_key_indexed(store: &TableStore, table: &str, column: &str) -> bool {
    if let Ok(Some(schema)) = store.get_schema(table) {
        if pk_columns(&schema) == [column.to_string()] {
            return true;
        }
    }
    store
        .list_secondary_indexes(Some(table))
        .unwrap_or_default()
        .iter()
        .any(|spec| {
            spec.predicate.is_none()
                && spec
                    .columns
                    .first()
                    .is_some_and(|first| first.name == column && first.expr.is_none())
        })
}
