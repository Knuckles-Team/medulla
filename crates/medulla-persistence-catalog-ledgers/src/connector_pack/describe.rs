//! Accepts what a host states about the packs of a tenant (MEDULLA-TYPED-PACKS-R106.10).
//!
//! A statement is judged against the pack the engine holds for exactly this tenant and
//! connector. All accepted statements of one request and their outbox events are one commit;
//! the projection worker derives the catalogs from them.

use std::collections::BTreeMap;

use medulla_agent_types::agent_component::{
    AgentComponentEntry, AgentComponentFacts, ToolSideEffects,
};
use medulla_agent_types::agent_library::{AgentLibraryLifecycle, AgentLibraryMutationContext};
use medulla_catalog_types::connector_pack::describe::{
    ConnectorPackDescribeResult, ConnectorStatement, PackAgreement, StatedEffect, StatementOutcome,
    MAX_DESCRIBED_CONNECTORS,
};
use medulla_catalog_types::connector_pack::ids::escape_pack_name;
use medulla_catalog_types::connector_pack::{
    PackEntryKind, PackImportRecord, CONNECTOR_PACK_SCHEMA_VERSION,
};
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::connector_pack_rows::admitted::{
    PackOwnerWrite, PackWriteEffects, PackWriteIdentity,
};
use medulla_persistence_records::connector_pack_rows::catalog_state::{
    PackCatalogState, WrittenCatalog,
};
use medulla_persistence_records::connector_pack_rows::decode_stored;
use medulla_types_contract::contract::{Digest256, ResourceId};
use redb::ReadableTable;

use super::{ConnectorPackCatalogExt, ConnectorPackHeadRow, ConnectorPackMemberRow};

const DESCRIBE_RESULT_SCHEMA_ID: &str = "connector-pack-describe-result.v1";

/// Statements about packs, over the Agent Library store.
pub trait ConnectorPackDescribeExt {
    /// Accept or refuse each statement; `stated_by` is the agent the catalogs are written as and
    /// `approved` answers whether somebody may import the pack of a connector now.
    fn describe_connector_packs(
        &self,
        context: AgentLibraryMutationContext,
        stated_by: &str,
        graph: &str,
        statements: &[ConnectorStatement],
        approved: &dyn Fn(&ResourceId) -> Result<(), String>,
    ) -> Result<ConnectorPackDescribeResult, String>;

    /// The head of `connector` when a host has described it.
    fn described_connector_pack(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Option<ConnectorPackHeadRow>, String>;

    /// Every connector of the tenant that has a pack.
    fn connector_names(&self, tenant_id: &str) -> Result<Vec<String>, String>;

    /// The published tools, prompts and skills of the current head with their components.
    fn published_pack_assets(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Vec<(ConnectorPackMemberRow, AgentComponentEntry)>, String>;

    /// End the work on a catalog: `written` is what the graph holds now, absent when the catalog
    /// was left as it is. A head that was described anew since keeps the newer statement.
    fn record_written_catalog(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        written: Option<&WrittenCatalog>,
    ) -> Result<(), String>;
}

/// What the pack says a call of this tool does: the strictest of its statements, and a write
/// when it makes none.
pub fn effect_of_pack(entry: &AgentComponentEntry) -> StatedEffect {
    let AgentComponentFacts::Tool {
        read_only_hint,
        destructive_hint,
        side_effects,
        ..
    } = &entry.facts
    else {
        return StatedEffect::Write;
    };
    let writes = side_effects
        .as_ref()
        .is_some_and(|effect| !matches!(effect, ToolSideEffects::None));
    if *destructive_hint == Some(true) {
        StatedEffect::Destroy
    } else if writes || *read_only_hint != Some(true) {
        StatedEffect::Write
    } else {
        StatedEffect::Read
    }
}

impl ConnectorPackDescribeExt for AgentLibraryStore {
    fn describe_connector_packs(
        &self,
        context: AgentLibraryMutationContext,
        stated_by: &str,
        graph: &str,
        statements: &[ConnectorStatement],
        approved: &dyn Fn(&ResourceId) -> Result<(), String>,
    ) -> Result<ConnectorPackDescribeResult, String> {
        if statements.is_empty() || statements.len() > MAX_DESCRIBED_CONNECTORS {
            return Err(format!(
                "INVALID_ARGUMENT: one request describes 1 to {MAX_DESCRIBED_CONNECTORS} connectors"
            ));
        }
        let judged: Vec<Judged> = statements
            .iter()
            .map(|row| Judged {
                verdict: judge(self, &context.tenant_id, row, approved),
                statement: row,
            })
            .collect();
        let body = rmp_serde::to_vec_named(&(graph, stated_by, statements))
            .map_err(|error| error.to_string())?;
        let discriminator = Digest256::framed(b"eg/connector-pack-describe/v1", &[&body])?.to_hex();
        let identity = PackWriteIdentity {
            purpose: "connector-pack:describe",
            kind: "connector-pack-describe",
            slug: "connector-pack-describe",
            subject: graph,
            revision: 0,
            discriminator: Some(&discriminator),
            result_schema: DESCRIBE_RESULT_SCHEMA_ID,
            noun: "connector pack description",
        };
        let mut outbox = Vec::new();
        for (record, _) in judged.iter().filter_map(|row| row.verdict.as_ref().ok()) {
            outbox.push(super::commit::import_event(record)?);
        }
        let effects = PackWriteEffects {
            operations: super::admin::admin_operation(
                "connector-pack-describe",
                &statements[0].connector,
                &discriminator,
            ),
            outbox,
        };
        self.commit_pack_write(&context, identity, effects, |write, _staged| {
            let state = |row: &Judged<'_>, agreement| PackCatalogState {
                graph: graph.to_string(),
                stated_by: stated_by.to_string(),
                statement: row.statement.clone(),
                agreement,
                written: None,
            };
            let mut outcomes = Vec::with_capacity(judged.len());
            for row in &judged {
                let stored = match &row.verdict {
                    Ok((_, agreement)) => store(write, &context.tenant_id, state(row, *agreement))?
                        .map(|()| *agreement),
                    Err(refusal) => Err(refusal.clone()),
                };
                outcomes.push(outcome(row.statement, stored));
            }
            Ok(ConnectorPackDescribeResult {
                schema_version: CONNECTOR_PACK_SCHEMA_VERSION,
                tenant_id: context.tenant_id.clone(),
                outcomes,
            })
        })
    }

    fn described_connector_pack(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Option<ConnectorPackHeadRow>, String> {
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        Ok(head_of(&heads, tenant_id, connector)?.filter(|head| head.catalog.is_some()))
    }

    fn connector_names(&self, tenant_id: &str) -> Result<Vec<String>, String> {
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let mut names = Vec::new();
        for row in heads
            .range((tenant_id, "")..)
            .map_err(|error| error.to_string())?
        {
            let (key, _) = row.map_err(|error| error.to_string())?;
            let (tenant, connector) = key.value();
            if tenant != tenant_id {
                break;
            }
            names.push(connector.to_string());
        }
        Ok(names)
    }

    fn published_pack_assets(
        &self,
        tenant_id: &str,
        connector: &ResourceId,
    ) -> Result<Vec<(ConnectorPackMemberRow, AgentComponentEntry)>, String> {
        let mut assets = Vec::new();
        for member in self.connector_pack_members(tenant_id, connector)? {
            let asset = matches!(
                member.kind,
                PackEntryKind::Tool | PackEntryKind::Prompt | PackEntryKind::Skill
            );
            if !asset || member.lifecycle != AgentLibraryLifecycle::Published {
                continue;
            }
            let entry = self
                .current_component(tenant_id, &member.component_id)?
                .ok_or_else(|| "CORRUPT_CONNECTOR_PACK: member has no component".to_string())?;
            assets.push((member, entry));
        }
        Ok(assets)
    }

    fn record_written_catalog(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        written: Option<&WrittenCatalog>,
    ) -> Result<(), String> {
        let body = rmp_serde::to_vec_named(&written).map_err(|error| error.to_string())?;
        let discriminator = Digest256::framed(b"eg/connector-catalog-written/v1", &[&body])?;
        let discriminator = discriminator.to_hex();
        let identity = PackWriteIdentity {
            purpose: "connector-pack:reproject",
            kind: "connector-catalog-written",
            slug: "connector-catalog-written",
            subject: connector.as_str(),
            revision: 0,
            discriminator: Some(&discriminator),
            result_schema: "connector-catalog-written-result.v1",
            noun: "written connector catalog",
        };
        let effects = PackWriteEffects {
            operations: super::admin::admin_operation(
                "connector-catalog-written",
                connector,
                &discriminator,
            ),
            outbox: Vec::new(),
        };
        self.commit_pack_write(&context, identity, effects, |write, _staged| {
            let mut heads = write.open_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
            let head = head_of(&heads, &context.tenant_id, connector)?;
            let Some(mut head) = head else {
                return Ok(());
            };
            if let (Some(state), Some(written)) = (head.catalog.as_mut(), written) {
                state.written = Some(written.clone());
            }
            if head.head.visible_record_id.as_ref() == Some(&head.head.record_id) {
                head.projection_retry = None;
            }
            let bytes =
                medulla_storage_recovery::codec::encode_bounded(&head, "connector pack head")?;
            heads
                .insert(
                    (context.tenant_id.as_str(), connector.as_str()),
                    bytes.as_slice(),
                )
                .map_err(|error| error.to_string())?;
            Ok(())
        })
    }
}

/// One stored head, when there is one.
fn head_of(
    heads: &impl ReadableTable<(&'static str, &'static str), &'static [u8]>,
    tenant: &str,
    connector: &ResourceId,
) -> Result<Option<ConnectorPackHeadRow>, String> {
    heads
        .get((tenant, connector.as_str()))
        .map_err(|error| error.to_string())?
        .map(|row| decode_stored(row.value(), "connector pack head"))
        .transpose()
}

struct Judged<'a> {
    statement: &'a ConnectorStatement,
    /// The import the statement is about and how the server compares with it, or the refusal.
    verdict: Result<(PackImportRecord, PackAgreement), String>,
}

fn outcome(row: &ConnectorStatement, stored: Result<PackAgreement, String>) -> StatementOutcome {
    let connector = row.connector.clone();
    match stored {
        Ok(agreement) => StatementOutcome::Accepted {
            connector,
            pack_digest: row.pack_digest,
            agreement,
        },
        Err(refusal) => {
            let (code, detail) = refusal.split_once(':').unwrap_or((&refusal, ""));
            StatementOutcome::Refused {
                connector,
                code: code.trim().to_string(),
                detail: detail.trim().to_string(),
            }
        }
    }
}

/// Judge one statement against the pack of its connector.
fn judge(
    store: &AgentLibraryStore,
    tenant: &str,
    row: &ConnectorStatement,
    approved: &dyn Fn(&ResourceId) -> Result<(), String>,
) -> Result<(PackImportRecord, PackAgreement), String> {
    row.validate()?;
    let current = current_import(store, tenant, &row.connector)?;
    let record = current
        .filter(|(head, _)| head.head.pack_digest == row.pack_digest)
        .map(|(_, record)| record)
        .ok_or_else(|| mismatch(&row.connector))?;
    approved(&row.connector).map_err(|error| format!("PACK_NOT_APPROVED: {error}"))?;
    let mut tools = BTreeMap::new();
    let assets = if row.differences.is_empty() {
        Vec::new()
    } else {
        store.published_pack_assets(tenant, &row.connector)?
    };
    for (member, entry) in assets {
        if member.kind != PackEntryKind::Tool {
            continue;
        }
        let name = member.uri.rsplit('/').next().unwrap_or_default();
        tools.insert(name.to_string(), effect_of_pack(&entry));
    }
    let mut agreement = PackAgreement::Matches;
    for tool in &row.differences {
        let of_pack = tools.get(&escape_pack_name(&tool.tool));
        if of_pack.is_some() != tool.served {
            agreement = PackAgreement::DiffersFromPack;
        }
        if let (Some(of_pack), Some(stated)) = (of_pack, tool.effect) {
            if stated < *of_pack {
                return Err(format!(
                    "EFFECT_LOOSER_THAN_PACK: tool '{}' is stated milder than its pack says",
                    tool.tool
                ));
            }
        }
    }
    Ok((record, agreement))
}

fn mismatch(connector: &ResourceId) -> String {
    format!(
        "PACK_DIGEST_MISMATCH: the engine holds no pack of '{}' with this digest",
        connector.as_str()
    )
}

/// The current head of a connector with its import record, when it has one.
pub(super) fn current_import(
    store: &AgentLibraryStore,
    tenant: &str,
    connector: &ResourceId,
) -> Result<Option<(ConnectorPackHeadRow, PackImportRecord)>, String> {
    let read = store.read()?;
    let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
    let imports = read.open_owner_table(medulla_storage::CONNECTOR_PACK_IMPORTS)?;
    let Some(head) = head_of(&heads, tenant, connector)? else {
        return Ok(None);
    };
    let record = imports
        .get((tenant, connector.as_str(), head.head.binding_revision))
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "CORRUPT_CONNECTOR_PACK: head has no import record".to_string())?;
    let record = decode_stored(record.value(), "connector pack import record")?;
    Ok(Some((head, record)))
}

/// The event that has the worker look at the catalog of a connector again, when it has a pack.
/// A withdrawal publishes it in its own commit (MEDULLA-TYPED-PACKS-R106.9).
pub(super) fn catalog_event(
    store: &AgentLibraryStore,
    tenant: &str,
    connector: &ResourceId,
) -> Result<Vec<medulla_mutation_types::mutation_scope::MutationOutboxIntent>, String> {
    current_import(store, tenant, connector)?
        .map(|(_, record)| super::commit::import_event(&record))
        .into_iter()
        .collect()
}

/// Store an accepted statement on its head. The head is compared again inside the write: one
/// that was replaced since the statement was judged refuses it, and only it.
fn store(
    write: &PackOwnerWrite<'_>,
    tenant: &str,
    mut state: PackCatalogState,
) -> Result<Result<(), String>, String> {
    let connector = state.statement.connector.clone();
    let mut heads = write.open_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
    let current = head_of(&heads, tenant, &connector)?;
    let current = current.filter(|row| row.head.pack_digest == state.statement.pack_digest);
    let Some(mut head) = current else {
        return Ok(Err(mismatch(&connector)));
    };
    state.written = head.catalog.take().and_then(|before| before.written);
    // What failed for the last statement says nothing about this one.
    if head.head.visible_record_id.as_ref() == Some(&head.head.record_id) {
        head.projection_retry = None;
    }
    head.catalog = Some(state);
    let bytes = medulla_storage_recovery::codec::encode_bounded(&head, "connector pack head")?;
    heads
        .insert((tenant, connector.as_str()), bytes.as_slice())
        .map_err(|error| error.to_string())?;
    Ok(Ok(()))
}
