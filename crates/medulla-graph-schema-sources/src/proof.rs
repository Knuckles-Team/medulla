//! The in-memory proof that the digests of a schema source were computed over its documents.
//!
//! A proof is made in two places only: [`super::GraphSchemaSource::new`], which computes the
//! digests, and [`super::GraphSchemaSource::validate`] after it has hashed the documents and
//! found them equal. It holds the documents themselves, so their allocations can neither be
//! changed nor used again while the proof lives, and it covers a source only when that source
//! points at the same allocations and names the same digests. It is never encoded: a decoded
//! source has none and is hashed. It is not part of equality.

use std::sync::{Arc, OnceLock};

use medulla_method_contract::contract::Digest256;

/// A document of a source with the digest the source names for it.
pub(crate) type Document<'a> = (Option<&'a Arc<str>>, Option<Digest256>);

type Proven = [Option<(Arc<str>, Digest256)>; 2];

/// See the module documentation.
#[derive(Clone, Default)]
pub(crate) struct DocumentProof(OnceLock<Proven>);

impl DocumentProof {
    /// Remember `documents`, whose digests the caller has just computed. The first proof stays.
    pub(crate) fn record(&self, documents: [Document<'_>; 2]) {
        let _ = self
            .0
            .set(documents.map(|(document, digest)| document.map(Arc::clone).zip(digest)));
    }

    /// Whether the proof was made over these allocations and digests.
    pub(crate) fn covers(&self, documents: [Document<'_>; 2]) -> bool {
        self.0.get().is_some_and(|proven| {
            proven
                .iter()
                .zip(documents)
                .all(
                    |(proven, (document, digest))| match (proven, document, digest) {
                        (None, None, None) => true,
                        (Some((held, held_digest)), Some(document), Some(digest)) => {
                            Arc::ptr_eq(held, document) && *held_digest == digest
                        }
                        _ => false,
                    },
                )
        })
    }
}

/// Two sources with the same documents are equal whether or not one was already checked.
impl PartialEq for DocumentProof {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for DocumentProof {}

impl std::fmt::Debug for DocumentProof {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("DocumentProof")
            .field(&self.0.get().is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{GraphSchemaSource, SchemaSourceOrigin};
    use super::*;

    fn source(document: &str) -> GraphSchemaSource {
        let origin = SchemaSourceOrigin::Admin {
            name: "proof".to_string(),
        };
        GraphSchemaSource::new(origin, None, Some(Arc::from(document)), 0).unwrap()
    }

    // spec: MEDULLA-TYPED-PACKS-R051.4
    #[test]
    fn a_proof_covers_the_hashed_documents_and_nothing_else() {
        let proven = source("@prefix a: <urn:a:> .");
        assert!(proven.proof.covers(proven.documents()));
        assert!(proven.clone().proof.covers(proven.documents()));

        // Another text under the proven digest, the same text in another allocation, another
        // digest over the proven text, and a missing document.
        let mut other_text = proven.clone();
        other_text.ontology_ttl = Some(Arc::from("@prefix b: <urn:b:> ."));
        assert!(!other_text.proof.covers(other_text.documents()));
        assert!(other_text.validate().is_err());

        let mut other_place = proven.clone();
        other_place.ontology_ttl = Some(Arc::from("@prefix a: <urn:a:> ."));
        assert!(!other_place.proof.covers(other_place.documents()));
        other_place.validate().unwrap();

        let mut other_digest = proven.clone();
        other_digest.ontology_sha256 = Some(Digest256::sha256(b"other"));
        assert!(other_digest.validate().is_err());

        let mut missing = proven;
        missing.ontology_ttl = None;
        assert!(missing.validate().is_err());
    }

    // spec: MEDULLA-TYPED-PACKS-R051.4
    #[test]
    fn a_decoded_source_has_no_proof_and_is_hashed() {
        let mut planted = source("@prefix a: <urn:a:> .");
        planted.ontology_sha256 = Some(Digest256::sha256(b"other"));
        let bytes = rmp_serde::to_vec_named(&planted).unwrap();
        let decoded: GraphSchemaSource = rmp_serde::from_slice(&bytes).unwrap();
        assert!(decoded.proof.0.get().is_none());
        assert!(decoded.validate().is_err());
        assert!(decoded.proof.0.get().is_none(), "a refusal leaves no proof");

        let bytes = rmp_serde::to_vec_named(&source("@prefix a: <urn:a:> .")).unwrap();
        let decoded: GraphSchemaSource = rmp_serde::from_slice(&bytes).unwrap();
        assert!(decoded.proof.0.get().is_none());
        decoded.validate().unwrap();
        assert!(decoded.proof.covers(decoded.documents()));
    }
}
