//! Request-boundary fixtures shared by the identity store and role-elevation
//! dispatch tests: a verified context with explicit scopes and delegation,
//! and one dispatch through the real boundary.

use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_identity_core_types::acl::RequestContextClaims;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::protocol::Request;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api::state::ServerState;

/// A verified context for `principal` (also the effective agent unless a
/// delegation chain is given).
pub fn verified(principal: &str, scopes: &[&str], delegation: &[&str]) -> VerifiedRequestContext {
    let agent = delegation.last().copied().unwrap_or(principal);
    verified_as(principal, agent, scopes, delegation)
}

/// [`verified`], with the effective agent named explicitly rather than
/// derived from `principal`/`delegation` -- for a caller whose own principal
/// naming convention (e.g. a `"user:"`-prefixed test principal) would
/// otherwise leak into the agent id.
pub fn verified_as(
    principal: &str,
    agent: &str,
    scopes: &[&str],
    delegation: &[&str],
) -> VerifiedRequestContext {
    static KEY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let key = KEY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    VerifiedRequestContext::from_verified_claims(
        RequestContextClaims {
            principal: principal.to_string(),
            tenant: "tenant-shared".to_string(),
            audience: "medulla-test".to_string(),
            agent_id: agent.to_string(),
            roles: Vec::new(),
            scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
            policy_version: "policy-test".to_string(),
            delegation: delegation.iter().map(|hop| hop.to_string()).collect(),
            node: None,
            priority: None,
            delegation_id: None,
        },
        format!("dispatch-test-{key}"),
    )
}

/// Dispatch `method` as `context` through the real request boundary.
pub async fn send(
    state: &Arc<RwLock<ServerState>>,
    context: VerifiedRequestContext,
    method: Method,
) -> Response {
    let request = Request {
        id: 11,
        graph: "__commons__".to_string(),
        auth_token: String::new(),
        agent_id: Some(context.agent_id().to_string()),
        method,
        trace_id: None,
    };
    Box::pin(super::request_boundary::dispatch_with_context(
        state,
        request,
        Some(context),
    ))
    .await
}

/// An engine with an empty authorization image.
pub fn state() -> Arc<RwLock<ServerState>> {
    Arc::new(RwLock::new(new_state_for_test(
        "dispatch-test-secret",
        medulla_isolation::isolation::IsolationLayer::new(),
    )))
}

/// An engine whose System identity already bootstrapped: the identity store
/// may hold real principals (IDM ordering).
pub fn bootstrapped_state() -> Arc<RwLock<ServerState>> {
    let mut layer = medulla_isolation::isolation::IsolationLayer::new();
    layer
        .try_bootstrap_system_identity(medulla_identity_core_types::acl::AgentIdentity {
            agent_id: "engine-root".to_string(),
            role: medulla_identity_core_types::acl::AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        })
        .expect("a fresh layer bootstraps its System identity");
    Arc::new(RwLock::new(new_state_for_test(
        "dispatch-test-secret",
        layer,
    )))
}

/// [`bootstrapped_state`] plus ordinary (non-System) principals provisioned with a role that
/// reads and writes the shared graph. The graph ACL admits only a provisioned identity, so a
/// test that dispatches as `principals` needs them registered; node-level ownership and
/// visibility still apply to them as to any agent.
pub fn provisioned_state(principals: &[&str]) -> Arc<RwLock<ServerState>> {
    Arc::new(RwLock::new(new_state_for_test(
        "dispatch-test-secret",
        provisioned_layer(
            medulla_isolation::isolation::IsolationLayer::new(),
            principals,
        ),
    )))
}

/// [`provisioned_state`] over the durable RBAC policy store, for a test whose served operation
/// writes a record the in-memory policy store does not hold (a data product, an access
/// request). The store lives under a fresh temporary directory.
pub fn durable_provisioned_state(principals: &[&str]) -> Arc<RwLock<ServerState>> {
    let dir = medulla_server_api::api::dispatch_support::unique_temp_dir("medulla-rbac-dispatch");
    let store = medulla_isolation::test_scope_grant::open_rbac_store(&dir)
        .expect("open the durable RBAC policy store");
    let layer = medulla_isolation::isolation::IsolationLayer::with_policy_store(
        std::sync::Arc::new(store),
    )
    .expect("a fresh durable store loads");
    Arc::new(RwLock::new(new_state_for_test(
        "dispatch-test-secret",
        provisioned_layer(layer, principals),
    )))
}

/// Bootstrap the System identity on `layer` and register `principals` as ordinary agents
/// holding a role that reads and writes the shared graph.
fn provisioned_layer(
    mut layer: medulla_isolation::isolation::IsolationLayer,
    principals: &[&str],
) -> medulla_isolation::isolation::IsolationLayer {
    use medulla_identity_core_types::acl::{
        AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector, Role,
    };
    layer
        .try_bootstrap_system_identity(AgentIdentity {
            agent_id: "engine-root".to_string(),
            role: AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        })
        .expect("a fresh layer bootstraps its System identity");
    // Boot registers the engine's own service identities once the bootstrap has consumed an
    // empty policy; this runs the same function.
    medulla_server_api_knob_config::service_grant::ensure_engine_service_identities(&mut layer)
        .expect("the engine service identities register");
    layer.add_role(Role::new("shared-graph-member".to_string()));
    for action in [RbacAction::Read, RbacAction::Write] {
        layer.add_grant(Grant {
            role: "shared-graph-member".to_string(),
            resource: ResourceSelector::Graph("__commons__".to_string()),
            action,
            effect: GrantEffect::Allow,
        });
    }
    for principal in principals {
        layer.register_agent(AgentIdentity {
            agent_id: (*principal).to_string(),
            role: AgentRole::Agent,
            teams: Vec::new(),
            roles: vec!["shared-graph-member".to_string()],
        });
    }
    layer
}

/// Whether `response` was refused with `code`.
pub fn refused_with(response: &Response, code: &str) -> bool {
    response
        .error
        .as_deref()
        .is_some_and(|error| error.contains(code))
}

/// A test state carrying the `DispatchSeam`, so lower-crate re-entry reaches the real router.
pub fn new_state_for_test(
    auth_secret: impl Into<String>,
    isolation: medulla_isolation::isolation::IsolationLayer,
) -> ServerState {
    medulla_server::seams_install::new_state_for_test(auth_secret, isolation)
}
