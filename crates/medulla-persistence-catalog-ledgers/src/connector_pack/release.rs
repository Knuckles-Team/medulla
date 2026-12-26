//! MEDULLA-TYPED-PACKS-R107.3: the active release summary and the one pending
//! breaking release of a connector pack.
//!
//! The import commit writes the active summary, in a row of its own, with the head
//! it moves. A breaking release never moves the head: it is stored as the head's
//! pending release, by the one write
//! [`AgentLibraryStore::hold_connector_pack_release`]. The next release, whether
//! it serves or is held as well, ends the hold through `PackReleaseMachine`, and
//! the head remembers what the ended one was.

use medulla_agent_types::agent_library::AgentLibraryMutationContext;
use medulla_catalog_types::connector_pack::conformance_evidence::{
    ConformanceEvidence, ConformanceEvidenceEvent,
};
use medulla_catalog_types::connector_pack::contract_version::{
    HeldPackRelease, HoldDecision, HoldRequest, PackRelease, PendingPackRelease,
};
use medulla_catalog_types::connector_pack::PackHeadRef;
use medulla_method_contract::contract::{Digest256, ResourceId};
use redb::ReadableTable;

use super::undecodable::UndecodableRows;
use super::{ConnectorPackHeadRow, ConnectorPackReleaseRow};
use medulla_connector_pack_records::connector_pack_rows::{
    decode_stored, HoldEnd, PACK_RECORD_UNDECODABLE,
};
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::connector_pack_rows::admitted::{
    PackOwnerWrite, PackWriteEffects, PackWriteIdentity,
};
use medulla_storage::{AgentLibraryOwner, ScopedRead};

const RELEASE_HOLD_RESULT_SCHEMA_ID: &str = "connector-pack-release-hold-result.v1";

/// The active and held releases of a connector pack, over the Agent Library store.
pub trait ConnectorPackReleaseExt {
    /// The release summary the connector's current head activated, read under
    /// the verified tenant's key. A connector with no head, or a head written
    /// before summaries existed, has none: the next import has no baseline. A head that no
    /// longer decodes is replaced by that import (MEDULLA-TYPED-PACKS-R041.2), so it has no
    /// baseline either.
    fn connector_pack_release(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Option<PackRelease>, String>;

    /// The breaking release held behind a change request, if any.
    fn connector_pack_pending_release(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Option<PendingPackRelease>, String>;

    /// The releases whose hold ended before they served, oldest first.
    fn connector_pack_ended_releases(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Vec<HeldPackRelease>, String>;

    /// Store `pending` on the connector's head row in one admitted write. The
    /// write is a compare-and-set on the head: a head that moved since the diff
    /// read it refuses `PACK_HEAD_CONFLICT`, and nothing but the pending field
    /// of the row changes, so the active release keeps serving.
    fn hold_connector_pack_release(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        expected_head: &PackHeadRef,
        pending: PendingPackRelease,
    ) -> Result<PendingPackRelease, String>;

    /// Let the held release that proposed `proposed_digest` wait for the stored change request
    /// `request` (MEDULLA-TYPED-PACKS-R107.7). A release that waits for another one refuses
    /// `CONFLICT`, unless that is `gone`, a request that is no longer stored. Without such a
    /// release nothing changes.
    fn bind_connector_pack_release(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        proposed_digest: &str,
        request: &HoldRequest,
        gone: Option<&HoldRequest>,
    ) -> Result<(), String>;

    /// End the hold of the release whose change request proposed `proposed_digest`, because
    /// `decision` rejected it for `reason`. A decision on another request is refused. Without
    /// such a release nothing changes.
    fn reject_connector_pack_release(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        proposed_digest: &str,
        decision: &HoldDecision,
        reason: &str,
    ) -> Result<(), String>;
}

impl ConnectorPackReleaseExt for AgentLibraryStore {
    fn connector_pack_release(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Option<PackRelease>, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, connector.as_str())?;
        let read = self.read()?;
        let row = release_row(&read, tenant_id, connector, UndecodableRows::Replace)?;
        Ok(row.and_then(|row| row.release))
    }

    fn connector_pack_pending_release(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Option<PendingPackRelease>, String> {
        Ok(
            connector_pack_head_row(self, tenant_id, connector, UndecodableRows::Refuse)?
                .and_then(|head| head.pending_release),
        )
    }

    fn connector_pack_ended_releases(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Vec<HeldPackRelease>, String> {
        Ok(
            connector_pack_head_row(self, tenant_id, connector, UndecodableRows::Refuse)?
                .map(|head| head.ended_releases)
                .unwrap_or_default(),
        )
    }

    fn hold_connector_pack_release(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        expected_head: &PackHeadRef,
        pending: PendingPackRelease,
    ) -> Result<PendingPackRelease, String> {
        medulla_agent_types::agent_library::validate_key(&context.tenant_id, connector.as_str())?;
        medulla_catalog_types::connector_pack::validate_connector(connector)?;
        pending.validate().map_err(|error| error.to_string())?;
        change_release(self, &context, connector, "hold", &pending, |head| {
            if head.head.binding_revision != expected_head.binding_revision
                || head.head.pack_digest != expected_head.pack_digest
            {
                return Err("PACK_HEAD_CONFLICT: connector pack head changed".to_string());
            }
            // The same release held once more is still the one that is held.
            let held = head.pending_release.as_ref();
            if held.is_some_and(|held| held.view().change_request != pending.view().change_request)
            {
                let next = pending.release.version.version.as_str();
                head.end_held_release(HoldEnd::SupersededBy(next))?;
            }
            let waits_for = head.pending_release.take().and_then(|held| held.waits_for);
            head.pending_release = Some(PendingPackRelease {
                waits_for,
                ..pending.clone()
            });
            Ok(())
        })?;
        Ok(pending)
    }

    fn bind_connector_pack_release(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        proposed_digest: &str,
        request: &HoldRequest,
        gone: Option<&HoldRequest>,
    ) -> Result<(), String> {
        let subject = (proposed_digest, request, gone);
        change_release(self, &context, connector, "bind", &subject, |head| {
            let Some(held) = head
                .pending_release
                .as_mut()
                .filter(|held| held.change_request.proposed_digest == proposed_digest)
            else {
                return Ok(());
            };
            let other = held
                .waits_for
                .as_ref()
                .filter(|bound| *bound != request && Some(*bound) != gone);
            if let Some(other) = other {
                return Err(other.conflict());
            }
            held.waits_for = Some(request.clone());
            Ok(())
        })
    }

    fn reject_connector_pack_release(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        proposed_digest: &str,
        decision: &HoldDecision,
        reason: &str,
    ) -> Result<(), String> {
        let subject = (proposed_digest, reason);
        change_release(self, &context, connector, "reject", &subject, |head| {
            let held = head.pending_release.as_ref();
            let held = held.filter(|held| held.change_request.proposed_digest == proposed_digest);
            if let Some(held) = held {
                held.admit_decision(decision)?;
                head.end_held_release(HoldEnd::Rejected(reason))?;
            }
            Ok(())
        })
    }
}

/// Change what a head knows of its held releases, in one admitted write. `subject` tells one
/// change of the kind `verb` from another.
fn change_release(
    store: &AgentLibraryStore,
    context: &AgentLibraryMutationContext,
    connector: &ResourceId,
    verb: &'static str,
    subject: &impl serde::Serialize,
    change: impl FnOnce(&mut ConnectorPackHeadRow) -> Result<(), String>,
) -> Result<(), String> {
    let subject = rmp_serde::to_vec_named(subject).map_err(|error| error.to_string())?;
    let discriminator = Digest256::framed(
        b"eg/connector-pack-release-hold/v2",
        &[verb.as_bytes(), connector.as_str().as_bytes(), &subject],
    )
    .map(Digest256::to_hex)?;
    let identity = PackWriteIdentity {
        purpose: "connector-pack:release-hold",
        kind: "connector-pack-release-hold",
        slug: "connector-pack-release-hold",
        subject: connector.as_str(),
        revision: 0,
        discriminator: Some(&discriminator),
        result_schema: RELEASE_HOLD_RESULT_SCHEMA_ID,
        noun: "connector pack release hold",
    };
    let effects = PackWriteEffects {
        operations: super::admin::admin_operation(
            &format!("connector-pack-release-{verb}"),
            connector,
            &discriminator,
        ),
        outbox: Vec::new(),
    };
    let tenant = context.tenant_id.as_str();
    store.commit_pack_write(context, identity, effects, |write, _staged| {
        let mut heads = write.open_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let current = heads
            .get((tenant, connector.as_str()))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "PACK_HEAD_CONFLICT: connector pack head is absent".to_string())?;
        let mut head: ConnectorPackHeadRow = decode_stored(current.value(), "connector pack head")?;
        drop(current);
        change(&mut head)?;
        let bytes = medulla_storage_layout::codec::encode_bounded(&head, "connector pack head")?;
        heads
            .insert((tenant, connector.as_str()), bytes.as_slice())
            .map_err(|error| error.to_string())?;
        Ok(())
    })
}

fn connector_pack_head_row(
    store: &AgentLibraryStore,
    tenant_id: &str,
    connector: &ResourceId,
    mode: UndecodableRows,
) -> Result<Option<ConnectorPackHeadRow>, String> {
    medulla_agent_types::agent_library::validate_key(tenant_id, connector.as_str())?;
    head_row(&store.read()?, tenant_id, connector, mode)
}

/// What the current head of `connector` is compared and judged by, or none without a head. The
/// two rows are of one read. `mode` is for the head alone: see [`committed_release`].
pub(super) fn release_row(
    read: &ScopedRead<'_, AgentLibraryOwner>,
    tenant_id: &str,
    connector: &ResourceId,
    mode: UndecodableRows,
) -> Result<Option<ConnectorPackReleaseRow>, String> {
    let Some(head) = head_row(read, tenant_id, connector, mode)? else {
        return Ok(None);
    };
    let rows = read.open_owner_table(medulla_storage::CONNECTOR_PACK_RELEASES)?;
    let row = rows
        .get((tenant_id, connector.as_str()))
        .map_err(|error| error.to_string())?;
    committed_release(&head, connector, row.as_ref().map(|row| row.value())).map(Some)
}

/// The release row that was committed with `head`. A head never exists without it, so a row that
/// is absent, belongs to another revision or does not decode is damage: it is refused by name,
/// also for an import, and never read as a connector without a release. An import that did so
/// would pass the check of a breaking change (MEDULLA-TYPED-PACKS-R106.22).
pub(super) fn committed_release(
    head: &ConnectorPackHeadRow,
    connector: &ResourceId,
    stored: Option<&[u8]>,
) -> Result<ConnectorPackReleaseRow, String> {
    let what = format!(
        "connector pack release of connector '{}'",
        connector.as_str()
    );
    let revision = head.head.binding_revision;
    let damaged = |found: &str| {
        format!(
            "{PACK_RECORD_UNDECODABLE}: stored {what} {found}, but the head is of revision \
             {revision}: restore the store from a backup, or take the importer of the connector \
             away (Unbind), bind it again and import the pack anew"
        )
    };
    let bytes = stored.ok_or_else(|| damaged("is absent"))?;
    let row: ConnectorPackReleaseRow = decode_stored(bytes, &what)?;
    if row.binding_revision != revision {
        return Err(damaged(&format!("is of revision {}", row.binding_revision)));
    }
    Ok(row)
}

/// End a release row that [`committed_release`] refuses, in the write that takes the importer of
/// `connector` away: the row that follows has no release and revoked evidence, so nothing serves
/// or compares by what was lost, and the next import, which an administrator has to allow by a new
/// binding, has no baseline. A row that is as it was committed stays.
pub(super) fn end_damaged_release(
    write: &PackOwnerWrite<'_>,
    context: &AgentLibraryMutationContext,
    connector: &ResourceId,
) -> Result<(), String> {
    let key = (context.tenant_id.as_str(), connector.as_str());
    let head: Option<ConnectorPackHeadRow> = {
        let heads = write.open_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let row = heads.get(key).map_err(|error| error.to_string())?;
        // An import replaces a head that does not decode, together with its release.
        row.and_then(|row| decode_stored(row.value(), "connector pack head").ok())
    };
    let Some(head) = head else {
        return Ok(());
    };
    let sound = {
        let rows = write.open_table(medulla_storage::CONNECTOR_PACK_RELEASES)?;
        let row = rows.get(key).map_err(|error| error.to_string())?;
        committed_release(&head, connector, row.as_ref().map(|row| row.value())).is_ok()
    };
    if sound {
        return Ok(());
    }
    let at_ms = context.created_at_ms;
    let mut evidence = ConformanceEvidence::issue(
        context.tenant_id.clone(),
        connector.clone(),
        head.head.binding_revision,
        head.head.pack_digest,
        Default::default(),
        at_ms,
        0,
    );
    let revoked = evidence.apply(ConformanceEvidenceEvent::Revoke, at_ms);
    revoked.map_err(|refused| refused.to_string())?;
    let row = ConnectorPackReleaseRow {
        binding_revision: head.head.binding_revision,
        release: None,
        conformance_evidence: evidence,
    };
    write_release_row(write, key.0, key.1, &row)
}

/// Write the row beside the head of `connector`, in the write that changes either.
pub(super) fn write_release_row(
    write: &PackOwnerWrite<'_>,
    tenant: &str,
    connector: &str,
    row: &ConnectorPackReleaseRow,
) -> Result<(), String> {
    let bytes = medulla_storage_layout::codec::encode_bounded(row, "connector pack release")?;
    write
        .open_table(medulla_storage::CONNECTOR_PACK_RELEASES)?
        .insert((tenant, connector), bytes.as_slice())
        .map(drop)
        .map_err(|error| error.to_string())
}

fn head_row(
    read: &ScopedRead<'_, AgentLibraryOwner>,
    tenant_id: &str,
    connector: &ResourceId,
    mode: UndecodableRows,
) -> Result<Option<ConnectorPackHeadRow>, String> {
    let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
    let Some(row) = heads
        .get((tenant_id, connector.as_str()))
        .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    match decode_stored(row.value(), "connector pack head") {
        Ok(head) => Ok(Some(head)),
        Err(_) if mode == UndecodableRows::Replace => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connector_pack::projection::tests::commit_pack;
    use crate::connector_pack::ConnectorPackCatalogExt;
    use medulla_catalog_types::connector_pack::contract_version::{
        ContractBreak, ContractBreakKind, PackContractVersion,
    };
    use medulla_catalog_types::connector_pack::release_machine::ReleaseStatus;
    use medulla_method_contract::transition_refused::MachineState;

    const TENANT: &str = "tenant-a";

    fn pending(version: &str, digit: char) -> PendingPackRelease {
        let digest = format!("sha256:{}", digit.to_string().repeat(64));
        PendingPackRelease {
            release: PackRelease {
                version: PackContractVersion {
                    connector: "demo".into(),
                    version: version.into(),
                    contract_digest: digest.clone(),
                    ontology_digest: digest.clone(),
                    shapes_digest: digest.clone(),
                    supersedes: None,
                },
                fields: Default::default(),
                mappings: Default::default(),
                schemas: Default::default(),
            },
            status: ReleaseStatus::Pending,
            pack_digest: Digest256::from_bytes([9; 32]),
            breaks: vec![ContractBreak {
                kind: ContractBreakKind::RemovedClass,
                item: "http://example.org/Order".into(),
            }],
            total_breaks: 1,
            change_request: serde_json::from_value(serde_json::json!({
                "target": "pack:demo",
                "proposed_digest": digest,
                "state": "open",
                "reviewers": [],
            }))
            .unwrap(),
            waits_for: None,
            staged: None,
        }
    }

    fn rejection(graph: &str) -> HoldDecision {
        HoldDecision {
            request: HoldRequest {
                graph: graph.into(),
                request_id: "change_request:demo".into(),
                opened_by: "importer".into(),
                reviewers: vec!["importer".into(), "steward".into()],
            },
            approved: false,
            decided_by: "steward".into(),
            principal: "steward".into(),
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R107.7
    #[test]
    fn only_the_reviewers_of_its_own_request_decide_a_held_release() {
        let mut held = pending("2", '2');
        let decision = HoldDecision {
            approved: true,
            ..rejection("graph-a")
        };
        assert!(held.admit_decision(&decision).is_err());
        held.waits_for = Some(decision.request.clone());
        held.admit_decision(&decision).unwrap();
        let refused = |change: &dyn Fn(&mut HoldDecision)| {
            let mut other = decision.clone();
            change(&mut other);
            let refusal = held.admit_decision(&other).unwrap_err();
            assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
        };
        refused(&|other| other.request.graph = "graph-b".into());
        refused(&|other| other.request.request_id = "change_request:other".into());
        refused(&|other| other.request.opened_by = "steward-2".into());
        refused(&|other| other.request.reviewers.push("mallory".into()));
        refused(&|other| other.principal = "mallory".into());
        refused(&|other| other.decided_by = "mallory".into());
        refused(&|other| other.decided_by = "importer".into());
        // The opener may give up its own request.
        let given_up = HoldDecision {
            approved: false,
            decided_by: "importer".into(),
            ..decision
        };
        held.admit_decision(&given_up).unwrap();
    }

    // spec: MEDULLA-TYPED-PACKS-R107.2
    // spec: MEDULLA-TYPED-PACKS-R107.4
    #[test]
    fn a_held_release_ends_by_an_event_and_stays_visible() {
        let (_dir, store) = medulla_persistence_records::agent_fixtures::open_agent_store();
        let demo = ResourceId::new("demo").unwrap();
        let context = |key: &str, nonce: u8| {
            medulla_persistence_records::agent_fixtures::mutation_context(
                &store,
                TENANT,
                key,
                nonce,
                0,
                "connector-pack:release-hold",
            )
        };
        let first = commit_pack(&store, TENANT, "demo", 1, None, 1);
        let head = PackHeadRef {
            binding_revision: first.binding_revision,
            pack_digest: first.pack_digest,
        };
        let hold = |key: &str, nonce: u8, release: &PendingPackRelease| {
            store
                .hold_connector_pack_release(context(key, nonce), &demo, &head, release.clone())
                .unwrap();
        };
        let shown = || {
            let status = store.connector_pack_status(TENANT, &demo).unwrap();
            status
                .held_releases
                .into_iter()
                .map(|held| {
                    let why = held.superseded_by.or(held.reason).unwrap_or_default();
                    (held.version, held.status.stored(), why)
                })
                .collect::<Vec<_>>()
        };
        let row = |version: &str, status, why: &str| (version.to_string(), status, why.to_string());

        let (two, three, four) = (pending("2", '2'), pending("3", '3'), pending("4", '4'));
        hold("hold-2", 2, &two);
        hold("hold-2-again", 3, &two);
        assert_eq!(shown(), [row("2", "pending", "")]);
        // Another held release takes the place of the first.
        hold("hold-3", 4, &three);
        let superseded = row("2", "superseded", "3");
        assert_eq!(shown(), [superseded.clone(), row("3", "pending", "")]);
        // A rejection of a request that holds nothing changes nothing.
        let decision = rejection("graph-a");
        let reject = |key: &str, nonce: u8, digest: &str| {
            let context = context(key, nonce);
            store.reject_connector_pack_release(context, &demo, digest, &decision, "not now")
        };
        reject("reject-2", 5, &two.change_request.proposed_digest).unwrap();
        assert_eq!(shown().len(), 2);
        assert_eq!(shown()[1].1, "pending");
        // A release that waits for no stored request, or for another one, is not rejected.
        let digest = three.change_request.proposed_digest.as_str();
        let bind = |key: &str, nonce: u8, graph: &str, gone: Option<&str>| {
            let gone = gone.map(|graph| rejection(graph).request);
            store.bind_connector_pack_release(
                context(key, nonce),
                &demo,
                digest,
                &rejection(graph).request,
                gone.as_ref(),
            )
        };
        assert!(reject("reject-3a", 9, digest).is_err());
        bind("bind-b", 10, "graph-b", None).unwrap();
        assert!(reject("reject-3b", 11, digest).is_err());
        assert_eq!(shown()[1].1, "pending");
        // It waits for one request; another takes its place only when that one is gone, and the
        // same release held once more waits for the same request.
        let conflict = bind("bind-a", 12, "graph-a", None).unwrap_err();
        assert!(conflict.starts_with("CONFLICT"), "{conflict}");
        bind("bind-a-instead", 13, "graph-a", Some("graph-b")).unwrap();
        hold("hold-3-again", 14, &three);
        reject("reject-3", 6, digest).unwrap();
        let rejected = row("3", "rejected", "not now");
        assert_eq!(shown(), [superseded.clone(), rejected.clone()]);
        assert!(store
            .connector_pack_pending_release(TENANT, &demo)
            .unwrap()
            .is_none());
        // An import that serves ends the hold as well.
        hold("hold-4", 7, &four);
        commit_pack(&store, TENANT, "demo", 2, Some(head.clone()), 8);
        let last = shown().pop().unwrap();
        assert_eq!((last.0.as_str(), last.1), ("4", "superseded"));
        assert_eq!(shown()[..2], [superseded, rejected]);
    }
}
