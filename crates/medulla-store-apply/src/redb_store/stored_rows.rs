//! The rows of one graph in one read of the store (MEDULLA-FEDERATED-QUERY-R768.5).
//!
//! A dump page opens a read of its own, so two pages can stand on two versions. [`StoredRows`]
//! keeps one read: every row it gives and the version it names belong together. The store can not
//! reuse the space of a removed row while an older read is open, so its holder ends it.

use medulla_storage::{GraphShardOwner, ScopedRead};
use medulla_store::redb_store::shard::Shard;
use medulla_store::redb_store::{DurableCrypto, EDGES, NODES};
use medulla_store::stored_graph::{Run, StoredGraph, StoredNode, StoredPair};

use super::dump::{open_payloads, read_catalog_record};

/// See the module documentation.
pub struct StoredRows<'a> {
    read: ScopedRead<'a, GraphShardOwner>,
    graph: String,
    crypto: DurableCrypto<'a>,
    version: u64,
    incarnation: String,
}

impl<'a> StoredRows<'a> {
    /// Open the one read; `None` for a graph the store does not have.
    pub fn open(
        shard: &'a Shard,
        graph: &str,
        crypto: DurableCrypto<'a>,
    ) -> Result<Option<Self>, String> {
        let Some(record) = read_catalog_record(shard, graph)? else {
            return Ok(None);
        };
        let handle = shard.graph(graph)?;
        let read = shard.read(&handle)?;
        let version = medulla_transaction::version(&read)?;
        Ok(Some(Self {
            read,
            graph: graph.to_string(),
            crypto,
            version,
            incarnation: record.incarnation_id,
        }))
    }
}

impl StoredGraph for StoredRows<'_> {
    fn version(&self) -> u64 {
        self.version
    }

    fn incarnation(&self) -> &str {
        &self.incarnation
    }

    fn pair(&self, source: &str, target: &str) -> Result<Vec<Vec<u8>>, String> {
        let table = self.read.scoped_owner_table(EDGES)?;
        let graph = self.graph.as_str();
        let run = table.range_inclusive(
            (graph, source, target, 0),
            (graph, source, target, u32::MAX),
        )?;
        let mut rows = Vec::new();
        for row in run {
            let (_, value) = row.map_err(|error| error.to_string())?;
            rows.push(self.crypto.unseal(value.value())?);
        }
        Ok(rows)
    }

    fn node(&self, id: &str) -> Result<Option<Vec<u8>>, String> {
        let nodes = self.read.scoped_owner_table(NODES)?;
        let row = nodes.get((self.graph.as_str(), id))?;
        let opened = row.map(|row| self.crypto.unseal_node(&self.graph, id, row.value()));
        Ok(opened.transpose()?)
    }

    fn nodes(&self, from: &str, behind: bool, bytes: usize) -> Result<Run<StoredNode>, String> {
        let table = self.read.scoped_owner_table(NODES)?;
        let mut sealed: Vec<(String, Vec<u8>)> = Vec::new();
        let (mut held, mut more) = (0, false);
        for row in table.scope_rows_from((self.graph.as_str(), from))? {
            let (key, value) = row?;
            let (_, id) = key.value();
            if behind && id == from {
                continue;
            }
            if held >= bytes && !sealed.is_empty() {
                more = true;
                break;
            }
            held += id.len() + value.value().len();
            sealed.push((id.to_string(), value.value().to_vec()));
        }
        let opened = open_payloads(&sealed, |(id, payload)| {
            let opened = self.crypto.unseal_node(&self.graph, id, payload);
            opened.map_err(String::from)
        })?;
        let ids = sealed.into_iter().map(|(id, _)| id);
        Ok(Run {
            rows: ids.zip(opened).collect(),
            more,
        })
    }

    fn edges(
        &self,
        from: &str,
        after: Option<&str>,
        only: bool,
        bytes: usize,
    ) -> Result<Run<StoredPair>, String> {
        let table = self.read.scoped_owner_table(EDGES)?;
        let mut sealed: Vec<(String, String, Vec<u8>)> = Vec::new();
        let (mut held, mut more) = (0, false);
        for row in table.scope_rows_from((self.graph.as_str(), from, after.unwrap_or(""), 0))? {
            let (key, value) = row?;
            let (_, source, target, _) = key.value();
            if only && source != from {
                break;
            }
            if source == from && after == Some(target) {
                continue;
            }
            let same = sealed
                .last()
                .is_some_and(|(of, to, _)| of == source && to == target);
            if held >= bytes && !same && !sealed.is_empty() {
                more = true;
                break;
            }
            held += source.len() + target.len() + value.value().len();
            let payload = value.value().to_vec();
            sealed.push((source.to_string(), target.to_string(), payload));
        }
        let opened = open_payloads(&sealed, |(.., payload)| self.crypto.unseal(payload))?;
        let mut rows: Vec<StoredPair> = Vec::new();
        for ((source, target, _), content) in sealed.into_iter().zip(opened) {
            match rows.last_mut() {
                Some((of, to, contents)) if *of == source && *to == target => {
                    contents.push(content);
                }
                _ => rows.push((source, target, vec![content])),
            }
        }
        Ok(Run { rows, more })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redb_store::mutation_fixtures;

    // spec: MEDULLA-FEDERATED-QUERY-R768.5
    #[test]
    fn a_graph_the_store_does_not_have_opens_no_read() {
        let dir = tempfile::tempdir().unwrap();
        let shard = mutation_fixtures::open(&dir.path().join("graph-0.redb"));
        assert!(StoredRows::open(&shard, "absent", DurableCrypto::default())
            .unwrap()
            .is_none());
    }
}
