//! What the engine holds of every connector of a tenant (MEDULLA-TYPED-PACKS-R106.11).
//!
//! A host asks once at its start. Where the content digest is the one it would import and the
//! connector is approved, projected and in the catalog, nothing is left to read, build or send.

use serde::{Deserialize, Serialize};

use super::result::PackProjectionState;
use medulla_types_contract::contract::{Digest256, ResourceId};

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
    /// What went wrong then, in words that name the place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_detail: Option<String>,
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
