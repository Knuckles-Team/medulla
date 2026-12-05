//! Graph access for an engine-owned background writer: one fixed service
//! principal, one engine-provisioned role per graph granting Read and Write on
//! exactly that graph (never a pattern). The writer then goes through the same
//! mutation gateway and RBAC check as any caller — no bypass, and not a System
//! identity. Used by the connector-pack projection worker (PB1) and the standing
//! impact watches (EH-526).
//!
//! An empty policy awaiting its signer-backed System bootstrap is never
//! touched: registering an identity there would consume the bootstrap.

use medulla_identity_core_types::acl::AgentIdentity;
use medulla_identity_core_types::acl::AgentRole;
use medulla_identity_core_types::acl::Grant;
use medulla_identity_core_types::acl::GrantEffect;
use medulla_identity_core_types::acl::RbacAction;
use medulla_identity_core_types::acl::ResourceSelector;
use medulla_identity_core_types::acl::Role;
use medulla_isolation::isolation::IsolationLayer;

/// One service writer's per-graph grant: `actor` holds role `<role_prefix>:<graph>`.
pub struct ServiceGraphGrant<'a> {
    pub actor: &'a str,
    pub role_prefix: &'a str,
    /// The refusal code prefix when the policy is not bootstrapped yet.
    pub unbootstrapped: &'a str,
}

impl ServiceGraphGrant<'_> {
    fn role(&self, graph: &str) -> String {
        format!("{}:{graph}", self.role_prefix)
    }

    /// Let the actor read and write exactly `graph`. Idempotent.
    pub fn ensure(&self, isolation: &mut IsolationLayer, graph: &str) -> Result<(), String> {
        if isolation.identity_bootstrap_pending() {
            return Err(format!(
                "{}: the identity policy awaits its System bootstrap; service graph access \
                 is provisioned after it",
                self.unbootstrapped
            ));
        }
        let role = self.role(graph);
        ensure_exact_graph_grant(isolation, graph, self.actor, role)
    }
}

/// Install an exact-graph read/write role and attach it to one service actor.
/// Callers retain their own policy-bootstrap refusal before entering here.
pub fn ensure_exact_graph_grant(
    isolation: &mut IsolationLayer,
    graph: &str,
    actor: &str,
    role: String,
) -> Result<(), String> {
    for action in [RbacAction::Read, RbacAction::Write] {
        let grant = Grant {
            role: role.clone(),
            resource: ResourceSelector::Graph(graph.to_string()),
            action,
            effect: GrantEffect::Allow,
        };
        if !isolation.rbac().grants().contains(&grant) {
            isolation.try_add_role(Role::new(role.clone()))?;
            isolation.try_add_grant(grant)?;
        }
    }
    let mut identity = isolation
        .get_identity(actor)
        .unwrap_or_else(|| AgentIdentity {
            agent_id: actor.to_string(),
            role: AgentRole::Agent,
            teams: Vec::new(),
            roles: Vec::new(),
        });
    if identity.roles.contains(&role) {
        return Ok(());
    }
    identity.roles.push(role);
    isolation.try_register_agent(identity)
}

/// The service the engine acts as when it carries a data-product steward's approval onto a node
/// the steward does not own (MEDULLA-TYPED-PACKS-R805.3). Its request principal and agent id are
/// `service:<this name>` (`VerifiedRequestContext::authenticated_fixed_service_actor`).
pub const PRODUCT_STEWARD_DELEGATE_SERVICE: &str = "product-steward-delegate";

/// The service the commons reconcile sweep acts as (MEDULLA-IDENTITY-R023.13.7): it reads each
/// `__commons__` copy and the source node, in whatever graph and under whatever owner, that
/// must still vouch for it, and removes the copy when none does.
pub const COMMONS_RECONCILE_SERVICE: &str = "engine:commons-reconcile";

/// The engine's fixed service identities that act across owners and graphs. Each is a `System`
/// identity with no teams and no roles: row-level security hides another owner's private node
/// from every other role, and each of these exists to read (and, for the sweep, remove) exactly
/// such nodes. The authority is narrowed where each is minted (the `kg:admin` scope only, and
/// for the steward delegate only for a dataset the verified steward governs).
const ENGINE_SERVICE_IDENTITIES: [&str; 2] =
    [PRODUCT_STEWARD_DELEGATE_SERVICE, COMMONS_RECONCILE_SERVICE];

/// Register the engine's fixed service identities in an identity policy that has finished its
/// System bootstrap. Idempotent; an empty policy awaiting its signer-backed bootstrap is never
/// touched (registering there would consume the bootstrap), so the bootstrap path calls this
/// again once it has consumed it.
pub fn ensure_engine_service_identities(isolation: &mut IsolationLayer) -> Result<(), String> {
    if isolation.identity_bootstrap_pending() {
        return Ok(());
    }
    for service in ENGINE_SERVICE_IDENTITIES {
        let agent_id = format!("service:{service}");
        let registered = isolation
            .get_identity(&agent_id)
            .is_some_and(|identity| identity.role == AgentRole::System);
        if registered {
            continue;
        }
        isolation.try_register_agent(AgentIdentity {
            agent_id,
            role: AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        })?;
    }
    Ok(())
}
