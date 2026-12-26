//! What a pack head knows about the catalog of its connector (MEDULLA-TYPED-PACKS-R106.10).
//!
//! The state follows `PackCatalogMachine`. Three things move it, each through one function
//! here: a host describes ([`PackCatalogState::describe`]), an import replaces the pack
//! ([`PackCatalogState::replace_pack`]) and the worker ends its work
//! ([`PackCatalogState::end_work`]).

use std::collections::BTreeSet;

use medulla_catalog_types::connector_pack::catalog_machine::PackCatalogEvent;
use medulla_catalog_types::connector_pack::describe::{ConnectorStatement, PackAgreement};
use medulla_catalog_types::connector_pack::namespace::{holds_namespace, RefusedClasses};
use medulla_catalog_types::connector_pack::overview::{PackCatalogProgress, RedactedTexts};
use medulla_catalog_types::connector_pack::PackHeadView;
use medulla_method_contract::contract::Digest256;
use medulla_method_contract::transition_refused::TransitionRefused;
use serde::{Deserialize, Serialize};

use super::projection_retry::{
    next_retry, FailedAttempt, PackProjectionRetry, ProjectionEvent, ProjectionPhase,
};

/// What a host stated of one connector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatedCatalog {
    /// The graph that holds the catalog.
    pub graph: String,
    /// The agent that made the statement; the catalog is written with its rights.
    pub stated_by: String,
    /// The statement.
    pub statement: ConnectorStatement,
    /// How the running server compares with the pack.
    pub agreement: PackAgreement,
}

impl StatedCatalog {
    /// The digest a catalog derived from this statement names it by.
    pub fn digest(&self) -> Result<Digest256, String> {
        let bytes = rmp_serde::to_vec_named(self).map_err(|error| error.to_string())?;
        Digest256::framed(b"eg/connector-catalog-statement/v1", &[&bytes])
    }
}

/// The statement a catalog follows from, and the catalog that was written last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackCatalogState {
    /// Where the catalog stands. No row stands for `undescribed`.
    state: PackCatalogProgress,
    /// What the host stated last.
    pub stated: StatedCatalog,
    /// What the graph holds now, absent before the first catalog is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    written: Option<WrittenCatalog>,
    /// The attempts that failed since the last one that did not: an instance of
    /// `PackProjectionMachine` of its own, beside the one of the graph of the pack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retry: Option<PackProjectionRetry>,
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
    /// The texts that lack what the graph refuses to store.
    #[serde(default, skip_serializing_if = "RedactedTexts::is_empty")]
    pub redacted: RedactedTexts,
    /// The classes of the pack that belong to another connector.
    #[serde(default, skip_serializing_if = "RefusedClasses::is_empty")]
    pub refused_classes: RefusedClasses,
    /// The namespaces of its other classes that nobody held when they were judged.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub open_namespaces: BTreeSet<String>,
}

/// How the work on a catalog ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogWork {
    /// The graph holds this catalog, derived from the statement of the digest.
    Written(WrittenCatalog, Digest256),
    /// Nobody may import the pack, and the graph holds nothing of it.
    Withdrawn(WrittenCatalog),
    /// There was nothing to change.
    Kept,
    /// The attempt failed.
    Failed(FailedAttempt),
}

impl PackCatalogState {
    /// Take the statement of a host: the first one, or one after `prior`. What failed for the
    /// statement before says nothing about a new one.
    pub fn describe(prior: Option<Self>, stated: StatedCatalog) -> Result<Self, TransitionRefused> {
        let from = prior.as_ref();
        let same = from.is_some_and(|prior| prior.stated == stated);
        let state = from
            .map_or(PackCatalogProgress::Undescribed, |prior| prior.state)
            .apply(PackCatalogEvent::Describe, same)?;
        Ok(Self {
            state,
            stated,
            written: prior.and_then(|prior| prior.written),
            retry: None,
        })
    }

    fn step(&mut self, event: PackCatalogEvent, holds: bool) -> Result<(), TransitionRefused> {
        self.state = self.state.apply(event, holds)?;
        Ok(())
    }

    /// Another pack is the current one. The assets of the one before stay until those of the new
    /// one are written.
    pub fn replace_pack(mut self) -> Result<Self, TransitionRefused> {
        self.step(PackCatalogEvent::ReplacePack, false)?;
        self.retry = None;
        Ok(self)
    }

    /// End the work on the catalog of the pack that `head` shows.
    pub fn end_work(&mut self, head: &PackHeadView, work: CatalogWork) -> Result<(), String> {
        let (event, holds, written) = match work {
            CatalogWork::Failed(failed) => {
                let prior = self.retry.as_ref();
                let prior = prior.filter(|retry| retry.record_id == head.record_id);
                let from = prior.map_or(ProjectionPhase::Pending, |retry| retry.phase);
                let next = next_retry(from, prior, &head.record_id, &failed);
                self.retry = Some(next.map_err(|refused| refused.to_string())?);
                return Ok(());
            }
            CatalogWork::Kept => return self.settle_attempts(),
            CatalogWork::Written(written, statement) => {
                let current = written.pack_digest == head.pack_digest
                    && written.graph == self.stated.graph
                    && statement == self.stated.digest()?;
                (PackCatalogEvent::Write, current, written)
            }
            CatalogWork::Withdrawn(written) => (PackCatalogEvent::Withdraw, false, written),
        };
        self.step(event, holds)
            .map_err(|refused| refused.to_string())?;
        self.written = Some(written);
        self.settle_attempts()
    }

    /// The attempts that failed are made good: nothing of them is left to say.
    fn settle_attempts(&mut self) -> Result<(), String> {
        if let Some(retry) = self.retry.take() {
            let applied = retry.phase.apply(ProjectionEvent::Apply, false);
            applied.map_err(|refused| refused.to_string())?;
        }
        Ok(())
    }

    /// Where the catalog stands.
    pub fn state(&self) -> PackCatalogProgress {
        self.state
    }

    /// What the graph holds now.
    pub fn written(&self) -> Option<&WrittenCatalog> {
        self.written.as_ref()
    }

    /// Whether one of `connectors` holds the namespace of a class that the written catalog of
    /// `head` calls its own, so that the catalog has to be derived again
    /// (MEDULLA-TYPED-PACKS-R106.26). A failed attempt has its own time for the next one.
    pub fn outdated_by<'a>(
        &self,
        head: &PackHeadView,
        connectors: impl Iterator<Item = &'a str> + Clone,
    ) -> bool {
        let current = self.state == PackCatalogProgress::Written
            && self.retry.is_none()
            && self.stated.statement.pack_digest == head.pack_digest
            && head.visible_record_id.as_ref() == Some(&head.record_id);
        let open = self.written.iter().flat_map(|own| &own.open_namespaces);
        current
            && open.into_iter().any(|namespace| {
                let mut others = connectors.clone();
                others.any(|other| holds_namespace(other, namespace))
            })
    }

    /// The attempts that failed and that nothing has made good since.
    pub fn retry(&self) -> Option<&PackProjectionRetry> {
        self.retry.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connector_pack_rows::projection_retry::RetryKnobs;
    use medulla_catalog_types::connector_pack::describe::AdmissionReceiptHead;
    use medulla_catalog_types::connector_pack::McpCatalogSnapshotBinding;
    use medulla_method_contract::contract::ResourceId;
    use PackCatalogProgress::{Waiting, Withdrawn, Written};

    fn digest(byte: u8) -> Digest256 {
        Digest256::from_bytes([byte; 32])
    }

    fn head(pack: u8) -> PackHeadView {
        PackHeadView {
            binding_revision: u64::from(pack),
            pack_digest: digest(pack),
            content_digest: digest(pack),
            catalog: McpCatalogSnapshotBinding {
                configuration_revision: 1,
                catalog_generation: 1,
                snapshot_digest: digest(1),
                child_connection_generation: 1,
                authorization_scope_digest: digest(1),
            },
            server_contract_version: None,
            server_package_version: "1".into(),
            record_id: format!("record-{pack}"),
            visible_record_id: None,
            committed_at_ms: 1,
        }
    }

    fn stated(pack: u8, version: &str) -> StatedCatalog {
        StatedCatalog {
            graph: "catalog".into(),
            stated_by: "host".into(),
            statement: ConnectorStatement {
                connector: ResourceId::new("demo").unwrap(),
                pack_digest: digest(pack),
                server_version: version.into(),
                owner: None,
                receipt: AdmissionReceiptHead {
                    receipt_id: "receipt".into(),
                    evidence_digest: digest(5),
                    admitted_at_ms: 1,
                },
                differences: Vec::new(),
            },
            agreement: PackAgreement::Matches,
        }
    }

    fn written(pack: u8, content: u8) -> WrittenCatalog {
        WrittenCatalog {
            graph: "catalog".into(),
            pack_digest: digest(pack),
            content_digest: Some(digest(content)),
            redacted: RedactedTexts::default(),
            refused_classes: RefusedClasses::default(),
            open_namespaces: BTreeSet::new(),
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R106.10
    #[test]
    fn the_work_on_an_outdated_statement_leaves_the_catalog_waiting() {
        let first = stated(1, "1");
        let mut catalog = PackCatalogState::describe(None, first.clone()).unwrap();
        assert_eq!(catalog.state(), Waiting);
        let work = CatalogWork::Written(written(1, 7), first.digest().unwrap());
        catalog.end_work(&head(1), work.clone()).unwrap();
        assert_eq!(catalog.state(), Written);
        // The same statement once more changes nothing; another one waits.
        let again = PackCatalogState::describe(Some(catalog.clone()), first).unwrap();
        assert_eq!(again, catalog);
        let mut newer = PackCatalogState::describe(Some(again), stated(1, "2")).unwrap();
        assert_eq!(newer.state(), Waiting);
        assert_eq!(newer.written(), Some(&written(1, 7)));
        // Work begun for the first statement ends now: the graph holds it, and the new one waits.
        newer.end_work(&head(1), work.clone()).unwrap();
        assert_eq!(newer.state(), Waiting);
        // So does work for a pack that was replaced meanwhile.
        let mut replaced = catalog.clone().replace_pack().unwrap();
        assert_eq!(replaced.state(), Waiting);
        replaced.end_work(&head(2), work).unwrap();
        assert_eq!(replaced.state(), Waiting);
    }

    // spec: MEDULLA-TYPED-PACKS-R106.10
    #[test]
    fn a_withdrawn_catalog_keeps_its_statement_and_returns() {
        let statement = stated(1, "1");
        let mut catalog = PackCatalogState::describe(None, statement.clone()).unwrap();
        let nothing = WrittenCatalog {
            content_digest: None,
            ..written(1, 7)
        };
        let withdrawn = CatalogWork::Withdrawn(nothing);
        catalog.end_work(&head(1), withdrawn).unwrap();
        assert_eq!(catalog.state(), Withdrawn);
        assert_eq!(catalog.stated, statement);
        assert_eq!(catalog.clone().replace_pack().unwrap().state(), Withdrawn);
        let back = CatalogWork::Written(written(1, 7), statement.digest().unwrap());
        catalog.end_work(&head(1), back).unwrap();
        assert_eq!(catalog.state(), Written);
    }

    // spec: MEDULLA-TYPED-PACKS-R096.2
    #[test]
    fn a_failed_attempt_at_a_catalog_is_forgotten_once_it_is_made_good() {
        let failed = |code: &str| {
            CatalogWork::Failed(FailedAttempt {
                code: code.into(),
                detail: None,
                retryable: true,
                now_ms: 10,
                knobs: RetryKnobs {
                    max_attempts: 2,
                    backoff_ms: 5,
                },
            })
        };
        let mut catalog = PackCatalogState::describe(None, stated(1, "1")).unwrap();
        catalog.end_work(&head(1), failed("ONE")).unwrap();
        let retry = catalog.retry().unwrap();
        assert_eq!((retry.attempt, retry.next_attempt_ms), (1, 15));
        assert!(!retry.is_terminal());
        catalog.end_work(&head(1), failed("TWO")).unwrap();
        assert!(catalog.retry().unwrap().is_terminal());
        assert_eq!(catalog.state(), Waiting);
        // The failures of one pack do not count for the next.
        catalog.end_work(&head(2), failed("THREE")).unwrap();
        assert_eq!(catalog.retry().unwrap().attempt, 1);
        catalog.end_work(&head(2), CatalogWork::Kept).unwrap();
        assert_eq!(catalog.retry(), None);
        assert_eq!(catalog.state(), Waiting);
    }
}
