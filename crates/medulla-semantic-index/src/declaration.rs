//! The one declaration of a graph's vectors, and the rows that wait for a new vector
//! (MEDULLA-FEDERATED-QUERY-R039.1.8, R039.1.9).

use medulla_index_types::embedding::{DeclarationOrigin, EmbeddingSpaceRef, VectorDeclaration};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Whose write a commit applies, and when.
#[derive(Debug, Clone, Copy)]
pub struct VectorWriter<'a> {
    /// The principal that writes.
    pub by: &'a str,
    /// When, in milliseconds since the Unix epoch.
    pub at_ms: u64,
}

/// What a vector store holds beside its vectors and its exact space.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Declared {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) current: Option<VectorDeclaration>,
    /// Rows whose vector was taken out with the former declaration.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) awaiting: BTreeSet<String>,
}

impl Declared {
    /// Read what a store holds. A store written before declarations were kept gets the one its
    /// space or its rows state; `width` is 0 without rows.
    pub(crate) fn restored(
        stored: Option<Self>,
        space: Option<&EmbeddingSpaceRef>,
        width: usize,
    ) -> Result<Self, String> {
        let mut declared = stored.unwrap_or_default();
        if declared.current.is_none() {
            declared.current = match (space, width) {
                (Some(space), _) => Some(made(space.dimensions, DeclarationOrigin::Declared)),
                (None, 0) => None,
                (None, width) => Some(made(width, DeclarationOrigin::FirstVector)),
            };
        }
        match &declared.current {
            Some(current) if width != 0 && current.dimensions != width => Err(format!(
                "the store declares vectors of {} numbers and holds vectors of {width}",
                current.dimensions
            )),
            _ => Ok(declared),
        }
    }

    /// What the store must keep of it: nothing when its space and its rows state the same.
    pub(crate) fn stored(&self, space: Option<&EmbeddingSpaceRef>, width: usize) -> Option<&Self> {
        (Self::restored(None, space, width).as_ref() != Ok(self)).then_some(self)
    }

    pub(crate) fn dimensions(&self) -> usize {
        self.current
            .as_ref()
            .map_or(0, |current| current.dimensions)
    }

    /// A vector of `width` numbers was written for `node_id`. The first one of a graph without a
    /// declaration makes it.
    pub(crate) fn embedded(&mut self, node_id: &str, width: usize) {
        self.current
            .get_or_insert_with(|| made(width, DeclarationOrigin::FirstVector));
        self.awaiting.remove(node_id);
    }

    pub(crate) fn declare(&mut self, space: &EmbeddingSpaceRef) {
        self.current = Some(made(space.dimensions, DeclarationOrigin::Declared));
    }
}

fn made(dimensions: usize, origin: DeclarationOrigin) -> VectorDeclaration {
    VectorDeclaration {
        dimensions,
        origin,
        by: None,
        at_ms: None,
    }
}
