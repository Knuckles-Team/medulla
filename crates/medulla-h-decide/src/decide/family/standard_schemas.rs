//! The component a decision family brings to a tenant itself (MEDULLA-BRANCH-MERGE-R005).
//!
//! `Decide` reads the feature schema of a request before any family runs, so the conflict family
//! needs one in every tenant. The engine publishes it with the first conflict of the tenant; it
//! needs no right of the caller, who chooses nothing about it.

use medulla_agent_types::agent_component::{
    AgentComponentDraft, AgentComponentEntry, AgentComponentKind, AgentComponentPublishRequest,
    ComponentDependency, DraftPublication, DraftSubject,
};
use medulla_agent_types::agent_library::AgentLibraryMutationContext;
use medulla_decision_program_types::decision::statistical::body::encode_body;
use medulla_decision_statistical_types::decision::resolve_conflict::{
    conflict_feature_schema_component_id, CONFLICT_SCHEMA_MISSING,
};
use medulla_h_decide_runlog_policy_activation::decide::family::resolve_conflict::conflict_feature_schema_body;
use medulla_persistence_records::agent_library::{
    current_agent_library_policy_digest, AgentLibraryStore,
};
use medulla_types_contract::contract::Nonce;

const SOURCE: &str = "engine-standard-schemas-v1";
const PURPOSE: &str = "agent-component:publish";
const SCOPE: &str = "action-scope:engine-standard-schemas";

/// The feature schema of the conflict family in `tenant`: the newest one published there, or the
/// one of the engine, which is published now.
pub(crate) fn ensure_conflict_feature_schema(
    store: &AgentLibraryStore,
    tenant: &str,
) -> Result<ComponentDependency, String> {
    if let Some(pin) = published(store, tenant)? {
        return Ok(pin);
    }
    let refused = publish(store, tenant).err();
    // Another conflict of the tenant may have published it first.
    published(store, tenant)?.ok_or_else(|| {
        format!(
            "{CONFLICT_SCHEMA_MISSING}: {} could not be published in this tenant, and nothing is \
             merged: {}",
            conflict_feature_schema_component_id(),
            refused.unwrap_or_else(|| "the stored revision can not be read".to_string())
        )
    })
}

fn published(
    store: &AgentLibraryStore,
    tenant: &str,
) -> Result<Option<ComponentDependency>, String> {
    let revisions = store.component_revisions(tenant, &conflict_feature_schema_component_id())?;
    let newest = revisions
        .into_iter()
        .rev()
        .find(|entry| entry.kind == AgentComponentKind::FeatureSchema);
    Ok(
        newest.map(|entry: AgentComponentEntry| ComponentDependency {
            component_id: entry.component_id,
            kind: AgentComponentKind::FeatureSchema,
            definition_digest: entry.definition_digest,
        }),
    )
}

fn publish(store: &AgentLibraryStore, tenant: &str) -> Result<(), String> {
    let component_id = conflict_feature_schema_component_id();
    let encoded = encode_body(&conflict_feature_schema_body()?)?;
    let policy_digest = current_agent_library_policy_digest()?;
    let component = AgentComponentDraft {
        attributes: encoded.attributes,
        ..AgentComponentDraft::bare(
            DraftSubject {
                component_id: &component_id,
                kind: AgentComponentKind::FeatureSchema,
                version: "1.0.0",
                content_digest: &encoded.content_digest,
                summary: "resolve_conflict feature schema",
            },
            DraftPublication {
                tenant_id: tenant,
                actor_scope: SCOPE,
                purpose_id: PURPOSE,
                policy_digest: &policy_digest,
                source_revision: SOURCE,
                source_revision_digest: &encoded.content_digest,
            },
        )
    };
    let head = store
        .component_revisions(tenant, &component_id)?
        .last()
        .map_or(0, |entry| entry.entry_revision);
    let owner = store.owner_principal().to_string();
    let context = AgentLibraryMutationContext {
        request_id: 0,
        principal: owner.clone(),
        caller_principal: owner,
        attempt_nonce: Nonce::minted(),
        tenant_id: tenant.to_string(),
        actor_scope: SCOPE.to_string(),
        purpose_id: PURPOSE.to_string(),
        policy_revision: SOURCE.to_string(),
        policy_digest,
        policy_decision_id: format!("agent-component:decision:{SOURCE}"),
        idempotency_key: format!("standard-schema:{component_id}:v1"),
        expected_revision: Some(head),
        trace_id: None,
        created_at_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
    };
    let request = AgentComponentPublishRequest {
        context,
        component,
        evaluation_receipt_digest: None,
        body: None,
    };
    store.publish_component(request, None).map(drop)
}
