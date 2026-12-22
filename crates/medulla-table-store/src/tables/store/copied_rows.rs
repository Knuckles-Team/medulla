//! The row copy a read projection is made of (MEDULLA-ENGINE-PARITY-R008.2).
//!
//! [`TableStore::rows_changed_since`] reads the rows the store's
//! [`RowLog`](medulla_table_catalog::row_log::RowLog) names as they stand now, from one
//! snapshot, and [`TableStore::apply_copied_rows`] writes them into the copy under the same
//! row ids.

use std::collections::BTreeMap;

use super::*;

/// One row by its row id: its cells, or `None` when it no longer exists.
pub type CopiedRow = (u64, Option<Vec<Cell>>);

/// Copied rows per table.
pub type CopiedRows = BTreeMap<String, Vec<CopiedRow>>;

pub(super) fn padded(stored: &[u8], width: usize) -> Result<Vec<Cell>, String> {
    let mut cells: Vec<Cell> = decode_stored(stored, "row")?;
    if cells.len() < width {
        cells.resize(width, Cell::Null);
    }
    Ok(cells)
}

impl TableStore {
    /// Every row changed after source epoch `since`, as it stands in ONE present snapshot, or
    /// `None` when a commit in between changed something else than logged rows. Applying the
    /// answer to a copy taken at `since` or later brings that copy to the snapshot.
    pub fn rows_changed_since(&self, since: u64) -> Result<Option<CopiedRows>, String> {
        let rtx = self.authority.read()?;
        let until = self.authority.source_snapshot(&rtx)?.epoch;
        let Some(changed) = self.row_log.between(since, until) else {
            return Ok(None);
        };
        let rows = rtx.open_owner_table(ROWS)?;
        let mut current = CopiedRows::new();
        for (table, rowids) in changed {
            let width = get_schema_read(&rtx, &table)?
                .ok_or_else(|| format!("table `{table}` does not exist"))?
                .columns()
                .len();
            let mut found = Vec::with_capacity(rowids.len());
            for rowid in rowids {
                let cells = rows
                    .get((table.as_str(), rowid))
                    .map_err(map_err)?
                    .map(|stored| padded(stored.value(), width))
                    .transpose()?;
                found.push((rowid, cells));
            }
            current.insert(table, found);
        }
        Ok(Some(current))
    }

    /// Write rows another store already validated into this internal copy, under the row ids
    /// they have there: a row with cells replaces what the copy holds, one without is removed.
    /// Rows leave before any enters, so two rows that swapped a unique key pass. No constraint
    /// and no trigger runs: the store that owns them ran them, and the copy may not hold the
    /// tables they name. The indexes the copy carries follow the rows.
    pub fn apply_copied_rows(&self, changed: &CopiedRows) -> Result<(), String> {
        let epoch = || {
            let rtx = self.authority.read()?;
            Ok::<_, String>(self.authority.source_snapshot(&rtx)?.epoch)
        };
        let before = epoch()?;
        self.authority
            .maintain("apply-copied-rows", self.index_scope(), |wtx| {
                for (table, rows) in changed {
                    copy_rows_in(wtx, self.index_scope(), table, rows)?;
                }
                Ok(())
            })?;
        self.column_blocks.rows_written(before, epoch()?, changed);
        Ok(())
    }

    /// Whether this handle is the only one on its open store, so nothing else can be reading it.
    pub fn is_sole_handle(&self) -> bool {
        Arc::strong_count(&self.authority) == 1
    }
}

fn copy_rows_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    rows: &[CopiedRow],
) -> Result<(), String> {
    let schema =
        get_schema_in(wtx, table)?.ok_or_else(|| format!("table `{table}` does not exist"))?;
    let width = schema.columns().len();
    let mut replaced = Vec::new();
    {
        let mut stored = wtx.open_table(ROWS)?;
        for (rowid, _) in rows {
            if let Some(old) = stored.remove((table, *rowid)).map_err(map_err)? {
                replaced.push((*rowid, padded(old.value(), width)?));
            }
        }
        for (rowid, cells) in rows {
            if let Some(cells) = cells {
                let blob =
                    rmp_serde::to_vec_named(cells).map_err(|e| format!("encode row: {e}"))?;
                stored
                    .insert((table, *rowid), blob.as_slice())
                    .map_err(map_err)?;
            }
        }
    }
    let indexes = TableIndexes::read_in(wtx, tenant_scope, table)?;
    for (rowid, old) in &replaced {
        maintain_indexed_row_in(wtx, &indexes, table, &schema, *rowid, Some(old), None)?;
    }
    for (rowid, cells) in rows {
        if let Some(cells) = cells {
            maintain_indexed_row_in(wtx, &indexes, table, &schema, *rowid, None, Some(cells))?;
        }
    }
    // The allocator stays above every copied id, so a row added to the copy never replaces one.
    let above = rows.iter().map(|(rowid, _)| rowid + 1).max().unwrap_or(0);
    let mut allocator = wtx.open_table(SEQ)?;
    let next = allocator
        .get(table)
        .map_err(map_err)?
        .map_or(0, |next| next.value());
    if above > next {
        allocator.insert(table, above).map_err(map_err)?;
    }
    Ok(())
}
