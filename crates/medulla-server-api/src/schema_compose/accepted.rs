//! Which schemas have passed the check of a schema that enters a graph
//! (MEDULLA-TYPED-PACKS-R051.1).
//!
//! The compiled compositions cost megabytes each, so few are kept, and a burst of packs pushes
//! one out between the check before a commit and the check inside it. The verdict alone is one
//! digest. It is held in memory only, and only an acceptance is held.

use std::collections::{HashSet, VecDeque};
use std::sync::OnceLock;

use medulla_graph_schema_sources::{GraphSchemaSources, MAX_SCHEMA_DOCUMENT_TRIPLES};
use medulla_types_contract::contract::Digest256;
use parking_lot::Mutex;

const DOMAIN: &[u8] = b"medulla/entering-schema-accepted/v1";
const CAPACITY: usize = 4_096;

pub(super) struct AcceptedSchemas {
    capacity: usize,
    /// The digests, and the order they came in.
    held: Mutex<(HashSet<Digest256>, VecDeque<Digest256>)>,
}

impl AcceptedSchemas {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            held: Mutex::default(),
        }
    }

    pub(super) fn process() -> &'static Self {
        static ACCEPTED: OnceLock<AcceptedSchemas> = OnceLock::new();
        ACCEPTED.get_or_init(|| Self::new(CAPACITY))
    }

    /// Accept `sources` when the same documents passed under the same limits, else ask `check`.
    /// The caller has validated `sources`, so their digests are those of their documents.
    pub(super) fn check(
        &self,
        sources: &GraphSchemaSources,
        abox_steps: u64,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let key = key(sources, abox_steps)?;
        if self.held.lock().0.contains(&key) {
            return Ok(());
        }
        check()?;
        let mut held = self.held.lock();
        let (digests, order) = &mut *held;
        if digests.insert(key) {
            order.push_back(key);
            if order.len() > self.capacity {
                if let Some(oldest) = order.pop_front() {
                    digests.remove(&oldest);
                }
            }
        }
        Ok(())
    }
}

/// Everything the verdict depends on: this kind of check, every core and attached document with
/// its id and origin, and the limits of the check. The rules themselves are part of the binary.
fn key(sources: &GraphSchemaSources, abox_steps: u64) -> Result<Digest256, String> {
    Digest256::framed(
        DOMAIN,
        &[
            sources.composed_digest().as_bytes(),
            &abox_steps.to_be_bytes(),
            &(MAX_SCHEMA_DOCUMENT_TRIPLES as u64).to_be_bytes(),
        ],
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use medulla_graph_schema_sources::{GraphSchemaSource, SchemaSourceOrigin};

    use super::*;

    fn sources(class: &str) -> GraphSchemaSources {
        let ontology = format!(
            "@prefix owl: <http://www.w3.org/2002/07/owl#> . <http://example/{class}> a owl:Class ."
        );
        let origin = SchemaSourceOrigin::Admin {
            name: "one".to_string(),
        };
        let source = GraphSchemaSource::new(origin, None, Some(Arc::from(ontology)), 0).unwrap();
        let mut sources = GraphSchemaSources::default();
        sources
            .attach_dynamic("admin:one".to_string(), source)
            .unwrap();
        sources
    }

    /// Whether `accepted` asked for the check, which answers `verdict`.
    fn asks(
        accepted: &AcceptedSchemas,
        sources: &GraphSchemaSources,
        steps: u64,
        verdict: Result<(), String>,
    ) -> bool {
        let mut asked = false;
        let expected = verdict.clone();
        let answer = accepted.check(sources, steps, || {
            asked = true;
            verdict
        });
        assert_eq!(answer, if asked { expected } else { Ok(()) });
        asked
    }

    #[test]
    fn a_changed_document_or_limit_is_checked_again() {
        let accepted = AcceptedSchemas::new(8);
        assert!(asks(&accepted, &sources("A"), 10, Ok(())));
        assert!(!asks(&accepted, &sources("A"), 10, Ok(())));
        assert!(asks(&accepted, &sources("A"), 11, Ok(())));
        assert!(asks(&accepted, &sources("B"), 10, Ok(())));
    }

    #[test]
    fn a_refusal_is_not_remembered_and_the_oldest_verdict_leaves_first() {
        let accepted = AcceptedSchemas::new(2);
        let refusal = || Err("ONTOLOGY_INCONSISTENT".to_string());
        assert!(asks(&accepted, &sources("A"), 10, refusal()));
        assert!(asks(&accepted, &sources("A"), 10, Ok(())));
        assert!(asks(&accepted, &sources("B"), 10, Ok(())));
        assert!(asks(&accepted, &sources("C"), 10, Ok(())));
        assert!(!asks(&accepted, &sources("B"), 10, Ok(())));
        assert!(asks(&accepted, &sources("A"), 10, Ok(())));
    }
}
