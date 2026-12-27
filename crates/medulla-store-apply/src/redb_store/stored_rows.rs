//! The rows of one graph in one read of the store (MEDULLA-FEDERATED-QUERY-R768.5).
//!
//! A dump page opens a read of its own, so two pages can stand on two versions. [`GraphRead`]
//! keeps one read: every row it gives and the version it names belong together. The store can not
//! reuse the space of a removed row while an older read is open, so its holder ends it.

use medulla_storage::{GraphShardOwner, ScopedRead};
use medulla_store::redb_store::shard::Shard;
use medulla_store::redb_store::{DurableCrypto, StoredRows};
use medulla_store::stored_graph::{Run, StoredGraph, StoredNode, StoredPair};

use super::dump::read_catalog_record;

/// See the module documentation.
pub struct GraphRead<'a> {
    /// Kept open: the version and the rows belong to it.
    _read: ScopedRead<'a, GraphShardOwner>,
    rows: StoredRows,
    version: u64,
    incarnation: String,
}

impl<'a> GraphRead<'a> {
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
            rows: StoredRows::open(&read, crypto)?,
            _read: read,
            version,
            incarnation: record.incarnation_id,
        }))
    }
}

impl StoredGraph for GraphRead<'_> {
    fn version(&self) -> u64 {
        self.version
    }

    fn incarnation(&self) -> &str {
        &self.incarnation
    }

    fn pair(&self, source: &str, target: &str) -> Result<Vec<Vec<u8>>, String> {
        let edges = self.rows.edges_between(source, target)?;
        Ok(edges.into_iter().map(|edge| edge.properties).collect())
    }

    fn node(&self, id: &str) -> Result<Option<Vec<u8>>, String> {
        self.rows.get(id)
    }

    fn nodes(&self, from: &str, behind: bool, bytes: usize) -> Result<Run<StoredNode>, String> {
        let mut from = if behind {
            format!("{from}\0")
        } else {
            from.to_owned()
        };
        let (mut rows, mut held) = (Vec::new(), 0);
        loop {
            let page = self.rows.next(&from, PAGE)?;
            let whole = page.len() == PAGE;
            for (id, content) in page {
                if held >= bytes && !rows.is_empty() {
                    return Ok(Run { rows, more: true });
                }
                let content = content?;
                held += id.len() + content.len();
                from = format!("{id}\0");
                rows.push((id, content));
            }
            if !whole {
                return Ok(Run { rows, more: false });
            }
        }
    }

    fn edges(
        &self,
        from: &str,
        after: Option<&str>,
        only: bool,
        bytes: usize,
    ) -> Result<Run<StoredPair>, String> {
        let (mut rows, mut held): (Vec<StoredPair>, usize) = (Vec::new(), 0);
        let (mut source, mut after) = (Some(from.to_owned()), after);
        while let Some(at) = source {
            for (target, edge) in self.rows.edges_from(&at)? {
                if after.is_some_and(|after| target.as_str() <= after) {
                    continue;
                }
                let content = edge.properties;
                let size = at.len() + target.len() + content.len();
                match rows.last_mut() {
                    Some((of, to, contents)) if *of == at && *to == target => {
                        contents.push(content);
                    }
                    Some(_) if held >= bytes => return Ok(Run { rows, more: true }),
                    _ => rows.push((at.clone(), target, vec![content])),
                }
                held += size;
            }
            after = None;
            source = if only {
                None
            } else {
                self.rows.name_after(&at)?
            };
        }
        Ok(Run { rows, more: false })
    }
}

/// How many nodes are read together.
const PAGE: usize = 512;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redb_store::mutation_fixtures;

    // spec: MEDULLA-FEDERATED-QUERY-R768.5
    #[test]
    fn a_graph_the_store_does_not_have_opens_no_read() {
        let dir = tempfile::tempdir().unwrap();
        let shard = mutation_fixtures::open(&dir.path().join("graph-0.redb"));
        assert!(GraphRead::open(&shard, "absent", DurableCrypto::default())
            .unwrap()
            .is_none());
    }
}
