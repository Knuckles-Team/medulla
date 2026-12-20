//! Pack administration: the one role whose holders import connector packs
//! (MEDULLA-TYPED-PACKS-R074.1).
//!
//! Connector pack graphs (`pack__<digest>`) and the commons graph a pack's glossary terms
//! join belong to the engine's system tenant: every tenant reads them, and only the served
//! pack import and its projection write them. Authority to import is a role grant, never a
//! grant to one principal and never a fixed service actor: [`PACK_ADMIN_ROLE`] grants Read
//! and Write on every pack graph and on the commons graph. A registered System identity is a
//! pack administrator too: its role list is empty by rule (a System identity's RBAC roles are
//! inert) and `check_access` lets it write every graph, so naming it grants nothing new.
//! `ConnectorPack.Import` refuses `ACCESS_DENIED` to a caller that is neither, and the
//! projection, which commits as the importer, refuses the same way when the importer no
//! longer is. Who may import for which connector stays the importer binding's decision.
//!
//! An operator assigns the role to an agent identity; the engine only defines it. An empty
//! policy awaiting its signer-backed System bootstrap is never touched: defining a role there
//! would consume the bootstrap.

use std::sync::Arc;

use medulla_identity_core_types::acl::AgentRole;
use medulla_isolation::isolation::IsolationLayer;
use medulla_server_api::state::ServerState;
use tokio::sync::RwLock;

use medulla_catalog_types::connector_pack::ids::PACK_ADMIN_ROLE;

/// The graph that records the glossary terms packs define
/// (MEDULLA-FEDERATED-QUERY-R058.9); pack administrators write it beside the pack graphs.
pub const COMMONS_GRAPH: &str = "__commons__";

/// The graph-name pattern every connector pack graph matches.
pub const PACK_GRAPH_PATTERN: &str = "pack__*";

/// Whether `agent_id` is a registered identity that is a System identity (whose access
/// decision is a standing allow on every graph, so the role would add nothing) or holds
/// [`PACK_ADMIN_ROLE`] now.
pub fn holds_pack_admin(isolation: &IsolationLayer, agent_id: &str) -> bool {
    isolation.get_identity(agent_id).is_some_and(|identity| {
        matches!(identity.role, AgentRole::System)
            || identity.roles.iter().any(|role| role == PACK_ADMIN_ROLE)
    })
}

/// Refuse `ACCESS_DENIED` unless `agent_id` is a System identity or holds [`PACK_ADMIN_ROLE`].
pub fn require_pack_admin(isolation: &IsolationLayer, agent_id: &str) -> Result<(), String> {
    if holds_pack_admin(isolation, agent_id) {
        return Ok(());
    }
    Err(format!(
        "ACCESS_DENIED: connector pack graphs are written only by a System identity or a \
         holder of the {PACK_ADMIN_ROLE} role"
    ))
}

/// Define [`PACK_ADMIN_ROLE`] and its grants. Idempotent: a defined role writes nothing.
#[cfg(feature = "security")]
pub fn ensure_pack_admin_role(isolation: &mut IsolationLayer) -> Result<(), String> {
    use medulla_identity_core_types::acl::{
        Grant, GrantEffect, RbacAction, ResourceSelector, Role,
    };

    if isolation.identity_bootstrap_pending() {
        return Err(
            "PACK_PROJECTION_POLICY_UNBOOTSTRAPPED: the identity policy awaits its System \
             bootstrap; the pack administration role is defined after it"
                .to_string(),
        );
    }
    let resources = [
        ResourceSelector::Pattern(PACK_GRAPH_PATTERN.to_string()),
        ResourceSelector::Graph(COMMONS_GRAPH.to_string()),
    ];
    for resource in resources {
        for action in [RbacAction::Read, RbacAction::Write] {
            let grant = Grant {
                role: PACK_ADMIN_ROLE.to_string(),
                resource: resource.clone(),
                action,
                effect: GrantEffect::Allow,
            };
            if !isolation.rbac().grants().contains(&grant) {
                isolation.try_add_role(Role::new(PACK_ADMIN_ROLE))?;
                isolation.try_add_grant(grant)?;
            }
        }
    }
    Ok(())
}

/// A build without the RBAC policy decides graph access by graph type alone: there is no
/// role to define.
#[cfg(not(feature = "security"))]
pub fn ensure_pack_admin_role(isolation: &mut IsolationLayer) -> Result<(), String> {
    let _ = isolation;
    Ok(())
}

/// Define [`PACK_ADMIN_ROLE`] on the engine's policy once, at the chokepoint every projection of
/// a pack head passes (`reproject::project_head`: the projection worker and
/// `ConnectorPack.Reproject` both end there), so no caller defines it for itself and a forced
/// reproject that is the first operation on a fresh engine finds the role granted
/// (MEDULLA-TYPED-PACKS-R074.1). Idempotent: a defined role writes nothing. An explicit
/// anonymous local-owner store has one owner and no role policy, so nothing is defined there.
pub async fn ensure_defined(state: &Arc<RwLock<ServerState>>) -> Result<(), String> {
    let mut guard = state.write().await;
    if guard.local_anonymous {
        return Ok(());
    }
    ensure_pack_admin_role(&mut guard.isolation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_identity_core_types::acl::AgentIdentity;

    fn identity(agent_id: &str, role: AgentRole, roles: &[&str]) -> AgentIdentity {
        AgentIdentity {
            agent_id: agent_id.to_string(),
            role,
            teams: Vec::new(),
            roles: roles.iter().map(|role| (*role).to_string()).collect(),
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R074.1
    #[test]
    fn a_system_identity_or_a_role_holder_is_a_pack_administrator_and_nothing_else_is() {
        let mut isolation = IsolationLayer::new();
        for registered in [
            identity("process", AgentRole::System, &[]),
            identity("holder", AgentRole::Agent, &[PACK_ADMIN_ROLE]),
            identity("plain", AgentRole::Agent, &[]),
            identity("other-role", AgentRole::Agent, &["reviewer"]),
        ] {
            isolation.register_agent(registered);
        }
        assert!(holds_pack_admin(&isolation, "process"));
        assert!(holds_pack_admin(&isolation, "holder"));
        assert!(!holds_pack_admin(&isolation, "plain"));
        assert!(!holds_pack_admin(&isolation, "other-role"));
        assert!(!holds_pack_admin(&isolation, "unregistered"));
        assert!(require_pack_admin(&isolation, "holder").is_ok());
        let refused = require_pack_admin(&isolation, "plain").unwrap_err();
        assert!(refused.starts_with("ACCESS_DENIED"), "{refused}");
    }
}
