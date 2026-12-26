//! The administrative ConnectorPack writes: importer binding and permanent
//! retirement (PB3, ruling D7), and the live body-holder set the orphan
//! reconciler compares the Blob CAS against (PA3).
//!
//! Each write is one admitted Agent Library batch through
//! [`AgentLibraryStore::commit_pack_write`], so a lost response replays its
//! recorded result and the same key with a different body is refused.

use redb::ReadableTable;
use std::collections::BTreeSet;

use medulla_agent_types::agent_template::{AgentTemplateMutationKind, TemplateOrigin};
use medulla_agent_types::{
    agent_component::AgentComponentEntry, agent_component::AgentComponentMutationKind,
};
use medulla_agent_types::{
    agent_library::AgentLibraryLifecycle, agent_library::AgentLibraryMutationContext,
};
use medulla_catalog_types::{
    connector_pack::ConnectorPackBindingResult, connector_pack::PackRetireResult,
};
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::MutationSurface;
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types::protocol::Method;
use medulla_types_contract::contract::{Digest256, ResourceId};

use super::commit::{
    apply_catalog_rows, component_effects, ConnectorPackComponentCommit,
    ConnectorPackTemplateCommit, PackCatalogRows,
};
use super::{ConnectorPackBindingRow, ConnectorPackBodyHolderRow, ConnectorPackMemberRow};
use crate::connector_pack::ConnectorPackCatalogExt;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::connector_pack_rows::admitted::{
    PackOwnerWrite, PackWriteEffects, PackWriteIdentity,
};
use medulla_persistence_records::connector_pack_rows::ConnectorPackHolderCommit;

/// Typed mutation-result schema of a binding change.
pub(crate) const CONNECTOR_PACK_BINDING_RESULT_SCHEMA_ID: &str = "connector-pack-binding-result.v1";
/// Typed mutation-result schema of a retirement.
pub(crate) const CONNECTOR_PACK_RETIRE_RESULT_SCHEMA_ID: &str = "connector-pack-retire-result.v1";

/// What a binding write does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingChange<'a> {
    /// Bind the connector to exactly this importer principal.
    Bind {
        /// The principal persistence id the connector is bound to.
        importer: &'a str,
    },
    /// Remove the connector's binding; the bootstrap importer applies again. A damaged release
    /// row ends with it, so the pack can be bound and imported anew (MEDULLA-TYPED-PACKS-R106.22).
    Unbind,
}

impl BindingChange<'_> {
    fn verb(self) -> (&'static str, &'static str) {
        match self {
            Self::Bind { .. } => ("connector-pack:bind", "connector-pack-bind"),
            Self::Unbind => ("connector-pack:unbind", "connector-pack-unbind"),
        }
    }
}

/// An importer is a verified agent id (MEDULLA-TYPED-PACKS-R074.2): a bounded, printable
/// principal id the identity plane can resolve. A principal persistence id
/// (`principal:sha256:<hex>`) names no agent whose grants can be read, so it is refused.
pub(crate) fn validate_importer(importer: &str) -> Result<(), String> {
    let invalid = || "INVALID_IMPORTER: importer must be a verified agent id".to_string();
    if importer.starts_with(PERSISTENCE_ID_PREFIX) {
        return Err(invalid());
    }
    medulla_identity_core_types::identity::validate_principal_id(importer).map_err(|_| invalid())
}

/// The prefix of a principal persistence id, which is never an importer.
pub const PERSISTENCE_ID_PREFIX: &str = "principal:sha256:";

/// Importer binding, entry retirement and held-body reads of the ConnectorPack catalog, over the Agent Library store.
pub trait ConnectorPackAdminExt {
    /// Bind a connector to one importer, or remove its binding.
    fn change_connector_pack_binding(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        change: BindingChange<'_>,
    ) -> Result<ConnectorPackBindingResult, String>;

    /// Permanently retire named members of one connector.
    ///
    /// Each member gets a new component revision in lifecycle `Retired`, its
    /// member row follows, and its body stays held by the new revision (every
    /// revision stays resolvable). A retired member that reappears in a later
    /// pack is refused with `RETIRED_ENTRY_RETURNED`.
    fn retire_connector_pack_entries(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        uris: &[String],
    ) -> Result<PackRetireResult, String>;

    /// Every body digest some component revision of `tenant_id` holds, in one
    /// Agent Library snapshot. The reconciler releases every engine pack body
    /// of the tenant that is NOT in this set.
    fn connector_pack_held_bodies(&self, tenant_id: &str) -> Result<BTreeSet<Digest256>, String>;

    /// The stored connectors of a tenant whose names differ in letter case only, in pairs. An
    /// import makes none; the engine opens a store that holds some and names them.
    fn look_alike_connectors(&self, tenant_id: &str) -> Result<Vec<[String; 2]>, String>;
}

impl ConnectorPackAdminExt for AgentLibraryStore {
    fn look_alike_connectors(&self, tenant_id: &str) -> Result<Vec<[String; 2]>, String> {
        let read = self.read()?;
        let mut spelled = std::collections::BTreeMap::new();
        let mut pairs = BTreeSet::new();
        for table in [
            medulla_storage::CONNECTOR_PACK_BINDINGS,
            medulla_storage::CONNECTOR_PACK_HEADS,
        ] {
            let rows = read.open_owner_table(table)?;
            for row in rows
                .range((tenant_id, "")..)
                .map_err(|error| error.to_string())?
            {
                let (key, _) = row.map_err(|error| error.to_string())?;
                let (of, name) = key.value();
                if of != tenant_id {
                    break;
                }
                let name = name.to_string();
                let first = spelled.entry(name.to_ascii_lowercase());
                let first = first.or_insert_with(|| name.clone());
                if *first != name {
                    pairs.insert([first.clone(), name]);
                }
            }
        }
        Ok(pairs.into_iter().collect())
    }

    fn change_connector_pack_binding(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        change: BindingChange<'_>,
    ) -> Result<ConnectorPackBindingResult, String> {
        medulla_agent_types::agent_library::validate_key(&context.tenant_id, connector.as_str())?;
        medulla_catalog_types::connector_pack::validate_connector(connector)?;
        let importer = match change {
            BindingChange::Bind { importer } => {
                validate_importer(importer)?;
                Some(importer)
            }
            BindingChange::Unbind => None,
        };
        let (purpose, kind) = change.verb();
        let identity = PackWriteIdentity {
            purpose,
            kind,
            slug: kind,
            subject: connector.as_str(),
            revision: 0,
            discriminator: importer,
            result_schema: CONNECTOR_PACK_BINDING_RESULT_SCHEMA_ID,
            noun: "connector pack binding",
        };
        let effects = PackWriteEffects {
            operations: admin_operation(kind, connector, importer.unwrap_or("")),
            // Who may import the pack decides whether its catalog stands.
            outbox: super::describe::catalog_event(self, &context.tenant_id, connector)?,
        };
        self.commit_pack_write(&context, identity, effects, |write, staged| {
            apply_binding(write, &context, connector, importer)?;
            Ok(ConnectorPackBindingResult {
                schema_version:
                    medulla_catalog_types::connector_pack::CONNECTOR_PACK_SCHEMA_VERSION,
                tenant_id: context.tenant_id.clone(),
                connector: connector.clone(),
                importer: importer.map(str::to_string),
                bound_by: context.caller_principal.clone(),
                bound_at_ms: context.created_at_ms,
                batch_id: staged.batch_id.clone(),
                committed_version: staged.committed_version,
            })
        })
        .inspect(|_| super::withdrawn::changed(self))
    }

    fn retire_connector_pack_entries(
        &self,
        context: AgentLibraryMutationContext,
        connector: &ResourceId,
        uris: &[String],
    ) -> Result<PackRetireResult, String> {
        medulla_agent_types::agent_library::validate_key(&context.tenant_id, connector.as_str())?;
        let plan = plan_retirement(self, &context, connector, uris)?;
        let discriminator = retire_discriminator(uris)?;
        let identity = PackWriteIdentity {
            purpose: "connector-pack:retire",
            kind: "connector-pack-retire",
            slug: "connector-pack-retire",
            subject: connector.as_str(),
            revision: 0,
            discriminator: Some(&discriminator),
            result_schema: CONNECTOR_PACK_RETIRE_RESULT_SCHEMA_ID,
            noun: "connector pack retirement",
        };
        let mut effects = component_effects(&plan.components, &plan.templates, &context)?;
        effects.outbox.extend(super::describe::catalog_event(
            self,
            &context.tenant_id,
            connector,
        )?);
        let retired = plan
            .components
            .iter()
            .map(
                |component| medulla_agent_types::agent_component::ComponentDependency {
                    component_id: component.entry.component_id.clone(),
                    kind: component.entry.kind,
                    definition_digest: component.entry.definition_digest.clone(),
                },
            )
            .collect::<Vec<_>>();
        self.commit_pack_write(&context, identity, effects, |write, staged| {
            apply_catalog_rows(
                write,
                &PackCatalogRows {
                    context: &context,
                    connector: connector.as_str(),
                    components: &plan.components,
                    templates: &plan.templates,
                    members: &plan.members,
                    holders: &plan.holders,
                },
            )?;
            Ok(PackRetireResult {
                schema_version:
                    medulla_catalog_types::connector_pack::CONNECTOR_PACK_SCHEMA_VERSION,
                tenant_id: context.tenant_id.clone(),
                connector: connector.clone(),
                retired_pages: medulla_catalog_types::connector_pack::paginate(retired)?,
                batch_id: staged.batch_id.clone(),
                committed_version: staged.committed_version,
                agents: None,
                agents_unlisted: false,
            })
        })
        .inspect(|_| super::withdrawn::changed(self))
    }

    fn connector_pack_held_bodies(&self, tenant_id: &str) -> Result<BTreeSet<Digest256>, String> {
        medulla_agent_types::agent_library::validate_key(tenant_id, "connector-pack")?;
        let read = self.read()?;
        let holders = read.open_owner_table(medulla_storage::CONNECTOR_PACK_BODY_HOLDERS)?;
        let mut held = BTreeSet::new();
        for row in holders
            .range((tenant_id, "", "", 0)..)
            .map_err(|error| error.to_string())?
        {
            let (key, _) = row.map_err(|error| error.to_string())?;
            let (row_tenant, body, _, _) = key.value();
            if row_tenant != tenant_id {
                break;
            }
            held.insert(Digest256::parse(body).map_err(|_| {
                "CORRUPT_CONNECTOR_PACK: body holder key is not a digest".to_string()
            })?);
        }
        drop(holders);
        // A held release's staged pack stays live until the next import or an approval clears it.
        let heads = read.open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        for (_, head) in super::undecodable::tenant_heads(&heads, tenant_id)? {
            // A head that does not decode has no release an approval could still install, and it
            // must not stop the import that replaces it.
            let Ok(head) = head else {
                continue;
            };
            if let Some(staged) = head.pending_release.and_then(|pending| pending.staged) {
                held.extend(staged.parts.iter().map(|part| part.sha256));
            }
        }
        Ok(held)
    }
}

fn plan_retirement(
    store: &AgentLibraryStore,
    context: &AgentLibraryMutationContext,
    connector: &ResourceId,
    uris: &[String],
) -> Result<RetirePlan, String> {
    let wanted = requested_uris(uris)?;
    let mut plan = RetirePlan::default();
    for member in store.connector_pack_members(&context.tenant_id, connector)? {
        if !wanted.contains(member.uri.as_str()) {
            continue;
        }
        if member.lifecycle == AgentLibraryLifecycle::Retired {
            return Err(format!(
                "PACK_ENTRY_ALREADY_RETIRED: '{}' is already retired",
                member.uri
            ));
        }
        let current = store
            .current_component(&context.tenant_id, &member.component_id)?
            .ok_or_else(|| {
                "CORRUPT_CONNECTOR_PACK: member has no component revision".to_string()
            })?;
        plan.add(member, current, context.created_at_ms)?;
    }
    if plan.members.len() != wanted.len() {
        return Err(
            "UNKNOWN_PACK_ENTRY: every retired uri must name a member of the connector".to_string(),
        );
    }
    plan.retire_templates(store, context, connector.as_str())?;
    Ok(plan)
}

#[derive(Default)]
struct RetirePlan {
    components: Vec<ConnectorPackComponentCommit>,
    templates: Vec<ConnectorPackTemplateCommit>,
    members: Vec<ConnectorPackMemberRow>,
    holders: Vec<ConnectorPackHolderCommit>,
}

impl RetirePlan {
    /// The template of a retired prompt goes with it (MEDULLA-TYPED-PACKS-R106.14). One that is
    /// withdrawn stays so: no pack may bring the prompt back, and only an import that has it
    /// publishes the template again.
    fn retire_templates(
        &mut self,
        store: &AgentLibraryStore,
        context: &AgentLibraryMutationContext,
        connector: &str,
    ) -> Result<(), String> {
        let gone: BTreeSet<&str> = self
            .members
            .iter()
            .map(|member| member.component_id.as_str())
            .collect();
        let templates = store.templates_of_connector(&context.tenant_id, connector)?;
        for template in templates.into_values() {
            let of_the_pack = matches!(template.origin, TemplateOrigin::PackPrompt { .. });
            if of_the_pack
                && template.lifecycle == AgentLibraryLifecycle::Published
                && gone.contains(template.base.system_prompt.component_id.as_str())
            {
                self.templates.push(ConnectorPackTemplateCommit {
                    expected_revision: template.entry_revision,
                    kind: AgentTemplateMutationKind::Retire,
                    entry: template.retire(template.entry_revision + 1, context.created_at_ms)?,
                });
            }
        }
        Ok(())
    }

    fn add(
        &mut self,
        member: ConnectorPackMemberRow,
        current: AgentComponentEntry,
        now_ms: u64,
    ) -> Result<(), String> {
        let revision = current
            .entry_revision
            .checked_add(1)
            .ok_or_else(|| "agent component revision overflow".to_string())?;
        let lifecycle = current
            .lifecycle
            .apply(
                medulla_agent_types::agent_library::agent_library_machine::AgentLibraryEvent::Retire,
                &medulla_agent_types::agent_library::agent_library_machine::LifecycleFacts::of_component(
                    &current.component_id,
                ),
            )
            .map_err(|refused| {
                medulla_agent_types::agent_library::agent_library_machine::lifecycle_refusal_text(
                    &refused,
                )
            })?;
        let retired = AgentComponentEntry::create(
            current.as_draft(),
            revision,
            lifecycle,
            current.created_at_ms,
            now_ms,
        )?;
        self.holders.push(ConnectorPackHolderCommit {
            body_sha256: member.body_sha256,
            component_id: member.component_id.clone(),
            entry_revision: revision,
            row: ConnectorPackBodyHolderRow {
                engine_manifest_digest: member.engine_manifest_digest.clone(),
                length: member.body_length,
            },
        });
        let mut row = member;
        row.entry_revision = revision;
        row.definition_digest = retired.definition_digest.clone();
        row.lifecycle = retired.lifecycle;
        self.members.push(row);
        self.components.push(ConnectorPackComponentCommit {
            expected_revision: current.entry_revision,
            kind: AgentComponentMutationKind::Retire,
            entry: retired,
        });
        Ok(())
    }
}

fn requested_uris(uris: &[String]) -> Result<BTreeSet<&str>, String> {
    let wanted: BTreeSet<&str> = uris.iter().map(String::as_str).collect();
    if wanted.is_empty() || wanted.len() != uris.len() {
        return Err(
            "INVALID_RETIREMENT: retire needs at least one uri and no uri twice".to_string(),
        );
    }
    Ok(wanted)
}

/// A content discriminator over the sorted uri set, so a replay of the same
/// retirement matches and a different set under the same key conflicts.
fn retire_discriminator(uris: &[String]) -> Result<String, String> {
    let sorted: BTreeSet<&str> = uris.iter().map(String::as_str).collect();
    let fields: Vec<&[u8]> = sorted.iter().map(|uri| uri.as_bytes()).collect();
    Ok(Digest256::framed(b"eg/connector-pack-retire/v1", &fields)?.to_hex())
}

pub(super) fn admin_operation(
    kind: &str,
    connector: &ResourceId,
    detail: &str,
) -> Vec<MutationOperation> {
    vec![MutationOperation {
        ordinal: 0,
        surface: MutationSurface::Lifecycle,
        domain: DurabilityDomain::ControlPlane,
        method: Method::ApplyMutation {
            event_type: kind.replace('-', "_"),
            query: format!("{}:{detail}", connector.as_str()),
            idempotency_key: None,
        },
    }]
}

/// Refuse the first row of a connector whose name another one of the tenant has in other letter
/// case (MEDULLA-TYPED-PACKS-R106.27). A name is plain ASCII, so case is the only other form it can
/// have. The library has one writer, so of two such names at once one is refused. A connector that
/// is stored already goes on; the projection worker names it when it starts.
pub(super) fn refuse_look_alike(
    write: &PackOwnerWrite<'_>,
    tenant: &str,
    connector: &str,
) -> Result<(), String> {
    let mut taken = None;
    for table in [
        medulla_storage::CONNECTOR_PACK_BINDINGS,
        medulla_storage::CONNECTOR_PACK_HEADS,
    ] {
        let rows = write.open_table(table)?;
        for row in rows
            .range((tenant, "")..)
            .map_err(|error| error.to_string())?
        {
            let (key, _) = row.map_err(|error| error.to_string())?;
            let (of, name) = key.value();
            if of != tenant {
                break;
            }
            if name == connector {
                return Ok(());
            }
            if name.eq_ignore_ascii_case(connector) {
                taken = Some(name.to_string());
            }
        }
    }
    let Some(name) = taken else { return Ok(()) };
    Err(format!(
        "CONNECTOR_PACK_NAME_TAKEN: connector '{connector}' has the name of connector '{name}' in \
         other letter case"
    ))
}

fn apply_binding(
    write: &PackOwnerWrite<'_>,
    context: &AgentLibraryMutationContext,
    connector: &ResourceId,
    importer: Option<&str>,
) -> Result<(), String> {
    let key = (context.tenant_id.as_str(), connector.as_str());
    if importer.is_some() {
        refuse_look_alike(write, key.0, key.1)?;
    }
    let mut bindings = write.open_table(medulla_storage::CONNECTOR_PACK_BINDINGS)?;
    let Some(importer) = importer else {
        let removed = bindings.remove(key).map_err(|error| error.to_string())?;
        removed.map(|_| ()).ok_or_else(|| {
            "CONNECTOR_PACK_UNBOUND: connector has no importer binding".to_string()
        })?;
        return super::release::end_damaged_release(write, context, connector);
    };
    let row = ConnectorPackBindingRow {
        importer: super::ConnectorPackImporter::Agent(importer.to_string()),
        bound_by: context.caller_principal.clone(),
        bound_at_ms: context.created_at_ms,
    };
    let bytes = medulla_storage_recovery::codec::encode_bounded(&row, "connector pack binding")?;
    bindings
        .insert(key, bytes.as_slice())
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_persistence_records::agent_fixtures::mutation_context;
    use medulla_persistence_records::agent_fixtures::open_agent_store;

    const IMPORTER: &str = "agent:connector-sync-01";

    fn connector() -> ResourceId {
        ResourceId::new("demo").unwrap()
    }

    fn context(store: &AgentLibraryStore, key: &str, nonce: u8) -> AgentLibraryMutationContext {
        mutation_context(store, "tenant-a", key, nonce, 0, "connector-pack:bind")
    }

    // spec: MEDULLA-TYPED-PACKS-R074.2
    #[test]
    fn importer_must_be_a_verified_agent_id() {
        assert!(validate_importer(IMPORTER).is_ok());
        for bad in [
            "",
            "agent with space",
            "agent\u{7}bell",
            "principal:sha256:0000000000000000000000000000000000000000000000000000000000000001",
            "principal:sha256:",
            medulla_identity_core_types::identity::REPLICATION_SLOT_AGENT,
            &"a".repeat(257),
        ] {
            let error = validate_importer(bad).unwrap_err();
            assert!(error.starts_with("INVALID_IMPORTER:"), "{bad}: {error}");
        }
    }

    #[test]
    fn retirement_names_each_uri_once_and_its_identity_ignores_order() {
        let a = vec!["tool://demo/a".to_string(), "tool://demo/b".to_string()];
        let b = vec!["tool://demo/b".to_string(), "tool://demo/a".to_string()];
        assert_eq!(
            retire_discriminator(&a).unwrap(),
            retire_discriminator(&b).unwrap()
        );
        assert!(requested_uris(&[]).is_err());
        let twice = vec!["tool://demo/a".to_string(), "tool://demo/a".to_string()];
        assert!(requested_uris(&twice).is_err());
    }

    /// Put the binding of a connector into the store without the check of its name.
    fn plant_binding(
        store: &AgentLibraryStore,
        context: &AgentLibraryMutationContext,
        connector: &ResourceId,
    ) {
        let identity = PackWriteIdentity {
            purpose: "connector-pack:bind",
            kind: "connector-pack-test-plant",
            slug: "connector-pack-test-plant",
            subject: connector.as_str(),
            revision: 0,
            discriminator: Some(IMPORTER),
            result_schema: CONNECTOR_PACK_BINDING_RESULT_SCHEMA_ID,
            noun: "planted connector pack binding",
        };
        let effects = PackWriteEffects {
            operations: admin_operation("connector-pack-test-plant", connector, IMPORTER),
            outbox: Vec::new(),
        };
        let row = ConnectorPackBindingRow {
            importer: super::super::ConnectorPackImporter::Agent(IMPORTER.to_string()),
            bound_by: context.caller_principal.clone(),
            bound_at_ms: context.created_at_ms,
        };
        store
            .commit_pack_write(context, identity, effects, |write, _| {
                let bytes = medulla_storage_recovery::codec::encode_bounded(&row, "binding")?;
                write
                    .open_table(medulla_storage::CONNECTOR_PACK_BINDINGS)?
                    .insert(
                        (context.tenant_id.as_str(), connector.as_str()),
                        bytes.as_slice(),
                    )
                    .map_err(|error| error.to_string())?;
                Ok(String::new())
            })
            .unwrap();
    }

    /// A store that holds two spellings of one name opens, names both and lets both go on.
    // spec: MEDULLA-TYPED-PACKS-R106.27
    #[test]
    fn a_store_with_two_spellings_opens_and_names_them() {
        let (_dir, store) = open_agent_store();
        let other = ResourceId::new("Demo").unwrap();
        let bind = |connector: &ResourceId, key: &str, nonce| {
            let change = BindingChange::Bind { importer: IMPORTER };
            store.change_connector_pack_binding(context(&store, key, nonce), connector, change)
        };
        bind(&connector(), "bind-1", 1).unwrap();
        assert!(store.look_alike_connectors("tenant-a").unwrap().is_empty());
        let refused = bind(&other, "bind-2", 2).unwrap_err();
        assert!(
            refused.starts_with("CONNECTOR_PACK_NAME_TAKEN:"),
            "{refused}"
        );
        assert!(refused.contains("'demo'"), "{refused}");

        plant_binding(&store, &context(&store, "plant", 3), &other);
        let pairs = store.look_alike_connectors("tenant-a").unwrap();
        assert_eq!(pairs, [["Demo", "demo"].map(str::to_string)]);
        let of = |name| super::super::overview::look_alikes_of(&pairs, name);
        assert_eq!(
            (of("demo"), of("Demo")),
            (vec!["Demo".into()], vec!["demo".into()])
        );
        assert!(of("another").is_empty());
        assert!(store.look_alike_connectors("tenant-b").unwrap().is_empty());
        for (at, connector) in [other, connector()].iter().enumerate() {
            bind(connector, &format!("again-{at}"), 4 + at as u8).unwrap();
        }
    }

    #[test]
    fn bind_then_unbind_moves_the_importer_and_a_second_unbind_is_refused() {
        let (_dir, store) = open_agent_store();
        let bound = store
            .change_connector_pack_binding(
                context(&store, "bind-1", 1),
                &connector(),
                BindingChange::Bind { importer: IMPORTER },
            )
            .unwrap();
        assert_eq!(bound.importer.as_deref(), Some(IMPORTER));
        assert_eq!(
            store
                .connector_pack_importer("tenant-a", &connector())
                .unwrap()
                .as_deref(),
            Some(IMPORTER)
        );
        let unbound = store
            .change_connector_pack_binding(
                context(&store, "unbind-1", 2),
                &connector(),
                BindingChange::Unbind,
            )
            .unwrap();
        assert_eq!(unbound.importer, None);
        assert_eq!(
            store
                .connector_pack_importer("tenant-a", &connector())
                .unwrap(),
            None
        );
        let error = store
            .change_connector_pack_binding(
                context(&store, "unbind-2", 3),
                &connector(),
                BindingChange::Unbind,
            )
            .unwrap_err();
        assert!(error.starts_with("CONNECTOR_PACK_UNBOUND:"), "{error}");
    }

    #[test]
    fn a_lost_bind_response_replays_and_a_changed_body_conflicts() {
        let (_dir, store) = open_agent_store();
        let first = store
            .change_connector_pack_binding(
                context(&store, "bind-once", 1),
                &connector(),
                BindingChange::Bind { importer: IMPORTER },
            )
            .unwrap();
        let replayed = store
            .change_connector_pack_binding(
                context(&store, "bind-once", 2),
                &connector(),
                BindingChange::Bind { importer: IMPORTER },
            )
            .unwrap();
        assert_eq!(first, replayed);
        let other = IMPORTER.replace("01", "02");
        let error = store
            .change_connector_pack_binding(
                context(&store, "bind-once", 3),
                &connector(),
                BindingChange::Bind { importer: &other },
            )
            .unwrap_err();
        assert!(error.starts_with("IDEMPOTENCY_CONFLICT:"), "{error}");
    }

    #[test]
    fn retiring_an_unknown_member_is_refused_before_any_write() {
        let (_dir, store) = open_agent_store();
        let error = store
            .retire_connector_pack_entries(
                context(&store, "retire-1", 1),
                &connector(),
                &["tool://demo/missing".to_string()],
            )
            .unwrap_err();
        assert!(error.starts_with("UNKNOWN_PACK_ENTRY:"), "{error}");
    }

    #[test]
    fn held_bodies_are_scoped_to_their_tenant() {
        let (_dir, store) = open_agent_store();
        assert!(store
            .connector_pack_held_bodies("tenant-a")
            .unwrap()
            .is_empty());
    }
}
