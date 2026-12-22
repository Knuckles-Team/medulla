//! The decoded rows of a read projection, kept as Arrow blocks (MEDULLA-ENGINE-PARITY-R008.2).
//!
//! A full read of a user table decodes every stored row and builds Arrow columns from it.
//! [`ColumnBlocks`] keeps that result per table, cut into blocks of consecutive row ids, so
//! the next full read of the same projection reuses it. [`TableStore::apply_copied_rows`]
//! marks the blocks of the rows it writes, and only those are decoded again. Any other write
//! moves the store's source epoch without telling the blocks, which drops all of them.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use arrow::record_batch::RecordBatch;
use parking_lot::Mutex;

use super::*;

/// The row ids one block covers.
const BLOCK_ROWS: u64 = 1_024;
/// The most Arrow bytes one store keeps; a table that would pass it is decoded per read.
const MAX_KEPT_BYTES: usize = MAX_SQL_SCAN_BYTES;

/// Builds the Arrow batch of some rows of one table.
pub type BuildBatch<'a> = &'a dyn Fn(&[Vec<Cell>]) -> Result<RecordBatch, String>;

#[derive(Debug, Clone)]
struct Block {
    batch: RecordBatch,
    /// The stored bytes the block was decoded from, for the scan limit.
    encoded_bytes: usize,
}

/// One table: a block for every range that holds rows, except the ranges in `stale`.
#[derive(Debug, Clone, Default)]
struct KeptTable {
    blocks: BTreeMap<u64, Block>,
    stale: BTreeSet<u64>,
}

#[derive(Debug, Clone, Default)]
struct Kept {
    /// The source epoch the blocks were read at.
    epoch: u64,
    tables: HashMap<String, KeptTable>,
}

impl Kept {
    fn bytes(&self) -> usize {
        self.tables
            .values()
            .flat_map(|table| table.blocks.values())
            .map(|block| block.batch.get_array_memory_size())
            .sum()
    }
}

/// The kept blocks of one open store, shared by its clones.
#[derive(Debug, Default)]
pub(super) struct ColumnBlocks {
    kept: Mutex<Kept>,
}

impl ColumnBlocks {
    /// The rows in `changed` were written by the one commit after `before`; the store is now
    /// at `after`. The other blocks stay valid when nothing else was committed in between.
    pub(super) fn rows_written(&self, before: u64, after: u64, changed: &CopiedRows) {
        let mut kept = self.kept.lock();
        if kept.epoch != before || before.checked_add(1) != Some(after) {
            return;
        }
        kept.epoch = after;
        for (table, rows) in changed {
            if let Some(table) = kept.tables.get_mut(table) {
                table
                    .stale
                    .extend(rows.iter().map(|(rowid, _)| rowid / BLOCK_ROWS));
            }
        }
    }
}

/// Decode the rows of `table` in blocks `first..=last` and hand each block to `keep`.
fn read_blocks(
    rows: &impl ReadableTable<(&'static str, u64), &'static [u8]>,
    table: &str,
    width: usize,
    (first, last): (u64, u64),
    build: BuildBatch<'_>,
    mut keep: impl FnMut(u64, Block),
) -> Result<(), String> {
    let mut open: Option<(u64, Vec<Vec<Cell>>, usize)> = None;
    let mut close = |(block, cells, encoded_bytes): (u64, Vec<Vec<Cell>>, usize)| {
        build(&cells).map(|batch| {
            keep(
                block,
                Block {
                    batch,
                    encoded_bytes,
                },
            )
        })
    };
    let (mut total_rows, mut total_bytes) = (0usize, 0usize);
    let until = last
        .saturating_mul(BLOCK_ROWS)
        .saturating_add(BLOCK_ROWS - 1);
    for row in rows
        .range((table, first * BLOCK_ROWS)..=(table, until))
        .map_err(map_err)?
    {
        let (key, stored) = row.map_err(map_err)?;
        let stored = stored.value();
        account_scan(&mut total_rows, &mut total_bytes, 1, stored.len())?;
        let block = key.value().1 / BLOCK_ROWS;
        if open.as_ref().is_some_and(|(held, _, _)| *held != block) {
            open.take().map(&mut close).transpose()?;
        }
        let (_, cells, bytes) =
            open.get_or_insert_with(|| (block, Vec::with_capacity(BLOCK_ROWS as usize), 0));
        cells.push(row_log::padded(stored, width)?);
        *bytes += stored.len();
    }
    open.take().map(&mut close).transpose()?;
    Ok(())
}

/// Count `rows` more rows of `bytes` stored bytes against the limits of one table scan.
fn account_scan(
    total_rows: &mut usize,
    total_bytes: &mut usize,
    rows: usize,
    bytes: usize,
) -> Result<(), String> {
    *total_rows += rows;
    *total_bytes = total_bytes.saturating_add(bytes);
    if *total_bytes > MAX_SQL_SCAN_BYTES {
        return Err("SQL scan response exceeds resource limits".to_string());
    }
    if *total_rows > MAX_SQL_SCAN_ROWS {
        return Err("SQL scan row limit exceeded".to_string());
    }
    Ok(())
}

impl TableStore {
    /// Every row of the table `schema` describes, in row-id order, as Arrow batches `build`
    /// made. Blocks no commit touched since the last call are answered from memory; the limits
    /// of [`Self::scan`] hold over the whole answer. `None` when the stored schema is not
    /// `schema`, so the caller's `build` would not fit the rows.
    pub fn column_blocks(
        &self,
        schema: &TableSchema,
        build: BuildBatch<'_>,
    ) -> Result<Option<Vec<RecordBatch>>, String> {
        let name = schema.name.as_str();
        let rtx = self.authority.read()?;
        if get_schema_read(&rtx, name)?.as_ref() != Some(schema) {
            return Ok(None);
        }
        let epoch = self.authority.source_snapshot(&rtx)?.epoch;
        let rows = rtx.open_owner_table(ROWS)?;
        let width = schema.columns().len();
        let mut kept = self.column_blocks.kept.lock();
        if kept.epoch < epoch {
            *kept = Kept {
                epoch,
                tables: HashMap::new(),
            };
        }
        // A newer reader may have moved the blocks past this snapshot; this read is then its own.
        let current = kept.epoch == epoch;
        let held = current.then(|| kept.tables.remove(name)).flatten();
        let table = match held {
            Some(mut table) => {
                for block in std::mem::take(&mut table.stale) {
                    table.blocks.remove(&block);
                    let blocks = &mut table.blocks;
                    read_blocks(&rows, name, width, (block, block), build, |at, block| {
                        blocks.insert(at, block);
                    })?;
                }
                table
            }
            None => {
                let mut table = KeptTable::default();
                let all = (0, u64::MAX / BLOCK_ROWS);
                read_blocks(&rows, name, width, all, build, |at, block| {
                    table.blocks.insert(at, block);
                })?;
                table
            }
        };
        let (mut total_rows, mut total_bytes) = (0usize, 0usize);
        let mut batches = Vec::with_capacity(table.blocks.len());
        for block in table.blocks.values() {
            let rows = block.batch.num_rows();
            account_scan(&mut total_rows, &mut total_bytes, rows, block.encoded_bytes)?;
            batches.push(block.batch.clone());
        }
        if current {
            kept.tables.insert(name.to_string(), table);
            if kept.bytes() > MAX_KEPT_BYTES {
                kept.tables.clear();
            }
        }
        Ok(Some(batches))
    }

    /// Take over the kept blocks of `source`, of which this store is a byte copy. Nothing is
    /// taken when either store has moved on since the copy was made.
    pub fn adopt_column_blocks(&self, source: &Self) -> Result<(), String> {
        let rtx = self.authority.read()?;
        let epoch = self.authority.source_snapshot(&rtx)?.epoch;
        let held = source.column_blocks.kept.lock().clone();
        if held.epoch == epoch {
            *self.column_blocks.kept.lock() = held;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::{Array, Int64Array};
    use medulla_tables::schema::{Column, ColumnType};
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
}
