//! The encoded form of [`GraphSchemaSources`]: the dynamic sources, and an empty core map.
//!
//! The core catalog belongs to the binary. Every durable or replicated reader replaces a core
//! map it reads by its own catalog, so the documents of the catalog (about 2 MB) carried nothing
//! and are not written into each graph row, snapshot and schema change any more. The `core` field
//! stays and is required. A record written with the documents reads the same.
//!
//! The approvals are stored beside the sources. A record of an earlier release has none, and
//! reading it takes the approvals its documents state as given.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::approvals::SourceApprovals;
use super::{current_core_catalog, GraphSchemaSource, GraphSchemaSources};

#[derive(Serialize)]
struct Encoded<'a> {
    core: BTreeMap<&'a str, ()>,
    dynamic: &'a BTreeMap<String, GraphSchemaSource>,
    #[serde(skip_serializing_if = "SourceApprovals::is_empty")]
    approvals: &'a SourceApprovals,
}

/// A decoded record as it was stored: the ids of the core modules it names, whose documents are
/// not read, and its dynamic sources, not yet validated.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredSchemaSources {
    core: BTreeMap<String, serde::de::IgnoredAny>,
    dynamic: BTreeMap<String, GraphSchemaSource>,
    #[serde(default)]
    approvals: SourceApprovals,
}

impl StoredSchemaSources {
    /// Whether the record is in the form this binary writes and its dynamic sources are valid.
    pub fn is_current(&self) -> bool {
        let mut settled = self.approvals.clone();
        self.core.is_empty()
            && super::validate_dynamic_sources(&self.dynamic).is_ok()
            && settled.settle(&self.dynamic, None).is_ok()
            && settled == self.approvals
    }
}

impl Serialize for GraphSchemaSources {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Encoded {
            core: BTreeMap::new(),
            dynamic: &self.dynamic,
            approvals: &self.approvals,
        }
        .serialize(serializer)
    }
}

/// The caller validates the result, as for every decoded record.
impl<'de> Deserialize<'de> for GraphSchemaSources {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = StoredSchemaSources::deserialize(deserializer)?;
        let mut sources = Self {
            core: current_core_catalog().clone(),
            dynamic: stored.dynamic,
            approvals: stored.approvals,
        };
        sources
            .settle_approvals(None)
            .map_err(serde::de::Error::custom)?;
        Ok(sources)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize)]
    struct WithDocuments<'a> {
        core: &'a BTreeMap<String, GraphSchemaSource>,
        dynamic: &'a BTreeMap<String, GraphSchemaSource>,
    }

    // spec: MEDULLA-TYPED-PACKS-R051.5
    #[test]
    fn the_encoded_form_holds_no_core_document_and_reads_back_whole() {
        let sources = GraphSchemaSources::default();
        let bytes = rmp_serde::to_vec_named(&sources).unwrap();
        assert!(bytes.len() < 64, "{} bytes", bytes.len());
        assert_eq!(
            rmp_serde::from_slice::<GraphSchemaSources>(&bytes).unwrap(),
            sources
        );
        assert!(rmp_serde::from_slice::<StoredSchemaSources>(&bytes)
            .unwrap()
            .is_current());
    }

    // spec: MEDULLA-TYPED-PACKS-R051.5
    #[test]
    fn a_record_with_core_documents_reads_as_the_catalog_of_this_binary() {
        let sources = GraphSchemaSources::default();
        let mut earlier = sources.core.clone();
        earlier.pop_first();
        let bytes = rmp_serde::to_vec_named(&WithDocuments {
            core: &earlier,
            dynamic: &sources.dynamic,
        })
        .unwrap();
        assert_eq!(
            rmp_serde::from_slice::<GraphSchemaSources>(&bytes).unwrap(),
            sources
        );
        assert!(!rmp_serde::from_slice::<StoredSchemaSources>(&bytes)
            .unwrap()
            .is_current());
    }

    // spec: MEDULLA-TYPED-PACKS-R051.5
    #[test]
    fn a_record_without_its_core_field_is_refused() {
        #[derive(Serialize)]
        struct NoCore {
            dynamic: BTreeMap<String, GraphSchemaSource>,
        }
        let bytes = rmp_serde::to_vec_named(&NoCore {
            dynamic: BTreeMap::new(),
        })
        .unwrap();
        assert!(rmp_serde::from_slice::<GraphSchemaSources>(&bytes).is_err());
    }
}
