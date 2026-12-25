//! The image of a few rows, for a write whose rows are known before it runs
//! (MEDULLA-DURABLE-KERNEL-R064.4).
//!
//! A write is staged on a copy of the graph and commits the row difference it leaves there.
//! When every row it can read or change is named beforehand, the copy needs to hold only those.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use petgraph::visit::EdgeRef;

use super::core_helpers::LEDGER_CAP;
use super::snapshot::{GraphSnapshot, GRAPH_SNAPSHOT_SCHEMA_VERSION};
use super::GraphCore;

/// Why a graph gives no image of some of its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowsImageRefusal {
    /// Rows were dropped from memory, so an absent row can be a stored one.
    Evicted,
    /// The stored vectors of the graph can not be read.
    VectorsUnreadable,
    /// The write could trim the ledger, whose entries the image does not carry.
    LedgerFull,
}

/// The rows of a graph that differ from an earlier copy of it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ChangedRows {
    pub nodes: std::collections::HashSet<String>,
    pub edges: std::collections::HashSet<(String, String)>,
}

impl ChangedRows {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.edges.is_empty()
    }
}

impl GraphCore {
    /// The rows that were added, changed or removed since `copy` was taken of this graph. `None`
    /// when that can not be said: rows are out of memory, or the graph has another schema.
    pub fn changed_since(&self, copy: &GraphSnapshot) -> Option<ChangedRows> {
        use std::collections::HashMap;
        let same = |now: &Arc<Vec<u8>>, then: &Arc<Vec<u8>>| Arc::ptr_eq(now, then) || now == then;
        let _topo = self.topo.read();
        if !self.holds_every_row() || *self.schema_sources.read() != copy.schema_sources {
            return None;
        }
        let mut changed = ChangedRows::default();
        let mut then: HashMap<&str, &Arc<Vec<u8>>> = copy
            .nodes
            .iter()
            .map(|(id, row)| (id.as_str(), row))
            .collect();
        for row in &self.node_properties {
            let before = then.remove(row.key().as_str());
            if !before.is_some_and(|before| same(row.value(), before)) {
                changed.nodes.insert(row.key().clone());
            }
        }
        changed.nodes.extend(then.into_keys().map(str::to_string));
        let mut then: HashMap<&str, HashMap<&str, Vec<&Arc<Vec<u8>>>>> = HashMap::new();
        for (source, target, row) in &copy.edges {
            let of_source = then.entry(source).or_default();
            of_source.entry(target).or_default().push(row);
        }
        for rows in &self.edge_properties {
            let (source, target) = rows.key();
            let before = then
                .get_mut(source.as_str())
                .and_then(|of_source| of_source.remove(target.as_str()))
                .unwrap_or_default();
            let equal = before.len() == rows.value().len()
                && rows
                    .value()
                    .iter()
                    .zip(before)
                    .all(|(now, then)| same(now, then));
            if !equal {
                changed.edges.insert(rows.key().clone());
            }
        }
        for (source, targets) in then {
            let gone = targets.into_keys();
            changed
                .edges
                .extend(gone.map(|target| (source.to_string(), target.to_string())));
        }
        Some(changed)
    }

    /// The rows `ids` that exist, the edges between them and their vectors, with the version they
    /// were read at. The ledger of the image has the length of the graph's and no content, so a
    /// row difference made from it continues the graph's own; the write may append at most
    /// `appends` entries to it.
    pub fn rows_image<'i>(
        &self,
        ids: impl IntoIterator<Item = &'i str>,
        appends: usize,
    ) -> Result<(GraphSnapshot, u64), RowsImageRefusal> {
        // As in `snapshot`: the read guard excludes every writer, so the rows are of one version.
        let topo = self.topo.read();
        if !self.holds_every_row() {
            return Err(RowsImageRefusal::Evicted);
        }
        let ledger = self.ledger.lock().len();
        if ledger.saturating_add(appends) > LEDGER_CAP {
            return Err(RowsImageRefusal::LedgerFull);
        }
        let mut rows = std::collections::BTreeMap::new();
        for id in ids {
            if let Some(index) = topo.node_map.get(id) {
                rows.insert(id, *index);
            }
        }
        let mut nodes = Vec::with_capacity(rows.len());
        for id in rows.keys() {
            let Some(properties) = self.node_properties.get(*id) else {
                return Err(RowsImageRefusal::Evicted);
            };
            nodes.push(((*id).to_string(), Arc::clone(properties.value())));
        }
        let mut edges = Vec::new();
        for (source, index) in &rows {
            let targets: std::collections::BTreeSet<&str> = topo
                .graph
                .edges_directed(*index, petgraph::Direction::Outgoing)
                .map(|edge| topo.graph[edge.target()].as_str())
                .filter(|target| rows.contains_key(target))
                .collect();
            for target in targets {
                let key = ((*source).to_string(), target.to_string());
                if let Some(parallel) = self.edge_properties.get(&key) {
                    for properties in parallel.value() {
                        edges.push((key.0.clone(), key.1.clone(), Arc::clone(properties)));
                    }
                }
            }
        }
        Ok((
            GraphSnapshot {
                schema_version: GRAPH_SNAPSHOT_SCHEMA_VERSION,
                schema_sources: Arc::clone(&self.schema_sources.read()),
                nodes,
                edges,
                ledger: vec![String::new(); ledger],
                semantic_store: self.vectors_of(rows.keys().copied())?,
            },
            self.version(),
        ))
    }

    fn vectors_of<'i>(
        &self,
        ids: impl Iterator<Item = &'i str>,
    ) -> Result<medulla_semantic_index::semantic::SemanticStore, RowsImageRefusal> {
        use medulla_semantic_index::semantic::SemanticStore;
        let live = self.semantic_store.read();
        if live.is_unreadable() {
            return Err(RowsImageRefusal::VectorsUnreadable);
        }
        let mut store = match live.space() {
            Some(space) => SemanticStore::new_in_space(space.clone())
                .map_err(|_| RowsImageRefusal::VectorsUnreadable)?,
            None => SemanticStore::new(),
        };
        for id in ids {
            if let Some(vector) = live.get_embedding(id) {
                store
                    .add_embedding(id.to_string(), vector)
                    .map_err(|_| RowsImageRefusal::VectorsUnreadable)?;
            }
        }
        Ok(store)
    }

    /// Note that rows leave memory while the durable tier keeps them. Whoever removes them from a
    /// graph in use holds its topology write lock from before the note until they are gone, so a
    /// reader of the topology finds the note or every row.
    ///
    /// Only [`Self::note_reload`] takes the note back. A replaced image does not: it can be a
    /// copy of this very graph, without the rows that had left.
    ///
    /// Returns the count to give to [`Self::note_reload`] when all rows are back.
    pub fn note_eviction(&self) -> u64 {
        self.evictions.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn evictions(&self) -> u64 {
        self.evictions.load(Ordering::Acquire)
    }

    /// Whether no row is out of memory, for a caller that holds the topology lock.
    pub fn holds_every_row(&self) -> bool {
        self.evictions() == self.evictions_reloaded.load(Ordering::Acquire)
    }

    /// Note that all rows are in memory again after the eviction `noted`. An eviction since then
    /// keeps the graph incomplete.
    pub fn note_reload(&self, noted: u64) {
        self.evictions_reloaded.fetch_max(noted, Ordering::AcqRel);
    }

    /// A copy of all rows for a writer that installs it here again, and whether it is complete.
    /// The writer of an incomplete copy calls [`Self::note_eviction`] right before it installs
    /// it: a refill can have ended since, and its note would hide the rows the copy lacks.
    pub fn snapshot_to_install(&self) -> (GraphSnapshot, bool) {
        let noted = self.evictions();
        let whole = self.holds_every_row();
        let copy = self.snapshot();
        (copy, whole && noted == self.evictions())
    }

    /// Count one copy of all rows. A writer that reads the stored image of this graph whole
    /// counts it here too.
    pub fn note_whole_copy(&self) {
        self.whole_copies.fetch_add(1, Ordering::Relaxed);
    }

    /// How often all rows of this graph were copied ([`Self::snapshot`],
    /// [`Self::analysis_snapshot`], the stored image a write is staged on) since it was
    /// made. A write whose rows are known beforehand adds none.
    pub fn whole_copies(&self) -> u64 {
        self.whole_copies.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MEDULLA-DURABLE-KERNEL-R064.4: an eviction is noted under the lock that removes its rows.
    /// Noted earlier, a refill in between would take the note back before the rows are gone.
    #[test]
    fn an_eviction_that_waits_for_the_lock_is_not_noted_yet() {
        for evict in [
            (|core: &GraphCore| {
                core.evict_resident_nodes(&["a".to_string()]);
            }) as fn(&GraphCore),
            |core| {
                core.hibernate();
            },
        ] {
            let core = GraphCore::new();
            core.add_node("a".to_string(), vec![1]);
            std::thread::scope(|scope| {
                let writer = core.txn();
                let started = Arc::new(std::sync::Barrier::new(2));
                let waiting = Arc::clone(&started);
                let core = &core;
                let evictor = scope.spawn(move || {
                    waiting.wait();
                    evict(core);
                });
                started.wait();
                std::thread::sleep(std::time::Duration::from_millis(50));
                assert_eq!(core.evictions(), 0, "noted while the rows were there");
                drop(writer);
                evictor.join().unwrap();
            });
            assert_eq!(
                core.rows_image(["a"], 1).err(),
                Some(RowsImageRefusal::Evicted)
            );
        }
    }
}
