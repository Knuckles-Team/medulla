//! The one engine maintenance principal (MEDULLA-IDENTITY-R760.3).
//!
//! Housekeeping — the actors of `specs/engine-identity-and-scope/research.md` that have no
//! originator — runs as the principal `engine:maintenance`, never as `System` and never as a
//! fixed service actor. The principal is registered at boot with [`AgentRole::Agent`] and one
//! role whose grants name only engine-internal and derived stores: indexes, projections,
//! caches, traces, the RUM store, lake tables, the capacity ledger and expired-transaction
//! records. Its rights stop there: the row rule of
//! [`IsolationLayer::can_see_row`] refuses it every user row, and the commit chokepoint
//! refuses its writes outside its own rows with `ACCESS_DENIED`.
//!
//! The row rule and the write refusal match the principal BY NAME, so housekeeping is
//! decided even before the identity is registered on a layer; registration keeps the
//! identity plane consistent and lets the engine's own registry lookups resolve it.

use super::IsolationLayer;
use medulla_identity_core_types::acl::AgentIdentity;
use medulla_identity_core_types::acl::AgentRole;

/// The principal housekeeping runs as (MEDULLA-IDENTITY-R760.3).
pub const MAINTENANCE_AGENT: &str = "engine:maintenance";

/// The role the maintenance principal holds. Its grants name only engine-internal and
/// derived stores; until the role's grant catalogue lands with the housekeeping migration
/// (MEDULLA-PLACEMENT-R790.3), the name resolves to no grant, which is fail-closed.
pub const MAINTENANCE_ROLE: &str = "engine-maintenance";

/// The grant catalogue of the engine's own housekeeping role
/// (MEDULLA-IDENTITY-R760.3, MEDULLA-PLACEMENT-R790.3): the coarse KG pair, and
/// nothing else.
///
/// The catalogue is deliberately coarse and deliberately narrow. The real
/// boundary is the row rule, not this list:
///
/// * It holds no admin-tier scope: admin-tier methods stay refused by
///   `coarse_kg_admin_only`, and user rows stay refused by
///   `IsolationLayer::can_see_row` plus the commit chokepoint's row write
///   guard, so the catalogue cannot widen the maintenance role past its row
///   boundary (schema rows, and rows it owns).
/// * The store boundary is the row rule above plus the non-graph stores: the
///   indexes, projections and caches, the trace store, the RUM store, the lake
///   tables, the capacity ledger and the expired-transaction records are not
///   graphs, so a `ResourceSelector::Graph` grant does not reach them and no
///   maintenance scope can reach them either. Per-actor housekeeping scopes
///   (R790.3's narrowing) stay on the actors themselves; a per-store scope has
///   nothing in the scope registry to attach to, and inventing one would be
///   sprawl — the row rule and the store boundaries are the enforcement.
pub const MAINTENANCE_SCOPES: &[&str] = &["kg:read", "kg:write"];

/// Whether `agent_id` is the engine maintenance principal.
pub fn is_maintenance(agent_id: &str) -> bool {
    agent_id == MAINTENANCE_AGENT
}

/// The boot identity of the maintenance principal: an `Agent`, never `System`.
pub fn maintenance_identity() -> AgentIdentity {
    AgentIdentity {
        agent_id: MAINTENANCE_AGENT.to_string(),
        role: AgentRole::Agent,
        teams: Vec::new(),
        roles: vec![MAINTENANCE_ROLE.to_string()],
    }
}

impl IsolationLayer {
    /// Register the maintenance principal at boot (MEDULLA-IDENTITY-R760.3). Idempotent.
    /// Skipped while the first-run identity bootstrap is pending: that bootstrap owns the
    /// first identity of an empty store, and consuming it here would close first-run
    /// setup. The row rule and the write refusal match the principal by name, so
    /// housekeeping is decided even before the identity is registered.
    pub fn register_maintenance_identity(&mut self) -> Result<(), String> {
        if self.agents.contains_key(MAINTENANCE_AGENT) {
            return Ok(());
        }
        if self.identity_bootstrap_pending() {
            return Ok(());
        }
        self.try_register_agent(maintenance_identity())
    }
}

#[cfg(all(test, feature = "security"))]
mod tests {
    use super::super::IsolationLayer;
    use super::{is_maintenance, maintenance_identity, MAINTENANCE_AGENT};
    use medulla_graph_row_rules::rls::RowVisibility;
    use medulla_identity_core_types::acl::AgentRole;

    fn row(owner: Option<&str>, public: bool, tagged: bool, schema: bool) -> RowVisibility {
        RowVisibility {
            owner: owner.map(str::to_string),
            public,
            grants: Vec::new(),
            tagged,
            schema,
        }
    }

    // spec: MEDULLA-IDENTITY-R760.3
    #[test]
    fn the_maintenance_principal_sees_no_user_row_and_is_not_system() {
        let mut layer = IsolationLayer::new();
        assert!(is_maintenance(MAINTENANCE_AGENT));
        assert!(!is_maintenance("engine-root"));
        // An empty store awaits its first-run bootstrap: the boot registration leaves it
        // pending rather than consuming it.
        layer.register_maintenance_identity().unwrap();
        assert!(!layer.is_registered(MAINTENANCE_AGENT));
        assert!(layer.identity_bootstrap_pending());
        // The bootstrap that closes first-run setup registers the principal with it, and the
        // boot registration is idempotent after.
        layer
            .try_bootstrap_system_identity(medulla_identity_core_types::acl::AgentIdentity {
                agent_id: "engine-root".into(),
                role: AgentRole::System,
                teams: Vec::new(),
                roles: Vec::new(),
            })
            .unwrap();
        assert!(layer.is_registered(MAINTENANCE_AGENT));
        layer.register_maintenance_identity().unwrap();
        assert!(layer.is_registered(MAINTENANCE_AGENT));

        // The principal is an Agent, never System: R760.1 keeps System for the engine
        // core alone.
        assert!(!layer.is_system(MAINTENANCE_AGENT));
        assert!(!layer
            .system_agent_ids()
            .contains(&MAINTENANCE_AGENT.to_string()));

        // Every user row is refused: an owned row, a public row, an unowned tagged row.
        assert!(!layer.can_see_row(MAINTENANCE_AGENT, &row(Some("alice"), false, true, false)));
        assert!(!layer.can_see_row(MAINTENANCE_AGENT, &row(Some("alice"), true, true, false)));
        assert!(!layer.can_see_row(MAINTENANCE_AGENT, &row(None, true, true, false)));
        assert!(!layer.can_see_row(MAINTENANCE_AGENT, &row(None, false, false, false)));

        // A schema row is structural, not user data; a row the principal owns is the
        // engine's own.
        assert!(layer.can_see_row(MAINTENANCE_AGENT, &row(None, false, false, true)));
        assert!(layer.can_see_row(
            MAINTENANCE_AGENT,
            &row(Some(MAINTENANCE_AGENT), false, true, false)
        ));

        // The registered identity is the boot shape: an Agent with the one maintenance role.
        let identity = maintenance_identity();
        assert_eq!(identity.agent_id, MAINTENANCE_AGENT);
        assert!(matches!(identity.role, AgentRole::Agent));
        assert_eq!(identity.roles, vec![super::MAINTENANCE_ROLE.to_string()]);
    }
}
