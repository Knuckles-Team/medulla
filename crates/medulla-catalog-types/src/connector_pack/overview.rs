//! What the engine holds of every connector of a tenant (MEDULLA-TYPED-PACKS-R106.11).
//!
//! A host asks once at its start. Where the content digest is the one it would import and the
//! connector is approved, projected and in the catalog, nothing is left to read, build or send.

use super::namespace::RefusedClasses;
use serde::{Deserialize, Serialize};

use super::result::PackProjectionState;
use medulla_method_contract::contract::{Digest256, ResourceId};

/// The most connectors one page lists.
pub const MAX_OVERVIEW_CONNECTORS: u32 = 1_024;

/// Ask for the connectors of a tenant in the order of their names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackOverviewRequest {
    /// The tenant; it has to be the one of the caller.
    pub tenant_id: String,
    /// The last connector of the previous page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<ResourceId>,
    /// The most connectors the page may list; absent means [`MAX_OVERVIEW_CONNECTORS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl ConnectorPackOverviewRequest {
    /// The size of the page, or the refusal of one that is no size.
    pub fn page(&self) -> Result<usize, String> {
        let limit = self.limit.unwrap_or(MAX_OVERVIEW_CONNECTORS);
        if !(1..=MAX_OVERVIEW_CONNECTORS).contains(&limit) {
            return Err(format!(
                "INVALID_ARGUMENT: a page lists 1 to {MAX_OVERVIEW_CONNECTORS} connectors"
            ));
        }
        Ok(limit as usize)
    }
}

/// Where the catalog of a connector stands: a state of `PackCatalogMachine`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PackCatalogProgress {
    /// No host stated anything, so there is no catalog to derive.
    Undescribed,
    /// Stated, and not yet written from the current pack.
    Waiting,
    /// The graph holds the catalog of the current pack.
    Written,
    /// Nobody may import the pack any more, and the graph holds nothing of it. What the host
    /// stated stays; the catalog returns once somebody may import the pack again.
    Withdrawn,
}

/// How many names of [`RedactedTexts`] are kept.
pub const MAX_REDACTED_NAMES: usize = 32;

/// The texts of a catalog in which a host path, a file address or an e-mail address was replaced
/// by a fixed mark, because no graph stores one (MEDULLA-DURABLE-KERNEL-R043.7). The pack itself
/// keeps the text as it was sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RedactedTexts {
    /// How many there are.
    pub count: u64,
    /// The first [`MAX_REDACTED_NAMES`] of them, as `tool:<name>.description`.
    pub names: Vec<String>,
}

impl RedactedTexts {
    /// Whether every text is stored as it was sent.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Take one more into account.
    pub fn note(&mut self, name: String) {
        self.count += 1;
        if self.names.len() < MAX_REDACTED_NAMES {
            self.names.push(name);
        }
    }
}

/// What the engine holds of one connector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HeldPack {
    /// The revision of the head.
    pub binding_revision: u64,
    /// The digest of the pack with the catalog binding the engine attested.
    pub pack_digest: Digest256,
    /// The digest of what the connector declares; a host compares this one.
    pub content_digest: Digest256,
    /// The version of the package that served the pack.
    pub server_package_version: String,
    /// Whether somebody may import the pack now. The assets of one that nobody may import are
    /// hidden.
    pub approved: bool,
    /// Where the graph of the pack stands, with the reason of a failure. `none` is an end as
    /// `applied` is: the pack declares nothing that has a graph.
    pub projection: PackProjectionState,
    /// Where the catalog stands.
    pub catalog: PackCatalogProgress,
    /// The code of the last failed attempt that nothing has made good since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_attempt: Option<String>,
    /// What the code means, with the terms of the pack at fault and the mark of the line in the
    /// log of the server that has the full error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_detail: Option<String>,
    /// When the next attempt is due, in milliseconds since the Unix epoch. Absent when nothing
    /// failed and when no attempt is left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_attempt_ms: Option<u64>,
    /// The texts of the written catalog that lack what the graph refuses to store.
    #[serde(default, skip_serializing_if = "RedactedTexts::is_empty")]
    pub redacted: RedactedTexts,
    /// The classes the pack declares in the namespace of another connector.
    #[serde(default, skip_serializing_if = "RefusedClasses::is_empty")]
    pub refused_classes: RefusedClasses,
    /// The digest of the evidence the host named in its last statement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_digest: Option<Digest256>,
}

/// One connector of the tenant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackOverviewRow {
    /// The connector.
    pub connector: ResourceId,
    /// Its pack; absent when this release cannot read the stored one, which then has to be
    /// imported again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<HeldPack>,
    /// Other stored connectors whose names differ from this one in letter case only. No import
    /// makes one; an operator decides which of them stays (MEDULLA-TYPED-PACKS-R106.27).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub look_alikes: Vec<String>,
}

/// One page of the connectors of a tenant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackOverview {
    /// The version of this form.
    pub schema_version: u16,
    /// The tenant.
    pub tenant_id: String,
    /// The connectors in the order of their names.
    pub connectors: Vec<ConnectorPackOverviewRow>,
    /// Hand it back as `after` for the next page; absent on the last one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<ResourceId>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_has_a_size_within_the_bound() {
        let mut request = ConnectorPackOverviewRequest {
            tenant_id: "tenant-a".into(),
            after: None,
            limit: None,
        };
        assert_eq!(request.page().unwrap(), MAX_OVERVIEW_CONNECTORS as usize);
        for (limit, fits) in [(0, false), (1, true), (1_024, true), (1_025, false)] {
            request.limit = Some(limit);
            assert_eq!(request.page().is_ok(), fits, "{limit}");
        }
    }
}
