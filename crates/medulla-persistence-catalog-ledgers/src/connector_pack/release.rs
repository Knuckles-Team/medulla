//! MEDULLA-TYPED-PACKS-R107.3: the active release summary and the one pending
//! breaking release of a connector pack.
//!
//! Both live on the connector's head row. The import commit writes the active
//! summary with the head it moves. A breaking release never moves the head: it
//! is stored here as the head's pending release, by the one write
//! [`AgentLibraryStore::hold_connector_pack_release`]. The next release, whether
//! it serves or is held as well, ends the hold through `PackReleaseMachine`, and
//! the head remembers what the ended one was.

use medulla_agent_types::agent_library::AgentLibraryMutationContext;
use medulla_catalog_types::connector_pack::contract_version::{
    HeldPackRelease, PackRelease, PendingPackRelease,
};
use medulla_catalog_types::connector_pack::PackHeadRef;
use medulla_types_contract::contract::{Digest256, ResourceId};
use redb::ReadableTable;

use super::undecodable::UndecodableRows;
use super::ConnectorPackHeadRow;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::connector_pack_rows::admitted::{
    PackWriteEffects, PackWriteIdentity,
};
use medulla_persistence_records::connector_pack_rows::HoldEnd;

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

    /// End the hold of the release whose change request proposed `proposed_digest`, because the
    /// request was rejected for `reason`. Without such a release nothing changes.
    fn reject_connector_pack_release(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        proposed_digest: &str,
        reason: &str,
    ) -> Result<(), String>;
}

impl ConnectorPackReleaseExt for AgentLibraryStore {
    fn connector_pack_release(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Option<PackRelease>, String> {
        Ok(
            connector_pack_head_row(self, tenant_id, connector, UndecodableRows::Replace)?
                .and_then(|head| head.release),
        )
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
            head.pending_release = Some(pending.clone());
            Ok(())
        })?;
        Ok(pending)
    }

    fn reject_connector_pack_release(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        proposed_digest: &str,
        reason: &str,
    ) -> Result<(), String> {
        let subject = (proposed_digest, reason);
        change_release(self, &context, connector, "reject", &subject, |head| {
            let held = head.pending_release.as_ref();
            if held.is_some_and(|held| held.change_request.proposed_digest == proposed_digest) {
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
        let mut head: ConnectorPackHeadRow =
            medulla_persistence_records::connector_pack_rows::decode_stored(
                current.value(),
                "connector pack head",
            )?;
        drop(current);
        change(&mut head)?;
        let bytes = medulla_storage_recovery::codec::encode_bounded(&head, "connector pack head")?;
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
    let read = store.read()?;
    let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
    let Some(row) = heads
        .get((tenant_id, connector.as_str()))
        .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    match medulla_persistence_records::connector_pack_rows::decode_stored(
        row.value(),
        "connector pack head",
    ) {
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
    use medulla_types_contract::transition_refused::MachineState;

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
            staged: None,
        }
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
        let reject = |key: &str, nonce: u8, digest: &str| {
            store
                .reject_connector_pack_release(context(key, nonce), &demo, digest, "not now")
                .unwrap();
        };
        reject("reject-2", 5, &two.change_request.proposed_digest);
        assert_eq!(shown().len(), 2);
        assert_eq!(shown()[1].1, "pending");
        reject("reject-3", 6, &three.change_request.proposed_digest);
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
