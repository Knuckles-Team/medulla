//! A graph's stored vectors as ONE caller may see them (EH-396, EH-397): the
//! graph ACL is checked when the view is opened, and every row is re-checked
//! against the caller's row-level security before its vector is read or it is
//! reported by a probe. A learned artefact is therefore fitted and evaluated
//! only on rows the caller could already read.

use std::sync::Arc;

use medulla_decision_statistical_types::decision::statistical::errors::StatisticalErrorCode;
use medulla_graph_core::graph::GraphCore;

use super::stat_support::readable_graph;
use medulla_isolation::isolation::IsolationLayer;

/// Over-fetch factor of a visibility-filtered probe.
const PROBE_OVERFETCH: usize = 4;

/// The stored vectors of one graph, as the caller may see them.
pub struct GraphVectors {
    core: Arc<GraphCore>,
    isolation: IsolationLayer,
    caller: String,
    embedder: Option<Arc<dyn medulla_semantic_index::semantic::EmbeddingProvider>>,
}

impl GraphVectors {
    /// A view of `core` as `caller` may see it.
    pub fn from_parts(core: Arc<GraphCore>, isolation: IsolationLayer, caller: String) -> Self {
        Self {
            core,
            isolation,
            caller,
            embedder: None,
        }
    }

    /// The view with the program-text embedder its composition holds.
    pub async fn with_embedder_of(
        mut self,
        state: &Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    ) -> Result<Self, String> {
        self.embedder = Some(super::program_embedding::embedder_of(state).await?);
        Ok(self)
    }

    /// The program-text embedder: the composition's, else one built from the declared settings.
    pub fn embedder(
        &self,
    ) -> Result<Arc<dyn medulla_semantic_index::semantic::EmbeddingProvider>, String> {
        match &self.embedder {
            Some(held) => Ok(held.clone()),
            None => Ok(Arc::new(
                super::program_embedding::SpacedEmbedder::configured()?,
            )),
        }
    }

    /// The graph the view reads.
    pub fn core(&self) -> &Arc<GraphCore> {
        &self.core
    }

    /// A node's stored properties, or `None` when the node is absent or the
    /// caller may not see it (the two are indistinguishable by design).
    pub fn visible_properties(&self, id: &str) -> Option<serde_json::Value> {
        if !self.visible(id) {
            return None;
        }
        self.core
            .get_node_properties(id)
            .and_then(|blob| rmp_serde::from_slice(&blob).ok())
    }

    /// Whether the store may hold vectors of `space_digest`: a store that
    /// declares a space must declare exactly that one.
    pub fn admits_space(&self, space_digest: &str) -> bool {
        self.core
            .semantic_store
            .read()
            .space()
            .is_none_or(|space| space.digest == space_digest)
    }

    /// The digest of the declared space, if the store declares one.
    pub fn space_digest(&self) -> Option<String> {
        self.core
            .semantic_store
            .read()
            .space()
            .map(|space| space.digest.clone())
    }

    /// Declare `space` when the store declares none. A store that already
    /// declares a space keeps it: the evaluation then admits only that one.
    pub fn ensure_space(
        &self,
        space: &medulla_index_types::embedding::EmbeddingSpaceRef,
    ) -> Result<(), String> {
        let mut store = self.core.semantic_store.write();
        if store.space().is_some() {
            return Ok(());
        }
        store.declare_space(space.clone())
    }

    /// The store's vector width.
    pub fn dimensions(&self) -> usize {
        self.core.semantic_store.read().dim()
    }

    /// The generation's width: its rows' width, or, before it holds a row, the
    /// width of the space it declares; 0 when it has neither.
    pub fn generation_dimensions(&self) -> usize {
        let store = self.core.semantic_store.read();
        match store.dim() {
            0 => store.space().map_or(0, |space| space.dimensions),
            width => width,
        }
    }

    /// The graph's mutation version when the view was opened.
    pub fn version(&self) -> u64 {
        self.core.version()
    }

    /// How many rows the store embeds.
    pub(super) fn embedded(&self) -> u64 {
        self.core.semantic_store.read().len() as u64
    }

    #[cfg(feature = "security")]
    fn visible(&self, id: &str) -> bool {
        self.core.get_node_properties(id).is_some_and(|blob| {
            self.isolation.can_see_row(
                &self.caller,
                &medulla_graph_core::rls::row_visibility(&blob),
            )
        })
    }

    #[cfg(not(feature = "security"))]
    fn visible(&self, id: &str) -> bool {
        let _ = (&self.isolation, &self.caller);
        self.core.get_node_properties(id).is_some()
    }

    /// A visible unit's stored vector; `None` when invisible or unembedded.
    fn vector(&self, id: &str) -> Option<Vec<f64>> {
        if !self.visible(id) {
            return None;
        }
        let vector = self.core.semantic_store.read().get_embedding(id)?;
        Some(vector.into_iter().map(f64::from).collect())
    }

    /// A visible unit's stored vector at its stored width; `None` when
    /// invisible or unembedded.
    pub fn stored_vector(&self, id: &str) -> Option<Vec<f32>> {
        if !self.visible(id) {
            return None;
        }
        self.core.semantic_store.read().get_embedding(id)
    }

    /// The visible stored vectors of `ids`, in order, skipping the rest.
    pub fn vectors(&self, ids: impl Iterator<Item = String>) -> Vec<Vec<f64>> {
        ids.filter_map(|id| self.vector(&id)).collect()
    }

    /// The ids of every node the caller may see, in byte order.
    pub fn node_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .core
            .node_ids()
            .into_iter()
            .filter(|id| self.visible(id))
            .collect();
        ids.sort();
        ids
    }

    /// The text a node is embedded from: its `text`, else its `name`, else its id.
    pub fn node_text(&self, id: &str) -> String {
        let props: Option<serde_json::Value> = self
            .core
            .get_node_properties(id)
            .and_then(|blob| rmp_serde::from_slice(&blob).ok());
        ["text", "name"]
            .iter()
            .find_map(|key| props.as_ref()?.get(key)?.as_str().map(str::to_string))
            .unwrap_or_else(|| id.to_string())
    }

    /// Store `vector` as the embedding of a visible node.
    pub fn store_embedding(&self, id: &str, vector: Vec<f32>) -> Result<(), String> {
        if !self.visible(id) {
            return Err(format!("node {id} is not visible to the caller"));
        }
        self.core
            .semantic_store
            .write()
            .add_embedding(id.to_string(), vector)
            .map_err(|error| error.to_string())?;
        // The write bypasses the dispatch shell, so nothing else stamps this
        // graph: bump the OCC write version like every committed write does
        // (`GraphCore::mark_dirty`). The RLS projection cache keys its copied
        // semantic store on (actor, `version()`); without the bump a cached
        // projection keeps serving the store as it was when first built, so a
        // later Discover reads the copied (empty) embeddings.
        self.core.mark_dirty();
        Ok(())
    }

    /// The top `k` VISIBLE rows for `query` whose node `allow` keeps; empty for a query of
    /// another width. `allow` sees the node's stored properties.
    pub fn probe_filtered(
        &self,
        query: &[f32],
        k: usize,
        allow: impl Fn(&serde_json::Value) -> bool,
    ) -> Vec<(String, f32)> {
        if query.len() != self.dimensions() {
            return Vec::new();
        }
        let hits = self
            .core
            .semantic_store
            .read()
            .semantic_search(query, k.saturating_mul(PROBE_OVERFETCH));
        hits.into_iter()
            .filter(|(id, _)| self.visible_properties(id).is_some_and(|node| allow(&node)))
            .take(k)
            .collect()
    }

    /// The top `k` VISIBLE rows for `query`; empty for a query of another width.
    pub fn probe(&self, query: &[f32], k: usize) -> Vec<(String, f32)> {
        if query.len() != self.dimensions() {
            return Vec::new();
        }
        let hits = self
            .core
            .semantic_store
            .read()
            .semantic_search(query, k.saturating_mul(PROBE_OVERFETCH));
        hits.into_iter()
            .filter(|(id, _)| self.visible(id))
            .take(k)
            .collect()
    }
}

/// `graph`, ACL-checked for `agent_id`, as that caller may see it.
pub async fn graph_vectors(
    state: &Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    agent_id: &str,
    graph: &str,
) -> Result<GraphVectors, String> {
    let (core, isolation) = readable_graph(
        state,
        agent_id,
        graph,
        StatisticalErrorCode::ParameterInvalid,
    )
    .await?;
    GraphVectors {
        core,
        isolation,
        caller: agent_id.to_string(),
        embedder: None,
    }
    .with_embedder_of(state)
    .await
}
