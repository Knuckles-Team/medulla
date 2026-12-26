//! Whose image a file under `reasoning-projections` is (MEDULLA-INCREMENTAL-VIEWS-R018).
//!
//! The file is found by the name of the graph, and a name can be given again after a deletion. The
//! image therefore names the incarnation of the graph it was made for. Everybody who reads it
//! compares: the image of a deleted graph is as good as none, whatever process or crash left it.

use std::sync::Arc;

use medulla_epistemic::IncrementalReasoningIndex;
use medulla_server_api::api::persistence::PersistenceBackend;
use serde::{Deserialize, Serialize};

/// The graph an image is read or written for.
#[derive(Clone, Debug)]
pub struct ImageOwner {
    pub(super) persist_dir: Option<String>,
    pub(super) graph_fname: String,
    /// `None` when the durable catalog has no row for the graph.
    pub(super) incarnation: Option<String>,
}

impl ImageOwner {
    /// The graph that has the name now, by the durable catalog.
    pub fn of(
        persistence: Option<&Arc<dyn PersistenceBackend>>,
        persist_dir: Option<&str>,
        graph: &str,
    ) -> Result<Self, String> {
        let graph_fname = medulla_kernel::persist::sanitize(graph);
        let incarnation = match persistence {
            Some(persistence) => persistence.graph_incarnation(&graph_fname)?,
            None => None,
        };
        Ok(Self {
            persist_dir: persist_dir.map(str::to_owned),
            graph_fname,
            incarnation,
        })
    }
}

/// The content of an image file.
#[derive(Serialize)]
pub(super) struct ImageRef<'a> {
    pub graph_incarnation: Option<&'a str>,
    pub index: &'a IncrementalReasoningIndex,
}

/// [`ImageRef`] as it is read.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Image {
    pub graph_incarnation: Option<String>,
    pub index: IncrementalReasoningIndex,
}
