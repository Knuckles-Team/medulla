use super::*;

impl GraphCore {
    // ── Graph Forking ────────────────────────────────────────────────────

    /// Deep-clone into a new, independent LIVE graph (fresh locks).
    pub fn fork(&self) -> GraphCore {
        let image = self.image();
        let topo = image.topo.read();
        let copy = Image {
            version: 0.into(),
            topo: Arc::new(RwLock::new(topo.clone())),
            node_properties: image
                .node_properties
                .iter()
                .map(|entry| (entry.key().clone(), entry.value().clone()))
                .collect(),
            edge_properties: image
                .edge_properties
                .iter()
                .map(|entry| (entry.key().clone(), entry.value().clone()))
                .collect(),
            semantic_store: Arc::new(RwLock::new(image.semantic_store.read().clone())),
            schema_sources: RwLock::new(Arc::clone(&image.schema_sources.read())),
            // What is kept while a request works on its own copy is kept for this graph.
            rights_mark: Arc::clone(&image.rights_mark),
            bloom_complete: true.into(),
            ..Image::empty()
        };
        let filter = medulla_graph_durable_tier::bloom::NodeBloomFilter::new(
            copy.node_properties.len(),
            0.01,
        );
        for row in &copy.node_properties {
            filter.insert(row.key());
        }
        *copy.node_bloom.write() = filter;
        let mut fork = Self::with_image(copy);
        fork.names_policy = self.names_policy().into();
        fork.ledger = Mutex::new(self.ledger.lock().clone());
        self.copy_fork_schema(&mut fork);
        fork.ledger_dropped_total = std::sync::atomic::AtomicU64::new(
            self.ledger_dropped_total
                .load(std::sync::atomic::Ordering::Relaxed),
        );
        fork
    }

    fn copy_fork_schema(&self, fork: &mut GraphCore) {
        fork.schema_refs = self
            .schema_refs
            .iter()
            .map(|entry| (entry.key().clone(), *entry.value()))
            .collect();
    }
}
