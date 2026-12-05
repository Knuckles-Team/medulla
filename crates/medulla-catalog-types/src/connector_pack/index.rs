//! What a connector publishes: one index over one archive.
//!
//! A pack is content-addressed end to end. The index names every entry by URI
//! and pins each of its sections as an `(offset, length, sha256)` triple into
//! one archive blob, so the engine can validate a section without reading the
//! rest and can prove the archive it read is the one the index describes.

use serde::{Deserialize, Serialize};

use super::annotations::PackAnnotations;
use medulla_types_contract::{contract::BoundedVec, contract::Digest256, contract::ResourceId};

/// What one pack entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum PackEntryKind {
    McpServer,
    Tool,
    Skill,
    Prompt,
    // One concrete MCP resource. Its URI is the upstream URI, not an
    // engine-invented `resource://` alias.
    Resource,
    // One MCP resource template. `uri` is the upstream URI template and the
    // input/output sections pin its argument/result schemas.
    ResourceTemplate,
    Ontology,
    Shapes,
    ModelProfile,
    A2aCard,
    // One supporting file of a skill (D11): a script, reference or asset the
    // skill's `SKILL.md` names by relative path. `name` is
    // `<skill>/<relative path>`, the URI `skill-file://<name>`, and the entry
    // references its skill's `SKILL.md`. A plain comment, like its siblings':
    // a doc comment would make schemars split this variant out of the enum
    // and the generated Python type would stop being an Enum.
    SkillFile,
    // One vocabulary crosswalk (MEDULLA-TYPED-PACKS-R071.1.3): the body is a
    // `VocabularyCrosswalk` JSON record. Plain comment, like its siblings'.
    Crosswalk,
    // One proposed canonical concept path (MEDULLA-TYPED-PACKS-R071.100): the
    // body is a `ConceptPathRecord` JSON record.
    ConceptPath,
    // One external schema (MEDULLA-TYPED-PACKS-R097.2.7.3): the body is an
    // `ExternalSchemaBody` JSON record. Plain comment, like its siblings'.
    ExternalSchema,
    // One part of the connect-time seed graph (MEDULLA-TYPED-PACKS-R104.3): the body
    // is the part's Turtle, and the URI `seed://identity`, `seed://catalog` or
    // `seed://references` names its `SeedPartKey`. Plain comment, like its siblings'.
    SeedPart,
}

/// Exact identity of the served MCP catalog snapshot this pack came from.
///
/// The pack digest binds this whole value. Consequently a stored resource can
/// never be mistaken for one observed under a different configuration,
/// connection or authorization scope even when its own body is byte-identical.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct McpCatalogSnapshotBinding {
    pub configuration_revision: u64,
    pub catalog_generation: u64,
    pub snapshot_digest: Digest256,
    pub child_connection_generation: u64,
    pub authorization_scope_digest: Digest256,
}

/// One byte range of the archive, pinned by its own digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackSection {
    pub offset: u64,
    pub length: u64,
    /// The digest of the section: of its bytes when `chunks` is empty, otherwise of the chunk
    /// digests in order (MEDULLA-TYPED-PACKS-R023.2).
    pub sha256: Digest256,
    /// The ordered chunks of a large section. Each is at most the bound of its kind and carries
    /// its own digest; together they cover `offset..offset + length` without a gap. Empty for
    /// a section that is one chunk, which is its own digest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chunks: Vec<PackChunk>,
}

/// One chunk of a large section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackChunk {
    pub length: u64,
    pub sha256: Digest256,
}

/// The digest of a chunked section: the framed digest of its chunk digests in order.
pub fn chunked_section_digest(chunks: &[PackChunk]) -> Result<Digest256, String> {
    let digests: Vec<&[u8]> = chunks
        .iter()
        .map(|chunk| chunk.sha256.as_bytes().as_slice())
        .collect();
    Digest256::framed(SECTION_CHUNKS_DIGEST_DOMAIN, &digests)
}

/// Framing domain of a chunked section's digest.
pub const SECTION_CHUNKS_DIGEST_DOMAIN: &[u8] = b"eg/connector-pack-section-chunks/v1";

/// A reference from one entry to another, by URI and kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackRef {
    pub uri: String,
    pub kind: PackEntryKind,
}

/// One published entry of a pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackEntry {
    pub kind: PackEntryKind,
    pub uri: String,
    pub name: String,
    pub media_type: String,
    pub body: PackSection,
    #[serde(default)]
    pub input_schema: Option<PackSection>,
    #[serde(default)]
    pub output_schema: Option<PackSection>,
    #[serde(default)]
    pub annotations: PackAnnotations,
    #[serde(default)]
    pub references: BoundedVec<PackRef, 64>,
}

/// Where the archive lives and what it must hash to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackArchiveRef {
    /// The engine blob reference the archive was uploaded under.
    pub blob_digest: String,
    pub length: u64,
    pub sha256: Digest256,
}

/// The tool that produced this pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackProducer {
    pub name: String,
    pub version: String,
}

/// One connector's complete published surface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackIndex {
    pub schema_version: u16,
    pub connector: ResourceId,
    /// The MCP server entry itself. Every other entry hangs off it.
    pub server: PackEntry,
    pub server_package_version: String,
    pub archive: PackArchiveRef,
    /// The other entries as ordered pages (MEDULLA-TYPED-PACKS-R023.1): no entry cap, one
    /// bound per page.
    pub pages: Vec<super::PackEntryPage>,
    pub producer: PackProducer,
    /// The exact served generation/digest observed by the catalog lister.
    pub catalog: McpCatalogSnapshotBinding,
    /// Ontology IRIs of a tenant's runtime-imported vocabularies the pack's mappings may target
    /// (MEDULLA-TYPED-PACKS-R819.1). Empty means the core modules only; the sorted, de-duplicated
    /// list is part of the pack digest when it is not empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub target_vocabulary: Vec<String>,
    /// The digest of everything above, recomputed by the engine before
    /// anything is committed.
    pub pack_digest: Digest256,
}

impl ConnectorPackIndex {
    /// Every entry except the server, in page order.
    pub fn all_entries(&self) -> impl Iterator<Item = &PackEntry> {
        super::flatten_pages(&self.pages)
    }

    /// How many entries the pages carry, not counting the server.
    pub fn entry_count(&self) -> usize {
        super::count_pages(&self.pages)
    }

    /// Replace the pages with `entries` split into a chained page list.
    pub fn set_entries(&mut self, entries: Vec<PackEntry>) -> Result<(), String> {
        self.pages = super::paginate(entries)?;
        Ok(())
    }
}

#[cfg(test)]
mod kind_wire_tests {
    use super::PackEntryKind;

    // spec: MEDULLA-TYPED-PACKS-R101.10
    #[test]
    fn the_manifest_kind_is_not_on_the_wire() {
        assert!(serde_json::from_str::<PackEntryKind>("\"manifest\"").is_err());
        assert_eq!(
            serde_json::from_str::<PackEntryKind>("\"resource\"").unwrap(),
            PackEntryKind::Resource
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{ConnectorPackIndex, PackEntry, PackEntryKind};

    fn msgpack_round_trip<T>(value: &T) -> T
    where
        T: serde::Serialize + serde::de::DeserializeOwned,
    {
        // The named MessagePack encoding `medulla_storage_recovery::codec::encode_bounded`
        // writes for the import index size bound.
        let bytes = rmp_serde::to_vec_named(value).expect("encode");
        rmp_serde::from_slice(&bytes).expect("decode")
    }

    // spec: MEDULLA-TYPED-PACKS-R001.1
    #[test]
    fn index_entry_round_trip_and_refusals() {
        let index = crate::catalog_fixtures::contract_pack::index();
        assert_eq!(msgpack_round_trip(&index), index);
        let json = serde_json::to_value(&index).unwrap();
        assert_eq!(
            serde_json::from_value::<ConnectorPackIndex>(json.clone()).unwrap(),
            index
        );
        for entry in std::iter::once(&index.server).chain(index.all_entries()) {
            assert_eq!(&msgpack_round_trip(entry), entry);
            assert_eq!(msgpack_round_trip(&entry.kind), entry.kind);
        }
        let kinds: std::collections::BTreeSet<PackEntryKind> = std::iter::once(index.server.kind)
            .chain(index.all_entries().map(|entry| entry.kind))
            .collect();
        assert_eq!(kinds.len(), 15, "the fixture carries every entry kind");

        let mut unknown_kind = json.clone();
        unknown_kind["pages"][0]["entries"][0]["kind"] = serde_json::json!("plugin");
        assert!(serde_json::from_value::<ConnectorPackIndex>(unknown_kind).is_err());
        let mut entry_wire = serde_json::to_value(&index.server).unwrap();
        entry_wire["kind"] = serde_json::json!("manifest");
        assert!(serde_json::from_value::<PackEntry>(entry_wire).is_err());

        for (field, bad) in [
            ("schema_version", serde_json::json!("1")),
            ("server_package_version", serde_json::json!(7)),
            ("pack_digest", serde_json::json!("not-a-digest")),
            ("pages", serde_json::json!({})),
            ("archive", serde_json::json!({ "length": 1 })),
        ] {
            let mut malformed = json.clone();
            malformed[field] = bad;
            assert!(
                serde_json::from_value::<ConnectorPackIndex>(malformed).is_err(),
                "a malformed `{field}` must refuse"
            );
        }
        let mut extra = json;
        extra["unexpected"] = serde_json::json!(true);
        assert!(serde_json::from_value::<ConnectorPackIndex>(extra).is_err());
    }
}
