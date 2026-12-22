use super::*;

impl GraphCore {
    pub fn get_nodes_arc(&self) -> Vec<(String, Arc<Vec<u8>>)> {
        self.node_properties
            .iter()
            .map(|e| (e.key().clone(), e.value().clone()))
            .collect()
    }

    pub fn get_node_properties(&self, node_id: &str) -> Option<Vec<u8>> {
        if let Some(a) = self.node_properties.get(node_id) {
            return Some((**a).clone());
        }
        // A durable node may have been
        // evicted from RAM to bound memory (CONCEPT:MEDULLA-KG.storage.read-through-seam-exercised); fetch its stored
        // blob from the durable tier so an evicted node still reads back correctly.
        // Without an installed read-through this is a genuine absence.
        self.read_through_get(node_id)
    }

    /// Consult the durable read-through on a RAM miss (CONCEPT:MEDULLA-KG.storage.read-through-seam-exercised). Returns
    /// the node's stored property blob from the durable tier, or `None` when no
    /// read-through is attached (default model) or the node is genuinely absent.
    /// Kept lock-scoped: the read-through guard is cloned out and released BEFORE
    /// the (possibly blocking) durable point-read so it never holds the lock across
    /// I/O. Serve-only — it does NOT repopulate RAM, so a full scan over evicted
    /// nodes cannot re-grow the resident set past the cap (memory stays bounded).
    pub(super) fn read_through_get(&self, node_id: &str) -> Option<Vec<u8>> {
        match self.read_through_outcome(node_id) {
            medulla_graph_durable_tier::read_through::NodeReadOutcome::Present(blob) => Some(blob),
            medulla_graph_durable_tier::read_through::NodeReadOutcome::Absent => None,
            medulla_graph_durable_tier::read_through::NodeReadOutcome::Unavailable(reason) => {
                crate::unreadable::unavailable(node_id, &reason);
                None
            }
        }
    }

    /// Like `get_node_properties`, but a durable-tier fault is an error, never
    /// an absent node (MEDULLA-DURABLE-KERNEL-R086.1).
    pub fn get_node_properties_checked(
        &self,
        node_id: &str,
    ) -> Result<Option<Vec<u8>>, medulla_graph_durable_tier::read_through::ReadThroughError> {
        if let Some(a) = self.node_properties.get(node_id) {
            return Ok(Some((**a).clone()));
        }
        match self.read_through_outcome(node_id) {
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

    /// Whether a row `node_id` is there, in memory or only in the durable store. A row the store
    /// holds and can not read is there; a store that does not answer refuses
    /// (MEDULLA-DURABLE-KERNEL-R086.13).
    pub fn is_stored(&self, node_id: &str) -> Result<bool, String> {
        use medulla_graph_durable_tier::read_through::NodeReadOutcome;
        if self.node_properties.contains_key(node_id) || self.has_node(node_id) {
            return Ok(true);
        }
        match self.read_through_outcome(node_id) {
            NodeReadOutcome::Present(_) => Ok(true),
            NodeReadOutcome::Absent => Ok(false),
            NodeReadOutcome::Unavailable(reason) => crate::unreadable::stored(node_id, &reason),
        }
    }

    fn read_through_outcome(
        &self,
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
        if self
            .bloom_complete
            .load(std::sync::atomic::Ordering::Acquire)
            && !self.node_bloom.read().might_contain(node_id)
        {
            return medulla_graph_durable_tier::read_through::NodeReadOutcome::Absent;
        }
        rt.read_node_blob(node_id)
    }

    /// Mark `node_bloom` as reflecting the COMPLETE known durable node-id set for
    /// this graph (CONCEPT:MEDULLA-KG.storage.bloom-negative-lookup-guard). Called by the registry once a
    /// full/eager load or the FINAL page of a paged-lazy-open has replayed every
    /// durable node through `add_node` — before that point `read_through_get`
    /// never gates on the filter, so an in-progress paged open cannot regress.
    #[doc(hidden)]
    pub fn mark_bloom_complete(&self) {
        self.bloom_complete
            .store(true, std::sync::atomic::Ordering::Release);
    }

    pub fn node_count(&self) -> usize {
        self.topo.read().node_map.len()
    }

    /// Return all node IDs without properties (lightweight enumeration).
    pub fn node_ids(&self) -> Vec<String> {
        self.topo.read().node_map.keys().cloned().collect()
    }

    // ── Edge CRUD ────────────────────────────────────────────────────────
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, Weak};

    #[derive(Debug)]
    struct LockCheckingStore {
        core: Weak<GraphCore>,
        calls: Mutex<Vec<String>>,
    }

    impl medulla_graph_durable_tier::read_through::ReadThrough for LockCheckingStore {
        fn read_node_blob(
            &self,
            node_id: &str,
        ) -> medulla_graph_durable_tier::read_through::NodeReadOutcome {
            let core = self.core.upgrade().expect("graph remains alive");
            assert!(
                core.read_through.try_write().is_some(),
                "the seam lock must be released before durable access"
            );
            self.calls.lock().unwrap().push(node_id.to_owned());
            medulla_graph_durable_tier::read_through::NodeReadOutcome::from_option(match node_id {
                "cold" => Some(vec![0, 255, 7]),
                "not-yet-loaded" => Some(vec![9, 0, 128]),
                _ => None,
            })
        }
    }

    #[derive(Debug)]
    struct OutcomeStore;

    impl medulla_graph_durable_tier::read_through::ReadThrough for OutcomeStore {
        fn read_node_blob(
            &self,
            node_id: &str,
        ) -> medulla_graph_durable_tier::read_through::NodeReadOutcome {
            use medulla_graph_durable_tier::read_through::NodeReadOutcome;
            match node_id {
                "present" => NodeReadOutcome::Present(vec![4, 2]),
                "down" => NodeReadOutcome::Unavailable("writer gone".to_owned()),
                _ => NodeReadOutcome::Absent,
            }
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.1
    #[test]
    fn read_through_model_outcomes() {
        use medulla_graph_durable_tier::read_through::{NodeReadOutcome, ReadThroughError};
        let core = GraphCore::new();
        core.set_read_through(Arc::new(OutcomeStore));
        assert_eq!(
            core.get_node_properties_checked("present"),
            Ok(Some(vec![4, 2]))
        );
        assert_eq!(core.get_node_properties_checked("missing"), Ok(None));
        assert_eq!(
            core.get_node_properties_checked("down"),
            Err(ReadThroughError {
                node_id: "down".to_owned(),
                reason: "writer gone".to_owned(),
            })
        );
        assert_ne!(
            NodeReadOutcome::Unavailable("writer gone".to_owned()),
            NodeReadOutcome::Absent
        );
        // The in-process `Option` form keeps claiming no durability.
        assert_eq!(core.get_node_properties("present"), Some(vec![4, 2]));
        assert_eq!(core.get_node_properties("down"), None);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.13
    #[test]
    fn a_failed_read_refuses_the_commit_of_its_request() {
        let core = GraphCore::new();
        core.set_read_through(Arc::new(OutcomeStore));
        let commit_after = |id: &str| {
            medulla_semantic_index::unreadable::refuse_if_read(|| {
                let _ = core.get_node_properties(id);
                crate::unreadable::refuse_commit()
            })
            .expect("no vectors are read")
        };
        assert!(commit_after("present").is_ok());
        assert!(commit_after("missing").is_ok());
        assert!(commit_after("down").is_err());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R064.4
    #[test]
    fn an_evicted_row_is_still_read_after_a_write_replaced_the_image() {
        let core = GraphCore::new();
        core.set_read_through(Arc::new(OutcomeStore));
        core.add_node("present".to_owned(), vec![4, 2]);
        core.add_node("hot".to_owned(), vec![1]);
        core.evict_resident_nodes(&["present".to_owned()]);
        // What the projection of a change envelope does: a copy of the graph, changed, comes back.
        core.install_committed_snapshot(core.snapshot(), 1).unwrap();
        assert_eq!(core.get_node_properties("present"), Some(vec![4, 2]));
        assert_eq!(core.get_node_properties("missing"), None);
    }

    #[test]
    fn evicted_reads_release_the_seam_and_never_repopulate_residency() {
        let core = Arc::new(GraphCore::new());
        core.add_node("hot".to_owned(), vec![1, 2]);
        core.add_node("cold".to_owned(), vec![0, 255, 7]);
        let store = Arc::new(LockCheckingStore {
            core: Arc::downgrade(&core),
            calls: Mutex::new(Vec::new()),
        });
        core.set_read_through(store.clone());
        assert_eq!(core.get_node_properties("hot"), Some(vec![1, 2]));
        assert!(store.calls.lock().unwrap().is_empty());

        assert_eq!(core.evict_resident_nodes(&["cold".to_owned()]), 1);
        let resident_count = core.node_properties.len();
        assert_eq!(resident_count, 1);
        for _ in 0..3 {
            assert_eq!(core.get_node_properties("cold"), Some(vec![0, 255, 7]));
            assert_eq!(core.node_properties.len(), resident_count);
            assert!(!core.node_properties.contains_key("cold"));
        }

        // An incomplete identity set cannot suppress a durable read for a node
        // not yet added to the Bloom filter during paged recovery.
        assert_eq!(
            core.get_node_properties("not-yet-loaded"),
            Some(vec![9, 0, 128])
        );
        assert_eq!(core.node_properties.len(), resident_count);
        assert_eq!(core.get_node_properties("absent"), None);
        // Recovery now accounts for the remaining durable identity before
        // declaring the Bloom set complete; the projection stays evicted.
        core.add_node("not-yet-loaded".to_owned(), vec![9, 0, 128]);
        assert_eq!(core.evict_resident_nodes(&["not-yet-loaded".to_owned()]), 1);
        assert_eq!(core.node_properties.len(), resident_count);
        core.mark_bloom_complete();
        assert_eq!(core.get_node_properties("cold"), Some(vec![0, 255, 7]));
        assert_eq!(core.get_node_properties("absent"), None);
        assert_eq!(core.node_properties.len(), resident_count);
        assert_eq!(
            *store.calls.lock().unwrap(),
            ["cold", "cold", "cold", "not-yet-loaded", "absent", "cold"]
        );
    }
}
