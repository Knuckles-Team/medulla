//! The startup rewrite of stored connector-pack importer bindings
//! (MEDULLA-TYPED-PACKS-R074.2).
//!
//! It runs once, before the projection worker's first sweep, in the layer that sees both the
//! identity store and the agent registry: every principal the engine knows is offered to the
//! store's migration, which rewrites a binding that matches one of them to that principal's
//! agent id and marks any other unresolved. Each rewrite commits as the engine maintenance
//! principal (MEDULLA-IDENTITY-R760.3) through the admitted Agent Library write.

use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_persistence_catalog_ledgers::connector_pack::importer_migration::{
    ConnectorPackImporterMigrationExt, EarlierBinding, ImporterMigrationReport,
};
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

/// The acting host the maintenance context names for the rewrite.
const MIGRATION_RUNNER: &str = "connector-pack-importer-migration";

/// Rewrite every stored binding of the earlier shape and log what changed.
pub(crate) async fn run(
    state: &Arc<RwLock<ServerState>>,
) -> Result<ImporterMigrationReport, String> {
    let (anonymous, principals) = {
        let state = state.read().await;
        (state.local_anonymous, known_principals(&state))
    };
    let store = super::open_agent_library(state).await?;
    let report = medulla_server_api::api::dispatch_support::blocking_task(
        "connector pack importer migration",
        move || {
            store.migrate_connector_pack_importers(
                principals.iter().map(String::as_str),
                |binding| context_for(&store, anonymous, binding),
            )
        },
    )
    .await?;
    if report.unresolved > 0 {
        tracing::warn!(
            code = "CONNECTOR_PACK_IMPORTER_UNRESOLVED",
            rewritten = report.rewritten,
            unresolved = report.unresolved,
            "connector pack importer migration: bindings no principal resolves refuse until rebound"
        );
    } else if report.rewritten > 0 {
        tracing::info!(
            rewritten = report.rewritten,
            "connector pack importer migration: bindings now name agent ids"
        );
    }
    Ok(report)
}

/// Every principal the engine knows: the identity store's users and the registered agents.
fn known_principals(state: &ServerState) -> Vec<String> {
    let mut principals = state.isolation.registered_agent_ids();
    #[cfg(feature = "security")]
    principals.extend(
        state
            .isolation
            .rbac()
            .identity_store()
            .principal_ids()
            .map(str::to_string),
    );
    principals.sort();
    principals.dedup();
    principals
}

/// The admitted context one binding's rewrite commits under: the engine maintenance
/// principal of the binding's tenant, or the local owner of an anonymous store.
fn context_for(
    store: &AgentLibraryStore,
    anonymous: bool,
    binding: &EarlierBinding,
) -> Result<medulla_agent_types::agent_library::AgentLibraryMutationContext, String> {
    let verified = if anonymous {
        VerifiedRequestContext::anonymous_local(Some(format!(
            "{MIGRATION_RUNNER}:{}",
            binding.connector.as_str()
        )))
    } else {
        maintenance_context(&binding.tenant_id)?
    };
    let mut shell = super::unbound_context(verified.tenant());
    shell.tenant_id = binding.tenant_id.clone();
    medulla_persistence_records::agent_library::context::bind_agent_library_context(
        store,
        0,
        &verified,
        shell,
        "connector-pack:bind",
        true,
    )
}

#[cfg(feature = "jobs")]
fn maintenance_context(tenant: &str) -> Result<VerifiedRequestContext, String> {
    let authority = medulla_jobs::JobAuthority {
        originator: medulla_isolation::isolation::maintenance::MAINTENANCE_AGENT.to_string(),
        tenant: tenant.to_string(),
        scopes: medulla_isolation::isolation::maintenance::MAINTENANCE_SCOPES
            .iter()
            .map(|scope| (*scope).to_string())
            .collect(),
        delegation: Vec::new(),
    };
    Ok(VerifiedRequestContext::acting_for_job(
        &authority,
        MIGRATION_RUNNER,
    ))
}

/// Without job authority there is no maintenance context to mint: the rewrite refuses, and
/// the bindings stay in the earlier shape, which every reader refuses.
#[cfg(not(feature = "jobs"))]
fn maintenance_context(_tenant: &str) -> Result<VerifiedRequestContext, String> {
    Err(
        "CONNECTOR_PACK_NO_JOB_AUTHORITY: this build carries no job authority; the importer migration is refused"
            .to_string(),
    )
}
