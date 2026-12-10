//! The one-time rewrite of stored importer bindings (MEDULLA-TYPED-PACKS-R074.2).
//!
//! A binding once recorded the importer's principal persistence id
//! (`principal:sha256:<hex>`), which names no agent whose grants can be read now. The
//! binding now records the importer's verified agent id. This step rewrites every stored
//! binding of the earlier shape: a binding whose persistence id matches a principal the
//! engine knows becomes that principal's agent id, and any other becomes
//! [`ConnectorPackImporter::Unresolved`].
//!
//! Under hard cutover no reader accepts the earlier shape: a binding row of that shape
//! decodes only here. Each rewrite is one admitted Agent Library write, so the migration
//! goes through the same replay ledger as an administrator's `Bind`. A second run finds no
//! row of the earlier shape and writes nothing.

use std::collections::BTreeMap;

use redb::ReadableTable;
use serde::Deserialize;

use medulla_agent_types::agent_library::AgentLibraryMutationContext;
use medulla_types::contract::ResourceId;

use super::admitted::{PackWriteEffects, PackWriteIdentity};
use super::{ConnectorPackBindingRow, ConnectorPackImporter};
use crate::agent_library::AgentLibraryStore;

/// The typed result schema one binding rewrite records.
const MIGRATION_RESULT_SCHEMA_ID: &str = "connector-pack-importer-migration.v1";

/// The binding row shape written before MEDULLA-TYPED-PACKS-R074.2. Read by this
/// migration alone.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct EarlierBindingRow {
    importer: String,
    bound_by: String,
    bound_at_ms: u64,
}

/// One stored binding of the earlier shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlierBinding {
    /// The tenant the binding is stored under.
    pub tenant_id: String,
    /// The bound connector.
    pub connector: ResourceId,
    /// The persistence id the binding recorded.
    pub importer: String,
}

/// What one run of the migration changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImporterMigrationReport {
    /// Bindings rewritten to the agent id of the principal they matched.
    pub rewritten: usize,
    /// Bindings no principal matched, now unresolved.
    pub unresolved: usize,
}

/// The result one binding rewrite records in the ledger.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct RewriteResult {
    connector: String,
    resolved: bool,
}

impl AgentLibraryStore {
    /// Every stored binding of the earlier shape, in key order.
    pub fn earlier_connector_pack_bindings(&self) -> Result<Vec<EarlierBinding>, String> {
        let read = self.read()?;
        let bindings = read.open_owner_table(medulla_storage::CONNECTOR_PACK_BINDINGS)?;
        let mut earlier = Vec::new();
        for row in bindings.iter().map_err(|error| error.to_string())? {
            let (key, value) = row.map_err(|error| error.to_string())?;
            let (tenant_id, connector) = key.value();
            if crate::agent_row::try_decode::<ConnectorPackBindingRow>(value.value()).is_ok() {
                continue;
            }
            let Ok(row) = crate::agent_row::try_decode::<EarlierBindingRow>(value.value()) else {
                continue;
            };
            earlier.push(EarlierBinding {
                tenant_id: tenant_id.to_string(),
                connector: ResourceId::new(connector)?,
                importer: row.importer,
            });
        }
        Ok(earlier)
    }

    /// Rewrite every binding of the earlier shape. `principals` are the ids of every
    /// principal the engine knows (identity-store users and registered agents); a binding
    /// whose persistence id is the hash of one of them is rewritten to that id, any other
    /// to the unresolved state. `context_for` binds the admitted write context of one
    /// binding's rewrite.
    pub fn migrate_connector_pack_importers<'p>(
        &self,
        principals: impl IntoIterator<Item = &'p str>,
        mut context_for: impl FnMut(&EarlierBinding) -> Result<AgentLibraryMutationContext, String>,
    ) -> Result<ImporterMigrationReport, String> {
        let by_persistence_id: BTreeMap<String, &str> = principals
            .into_iter()
            .map(|principal| {
                (
                    medulla_server_api::mutation_batch::identity_metadata::principal_persistence_id(
                        principal,
                    ),
                    principal,
                )
            })
            .collect();
        let mut report = ImporterMigrationReport::default();
        for binding in self.earlier_connector_pack_bindings()? {
            let importer = by_persistence_id
                .get(&binding.importer)
                .map_or(ConnectorPackImporter::Unresolved, |principal| {
                    ConnectorPackImporter::Agent((*principal).to_string())
                });
            let resolved = matches!(importer, ConnectorPackImporter::Agent(_));
            let context = context_for(&binding)?;
            self.rewrite_binding(&context, &binding, importer)?;
            if resolved {
                report.rewritten += 1;
            } else {
                report.unresolved += 1;
            }
        }
        Ok(report)
    }

    fn rewrite_binding(
        &self,
        context: &AgentLibraryMutationContext,
        binding: &EarlierBinding,
        importer: ConnectorPackImporter,
    ) -> Result<(), String> {
        if context.tenant_id != binding.tenant_id {
            return Err(
                "ACCESS_DENIED: the migration context names another tenant than the binding"
                    .to_string(),
            );
        }
        let resolved = matches!(importer, ConnectorPackImporter::Agent(_));
        let discriminator = match &importer {
            ConnectorPackImporter::Agent(agent_id) => agent_id.as_str(),
            ConnectorPackImporter::Unresolved => "unresolved",
        };
        let identity = PackWriteIdentity {
            purpose: "connector-pack:bind",
            kind: "connector-pack-importer-migrate",
            slug: "connector-pack-importer-migrate",
            subject: binding.connector.as_str(),
            revision: 0,
            discriminator: Some(discriminator),
            result_schema: MIGRATION_RESULT_SCHEMA_ID,
            noun: "connector pack importer migration",
        };
        let effects = PackWriteEffects {
            operations: super::admin::admin_operation(
                "connector-pack-importer-migrate",
                &binding.connector,
                discriminator,
            ),
            outbox: Vec::new(),
        };
        let key = (binding.tenant_id.as_str(), binding.connector.as_str());
        self.commit_pack_write(context, identity, effects, |write, _| {
            let mut bindings = write.open_table(medulla_storage::CONNECTOR_PACK_BINDINGS)?;
            let stored = bindings
                .get(key)
                .map_err(|error| error.to_string())?
                .map(|row| row.value().to_vec())
                .ok_or_else(|| {
                    "CONNECTOR_PACK_UNBOUND: the binding was removed during the migration"
                        .to_string()
                })?;
            let earlier: EarlierBindingRow =
                crate::agent_row::try_decode(&stored).map_err(|_| {
                    "CONNECTOR_PACK_BINDING_CHANGED: the binding was rewritten during the migration"
                        .to_string()
                })?;
            let row = ConnectorPackBindingRow {
                importer,
                bound_by: earlier.bound_by,
                bound_at_ms: earlier.bound_at_ms,
            };
            let bytes = medulla_storage::encode_bounded(&row, "connector pack binding")?;
            bindings
                .insert(key, bytes.as_slice())
                .map_err(|error| error.to_string())?;
            Ok(RewriteResult {
                connector: binding.connector.as_str().to_string(),
                resolved,
            })
        })
        .map(drop)
    }
}

/// Plant a binding of the earlier shape, so the migration's test has a row to rewrite.
#[cfg(test)]
pub(crate) fn plant_earlier_binding(
    store: &AgentLibraryStore,
    context: &AgentLibraryMutationContext,
    connector: &ResourceId,
    importer: &str,
) {
    #[derive(serde::Serialize)]
    struct Planted<'a> {
        importer: &'a str,
        bound_by: &'a str,
        bound_at_ms: u64,
    }
    let identity = PackWriteIdentity {
        purpose: "connector-pack:bind",
        kind: "connector-pack-test-plant",
        slug: "connector-pack-test-plant",
        subject: connector.as_str(),
        revision: 0,
        discriminator: Some(importer),
        result_schema: super::admin::CONNECTOR_PACK_BINDING_RESULT_SCHEMA_ID,
        noun: "planted connector pack binding",
    };
    let effects = PackWriteEffects {
        operations: super::admin::admin_operation("connector-pack-test-plant", connector, importer),
        outbox: Vec::new(),
    };
    let tenant = context.tenant_id.as_str();
    store
        .commit_pack_write(context, identity, effects, |write, _| {
            let bytes = medulla_storage::encode_bounded(
                &Planted {
                    importer,
                    bound_by: "principal:sha256:planted",
                    bound_at_ms: 7,
                },
                "planted binding",
            )?;
            write
                .open_table(medulla_storage::CONNECTOR_PACK_BINDINGS)?
                .insert((tenant, connector.as_str()), bytes.as_slice())
                .map_err(|error| error.to_string())?;
            Ok(String::new())
        })
        .unwrap();
}
