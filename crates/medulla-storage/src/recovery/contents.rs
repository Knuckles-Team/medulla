//! What a set of graph shard files holds: every table of every scope, as row counts and digests.
//!
//! A move of graphs between shard files (a restore, a change of the shard count) measures the
//! source files before it and the destination files after it, and compares the two. Each table of
//! the registry is either compared or named in [`TABLES_NOT_MOVED`] with its reason; the closed
//! table lists are expanded here, so a new table joins the comparison by itself.

use std::collections::{BTreeMap, BTreeSet};

use medulla_storage_recovery::codec::decode_ledger_record;
use medulla_storage_recovery::tables::{
    LedgerRowScope, ScopeFence, BATCHES, CLASSES, FENCES, MAINTENANCE, SCOPE_BINDINGS, VERSIONS,
};
use medulla_storage_recovery::visit_ledger_content_tables;
use redb::{ReadTransaction, ReadableTable, TableDefinition, TableHandle};
use sha2::{Digest, Sha256};

use crate::owner::graph_rows::{visit_graph_scoped_tables, GraphTableVisitor};
use crate::owner::graph_shard::{scope, visit_graph_shard_tables};
use crate::owner::layout::OwnerLayout;
use crate::owner::row_key::{OwnerRowScope, OwnerRowScopeStart, GRAPH_SHARD_CONTROL_GRAPH};
use crate::physical::binding::decode_binding;
use crate::physical::manifest::TableScope;
use crate::StorageKernel;

/// The tables of a shard file that a move does not carry, each with its reason.
pub const TABLES_NOT_MOVED: [(&str, &str); 2] = [
    (
        "encryption_canary",
        "each destination file gets the one key binding that all source files share",
    ),
    (
        "storage_scrub_cursor",
        "the position of a background check in one file; without it the check starts again",
    ),
];

/// The batch ids of the move itself. Each moved scope gets one such receipt.
const MOVE_RECEIPT_PREFIX: &str = "kernel.graft/";

/// How many differences a failed comparison names.
const NAMED_DIFFERENCES: usize = 8;

/// The rows of one table in one scope: their number and the sum of their digests, which does not
/// depend on the order of the rows or on the file they lie in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RowSum {
    rows: u64,
    sum: [u64; 4],
}

impl RowSum {
    fn add(&mut self, key: &[u8], value: &[u8]) {
        let mut hasher = Sha256::new();
        hasher.update((key.len() as u64).to_be_bytes());
        hasher.update(key);
        hasher.update(value);
        self.rows = self.rows.saturating_add(1);
        for (part, word) in self.sum.iter_mut().zip(hasher.finalize().chunks_exact(8)) {
            let word = word
                .iter()
                .fold(0_u64, |all, byte| (all << 8) | u64::from(*byte));
            *part = part.wrapping_add(word);
        }
    }
}

/// The contents of a set of graph shard files.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ShardContents {
    /// By scope and table; the scope is empty for a table that belongs to the whole file.
    tables: BTreeMap<(String, String), RowSum>,
    /// The version of each scope. The move itself raises it by one.
    versions: BTreeMap<String, u64>,
    /// The route fence of each scope that has one other than the first.
    fences: BTreeMap<String, (u64, u64)>,
    scopes: BTreeSet<String>,
    /// Rows by table and name whose scope their file does not bind. An online move by an earlier
    /// release left such rows behind. No reader reaches them, and a move does not carry them.
    unbound: BTreeMap<(String, String), u64>,
}

impl ShardContents {
    /// Add what one open shard file holds. Reads every row.
    pub fn add(&mut self, shard: &StorageKernel) -> Result<(), String> {
        if shard.layout() != OwnerLayout::GraphShard {
            return Err("only a graph shard file has graph contents".to_string());
        }
        let read = shard.store().begin_read()?;
        let names = scope_names(&read)?;
        for name in names.values().filter(|name| !is_control(name)) {
            if !self.scopes.insert(name.clone()) {
                return Err(format!("two shard files hold the scope '{name}'"));
            }
        }
        visit_graph_scoped_tables(&mut Rows {
            read: &read,
            bound: names.values().map(String::as_str).collect(),
            contents: self,
        })?;
        macro_rules! file_wide {
            ($table:expr) => {{
                self.add_file_wide(&read, $table)?;
            }};
        }
        visit_graph_shard_tables!(file_wide);
        macro_rules! ledger {
            ($table:expr) => {{
                self.add_ledger(&read, &names, $table)?;
            }};
        }
        visit_ledger_content_tables!(ledger);
        self.add_versions(&read, &names)
    }

    fn add_row(&mut self, scope: &str, table: &str, key: &[u8], value: &[u8]) {
        let entry = (scope.to_string(), table.to_string());
        self.tables.entry(entry).or_default().add(key, value);
    }

    fn add_unbound(&mut self, table: &str, name: &str) {
        let entry = (table.to_string(), name.to_string());
        *self.unbound.entry(entry).or_default() += 1;
    }

    /// One line for each table and name with rows that no scope of their file owns.
    pub fn unbound_rows(&self) -> Vec<String> {
        self.unbound
            .iter()
            .map(|((table, name), rows)| format!("{rows} rows of '{name}' in {table}"))
            .collect()
    }

    fn add_file_wide<K, V>(
        &mut self,
        read: &ReadTransaction,
        definition: TableDefinition<'static, K, V>,
    ) -> Result<(), String>
    where
        K: redb::Key + 'static,
        V: redb::Value + 'static,
    {
        let name = definition.name().to_string();
        let not_moved = TABLES_NOT_MOVED.iter().any(|(table, _)| *table == name);
        if not_moved || scope(&name) == Some(TableScope::Serving) {
            return Ok(());
        }
        for row in rows(read, definition)?.iter().map_err(text)? {
            let (key, value) = row.map_err(text)?;
            let (key, value) = (key.value(), value.value());
            self.add_row(
                "",
                &name,
                K::as_bytes(&key).as_ref(),
                V::as_bytes(&value).as_ref(),
            );
        }
        Ok(())
    }

    /// The receipts, events and replay rows of each scope. The control scope holds the receipts
    /// of the file's own bookkeeping, which stay with the file.
    fn add_ledger<K, V>(
        &mut self,
        read: &ReadTransaction,
        names: &BTreeMap<String, String>,
        definition: TableDefinition<'static, K, V>,
    ) -> Result<(), String>
    where
        K: redb::Key + 'static,
        for<'k> K::SelfType<'k>: LedgerRowScope,
        V: redb::Value + 'static,
    {
        let table = definition.name().to_string();
        if table == VERSIONS.name() || table == FENCES.name() {
            return Ok(());
        }
        let receipts = [BATCHES.name(), MAINTENANCE.name(), CLASSES.name()];
        let may_be_move_receipt = receipts.contains(&table.as_str());
        for row in rows(read, definition)?.iter().map_err(text)? {
            let (key, value) = row.map_err(text)?;
            let (key, value) = (key.value(), value.value());
            let Some(name) = names.get(key.ledger_scope()) else {
                self.add_unbound(&table, key.ledger_scope());
                continue;
            };
            let bytes = K::as_bytes(&key);
            let bytes = bytes.as_ref();
            let moved = may_be_move_receipt
                && bytes
                    .windows(MOVE_RECEIPT_PREFIX.len())
                    .any(|part| part == MOVE_RECEIPT_PREFIX.as_bytes());
            if is_control(name) || moved {
                continue;
            }
            self.add_row(name, &table, bytes, V::as_bytes(&value).as_ref());
        }
        Ok(())
    }

    fn add_versions(
        &mut self,
        read: &ReadTransaction,
        names: &BTreeMap<String, String>,
    ) -> Result<(), String> {
        let versions = rows(read, VERSIONS)?;
        let fences = rows(read, FENCES)?;
        for (key, name) in names.iter().filter(|(_, name)| !is_control(name)) {
            let version = versions.get(key.as_str()).map_err(text)?;
            self.versions
                .insert(name.clone(), version.map_or(0, |version| version.value()));
            if let Some(row) = fences.get(key.as_str()).map_err(text)? {
                let fence: ScopeFence = decode_ledger_record(row.value())?;
                let fence = (fence.placement_epoch, fence.fencing_token);
                if fence != (0, 0) {
                    self.fences.insert(name.clone(), fence);
                }
            }
        }
        Ok(())
    }

    /// Refuse when `moved`, the destination of a move, does not hold exactly these contents.
    pub fn require_moved_to(&self, moved: &Self) -> Result<(), String> {
        let mut differences = Vec::new();
        for scope in self.scopes.symmetric_difference(&moved.scopes) {
            differences.push(format!("the scope '{scope}' is on one side only"));
        }
        let entries: BTreeSet<_> = self.tables.keys().chain(moved.tables.keys()).collect();
        for entry in entries {
            let count = |side: &Self| side.tables.get(entry).copied().unwrap_or_default();
            let (before, after) = (count(self), count(moved));
            if before != after {
                let (scope, table) = entry;
                let owner = if scope.is_empty() {
                    String::new()
                } else {
                    format!(" of '{scope}'")
                };
                differences.push(format!(
                    "table {table}{owner}: {} rows before, {} rows after{}",
                    before.rows,
                    after.rows,
                    if before.rows == after.rows {
                        ", with other content"
                    } else {
                        ""
                    }
                ));
            }
        }
        for (scope, version) in &self.versions {
            let after = moved.versions.get(scope).copied().unwrap_or_default();
            if after != version.saturating_add(1) {
                differences.push(format!(
                    "version of '{scope}': {version} before, {after} after"
                ));
            }
        }
        if self.fences != moved.fences {
            differences.push("the route fences of the scopes".to_string());
        }
        if differences.is_empty() {
            return Ok(());
        }
        let hidden = differences.len().saturating_sub(NAMED_DIFFERENCES);
        differences.truncate(NAMED_DIFFERENCES);
        if hidden > 0 {
            differences.push(format!("{hidden} more"));
        }
        Err(format!(
            "MOVE_INCOMPLETE: the new shard files do not hold what the source files held: {}",
            differences.join("; ")
        ))
    }
}

struct Rows<'r> {
    read: &'r ReadTransaction,
    /// The scopes this file binds.
    bound: BTreeSet<&'r str>,
    contents: &'r mut ShardContents,
}

impl GraphTableVisitor for Rows<'_> {
    fn visit<K, V>(&mut self, definition: TableDefinition<'static, K, V>) -> Result<(), String>
    where
        K: redb::Key + 'static,
        for<'k> K::SelfType<'k>: OwnerRowScope + OwnerRowScopeStart<'k>,
        V: redb::Value + 'static,
    {
        let table = definition.name().to_string();
        for row in rows(self.read, definition)?.iter().map_err(text)? {
            let (key, value) = row.map_err(text)?;
            let (key, value) = (key.value(), value.value());
            let name = key.owner_scope();
            if !self.bound.contains(name) {
                self.contents.add_unbound(&table, name);
                continue;
            }
            let (key, value) = (K::as_bytes(&key), V::as_bytes(&value));
            self.contents
                .add_row(name, &table, key.as_ref(), value.as_ref());
        }
        Ok(())
    }
}

fn is_control(name: &str) -> bool {
    name == GRAPH_SHARD_CONTROL_GRAPH
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn rows<K, V>(
    read: &ReadTransaction,
    definition: TableDefinition<'static, K, V>,
) -> Result<redb::ReadOnlyTable<K, V>, String>
where
    K: redb::Key + 'static,
    V: redb::Value + 'static,
{
    read.open_table(definition).map_err(text)
}

/// The name of each scope of one shard file, by the key of its ledger rows.
pub(crate) fn scope_names(read: &ReadTransaction) -> Result<BTreeMap<String, String>, String> {
    let mut names = BTreeMap::new();
    for row in rows(read, SCOPE_BINDINGS)?.iter().map_err(text)? {
        let (key, value) = row.map_err(text)?;
        let binding = decode_binding(value.value())?;
        let name = binding
            .identity
            .scope()
            .graph_name()
            .ok_or("a shard file binds a scope that is no graph scope")?;
        names.insert(key.value().to_string(), name.as_str().to_string());
    }
    Ok(names)
}
