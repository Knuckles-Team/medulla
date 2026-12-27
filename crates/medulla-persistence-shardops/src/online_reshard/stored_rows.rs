//! The nodes and edges of one graph as they lie in the store: the sealed rows of its three tables.
//!
//! A move and a snapshot copy them as they are, so neither opens a row nor needs a key.

use std::collections::BTreeMap;

use medulla_storage_recovery::shard_tables::{GRAPH_BLOCKS, GRAPH_HEADS, GRAPH_PIECES};

use super::*;

/// The table a stored row lies in.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum StoredTable {
    /// Folded entries.
    Blocks,
    /// The directory of a part.
    Heads,
    /// Entries that no fold has taken yet.
    Pieces,
}

/// The table and the numbers of one stored row. The second number is 0 where a table has one.
pub type StoredPlace = (StoredTable, u64, u64);

/// One stored row with its sealed bytes.
pub type StoredRow = (StoredPlace, Vec<u8>);

/// The difference of two images of one graph.
#[derive(Debug, Default)]
pub struct StoredRowChanges {
    /// New rows and rows with another content.
    pub put: Vec<StoredRow>,
    /// Rows that are gone.
    pub remove: Vec<StoredPlace>,
}

impl StoredRowChanges {
    /// What leads from `before` to `now`.
    pub(super) fn between(before: &[StoredRow], now: &[StoredRow]) -> Self {
        let mut gone: BTreeMap<_, _> = before.iter().map(|(at, row)| (*at, row)).collect();
        let changed = now.iter().filter(|(at, row)| gone.remove(at) != Some(row));
        let put = changed.cloned().collect();
        let remove = gone.into_keys().collect();
        Self { put, remove }
    }

    /// How many rows differ.
    pub fn len(&self) -> usize {
        self.put.len() + self.remove.len()
    }

    /// Whether both images are the same.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Every stored row of the graph of `read`.
pub(super) fn export(read: &GraphRead<'_>) -> Result<Vec<StoredRow>, String> {
    use StoredTable::{Blocks, Heads, Pieces};
    let mut rows = export_rows(read, GRAPH_BLOCKS, |(_, id), row| {
        ((Blocks, id, 0), row.to_vec())
    })?;
    rows.extend(export_rows(read, GRAPH_HEADS, |(_, part), row| {
        ((Heads, part, 0), row.to_vec())
    })?);
    rows.extend(export_rows(read, GRAPH_PIECES, |(_, part, n), row| {
        ((Pieces, part, n), row.to_vec())
    })?);
    Ok(rows)
}

/// Remove every stored row of the graph.
pub(super) fn clear(write: &impl OwnerPayloadWrite, graph: &str) -> Result<(), String> {
    clear_sequence(write, graph, GRAPH_BLOCKS)?;
    clear_sequence(write, graph, GRAPH_HEADS)?;
    let mut pieces = write.open_scoped_table(GRAPH_PIECES)?;
    for (part, number) in scope_keys(&pieces, |(_, part, number)| (part, number))? {
        pieces.remove((graph, part, number))?;
    }
    Ok(())
}

/// Store and remove rows as `put` and `remove` say.
pub(super) fn apply(
    write: &impl OwnerPayloadWrite,
    graph: &str,
    put: &[StoredRow],
    remove: &[StoredPlace],
) -> Result<(), String> {
    let mut blocks = write.open_scoped_table(GRAPH_BLOCKS)?;
    let mut heads = write.open_scoped_table(GRAPH_HEADS)?;
    let mut pieces = write.open_scoped_table(GRAPH_PIECES)?;
    for ((table, first, second), row) in put {
        match table {
            StoredTable::Blocks => blocks.insert((graph, *first), row.as_slice())?,
            StoredTable::Heads => heads.insert((graph, *first), row.as_slice())?,
            StoredTable::Pieces => pieces.insert((graph, *first, *second), row.as_slice())?,
        };
    }
    for (table, first, second) in remove {
        match table {
            StoredTable::Blocks => blocks.remove((graph, *first))?,
            StoredTable::Heads => heads.remove((graph, *first))?,
            StoredTable::Pieces => pieces.remove((graph, *first, *second))?,
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_changes_lead_from_one_image_to_the_other() {
        let at = |n| (StoredTable::Pieces, 7, n);
        let before = [(at(1), vec![1]), (at(2), vec![2]), (at(3), vec![3])];
        let now = [(at(1), vec![1]), (at(2), vec![9]), (at(4), vec![4])];
        let changes = StoredRowChanges::between(&before, &now);
        assert_eq!(changes.put, [(at(2), vec![9]), (at(4), vec![4])]);
        assert_eq!(changes.remove, [at(3)]);
        assert!(StoredRowChanges::between(&now, &now).is_empty());
    }
}
