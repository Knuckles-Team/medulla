//! Facade adapter wiring the durable [`PersistenceBackend`] to medulla-core's
//! read-through seam (CONCEPT:MEDULLA-KG.storage.read-through-seam-exercised).
//!
//! medulla-core defines `ReadThrough` / `ReadThroughFactory` but must not know about
//! `PersistenceBackend` (that would invert the crate DAG). This module — in the
//! FACADE, ABOVE medulla-core — implements those medulla-core traits over a backend trait
//! object, so the dependency points the correct way (facade → medulla-core, facade →
//! backend) and no facade type leaks down into medulla-core.
//!
//! Installed once at startup via
//! `GraphRegistry::set_read_through_factory`. On a RAM miss, `GraphCore` calls
//! `ReadThrough::read_node_blob`, which routes to the backend's SYNC point-read.

use medulla_method_contract::readiness_report;
use std::sync::Arc;

use medulla_graph_durable_tier::read_through::NodeReadOutcome;
use medulla_graph_durable_tier::read_through::ReadThrough;
use medulla_graph_durable_tier::read_through::ReadThroughFactory;

use medulla_kernel::persist::sanitize;
use medulla_server_api::api::persistence::PersistenceBackend;

/// A per-graph read-through bound to one graph's sanitized durable key.
struct BackendReadThrough {
    backend: Arc<dyn PersistenceBackend>,
    /// Sanitized graph file name — the key the redb backend stores rows under.
    graph_fname: String,
}

// `medulla_core::ReadThrough` requires `Debug`, but the backend trait object is not
// Debug; print only the graph key (the backend pointer carries no useful debug).
impl std::fmt::Debug for BackendReadThrough {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackendReadThrough")
            .field("graph_fname", &self.graph_fname)
            .finish_non_exhaustive()
    }
}

impl ReadThrough for BackendReadThrough {
    fn read_node_blob(&self, node_id: &str) -> NodeReadOutcome {
        // A durable read error (writer gone, etc.) is `Unavailable`, never
        // "not found" (MEDULLA-DURABLE-KERNEL-R086.1).
        match self.backend.read_node_blocking(&self.graph_fname, node_id) {
            Ok(Some(blob)) => NodeReadOutcome::Present(blob),
            Ok(None) => NodeReadOutcome::Absent,
            Err(e) => NodeReadOutcome::Unavailable(format!("graph '{}': {}", self.graph_fname, e)),
        }
    }

    fn read_node_blobs(&self, node_ids: &[&str]) -> Vec<NodeReadOutcome> {
        match self
            .backend
            .read_nodes_blocking(&self.graph_fname, node_ids)
        {
            Ok(rows) => rows.into_iter().map(NodeReadOutcome::from_option).collect(),
            // One of them can not be read: each says for itself whether it can.
            Err(_) => node_ids.iter().map(|id| self.read_node_blob(id)).collect(),
        }
    }
}

/// Builds per-graph read-throughs over a shared backend. The factory sanitizes the
/// logical graph name to the durable key, so medulla-core stays unaware of the
/// filename-sanitization rule.
pub struct BackendReadThroughFactory {
    backend: Arc<dyn PersistenceBackend>,
}

impl BackendReadThroughFactory {
    pub fn new(backend: Arc<dyn PersistenceBackend>) -> Self {
        Self { backend }
    }
}

impl ReadThroughFactory for BackendReadThroughFactory {
    fn for_graph(&self, graph_name: &str) -> Arc<dyn ReadThrough> {
        Arc::new(BackendReadThrough {
            backend: self.backend.clone(),
            graph_fname: sanitize(graph_name),
        })
    }
}

/// A [`medulla_core::registry::GraphMaterializer`] over a [`PersistenceBackend`]
/// (CONCEPT:MEDULLA-KG.sharding.lazy-graph-catalog, DIST-P2-3): fetches ONE graph's durable material
/// (nodes/edges/semantic store) on lazy first-open by calling
/// [`PersistenceBackend::read_graph_material_blocking`]. Installed once at
/// startup when lazy startup is enabled, mirroring
/// [`BackendReadThroughFactory`] above.
pub struct BackendGraphMaterializer {
    backend: Arc<dyn PersistenceBackend>,
    /// The graphs whose load failed and has not been complete since.
    failed: parking_lot::Mutex<std::collections::BTreeSet<String>>,
}

impl BackendGraphMaterializer {
    pub fn new(backend: Arc<dyn PersistenceBackend>) -> Self {
        Self {
            backend,
            failed: parking_lot::Mutex::default(),
        }
    }

    fn remember_failure(&self, graph_name: &str, failure: &str) {
        self.failed.lock().insert(graph_name.to_string());
        let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        readiness_report::note_graph_closed(graph_name, failure, now);
        medulla_kernel::metrics::process().set_closed_graphs(&readiness_report::closed_graphs());
    }

    fn forget_failure(&self, graph_name: &str) {
        if self.failed.lock().remove(graph_name) {
            readiness_report::note_graph_open(graph_name);
            medulla_kernel::metrics::process()
                .set_closed_graphs(&readiness_report::closed_graphs());
        }
    }
}

impl medulla_core::registry::GraphMaterializer for BackendGraphMaterializer {
    fn materialize(&self, graph_name: &str) -> Option<medulla_core::registry::GraphMaterial> {
        let fname = sanitize(graph_name);
        match self.backend.read_graph_material_blocking(&fname) {
            Ok(material) => {
                self.forget_failure(graph_name);
                material
            }
            Err(e) => {
                self.remember_failure(graph_name, &e.to_string());
                tracing::warn!(
                    "lazy-open materialize failed for graph '{}': {}",
                    graph_name,
                    e
                );
                None
            }
        }
    }

    fn load_failed(&self, graph_name: &str) -> bool {
        self.failed.lock().contains(graph_name)
    }

    fn note_failed_load(&self, graph_name: &str) {
        self.remember_failure(graph_name, "LOAD_PANICKED");
    }

    fn forget_load(&self, graph_name: &str) {
        self.forget_failure(graph_name);
    }

    /// Bounded-page override (CONCEPT:MEDULLA-KG.sharding.paged-lazy-open, L38 "paged adjacency") — routes to
    /// [`PersistenceBackend::read_graph_material_page_blocking`] instead of
    /// inheriting the trait's own default (which would call [`materialize`](Self::materialize)
    /// above and slice in memory). Only the redb backend gives this a genuinely
    /// bounded SOURCE fetch today; any other backend still gets a correct — just
    /// not SOURCE-bounded — page via that method's own default fallback.
    fn materialize_page(
        &self,
        graph_name: &str,
        cursor: Option<medulla_core::registry::MaterializeCursor>,
        page_size: usize,
    ) -> Option<medulla_core::registry::MaterialPage> {
        let fname = sanitize(graph_name);
        match self
            .backend
            .read_graph_material_page_blocking(&fname, cursor, page_size)
        {
            Ok(page) => {
                // A page that is not the last one says nothing about the rows after it.
                if page.as_ref().is_none_or(|page| page.next_cursor.is_none()) {
                    self.forget_failure(graph_name);
                }
                page
            }
            Err(e) => {
                self.remember_failure(graph_name, &e.to_string());
                tracing::warn!(
                    "paged lazy-open materialize_page failed for graph '{}': {}",
                    graph_name,
                    e
                );
                None
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::Mutex;

    struct ProbeBackend {
        reply: Result<Option<Vec<u8>>, String>,
        calls: Mutex<Vec<(String, String)>>,
    }

    #[async_trait::async_trait]
    impl PersistenceBackend for ProbeBackend {
        fn read_node_blocking(
            &self,
            graph_fname: &str,
            node_id: &str,
        ) -> Result<Option<Vec<u8>>, String> {
            self.calls
                .lock()
                .unwrap()
                .push((graph_fname.to_owned(), node_id.to_owned()));
            self.reply.clone()
        }

        fn shutdown(&self) {}
    }

    /// A backend whose graph material fails while `fails` is set, and is absent otherwise. A page
    /// size of 1 answers a first page that is not the last one.
    struct MaterialBackend {
        fails: std::sync::atomic::AtomicBool,
    }

    #[async_trait::async_trait]
    impl PersistenceBackend for MaterialBackend {
        fn read_graph_material_blocking(
            &self,
            _graph_fname: &str,
        ) -> Result<Option<medulla_core::registry::GraphMaterial>, String> {
            if self.fails.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("NODE_UNREADABLE: one row".to_owned());
            }
            Ok(None)
        }

        fn read_graph_material_page_blocking(
            &self,
            graph_fname: &str,
            cursor: Option<medulla_core::registry::MaterializeCursor>,
            page_size: usize,
        ) -> Result<Option<medulla_core::registry::MaterialPage>, String> {
            if page_size == 1 && cursor.is_none() {
                return Ok(Some(medulla_core::registry::MaterialPage {
                    next_cursor: Some(medulla_core::registry::MaterializeCursor::default()),
                    ..Default::default()
                }));
            }
            self.read_graph_material_blocking(graph_fname)
                .map(|_| Some(medulla_core::registry::MaterialPage::default()))
        }

        fn shutdown(&self) {}
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.14
    #[test]
    fn a_failed_load_is_told_from_an_absent_graph() {
        use medulla_core::registry::GraphMaterializer;

        let backend = Arc::new(MaterialBackend {
            fails: std::sync::atomic::AtomicBool::new(true),
        });
        let materializer = BackendGraphMaterializer::new(backend.clone());
        assert!(!materializer.load_failed("kept"));
        assert!(materializer.materialize_page("kept", None, 10).is_none());
        assert!(materializer.load_failed("kept"));
        assert!(!materializer.load_failed("other"));

        backend
            .fails
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let next = Some(medulla_core::registry::MaterializeCursor::default());
        assert!(materializer.materialize_page("kept", None, 1).is_some());
        assert!(
            materializer.load_failed("kept"),
            "a first page says nothing about the rows after it"
        );
        assert!(materializer.materialize_page("kept", next, 1).is_some());
        assert!(!materializer.load_failed("kept"));

        backend
            .fails
            .store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(materializer.materialize("kept").is_none());
        assert!(materializer.load_failed("kept"));
        materializer.forget_load("kept");
        assert!(!materializer.load_failed("kept"));
    }

    #[derive(Clone, Default)]
    struct CapturedWarnings(Arc<Mutex<Vec<u8>>>);

    impl Write for CapturedWarnings {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.7
    #[test]
    fn backend_failure_is_not_absence_evidence() {
        let committed_bytes = vec![0, 255, 7, 0];
        // MEDULLA-DURABLE-KERNEL-R086.1 replaced the warn-and-`None` branch:
        // a backend error is the typed `Unavailable` arm, never `Absent`.
        for (reply, expected) in [
            (
                Err("durable read unavailable".to_owned()),
                NodeReadOutcome::Unavailable(format!(
                    "graph '{}': durable read unavailable",
                    sanitize("scope/alpha")
                )),
            ),
            (Ok(None), NodeReadOutcome::Absent),
            (
                Ok(Some(committed_bytes.clone())),
                NodeReadOutcome::Present(committed_bytes.clone()),
            ),
        ] {
            let backend = Arc::new(ProbeBackend {
                reply,
                calls: Mutex::new(Vec::new()),
            });
            let factory = BackendReadThroughFactory::new(backend.clone());
            let logical_graph = "scope/alpha";
            let node_id = "node-a";
            let adapter = factory.for_graph(logical_graph);
            let captured = CapturedWarnings::default();
            let writer = captured.clone();
            let subscriber = tracing_subscriber::fmt()
                .with_ansi(false)
                .without_time()
                .with_max_level(tracing::Level::WARN)
                .with_writer(move || writer.clone())
                .finish();

            let observed =
                tracing::subscriber::with_default(subscriber, || adapter.read_node_blob(node_id));
            assert_eq!(observed, expected);
            assert_eq!(
                *backend.calls.lock().unwrap(),
                vec![(sanitize(logical_graph), node_id.to_owned())]
            );
            let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
            assert!(
                log.is_empty(),
                "the typed outcome replaces the warning: {log}"
            );
        }
    }
}
