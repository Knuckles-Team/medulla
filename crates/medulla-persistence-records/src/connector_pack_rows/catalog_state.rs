//! What a pack head knows about the catalog of its connector (MEDULLA-TYPED-PACKS-R106.10).

use medulla_catalog_types::connector_pack::describe::{ConnectorStatement, PackAgreement};
use medulla_types_contract::contract::Digest256;
use serde::{Deserialize, Serialize};

/// The statement a catalog follows from, and the catalog that was written last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackCatalogState {
    /// The graph that holds the catalog.
    pub graph: String,
    /// The agent that made the statement; the catalog is written with its rights.
    pub stated_by: String,
    /// The statement.
    pub statement: ConnectorStatement,
    /// How the running server compares with the pack.
    pub agreement: PackAgreement,
    /// What the graph holds now, absent before the first catalog is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<WrittenCatalog>,
}

/// The catalog a graph holds of one connector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WrittenCatalog {
    /// The graph it was written to.
    pub graph: String,
    /// The pack it was derived from.
    pub pack_digest: Digest256,
    /// The digest of its triples. An empty catalog has none, so nothing stands for it.
    pub content_digest: Option<Digest256>,
}
