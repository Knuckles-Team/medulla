//! The port `Discover` reads drift and adapter evidence through
//! (MEDULLA-FEDERATED-QUERY-R089.7).
//!
//! The decision engine owns the drift monitor (MEDULLA-DECISION-ENGINE-R174.8) and the
//! scoped query adapter (MEDULLA-DECISION-ENGINE-R174.7). The retrieval verdict never
//! depends on those crates: it reads one [`DiscoverSignals`] implementation installed at
//! server start, and a response reads it once so no response mixes generations.

use std::sync::{Arc, OnceLock};

/// The adapter digest a verdict names when no adapter re-aimed the probe.
pub const BASE_ADAPTER: &str = "base";

/// One read of the drift and adapter evidence for the shards a query touches.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SignalsReading {
    /// Shards whose drift signal is firing.
    pub firing_shards: Vec<String>,
    /// Each candidate shard and the generation it serves.
    pub shard_generations: Vec<(String, u64)>,
    /// Digest of the active adapter, `None` when the base space answered.
    pub adapter_digest: Option<String>,
}

/// One written vector, as the commit path reports it to the drift monitors.
#[derive(Debug, Clone, Copy)]
pub struct WrittenVector<'a> {
    /// The verified carrier's tenant scope; monitors are never shared across tenants.
    pub tenant: &'a str,
    /// The graph the vector was committed to.
    pub graph: &'a str,
    /// The shard that stores the graph.
    pub shard: u32,
    /// The node the vector belongs to.
    pub node_id: &'a str,
    /// The node's type.
    pub node_type: &'a str,
    /// The embedding that was committed.
    pub vector: &'a [f32],
    /// The text tokens of the node.
    pub tokens: &'a [String],
    /// The graph version the write committed at.
    pub version: u64,
}

/// Drift and adapter evidence, read once per `Discover` response, and the write feed
/// that keeps it current.
pub trait DiscoverSignals: Send + Sync {
    /// Read the evidence for the caller's graph under the caller's tenant.
    fn read(&self, tenant: &str, graph: &str) -> SignalsReading;

    /// One committed embedding write (the write commit path of
    /// MEDULLA-DECISION-ENGINE-R174.8.3).
    fn observe_write(&self, write: &WrittenVector<'_>);
}

static SIGNALS: OnceLock<Arc<dyn DiscoverSignals>> = OnceLock::new();

/// Install the signal source, once, at server start. A second install is refused.
pub fn set_discover_signals(signals: Arc<dyn DiscoverSignals>) -> bool {
    SIGNALS.set(signals).is_ok()
}

/// The installed signal source, if any. With none installed a verdict reports no drift,
/// no shard generations and the `base` adapter.
pub fn discover_signals() -> Option<Arc<dyn DiscoverSignals>> {
    SIGNALS.get().cloned()
}

/// Where a committed embedding write landed: the tenant scope, the graph and the shard that
/// stores it.
#[derive(Debug, Clone, Copy)]
pub struct EmbeddingScope<'a> {
    /// The verified carrier's tenant scope.
    pub tenant: &'a str,
    /// The graph the vector was committed to.
    pub graph: &'a str,
    /// The shard that stores the graph.
    pub shard: u32,
}

/// The lowercase words a node was written with: its `name`, `description` and `text`
/// properties. The node id is not a word of the node: every new id would count as growth of the
/// vocabulary. The write path and the refresh read the words here, so a refreshed reference and
/// the writes held against it use one definition.
pub fn written_words(core: &medulla_graph_core::graph::GraphCore, node_id: &str) -> Vec<String> {
    let properties = core
        .get_node_properties(node_id)
        .and_then(|blob| medulla_types::msgpack::decode_property_object(&blob).ok())
        .unwrap_or_default();
    ["name", "description", "text"]
        .iter()
        .filter_map(|key| properties.get(*key)?.as_str())
        .flat_map(str::split_whitespace)
        .map(str::to_lowercase)
        .collect()
}

/// Report one committed embedding to the installed drift monitors
/// (MEDULLA-DECISION-ENGINE-R174.8.3). The one reporting point: the single `AddEmbedding`
/// commit and the ChangeEnvelope projection both pass through it, so a write path cannot
/// reach the semantic store without the monitors seeing it. The node's words
/// ([`written_words`]) are read from `core`, which therefore holds the node when this is
/// called. With no signal source installed it does nothing.
pub fn report_embedding_write(
    core: &medulla_graph_core::graph::GraphCore,
    scope: &EmbeddingScope<'_>,
    node_id: &str,
    vector: &[f32],
    version: u64,
) {
    let Some(signals) = discover_signals() else {
        return;
    };
    let (_, _, node_type) = crate::candidate_rank::node_text(core, node_id);
    let tokens = written_words(core, node_id);
    signals.observe_write(&WrittenVector {
        tenant: scope.tenant,
        graph: scope.graph,
        shard: scope.shard,
        node_id,
        node_type: &node_type,
        vector,
        tokens: &tokens,
        version,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifies MEDULLA-DECISION-ENGINE-R174.8.3: the monitors read the words a node was
    /// written with, and its id is not one of them.
    // spec: MEDULLA-DECISION-ENGINE-R174.8.3
    #[test]
    fn written_words_are_the_text_of_the_node_and_not_its_id() {
        let core = medulla_graph_core::graph::GraphCore::new();
        let write = |id: &str, properties: serde_json::Value| {
            core.add_node(
                id.to_string(),
                rmp_serde::to_vec_named(&properties).unwrap(),
            );
        };
        write(
            "doc-1",
            serde_json::json!({"type": "Document", "text": "Known words"}),
        );
        write(
            "doc-2",
            serde_json::json!({"name": "Title", "description": "a line", "text": "body"}),
        );
        write("doc-3", serde_json::json!({"type": "Document"}));
        assert_eq!(written_words(&core, "doc-1"), ["known", "words"]);
        assert_eq!(
            written_words(&core, "doc-2"),
            ["title", "a", "line", "body"]
        );
        assert!(written_words(&core, "doc-3").is_empty());
        assert!(written_words(&core, "absent").is_empty());
    }
}
