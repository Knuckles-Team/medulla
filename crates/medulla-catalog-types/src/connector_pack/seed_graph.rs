//! The connect-time seed graph carried beside a connector pack.
//!
//! A seed graph is a small, typed set of instance, catalog and reference
//! triples.  The import handler owns parsing and validation; this module keeps
//! the wire shape closed so a caller cannot silently add a fourth part kind.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use medulla_method_contract::{contract::Digest256, contract::ResourceId};

/// The three seed parts a connector may publish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SeedPartKey {
    Identity,
    Catalog,
    References,
}

impl SeedPartKey {
    /// Every key, in the order the content digest folds them.
    pub const ALL: [SeedPartKey; 3] = [
        SeedPartKey::Identity,
        SeedPartKey::Catalog,
        SeedPartKey::References,
    ];

    /// The wire token, also the host of the part's pack entry URI.
    pub fn token(self) -> &'static str {
        match self {
            Self::Identity => "identity",
            Self::Catalog => "catalog",
            Self::References => "references",
        }
    }

    /// The key a seed part entry URI (`seed://<token>`) names.
    pub fn from_uri(uri: &str) -> Option<Self> {
        let token = uri.strip_prefix("seed://")?;
        Self::ALL.into_iter().find(|key| key.token() == token)
    }
}

/// One seed part, addressed by the map key in [`SeedGraphImport::parts`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SeedPart {
    pub key: SeedPartKey,
    pub turtle: String,
    pub digest: Digest256,
}

/// The typed body supplied beside a connector pack at connect time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SeedGraphImport {
    pub connector: ResourceId,
    pub instance_iri: String,
    pub pack_digest: Digest256,
    pub parts: BTreeMap<SeedPartKey, SeedPart>,
    pub content_digest: Digest256,
}

/// What an import did to one seed part: the closed set of part outcomes
/// (MEDULLA-TYPED-PACKS-R104.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SeedPartOutcome {
    /// No prior seed state existed: the part is new.
    Inserted,
    /// The part differs from the prior head's, and replaced it.
    Replaced,
    /// The part is byte-equal to the prior head's.
    Unchanged,
}

/// The receipt of one seed import: the connector, the content digest, one outcome per
/// part, and the IRI of the seed revision node the projection writes into the pack
/// graph (MEDULLA-TYPED-PACKS-R104.5). Each seed subject links to that node with
/// `seed:fromSeed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SeedImportReceipt {
    pub connector: ResourceId,
    pub content_digest: Digest256,
    pub outcomes: BTreeMap<SeedPartKey, SeedPartOutcome>,
    pub graph_revision: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(byte: u8) -> Digest256 {
        Digest256::from_bytes([byte; 32])
    }

    fn sample() -> SeedGraphImport {
        let mut parts = BTreeMap::new();
        parts.insert(
            SeedPartKey::Identity,
            SeedPart {
                key: SeedPartKey::Identity,
                turtle: "<urn:seed:instance> a <urn:seed:Identity> .".to_string(),
                digest: digest(2),
            },
        );
        parts.insert(
            SeedPartKey::Catalog,
            SeedPart {
                key: SeedPartKey::Catalog,
                turtle: "<urn:seed:item> a <urn:seed:CatalogEntry> .".to_string(),
                digest: digest(3),
            },
        );
        parts.insert(
            SeedPartKey::References,
            SeedPart {
                key: SeedPartKey::References,
                turtle: "<urn:seed:item> <urn:seed:references> <urn:source:item> .".to_string(),
                digest: digest(4),
            },
        );
        SeedGraphImport {
            connector: ResourceId::new("example").unwrap(),
            instance_iri: "urn:connector:example:instance".to_string(),
            pack_digest: digest(1),
            parts,
            content_digest: digest(5),
        }
    }

    /// R104.1: every model field round-trips, and the closed part key rejects
    /// an unknown map member before any seed import handler can run.
    // spec: MEDULLA-TYPED-PACKS-R104.5
    #[test]
    fn receipt_outcomes_are_the_closed_set() {
        let receipt = SeedImportReceipt {
            connector: ResourceId::new("example").unwrap(),
            content_digest: digest(5),
            outcomes: BTreeMap::from([
                (SeedPartKey::Identity, SeedPartOutcome::Unchanged),
                (SeedPartKey::Catalog, SeedPartOutcome::Replaced),
                (SeedPartKey::References, SeedPartOutcome::Inserted),
            ]),
            graph_revision: "urn:medulla:seed:example:00".to_string(),
        };
        let wire = serde_json::to_value(&receipt).unwrap();
        assert_eq!(wire["outcomes"]["catalog"], "replaced");
        assert_eq!(
            serde_json::from_value::<SeedImportReceipt>(wire.clone()).unwrap(),
            receipt
        );
        let mut unknown = wire;
        unknown["outcomes"]["catalog"] = serde_json::json!("merged");
        assert!(serde_json::from_value::<SeedImportReceipt>(unknown).is_err());
    }

    // spec: MEDULLA-TYPED-PACKS-R104.1
    #[test]
    fn seed_import_round_trips() {
        let import = sample();
        let wire = serde_json::to_value(&import).unwrap();
        let decoded: SeedGraphImport = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(decoded, import);
        assert_eq!(wire["parts"]["identity"]["key"], "identity");
        assert_eq!(wire["parts"]["catalog"]["key"], "catalog");
        assert_eq!(wire["parts"]["references"]["key"], "references");

        let mut unknown = wire;
        let parts = unknown["parts"].as_object_mut().unwrap();
        let identity = parts.remove("identity").unwrap();
        parts.insert("unknown".to_string(), identity);
        assert!(serde_json::from_value::<SeedGraphImport>(unknown).is_err());
    }
}
