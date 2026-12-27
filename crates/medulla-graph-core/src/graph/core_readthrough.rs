use super::*;
use std::sync::atomic::Ordering;

/// What a rule about who may read a row finds under its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoredRow {
    /// The graph has no such row.
    Absent,
    /// The graph names the row and does not give its content. Nobody reads it.
    Unreadable,
    /// The content of the row.
    Row(Vec<u8>),
}

impl GraphCore {
    pub fn get_nodes_arc(&self) -> Vec<(String, Arc<Vec<u8>>)> {
        self.image()
            .node_properties
            .iter()
            .map(|e| (e.key().clone(), e.value().clone()))
            .collect()
    }

    pub fn get_node_properties(&self, node_id: &str) -> Option<Vec<u8>> {
        let image = self.image();
        if let Some(a) = image.node_properties.get(node_id) {
            return Some((**a).clone());
        }
        // A durable node may have been
        // evicted from RAM to bound memory (CONCEPT:MEDULLA-KG.storage.read-through-seam-exercised); fetch its stored
        // blob from the durable tier so an evicted node still reads back correctly.
        // Without an installed read-through this is a genuine absence.
        self.read_through_get(&image, node_id)
    }

    /// Consult the durable read-through on a RAM miss (CONCEPT:MEDULLA-KG.storage.read-through-seam-exercised). Returns
    /// the node's stored property blob from the durable tier, or `None` when no
    /// read-through is attached (default model) or the node is genuinely absent.
    /// Kept lock-scoped: the read-through guard is cloned out and released BEFORE
    /// the (possibly blocking) durable point-read so it never holds the lock across
    /// I/O. Serve-only — it does NOT repopulate RAM, so a full scan over evicted
    /// nodes cannot re-grow the resident set past the cap (memory stays bounded).
    pub(super) fn read_through_get(&self, image: &Image, node_id: &str) -> Option<Vec<u8>> {
        match self.read_through_outcome(image, node_id) {
            medulla_graph_durable_tier::read_through::NodeReadOutcome::Present(blob) => Some(blob),
            medulla_graph_durable_tier::read_through::NodeReadOutcome::Absent => None,
            medulla_graph_durable_tier::read_through::NodeReadOutcome::Unavailable(reason) => {
                crate::unreadable::unavailable(node_id, &reason);
                None
            }
        }
    }

    /// The properties of every node that `node_id` has an edge to. A fault of the durable tier is
    /// an error; a node without edges, or an unknown one, has none.
    pub fn linked_rows(&self, node_id: &str) -> Result<Vec<Vec<u8>>, String> {
        let mut rows = Vec::new();
        for target in self.get_successors(node_id).unwrap_or_default() {
            let row = self
                .get_node_properties_checked(&target)
                .map_err(|error| error.to_string())?;
            rows.extend(row);
        }
        Ok(rows)
    }

    /// Like `get_node_properties`, but a durable-tier fault is an error, never
    /// an absent node (MEDULLA-DURABLE-KERNEL-R086.1).
    pub fn get_node_properties_checked(
        &self,
        node_id: &str,
    ) -> Result<Option<Vec<u8>>, medulla_graph_durable_tier::read_through::ReadThroughError> {
        let image = self.image();
        if let Some(a) = image.node_properties.get(node_id) {
            return Ok(Some((**a).clone()));
        }
        match self.read_through_outcome(&image, node_id) {
            medulla_graph_durable_tier::read_through::NodeReadOutcome::Present(blob) => {
                Ok(Some(blob))
            }
            medulla_graph_durable_tier::read_through::NodeReadOutcome::Absent => Ok(None),
            medulla_graph_durable_tier::read_through::NodeReadOutcome::Unavailable(reason) => {
                Err(medulla_graph_durable_tier::read_through::ReadThroughError {
                    node_id: node_id.to_owned(),
                    reason,
                })
            }
        }
    }

    /// [`Self::get_node_properties_checked`] of `node_ids`, in their order. The rows that are not
    /// in memory are one read of the durable tier.
    pub fn get_nodes_properties_checked(
        &self,
        node_ids: &[&str],
    ) -> Result<Vec<Option<Vec<u8>>>, medulla_graph_durable_tier::read_through::ReadThroughError>
    {
        let image = self.image();
        use medulla_graph_durable_tier::read_through::{NodeReadOutcome, ReadThroughError};
        let held = |id: &&str| image.node_properties.get(*id).map(|row| (**row).clone());
        let mut rows: Vec<Option<Vec<u8>>> = node_ids.iter().map(held).collect();
        let Some(tier) = self.read_through.read().clone() else {
            return Ok(rows);
        };
        let missed: Vec<usize> = (0..node_ids.len())
            .filter(|at| rows[*at].is_none() && !self.is_known_absent(&image, node_ids[*at]))
            .collect();
        if missed.is_empty() {
            return Ok(rows);
        }
        let ids: Vec<&str> = missed.iter().map(|at| node_ids[*at]).collect();
        for (at, outcome) in missed.into_iter().zip(tier.read_node_blobs(&ids)) {
            rows[at] = match outcome {
                NodeReadOutcome::Present(row) => Some(row),
                NodeReadOutcome::Absent => None,
                NodeReadOutcome::Unavailable(reason) => {
                    return Err(ReadThroughError {
                        node_id: node_ids[at].to_owned(),
                        reason,
                    })
                }
            };
        }
        Ok(rows)
    }

    /// The row `node_id`, for a rule about who may read it (MEDULLA-IDENTITY-R944). A row the
    /// graph names and whose content does not come is [`StoredRow::Unreadable`] and never absent.
    pub fn stored_row(&self, node_id: &str) -> StoredRow {
        let image = self.image();
        if let Some(row) = image.node_properties.get(node_id) {
            return StoredRow::Row((**row).clone());
        }
        let named = image.topo.read().node_map.contains_key(node_id);
        match self.get_node_properties_checked(node_id) {
            Ok(Some(row)) => StoredRow::Row(row),
            Ok(None) if !named => StoredRow::Absent,
            Ok(None) => StoredRow::Unreadable,
            Err(error) => {
                crate::unreadable::unavailable(node_id, &error.reason);
                StoredRow::Unreadable
            }
        }
    }

    /// Whether a row `node_id` is there, in memory or only in the durable store. A row the store
    /// holds and can not read is there; a store that does not answer refuses
    /// (MEDULLA-DURABLE-KERNEL-R086.13).
    pub fn is_stored(&self, node_id: &str) -> Result<bool, String> {
        let image = self.image();
        use medulla_graph_durable_tier::read_through::NodeReadOutcome;
        if image.node_properties.contains_key(node_id) || self.has_node(node_id) {
            return Ok(true);
        }
        match self.read_through_outcome(&image, node_id) {
            NodeReadOutcome::Present(_) => Ok(true),
            NodeReadOutcome::Absent => Ok(false),
            NodeReadOutcome::Unavailable(reason) => crate::unreadable::stored(node_id, &reason),
        }
    }

    fn read_through_outcome(
        &self,
        image: &Image,
        node_id: &str,
    ) -> medulla_graph_durable_tier::read_through::NodeReadOutcome {
        let Some(rt) = self.read_through.read().clone() else {
            return medulla_graph_durable_tier::read_through::NodeReadOutcome::Absent;
        };
        // CONCEPT:MEDULLA-KG.storage.bloom-negative-lookup-guard — only trust a bloom "no"
        // once `node_bloom` reflects the COMPLETE durable node-id set (never during
        // a paged-lazy-open still in progress: CONCEPT:MEDULLA-KG.sharding.paged-lazy-open); a not-yet-
        // paged-in-but-durable node would otherwise be wrongly reported absent. When
        // incomplete this is a no-op guard and behavior is byte-for-byte the
        // pre-bloom original: every miss falls through to the durable point-read.
        if self.is_known_absent(image, node_id) {
            return medulla_graph_durable_tier::read_through::NodeReadOutcome::Absent;
        }
        rt.read_node_blob(node_id)
    }

    /// Whether the filter over all stored ids is complete and does not hold `node_id`.
    fn is_known_absent(&self, image: &Image, node_id: &str) -> bool {
        if image.is_closed() && image.bloom_complete.load(Ordering::Acquire) {
            // The store has the rows of the image that followed.
            return !image.topo.read().node_map.contains_key(node_id);
        }
        image.bloom_complete.load(Ordering::Acquire)
            && !image.node_bloom.read().might_contain(node_id)
    }

    /// Mark `node_bloom` as reflecting the COMPLETE known durable node-id set for
    /// this graph (CONCEPT:MEDULLA-KG.storage.bloom-negative-lookup-guard). Called by the registry once a
    /// full/eager load or the FINAL page of a paged-lazy-open has replayed every
    /// durable node through `add_node` — before that point `read_through_get`
    /// never gates on the filter, so an in-progress paged open cannot regress.
    #[doc(hidden)]
    pub fn mark_bloom_complete(&self) {
        let image = self.image();
        image
            .bloom_complete
            .store(true, std::sync::atomic::Ordering::Release);
    }

    pub fn node_count(&self) -> usize {
        self.image().topo.read().node_map.len()
    }

    /// Return all node IDs without properties (lightweight enumeration).
    pub fn node_ids(&self) -> Vec<String> {
        self.image().topo.read().node_map.keys().cloned().collect()
    }

    // ── Edge CRUD ────────────────────────────────────────────────────────
}
