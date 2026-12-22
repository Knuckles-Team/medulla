//! The Arrow blocks a read projection keeps (moved from
//! `medulla_table_store::tables::store::column_blocks`).

use arrow::array::{Array, Int64Array};
use arrow::record_batch::RecordBatch;
use medulla_table_store::tables::store::{CopiedRows, TableStore};
use medulla_tables::schema::{Cell, Column, ColumnType, TableSchema};
use serde_json::Value;
use std::cell::Cell as Counter;
use std::sync::Arc;

fn schema() -> TableSchema {
    TableSchema::new("t", vec![Column::new("v", ColumnType::BigInt, true, false)])
}

fn ints(rows: &[Vec<Cell>]) -> Result<RecordBatch, String> {
    let values: Int64Array = rows
        .iter()
        .map(|row| match row[0] {
            Cell::Int(value) => Some(value),
            _ => None,
        })
        .collect();
    RecordBatch::try_from_iter([("v", Arc::new(values) as _)]).map_err(|e| e.to_string())
}

/// The values a read answers, and how many rows it had to decode.
fn read(store: &TableStore) -> (Vec<i64>, usize) {
    let decoded = Counter::new(0);
    let batches = store
        .column_blocks(&schema(), &|rows| {
            decoded.set(decoded.get() + rows.len());
            ints(rows)
        })
        .unwrap()
        .expect("the schema is the stored one");
    let values = batches
        .iter()
        .flat_map(|batch| {
            let column = batch.column(0).as_any().downcast_ref::<Int64Array>();
            column.unwrap().values().to_vec()
        })
        .collect();
    (values, decoded.get())
}

fn stored(store: &TableStore) -> Vec<i64> {
    let rows = store.scan("t").unwrap();
    rows.iter()
        .map(|row| match row[0] {
            Cell::Int(value) => value,
            _ => panic!("an integer"),
        })
        .collect()
}

// spec: MEDULLA-ENGINE-PARITY-R008.2
#[test]
fn a_read_decodes_only_the_blocks_changed_rows_are_in() {
    let (store, path) = TableStore::open_temp().unwrap();
    store.create_table(&schema(), false).unwrap();
    let rows: Vec<Vec<Value>> = (0..3_000).map(|v| vec![Value::from(v)]).collect();
    store.insert_rows("t", &["v".to_string()], &rows).unwrap();
    assert_eq!(read(&store), (stored(&store), 3_000));
    assert_eq!(read(&store).1, 0, "nothing changed");

    // One row replaced, one removed, one added at the end: two blocks are read again.
    let changed = CopiedRows::from([(
        "t".to_string(),
        vec![
            (5, Some(vec![Cell::Int(-5)])),
            (6, None),
            (3_000, Some(vec![Cell::Int(7)])),
        ],
    )]);
    store.apply_copied_rows(&changed).unwrap();
    let (values, decoded) = read(&store);
    assert_eq!(values, stored(&store));
    assert_eq!((values.len(), values[5]), (3_000, -5));
    assert_eq!(decoded, (1_024 - 1) + (3_001 - 2_048));

    // A write that does not name its rows drops every block.
    store
        .insert_rows("t", &["v".to_string()], &[vec![Value::from(8)]])
        .unwrap();
    assert_eq!(read(&store), (stored(&store), 3_001));

    // Another schema than the stored one is not answered.
    let other = TableSchema::new("t", vec![Column::new("w", ColumnType::Text, true, false)]);
    assert!(store.column_blocks(&other, &ints).unwrap().is_none());
    drop(store);
    let _ = std::fs::remove_file(path);
}
