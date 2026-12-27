//! The trusted authority context produced after request authentication.
//!
//! This module owns the immutable, crate-private projection that dispatch and
//! auxiliary protocol adapters consume. `auth` remains responsible for envelope
//! cryptography and deployment claim validation; this type is deliberately
//! re-exported there so existing server call sites cannot construct a trusted
//! context through an alternate path.

use hmac::{Hmac, Mac};
use medulla_capabilities::scopes::Coverage;
use medulla_graph_core::rls::Reader;
use medulla_identity_core_types::acl::RequestContextClaims;
use medulla_types_contract::contract::{Digest256, Nonce};
use sha2::Sha256;
use std::collections::HashSet;

use crate::server_context::ServerContext;

type HmacSha256 = Hmac<Sha256>;

/// Request authority, retaining its historical name for internal compatibility.
/// `Verified` follows cryptographic verification; `AnonymousLocal` is explicit
/// deployment authorization of an isolated local store, never authentication.
/// Fields are private so downstream code cannot construct a trusted context
/// from caller-supplied JSON.
#[derive(Debug, Clone)]
pub struct VerifiedRequestContext {
    // Historical type name: origin distinguishes verified identity from a
    // deployment-authorized anonymous local store owner. Never caller-set.
    origin: AuthorityOrigin,
    claims: RequestContextClaims,
    idempotency_key: String,
    /// The authenticated transport nonce, converted to the fixed-width kernel
    /// value before a mutation compiler receives it. Read-only requests carry
    /// this for parity, but only a mutation envelope consumes it durably.
    wire_nonce: Option<Nonce>,
    grants: ScopeGrants,
    /// The grants of the session itself, when it runs under its own delegation: an action needs
    /// both, so a delegation takes rights away and never adds one (MEDULLA-IDENTITY-R744).
    within: Option<ScopeGrants>,
    /// The host that signed the request when it acts under an agent-run delegation
    /// (MEDULLA-IDENTITY-R744); `None` for every request that acts as itself. Set only by
    /// [`VerifiedRequestContext::acting_under_delegation`], never caller-set.
    acting_host: Option<ActingHost>,
    /// Whether this request may administer (MEDULLA-IDENTITY-R945). False until
    /// [`Self::judged`] decides it, and true from the start only for the two origins that are not
    /// a person: the owner of an engine without sign-in and the replay of a decided entry.
    administrator: bool,
}

/// What a verified request lacks to administer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminRightMissing {
    /// The token holds none of the administrator scopes.
    Scope,
    /// The engine gives the person no administrator capability.
    Capability,
}

impl AdminRightMissing {
    /// The refusal of `action`. `ADMIN_RIGHT_MISSING` is stable; clients show it.
    pub fn refusal(self, action: &str) -> String {
        let missing = match self {
            Self::Scope => "the token has no administrator scope",
            Self::Capability => "the person has no administrator capability in the engine",
        };
        format!(
            "ACCESS_DENIED: ADMIN_RIGHT_MISSING: {action} needs the administrator right: {missing}"
        )
    }
}

/// The signer of a request that acts for another principal under an agent-run delegation: the
/// identity the audit records as the actor on behalf of the delegation's principal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActingHost {
    /// The authenticated principal of the signing host.
    pub principal: String,
    /// The effective agent the signing host presented.
    pub agent_id: String,
    /// The run of an agent the request belongs to; `None` for a background job, which carries on
    /// the work of its originator.
    pub run: Option<AgentRun>,
}

/// The run of an agent, as its delegation names it (MEDULLA-IDENTITY-R744).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRun {
    pub run_id: String,
    /// The agent the delegation names, as it was recorded with it; `None` when it names none.
    pub agent: Option<String>,
    /// Whether the host only states the run: an engine without sign-in verifies nobody, so it can
    /// not verify a run either (MEDULLA-DECISION-ENGINE-R651.14).
    pub stated: bool,
}

/// Whether `scopes` allow a method that writes under the right `action`, for a principal that is
/// an `administrator` of the engine or not.
pub fn scopes_allow_method(scopes: &[String], action: &str, administrator: bool) -> bool {
    ScopeGrants::of(scopes).method(action, true, administrator)
}

/// Whether `scopes` hold one that lets an administrator administer: one half of the right, beside
/// the capability the engine stores (MEDULLA-IDENTITY-R945).
pub fn scopes_of_administrator(scopes: &[String]) -> bool {
    ScopeGrants::of(scopes).administrator()
}

/// What a list of scopes grants.
#[derive(Debug, Clone, Default)]
struct ScopeGrants {
    exact: HashSet<String>,
    wildcard_domains: HashSet<String>,
}

impl ScopeGrants {
    fn of(scopes: &[String]) -> Self {
        Self {
            exact: scopes.iter().cloned().collect(),
            wildcard_domains: scopes
                .iter()
                .filter_map(|scope| scope.strip_suffix(":*").map(str::to_owned))
                .collect(),
        }
    }

    /// Whether the list grants `action`, by its name or by the name of the action it is held by.
    fn action(&self, action: &str, administrator: bool) -> bool {
        self.names(action, administrator)
            || medulla_capabilities::scopes::held_by(action)
                .is_some_and(|by| self.names(by, administrator))
    }

    /// Whether the list names `action`. The global scope covers an action that no coarse scope
    /// covers only for an `administrator` (MEDULLA-IDENTITY-R945).
    fn names(&self, action: &str, administrator: bool) -> bool {
        self.exact.contains(action)
            || (self.exact.contains("*") && (administrator || !administers(action)))
            || action
                .match_indices(':')
                .any(|(offset, _)| self.wildcard_domains.contains(&action[..offset]))
    }

    fn method(&self, action: &str, mutates: bool, administrator: bool) -> bool {
        if self.action(action, administrator) {
            return true;
        }
        match medulla_capabilities::scopes::covered_by(action) {
            Coverage::Nothing => false,
            Coverage::Admin => administrator,
            Coverage::KgWrite => self.covers("kg:write"),
            // A write workflow may perform non-mutating precondition reads on the same graph.
            // This does not widen it into another write domain.
            Coverage::Kg => self.covers("kg:write") || (!mutates && self.covers("kg:read")),
        }
    }

    /// Whether the list names `scope` or the scope of an administrator, which covers what
    /// `kg:read` and `kg:write` cover, also for a person who is no administrator here: the rights
    /// to each graph still decide.
    fn covers(&self, scope: &str) -> bool {
        self.exact.contains(scope) || self.exact.contains(ADMIN_SCOPE)
    }

    /// Whether the list holds a scope that lets an administrator administer.
    fn administrator(&self) -> bool {
        self.exact.contains("*") || self.exact.contains(ADMIN_SCOPE)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthorityOrigin {
    Verified,
    AnonymousLocal,
    /// A sandbox-minted principal admitted into one named tenant by an engine running
    /// with `--auth-mode none` (MEDULLA-IDENTITY-R003.9). Never caller-set.
    SandboxTenant,
}

impl VerifiedRequestContext {
    pub fn is_authenticated(&self) -> bool {
        self.origin == AuthorityOrigin::Verified
    }

    pub fn anonymous_local(idempotency_key: Option<String>) -> Self {
        let nonce = Nonce::minted();
        let mut context = Self::from_verified_claims_with_nonce(
            RequestContextClaims {
                principal: "anonymous".into(),
                agent_id: "anonymous".into(),
                tenant: "local".into(),
                audience: "medulla".into(),
                policy_version: "no-auth".into(),
                scopes: vec!["*".into()],
                roles: vec!["anonymous-local-owner".into()],
                delegation: Vec::new(),
                node: None,
                priority: None,
                delegation_id: None,
            },
            idempotency_key.unwrap_or_else(|| format!("anonymous:{}", nonce.to_hex())),
            Some(nonce),
        );
        context.origin = AuthorityOrigin::AnonymousLocal;
        context.administrator = true;
        context
    }

    /// The context of a sandbox-minted principal admitted into the named `tenant`
    /// (MEDULLA-IDENTITY-R003.9). Only the `--auth-mode none` decoder in
    /// `anonymous.rs` and [`Self::without_sign_in`] call this. The tenant is the verified
    /// tenant of every handler, so the principal resolves to that tenant's session and no
    /// other; the scopes are the caller's, never the owner's wildcard.
    pub fn sandbox_tenant(
        principal: &str,
        tenant: &str,
        scopes: Vec<String>,
        idempotency_key: String,
    ) -> Self {
        let nonce = Nonce::minted();
        let mut context = Self::from_verified_claims_with_nonce(
            RequestContextClaims {
                principal: principal.into(),
                agent_id: principal.into(),
                tenant: tenant.into(),
                audience: "medulla".into(),
                policy_version: "no-auth".into(),
                scopes,
                roles: vec!["sandbox-tenant-member".into()],
                delegation: Vec::new(),
                node: None,
                priority: None,
                delegation_id: None,
            },
            idempotency_key,
            Some(nonce),
        );
        context.origin = AuthorityOrigin::SandboxTenant;
        context
    }

    /// The owner of the engine without sign-in, when `actor` is one of the names the owner is
    /// recorded by; an empty name is nobody's. For work that only the owner may leave behind.
    pub fn owner_without_sign_in(actor: &str, idempotency_key: &str) -> Option<Self> {
        let owner = Self::anonymous_local(Some(idempotency_key.to_string()));
        (actor == owner.principal() || actor == owner.principal_persistence_id()).then_some(owner)
    }

    /// For whom the engine does the work a commit left behind, without sign-in: for `actor`, who
    /// committed it in `tenant`. That is the owner of the engine, or a sandbox principal of a named
    /// tenant, who holds `scopes` and no more. `actor` is an agent id, or the persistence id of one
    /// of them, and has to be one of the `registered` agents; any other is refused. Every consumer that acts for the sender of
    /// a commit asks here (MEDULLA-INCREMENTAL-VIEWS-R018.8).
    pub fn without_sign_in(
        actor: &str,
        registered: &[String],
        tenant: &str,
        scopes: Vec<String>,
        idempotency_key: String,
    ) -> Result<Self, String> {
        if let Some(owner) = Self::owner_without_sign_in(actor, &idempotency_key) {
            return Ok(owner);
        }
        let principal =
            Self::agent_id_for_persistence_id(actor, registered.iter().map(String::as_str))
                .filter(|agent| registered.contains(agent))
                .ok_or("ACCESS_DENIED: the sender of the commit is not a registered agent")?;
        Ok(Self::sandbox_tenant(
            &principal,
            tenant,
            scopes,
            idempotency_key,
        ))
    }

    /// The same context inside the run its host states. Only the `--auth-mode none` decoder in
    /// `anonymous.rs` calls this; a verified context names its run by a delegation.
    pub fn in_stated_run(mut self, agent: String, run_id: String) -> Self {
        self.acting_host = Some(ActingHost {
            principal: self.claims.principal.clone(),
            agent_id: self.claims.agent_id.clone(),
            run: Some(AgentRun {
                run_id,
                agent: Some(agent),
                stated: true,
            }),
        });
        self
    }

    /// Whether this context is a sandbox principal admitted into a named tenant.
    pub fn is_sandbox_tenant(&self) -> bool {
        self.origin == AuthorityOrigin::SandboxTenant
    }

    pub fn from_verified_claims(claims: RequestContextClaims, idempotency_key: String) -> Self {
        Self::from_verified_claims_with_nonce(claims, idempotency_key, None)
    }

    pub fn from_verified_claims_with_nonce(
        claims: RequestContextClaims,
        idempotency_key: String,
        wire_nonce: Option<Nonce>,
    ) -> Self {
        let grants = ScopeGrants::of(&claims.scopes);
        Self {
            origin: AuthorityOrigin::Verified,
            claims,
            idempotency_key,
            wire_nonce,
            grants,
            within: None,
            acting_host: None,
            administrator: false,
        }
    }

    /// Decide once for the request whether it may administer: the token holds an administrator
    /// scope AND the engine gives its effective agent the administrator capability
    /// (`IsolationLayer::has_admin_capability`). Nothing else in the engine reads a scope for that
    /// question. An engine without sign-in keeps its owner the administrator.
    #[must_use]
    pub fn judged(mut self, has_capability: impl FnOnce(&str) -> bool) -> Self {
        self.administrator = self.origin == AuthorityOrigin::AnonymousLocal
            || self.holds_administrator_scope() && has_capability(self.agent_id());
        self
    }

    /// Whether the token holds a scope that lets an administrator administer. It is one half of
    /// the right; ask [`Self::is_administrator`].
    fn holds_administrator_scope(&self) -> bool {
        self.granted(ScopeGrants::administrator)
    }

    /// Whether this request may administer, as [`Self::judged`] decided it.
    pub fn is_administrator(&self) -> bool {
        self.administrator
    }

    /// Require the administrator right for `action`.
    pub fn require_administrator(&self, action: &str) -> Result<(), String> {
        if self.administrator {
            return Ok(());
        }
        medulla_kernel::metrics::process().access_denied();
        Err(self.administrator_missing().refusal(action))
    }

    /// The refusal of a method whose `action` the request may not take: the missing scope, or the
    /// missing capability of a person whose token would administer.
    pub fn scope_refusal(&self, action: &str) -> String {
        if administers(action) && !self.administrator && self.holds_administrator_scope() {
            return self.administrator_missing().refusal(action);
        }
        // MEDULLA-FEDERATED-QUERY-R058.7: a correction has a refusal of its own.
        let code = if action == medulla_query_types::nl_query::NL_CERTIFY_SCOPE {
            medulla_query_types::nl_query::NL_CORRECTION_UNAUTHORIZED
        } else {
            "ACCESS_DENIED"
        };
        format!("{code}: verified request context lacks required scope '{action}'")
    }

    /// The half of the administrator right a request without it lacks.
    pub fn administrator_missing(&self) -> AdminRightMissing {
        if self.holds_administrator_scope() {
            AdminRightMissing::Capability
        } else {
            AdminRightMissing::Scope
        }
    }

    /// The agent-run delegation the signed envelope names, if any (MEDULLA-IDENTITY-R744). A
    /// claim only: the dispatch chokepoint verifies it against the identity store and replaces
    /// this context with [`Self::acting_under_delegation`].
    pub fn delegation_claim(&self) -> Option<&str> {
        self.claims.delegation_id.as_deref()
    }

    /// The host that signed this request, when it acts under a verified delegation.
    pub fn acting_host(&self) -> Option<&ActingHost> {
        self.acting_host.as_ref()
    }

    /// The context a verified agent-run delegation runs a request under (MEDULLA-IDENTITY-R744):
    /// the principal and effective agent are the delegation's principal, the roles are the roles
    /// that principal holds, and the scopes are exactly the delegation's operations, so nothing
    /// outside them passes the method gate. The signing host is kept as [`Self::acting_host`].
    /// Tenant, audience, policy version, idempotency key and nonce are the signed request's.
    /// A context already acting under a delegation cannot be delegated again.
    pub fn acting_under_delegation(
        &self,
        principal: &str,
        roles: Vec<String>,
        operations: Vec<String>,
        run_id: Option<String>,
        agent: Option<String>,
    ) -> Option<Self> {
        if self.acting_host.is_some() {
            return None;
        }
        let mut claims = self.claims.clone();
        let host = ActingHost {
            principal: claims.principal.clone(),
            agent_id: claims.agent_id.clone(),
            run: Some(AgentRun {
                run_id: run_id.unwrap_or_default(),
                agent,
                stated: false,
            }),
        };
        claims.principal = principal.to_string();
        claims.agent_id = principal.to_string();
        claims.roles = roles;
        claims.scopes = operations;
        claims.delegation = Vec::new();
        let mut acting = Self::from_verified_claims_with_nonce(
            claims,
            self.idempotency_key.clone(),
            self.wire_nonce,
        );
        acting.origin = self.origin;
        acting.acting_host = Some(host);
        Some(acting)
    }

    /// The context a session runs a request under when it names its own agent-run delegation
    /// (MEDULLA-IDENTITY-R744). The person stays who it is: principal, agent, tenant, roles and
    /// markings are the session's. An action needs the scope of the session and an operation of
    /// the delegation, so the request holds no right the session does not hold.
    pub fn narrowed_to_delegation(
        &self,
        operations: &[String],
        run_id: Option<String>,
        agent: Option<String>,
    ) -> Option<Self> {
        if self.acting_host.is_some() {
            return None;
        }
        let bounds = ScopeGrants::of(operations);
        let is_marking =
            |scope: &str| scope.starts_with(medulla_graph_core::rls::MARKING_SCOPE_PREFIX);
        // The list for those who read single scopes: what one side names and the other covers. A
        // marking is held by its own name only, so none comes from the delegation. Whether the
        // request may administer is judged later, of both lists.
        let named = self
            .claims
            .scopes
            .iter()
            .filter(|scope| is_marking(scope) || bounds.action(scope, true));
        let covered = operations
            .iter()
            .filter(|scope| !is_marking(scope) && self.grants.action(scope, true));
        let scopes: std::collections::BTreeSet<String> = named.chain(covered).cloned().collect();
        let mut narrowed = self.clone();
        narrowed.acting_host = Some(ActingHost {
            principal: self.claims.principal.clone(),
            agent_id: self.claims.agent_id.clone(),
            run: Some(AgentRun {
                run_id: run_id.unwrap_or_default(),
                agent,
                stated: false,
            }),
        });
        narrowed.claims.scopes = scopes.into_iter().collect();
        narrowed.within = Some(std::mem::replace(&mut narrowed.grants, bounds));
        Some(narrowed)
    }

    /// The context a background job runs under (MEDULLA-IDENTITY-R761.1): the principal, the
    /// effective agent and the tenant are the originator's, the scopes are exactly the
    /// authority record's scope set, and the runner is kept as [`Self::acting_host`], the way
    /// [`Self::acting_under_delegation`] keeps the signing host. The delegation chain is the
    /// runner, then the originator.
    ///
    /// The caller re-checks the originator's CURRENT grants before minting
    /// (`medulla_jobs::JobAuthority::recheck`): a job never runs with a scope the originator
    /// no longer holds. Each dispatch gets a fresh nonce and idempotency key, so a retried
    /// claim is a new operation to the replay ledger, never a replay of the first.
    #[cfg(feature = "jobs")]
    pub fn acting_for_job(authority: &medulla_jobs::JobAuthority, runner: &str) -> Self {
        let nonce = Nonce::minted();
        let claims = RequestContextClaims {
            principal: authority.originator.clone(),
            agent_id: authority.originator.clone(),
            tenant: authority.tenant.clone(),
            audience: "medulla".to_string(),
            policy_version: "engine-job".to_string(),
            scopes: authority.scopes.clone(),
            roles: Vec::new(),
            delegation: vec![runner.to_string(), authority.originator.clone()],
            node: None,
            priority: None,
            delegation_id: None,
        };
        let mut acting = Self::from_verified_claims_with_nonce(
            claims,
            format!("job:{}:{}", authority.originator, nonce.to_hex()),
            Some(nonce),
        );
        acting.acting_host = Some(ActingHost {
            principal: runner.to_string(),
            agent_id: runner.to_string(),
            run: authority.run.as_ref().map(|run| AgentRun {
                run_id: run.run_id.clone(),
                agent: Some(run.agent.clone()),
                stated: run.stated,
            }),
        });
        acting
    }

    /// The caller of a write that was admitted and sealed before, for the engine that finishes it
    /// (MEDULLA-DURABLE-KERNEL-R034.2). `caller` is the tenant, the opaque principal and the agent
    /// from inside the seal. No request reaches this constructor.
    pub fn finishing_sealed_write(
        server: &ServerContext,
        caller: [&str; 3],
        idempotency_key: String,
    ) -> Self {
        let policy = server.request_policy().ok();
        let [tenant, principal, agent] = caller.map(str::to_string);
        Self::from_verified_claims_with_nonce(
            RequestContextClaims {
                principal,
                tenant,
                audience: policy.map_or_else(String::new, |of| of.expected_audience.clone()),
                agent_id: agent,
                roles: vec!["sealed-write".to_string()],
                scopes: vec!["*".to_string()],
                policy_version: policy
                    .map_or_else(String::new, |of| of.expected_policy_version.clone()),
                delegation: Vec::new(),
                node: None,
                priority: None,
                delegation_id: None,
            },
            idempotency_key,
            Some(Nonce::minted()),
        )
    }

    /// Reconstruct the privacy-safe authority carried by a committed Raft entry.
    /// This path is reachable only from the state-machine apply task: external
    /// requests must pass ordinary signature, scope, nonce, and RBAC verification
    /// before the leader can propose the entry. Raw tenant/principal identities are
    /// intentionally unavailable here; followers operate on their one-way scopes.
    #[cfg(feature = "raft")]
    pub fn replicated_mutation(
        server: &ServerContext,
        authority: &crate::RaftMutationContext,
    ) -> Result<Self, String> {
        let policy = server.request_policy()?;
        let mut replayed = Self::from_verified_claims_with_nonce(
            RequestContextClaims {
                principal: authority.principal_fingerprint.clone(),
                tenant: authority.tenant_scope.clone(),
                audience: policy.expected_audience.clone(),
                agent_id: authority.principal_fingerprint.clone(),
                roles: vec!["replicated-state-machine".to_string()],
                scopes: vec!["*".to_string()],
                policy_version: policy.expected_policy_version.clone(),
                delegation: Vec::new(),
                node: None,
                priority: None,
                delegation_id: None,
            },
            authority.batch_id.clone(),
            authority.attempt_nonce,
        );
        replayed.administrator = true;
        Ok(replayed)
    }

    pub fn agent_id(&self) -> &str {
        self.claims.agent_id.as_str()
    }

    pub fn principal(&self) -> &str {
        &self.claims.principal
    }

    /// Whether the verified submitter is a service or an agent rather than a person
    /// (MEDULLA-SDLC-R017.4). Read only from the MAC-covered claims: a `service:` or `agent:`
    /// principal, a request an agent makes on a principal's behalf (a delegation path, or an
    /// effective agent that is not the principal). A request
    /// field never decides it.
    pub fn is_loop_principal(&self) -> bool {
        if self.origin != AuthorityOrigin::Verified {
            return false;
        }
        let claims = &self.claims;
        claims.principal.starts_with("service:")
            || claims.principal.starts_with("agent:")
            || !claims.delegation.is_empty()
            || claims.agent_id != claims.principal
    }

    /// Whether a run, a job or an agent sends the request on behalf of its principal: under a
    /// verified delegation, along a delegation path, or as an effective agent that is not the
    /// principal (MEDULLA-IDENTITY-R760.40).
    pub fn acts_for_another(&self) -> bool {
        self.acting_host.is_some()
            || (self.origin == AuthorityOrigin::Verified
                && (!self.claims.delegation.is_empty()
                    || self.claims.agent_id != self.claims.principal))
    }

    /// Whether the caller is a person in a session of their own: no service, no agent, and nobody
    /// who acts for the person.
    pub fn is_person_in_session(&self) -> bool {
        !self.acts_for_another() && !self.is_loop_principal()
    }

    /// Who reads through this context, for the rows kept for one agent
    /// (MEDULLA-DECISION-ENGINE-R651.15). A run whose agent nobody names, a tool task and a job
    /// that belongs to no run are [`Reader::Unknown`].
    pub fn reader(&self) -> Reader {
        match &self.acting_host {
            Some(host) => host
                .run
                .as_ref()
                .and_then(|run| run.agent.clone())
                .map_or(Reader::Unknown, Reader::Agent),
            None if self.is_loop_principal() => Reader::Agent(self.claims.agent_id.clone()),
            None => Reader::Person,
        }
    }

    /// The role names of the verified (MAC-covered) request context.
    pub fn roles(&self) -> &[String] {
        &self.claims.roles
    }

    /// The request's MAC-covered advisory QoS priority claim, if any (W2.4 —
    /// engine-native QoS lanes). Read by the transport's QoS admission gate and
    /// mapped to an admission class by `medulla_server::qos::QosClass::from_priority_claim`.
    /// `None` for a client that predates the claim (treated as the orchestration
    /// default). Because it is bound into the verified envelope MAC, a principal
    /// cannot forge a higher class than it signed.
    pub fn priority(&self) -> Option<&str> {
        self.claims.priority.as_deref()
    }

    /// Tenant carried by the cryptographically verified context. Callers at
    /// subordinate (non-graph) stores must use this value rather than a tenant-like
    /// string supplied in the method body.
    pub fn tenant(&self) -> &str {
        self.claims.tenant.as_str()
    }

    /// Stable tenant-local MCP discovery partition from the verified carrier.
    /// This binds the tenant and logical server; the caller still needs an
    /// authenticated mounted-child observation before publishing a catalog.
    pub fn tenant_local_catalog_partition_digest(
        &self,
        server_name: &str,
    ) -> Result<Digest256, String> {
        if self.tenant().is_empty()
            || !medulla_catalog_types::fleet_catalog::is_valid_server_name(server_name)
        {
            return Err("invalid tenant-local catalog partition".into());
        }
        Digest256::framed(
            b"eg/mcp-tenant-local-catalog-partition/v1",
            &[
                self.tenant().as_bytes(),
                server_name.as_bytes(),
                b"tenant_local",
            ],
        )
    }

    /// Opaque stable subject identifier safe for durable mutation/audit rows.
    /// Raw identity-provider subjects remain inside the verified request context
    /// and are never copied into graph persistence.
    pub fn principal_persistence_id(&self) -> String {
        Self::persistence_id_of(&self.claims.principal)
    }

    /// The persistence id of `principal`: what [`Self::principal_persistence_id`] stores for a
    /// context whose verified principal is `principal`.
    pub fn persistence_id_of(principal: &str) -> String {
        use sha2::{Digest, Sha256};
        format!(
            "principal:sha256:{}",
            hex::encode(Sha256::digest(principal.as_bytes()))
        )
    }

    /// The registered agent id whose persistence id is `persistence_id`, among `registered`.
    ///
    /// A durable row names its acting principal by persistence id only (raw subjects never
    /// reach persistence). A background projection that must act as that principal looks the
    /// id up among the agents the engine has registered, because the access chokepoint decides
    /// only for a registered agent id. A value that is not a persistence id is already an agent
    /// id and answers itself; a persistence id no registered agent maps to answers `None`, so
    /// the caller refuses instead of acting as an identity the engine does not know.
    pub fn agent_id_for_persistence_id<'a>(
        persistence_id: &str,
        registered: impl IntoIterator<Item = &'a str>,
    ) -> Option<String> {
        if !persistence_id.starts_with("principal:sha256:") {
            return (!persistence_id.trim().is_empty()).then(|| persistence_id.to_string());
        }
        registered
            .into_iter()
            .find(|agent| Self::persistence_id_of(agent) == persistence_id)
            .map(str::to_string)
    }

    /// Scope gate for capability-ledger actions. A verified context must carry an exact scope,
    /// a domain wildcard (`graph:*`), or the global `*` scope.
    ///
    /// The global scope covers an administrator's action only for an administrator, and
    /// [`ADMIN_SCOPE`] is asked as the right, never as a word of the token
    /// (MEDULLA-IDENTITY-R945).
    pub fn allows_action(&self, action: &str) -> bool {
        if action == ADMIN_SCOPE {
            return self.administrator;
        }
        self.granted(|grants| grants.action(action, self.administrator))
    }

    /// Whether a context this request passes on may name `scope`: an action it is allowed, or a
    /// name its own token holds. It compares names, so a person whose token holds the scope of an
    /// administrator passes it on and is still judged as no administrator
    /// (MEDULLA-IDENTITY-R945).
    pub fn passes_on(&self, scope: &str) -> bool {
        self.allows_action(scope)
            || scope == ADMIN_SCOPE && self.granted(|grants| grants.exact.contains(scope))
    }

    /// Dedicated authority for remote analytics worker leases. A general
    /// `kg:write` grant cannot read job payloads or publish results.
    pub fn allows_analytics_worker(&self) -> bool {
        self.administrator || self.granted(|grants| grants.action("analytics:worker", false))
    }

    /// Whether every list of scopes this request is bounded by grants it.
    fn granted(&self, grants: impl Fn(&ScopeGrants) -> bool) -> bool {
        grants(&self.grants) && self.within.as_ref().is_none_or(grants)
    }

    pub fn allows_identity_bootstrap(&self) -> bool {
        self.acting_host.is_none()
            && self.claims.principal == self.claims.agent_id
            && self.claims.delegation.is_empty()
            && self.claims.scopes.len() == 1
            && self.claims.scopes[0] == "security:bootstrap"
    }

    /// Evaluate a primitive capability action with the coarse graph-os scopes.
    ///
    /// Exact capability scopes and domain wildcards remain the most precise
    /// grant. ``kg:read``/``kg:write`` are the served API's stable aggregate
    /// scopes and are interpreted using the capability ledger's ``mutates``
    /// bit. The registry says for every action which aggregate scope holds it: administration
    /// and the rights to decide, approve or delegate need ``kg:admin`` or their own name, and
    /// the release of an order needs its own name (MEDULLA-IDENTITY-R760.36).
    pub fn allows_method(&self, action: &str, mutates: bool) -> bool {
        if action == ADMIN_SCOPE {
            return self.administrator;
        }
        self.granted(|grants| grants.method(action, mutates, self.administrator))
    }

    #[allow(dead_code)]
    pub fn claims(&self) -> &RequestContextClaims {
        &self.claims
    }

    #[allow(dead_code)]
    pub fn idempotency_key(&self) -> &str {
        &self.idempotency_key
    }

    pub fn attempt_nonce(&self) -> Option<Nonce> {
        self.wire_nonce
    }

    /// This context under its own attempt identity for one engine-internal durable commit that
    /// follows the caller's write. The replay ledger refuses a second commit under one nonce
    /// (`REPLAY_NONCE_CONSUMED`), so the follow-up derives a nonce and an idempotency key from the
    /// caller's and `purpose`: distinct from the caller's and from every other purpose, and
    /// deterministic, so a retried request derives the same identity.
    pub fn with_derived_attempt(&self, purpose: &str) -> Self {
        use sha2::{Digest, Sha256};
        let mut derived = self.clone();
        derived.idempotency_key = format!("{}#{purpose}", self.idempotency_key);
        derived.wire_nonce = self.wire_nonce.map(|nonce| {
            let mut hasher = Sha256::new();
            hasher.update(nonce.as_bytes());
            hasher.update(purpose.as_bytes());
            Nonce::from_bytes(hasher.finalize().into())
        });
        derived
    }

    /// A context for a test. Every constructor `verified_for_test*` stands for a person the engine
    /// knows as an administrator, so its scopes alone decide what it may do.
    #[cfg(any(test, feature = "test-support"))]
    pub fn verified_for_test(agent_id: &str) -> Self {
        Self::verified_for_test_in_tenant(agent_id, "tenant-shared")
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn verified_for_test_in_tenant(agent_id: &str, tenant: &str) -> Self {
        Self::from_verified_claims(
            RequestContextClaims {
                principal: format!("principal:{agent_id}"),
                tenant: tenant.to_string(),
                agent_id: agent_id.to_string(),
                audience: "medulla".to_string(),
                policy_version: "policy-test".to_string(),
                scopes: vec!["kg:read".to_string()],
                ..RequestContextClaims::default()
            },
            format!("test:{agent_id}"),
        )
        .judged(|_| true)
    }

    /// Same shape as [`Self::verified_for_test_in_tenant`] but carrying the given
    /// verified `roles`, for surfaces that gate on a role (MEDULLA-DECISION-ENGINE-R702.4).
    #[cfg(any(test, feature = "test-support"))]
    pub fn verified_for_test_with_roles(agent_id: &str, tenant: &str, roles: &[&str]) -> Self {
        Self::from_verified_claims(
            RequestContextClaims {
                principal: format!("principal:{agent_id}"),
                tenant: tenant.to_string(),
                agent_id: agent_id.to_string(),
                audience: "medulla".to_string(),
                policy_version: "policy-test".to_string(),
                scopes: vec!["*".to_string()],
                roles: roles.iter().map(|r| r.to_string()).collect(),
                ..RequestContextClaims::default()
            },
            format!("test:{agent_id}"),
        )
        .judged(|_| true)
    }

    /// As [`Self::verified_for_test_with_roles`] under an idempotency key of its own per context:
    /// a fixture that issues several writes of one method tag under one identity gets a new
    /// operation each time, not a conflicting replay of the first.
    #[cfg(any(test, feature = "test-support"))]
    pub fn verified_for_test_with_roles_unique(
        agent_id: &str,
        tenant: &str,
        roles: &[&str],
    ) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let attempt = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self::from_verified_claims(
            RequestContextClaims {
                principal: format!("principal:{agent_id}"),
                tenant: tenant.to_string(),
                agent_id: agent_id.to_string(),
                audience: "medulla".to_string(),
                policy_version: "policy-test".to_string(),
                scopes: vec!["*".to_string()],
                roles: roles.iter().map(|r| r.to_string()).collect(),
                ..RequestContextClaims::default()
            },
            format!("test:{agent_id}:{attempt}"),
        )
        .judged(|_| true)
    }

    /// Same shape as [`Self::verified_for_test_in_tenant`] but with an explicit
    /// IDEMPOTENCY KEY, for fixtures that issue more than one request of the SAME
    /// method tag under one identity.
    ///
    /// The shared helper pins a constant `test:{agent_id}` key, which is fine as
    /// long as every call differs by method tag: a lifecycle saga key is
    /// `opaque_coordinator_key("transaction-lifecycle", owner_scope,
    /// "{tag}:{idempotency_key}")`, so `BeginTxn`/`TxnAddNode`/`TxnAddEmbedding`
    /// separate on the tag alone. Two `TxnAddNode` calls do not: they mint the
    /// IDENTICAL saga key and the second is refused with an
    /// `IDEMPOTENCY_CONFLICT` naming a key that is byte-identical across
    /// unrelated tests. A real client never hits this -- `auth.rs` binds a
    /// per-request idempotency key into the signed envelope's MAC -- so the fix
    /// belongs in the fixture, not in the key derivation.
    #[cfg(any(test, feature = "test-support"))]
    pub fn verified_for_test_with_idempotency_key(agent_id: &str, idempotency_key: &str) -> Self {
        Self::from_verified_claims(
            RequestContextClaims {
                principal: format!("principal:{agent_id}"),
                tenant: "tenant-shared".to_string(),
                agent_id: agent_id.to_string(),
                audience: "medulla".to_string(),
                policy_version: "policy-test".to_string(),
                scopes: vec!["kg:read".to_string()],
                ..RequestContextClaims::default()
            },
            idempotency_key.to_string(),
        )
        .judged(|_| true)
    }

    /// Same shape as [`Self::verified_for_test_in_tenant`] but with an explicit
    /// scope set, for surfaces (`lake::rest`'s Iceberg-REST tests, NE-048) that
    /// need to exercise a carrier with a specific `kg:read`/`kg:write` grant
    /// rather than the shared fixture's fixed `kg:read`-only default.
    #[cfg(any(test, feature = "test-support"))]
    pub fn verified_for_test_with_scopes(agent_id: &str, tenant: &str, scopes: &[&str]) -> Self {
        Self::from_verified_claims(
            RequestContextClaims {
                principal: format!("principal:{agent_id}"),
                tenant: tenant.to_string(),
                agent_id: agent_id.to_string(),
                audience: "medulla".to_string(),
                policy_version: "policy-test".to_string(),
                scopes: scopes.iter().map(|s| s.to_string()).collect(),
                ..RequestContextClaims::default()
            },
            format!("test:{agent_id}"),
        )
        .judged(|_| true)
    }

    /// As [`Self::verified_for_test_with_scopes`] for a caller whose verified principal IS its
    /// agent id, the shape a signed served request carries. The shared helpers prefix the
    /// principal, so their authority digests differ from a served caller's.
    #[cfg(any(test, feature = "test-support"))]
    pub fn verified_for_test_as_principal(agent_id: &str, tenant: &str, scopes: &[&str]) -> Self {
        Self::from_verified_claims(
            RequestContextClaims {
                principal: agent_id.to_string(),
                tenant: tenant.to_string(),
                agent_id: agent_id.to_string(),
                audience: "medulla".to_string(),
                policy_version: "policy-test".to_string(),
                scopes: scopes.iter().map(|s| s.to_string()).collect(),
                ..RequestContextClaims::default()
            },
            format!("test:{agent_id}"),
        )
        .judged(|_| true)
    }

    /// As [`Self::verified_for_test_with_scopes`] under an idempotency key of its own: a fixture
    /// that issues several writes of one method tag through helper calls gets a distinct key per
    /// context, so the second write is a new operation, not a conflicting replay of the first.
    #[cfg(any(test, feature = "test-support"))]
    pub fn verified_for_test_with_scopes_unique(
        agent_id: &str,
        tenant: &str,
        scopes: &[&str],
    ) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let attempt = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self::verified_for_test_with_scopes_and_idempotency_key(
            agent_id,
            tenant,
            scopes,
            &format!("test:{agent_id}:{attempt}"),
        )
    }

    /// As [`Self::verified_for_test_with_scopes`] with an explicit IDEMPOTENCY KEY, for a
    /// fixture that issues several requests of the same method tag under one identity: the
    /// shared `test:{agent_id}` key would make the second a conflicting replay of the first.
    #[cfg(any(test, feature = "test-support"))]
    pub fn verified_for_test_with_scopes_and_idempotency_key(
        agent_id: &str,
        tenant: &str,
        scopes: &[&str],
        idempotency_key: &str,
    ) -> Self {
        Self::from_verified_claims(
            RequestContextClaims {
                principal: format!("principal:{agent_id}"),
                tenant: tenant.to_string(),
                agent_id: agent_id.to_string(),
                audience: "medulla".to_string(),
                policy_version: "policy-test".to_string(),
                scopes: scopes.iter().map(|s| s.to_string()).collect(),
                ..RequestContextClaims::default()
            },
            idempotency_key.to_string(),
        )
        .judged(|_| true)
    }

    /// Build the authenticated in-process context used only after an auxiliary broker
    /// protocol has verified its own credential and converted the principal to
    /// a secret-keyed opaque actor reference.
    pub fn authenticated_broker_actor(
        server: &ServerContext,
        actor_ref: &str,
        request_id: u64,
    ) -> Result<Self, String> {
        let digest = actor_ref
            .strip_prefix("broker:actor:hmac-sha256:")
            .ok_or_else(|| "broker actor reference is invalid".to_string())?;
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("broker actor reference is invalid".to_string());
        }
        let policy = server.request_policy()?;
        Ok(Self::from_verified_claims(
            RequestContextClaims {
                principal: actor_ref.to_string(),
                tenant: policy.expected_tenant.clone(),
                audience: policy.expected_audience.clone(),
                agent_id: actor_ref.to_string(),
                roles: vec!["broker-client".to_string()],
                scopes: vec!["broker:*".to_string()],
                policy_version: policy.expected_policy_version.clone(),
                delegation: Vec::new(),
                node: None,
                priority: None,
                delegation_id: None,
            },
            format!("broker-request:{request_id}"),
        ))
    }

    /// Build the authenticated in-process context for a RESP session after the
    /// listener has verified the `AUTH` credential and converted the principal to a
    /// secret-keyed opaque actor reference. The grant is the served key-value
    /// surface only (`kv:read`, `kv:write`); it never carries `kg:*` or `broker:*`.
    pub fn authenticated_resp_actor(
        server: &ServerContext,
        actor_ref: &str,
        request_id: u64,
    ) -> Result<Self, String> {
        let digest = actor_ref
            .strip_prefix("broker:actor:hmac-sha256:")
            .ok_or_else(|| "resp actor reference is invalid".to_string())?;
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("resp actor reference is invalid".to_string());
        }
        let policy = server.request_policy()?;
        Ok(Self::from_verified_claims(
            RequestContextClaims {
                principal: actor_ref.to_string(),
                tenant: policy.expected_tenant.clone(),
                audience: policy.expected_audience.clone(),
                agent_id: actor_ref.to_string(),
                roles: vec!["resp-client".to_string()],
                scopes: vec!["kv:read".to_string(), "kv:write".to_string()],
                policy_version: policy.expected_policy_version.clone(),
                delegation: Vec::new(),
                node: None,
                priority: None,
                delegation_id: None,
            },
            format!("resp-request:{request_id}"),
        ))
    }

    /// Bind an engine-owned local query adapter to a fixed service identity.
    /// External traffic reaches this path only after its carrier has passed the
    /// adapter's authentication gate; the service identity must also be present
    /// in durable RBAC policy and receives read scope only.
    pub fn authenticated_local_query(
        server: &ServerContext,
        request_id: u64,
    ) -> Result<Self, String> {
        let policy = server.request_policy()?;
        Ok(Self::from_verified_claims(
            RequestContextClaims {
                principal: "service:local-query".to_string(),
                tenant: policy.expected_tenant.clone(),
                audience: policy.expected_audience.clone(),
                agent_id: "service:local-query".to_string(),
                roles: vec!["local-query-adapter".to_string()],
                scopes: vec!["kg:read".to_string()],
                policy_version: policy.expected_policy_version.clone(),
                delegation: Vec::new(),
                node: None,
                priority: None,
                delegation_id: None,
            },
            format!("local-query:{request_id}"),
        ))
    }

    /// Bind a fixed engine-owned service identity for an auxiliary HTTP surface
    /// whose OWN protocol-native guard authenticates the caller but cannot
    /// distinguish one caller from another (a single configured SigV4 credential
    /// pair, a shared bearer secret, or a JWT proving only platform membership).
    /// Mirrors [`Self::authenticated_local_query`]'s fixed-identity shape; callers
    /// pass ONLY after their own gate has already succeeded — this never
    /// authenticates anything itself.
    pub fn authenticated_fixed_service_actor(
        server: &ServerContext,
        service: &str,
        scopes: &[&str],
    ) -> Result<Self, String> {
        let policy = server.request_policy()?;
        let principal = format!("service:{service}");
        Ok(Self::from_verified_claims(
            RequestContextClaims {
                principal: principal.clone(),
                tenant: policy.expected_tenant.clone(),
                audience: policy.expected_audience.clone(),
                agent_id: principal,
                roles: vec![format!("{service}-adapter")],
                scopes: scopes.iter().map(|s| s.to_string()).collect(),
                policy_version: policy.expected_policy_version.clone(),
                delegation: Vec::new(),
                node: None,
                priority: None,
                delegation_id: None,
            },
            format!("{service}-session"),
        ))
    }

    /// Bind an Iceberg-REST OAuth2 bearer's own verified subject + tenant
    /// claim to the engine-owned request context (BUG-222,
    /// `medulla_server::lake::rest`).
    ///
    /// Unlike [`Self::authenticated_fixed_service_actor`] (used by S3 SigV4
    /// and the KV-cache/`/sparql` bearer-JWT legs — protocols whose own
    /// credential carries no distinguishable per-caller tenant, so those mint
    /// ONE fixed service identity for every caller), a Keycloak-issued
    /// Iceberg bearer's verified `tenant`/`tenant_id`/`org`/`org_id`/`tid`
    /// claim (projected by `oidc::JwtValidator::validate_claims`) is itself
    /// compared against this deployment's own configured tenant
    /// (`MEDULLA_TENANT`) and REJECTED on any mismatch — a
    /// validly-signed bearer minted for a different tenant must never open a
    /// `CarrierAuthority` against this deployment's catalog. Namespace/table-
    /// level per-tenant projection of the catalog itself is a separate,
    /// later concern (GOC-75-W04); this is the identity-binding boundary,
    /// mirroring [`bind_verified_identity`]'s SAME tenant-claim requirement
    /// for the primary `eg2.` protocol.
    ///
    /// **Minted scopes are derived from the bearer's own verified `scope`/`scp`
    /// claim (NE-048, P0), never hardcoded.** Before this fix every
    /// tenant-matching Iceberg bearer was unconditionally minted BOTH
    /// `kg:read` AND `kg:write` regardless of what the token actually
    /// granted — a `kg:read`-only bearer silently received write authority.
    /// [`iceberg_bearer_scopes`] projects `verified.scopes` (already parsed
    /// by `oidc::JwtValidator::validate_claims` from the standard
    /// space-delimited `scope`/`scp` OAuth2 claim into a `HashSet<String>` —
    /// reused as-is, not re-parsed here) into the narrower Iceberg-REST
    /// vocabulary and fails closed on anything it does not recognize: an
    /// absent/empty claim, or a claim containing a scope this deployment does
    /// not project for this surface, both deny the bearer outright rather
    /// than falling back to the old always-both-scopes default or silently
    /// dropping the unrecognized token and granting whatever remainder is
    /// left. `medulla_server::lake::rest::handle` maps each REST operation to the
    /// minimum of these two scopes it actually needs (reads ⇒ `kg:read`,
    /// mutations ⇒ `kg:write`) via `CarrierAuthority::can_read`/`can_write`.
    ///
    /// `verified` has already passed RSA/JWKS signature + issuer + audience +
    /// expiry verification in the caller
    /// (`oidc::JwtValidator::validate_claims`) — this function only projects
    /// an already-verified claim set, exactly like
    /// [`Self::authenticated_fixed_service_actor`] never re-authenticates.
    #[cfg(feature = "oidc")]
    pub fn authenticated_iceberg_bearer(
        server: &ServerContext,
        verified: &crate::oidc::VerifiedTokenClaims,
    ) -> Result<Self, String> {
        let policy = server.request_policy()?;
        let subject = verified.subject.trim();
        if subject.is_empty() {
            return Err("verified Iceberg-REST bearer is missing a subject".to_string());
        }
        // A tenant claim is required, not merely compared-if-present: an
        // absent tenant claim is proof of nothing (same reasoning as
        // `bind_verified_identity`'s identical requirement below).
        let tenant = verified
            .tenant
            .as_deref()
            .ok_or_else(|| "verified Iceberg-REST bearer is missing a tenant claim".to_string())?;
        if tenant != policy.expected_tenant {
            return Err(
                "verified Iceberg-REST bearer tenant does not match this deployment's \
                 configured tenant"
                    .to_string(),
            );
        }
        let scopes = iceberg_bearer_scopes(&verified.scopes).map_err(|detail| {
            // Logged with detail for operator diagnosis; the caller
            // (`mint_iceberg_carrier`) discards the `Err` and every denial
            // path collapses to the SAME generic 403 `resolve_carrier`
            // already returns for a missing/cross-tenant bearer, so nothing
            // here tells an unauthorized caller WHICH check failed.
            tracing::warn!(subject, "Iceberg-REST bearer denied: {detail}");
            "verified Iceberg-REST bearer does not carry an authorized scope claim".to_string()
        })?;
        let principal = format!("iceberg:{subject}");
        Ok(Self::from_verified_claims(
            RequestContextClaims {
                principal: principal.clone(),
                tenant: policy.expected_tenant.clone(),
                audience: policy.expected_audience.clone(),
                agent_id: principal,
                roles: vec!["iceberg-rest-client".to_string()],
                scopes,
                policy_version: policy.expected_policy_version.clone(),
                delegation: Vec::new(),
                node: None,
                priority: None,
                delegation_id: None,
            },
            format!("iceberg-rest-session:{subject}"),
        ))
    }

    /// Build the engine-owned authority for a native SQL connection after that
    /// protocol has completed its mandatory cryptographic password proof.
    ///
    /// Native SQL protocols do not carry an `eg2.` envelope per statement.  Their
    /// loopback adapters therefore act as authenticated proxies: after SCRAM/HMAC
    /// verification they bind the authenticated ACL actor to the deployment's
    /// configured tenant/audience/policy.  The principal stored downstream is a
    /// secret-keyed opaque reference, never the login name. `scopes` are the login's: the wire
    /// login record's (`kg:read` and `kg:write` unless its grant names others), or the default
    /// pair for an engine agent login.
    pub fn authenticated_sql_wire_actor(
        server: &ServerContext,
        secret: &str,
        protocol: &str,
        agent_id: &str,
        scopes: &[String],
    ) -> Result<Self, String> {
        let protocol = match protocol {
            "pgwire" | "mysql-wire" | "mssql-wire" => protocol,
            _ => return Err("native SQL authority protocol is invalid".to_string()),
        };
        let agent_id = agent_id.trim();
        if secret.is_empty() || agent_id.is_empty() {
            return Err("native SQL authority requires a verified identity".to_string());
        }
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
            .map_err(|_| "native SQL authority key is invalid".to_string())?;
        mac.update(b"native-sql-authority\0");
        mac.update(protocol.as_bytes());
        mac.update(&[0]);
        mac.update(agent_id.as_bytes());
        let principal = format!(
            "sql-wire:actor:hmac-sha256:{}",
            hex::encode(mac.finalize().into_bytes())
        );
        let idempotency_key = format!("native-sql-session:{protocol}:{principal}");
        let policy = server.request_policy()?;
        Ok(Self::from_verified_claims(
            RequestContextClaims {
                principal,
                tenant: policy.expected_tenant.clone(),
                audience: policy.expected_audience.clone(),
                agent_id: agent_id.to_string(),
                roles: vec!["native-sql-client".to_string()],
                scopes: scopes.to_vec(),
                policy_version: policy.expected_policy_version.clone(),
                delegation: Vec::new(),
                node: None,
                priority: None,
                delegation_id: None,
            },
            idempotency_key,
        ))
    }
}

/// The scopes of a test member that is no administrator of its engine. The global scope covers
/// what a member may do; what only an administrator may do otherwise is named action by action
/// (MEDULLA-IDENTITY-R945).
#[cfg(any(test, feature = "test-support"))]
pub const TEST_MEMBER_SCOPES: &[&str] = &[
    "*",
    "channel:admin",
    "federation:admin",
    "graph:admin",
    "retention:run",
    "stewardship:write",
    "txn:control",
    "udf:admin",
];

/// The signed request-context claims the server test harnesses issue for `agent` in the
/// deployment's one tenant ([`TEST_MEMBER_SCOPES`]): the native, sqlite and wire front-end
/// tests all sign with exactly these.
#[cfg(any(test, feature = "test-support"))]
pub fn signed_test_claims(agent: &str) -> RequestContextClaims {
    RequestContextClaims {
        principal: agent.to_string(),
        tenant: "tenant-shared".to_string(),
        audience: "medulla-test".to_string(),
        agent_id: agent.to_string(),
        roles: vec!["test".to_string()],
        scopes: TEST_MEMBER_SCOPES.iter().map(|s| s.to_string()).collect(),
        policy_version: "policy-test".to_string(),
        delegation: Vec::new(),
        node: None,
        priority: None,
        delegation_id: None,
    }
}

#[cfg(test)]
mod catalog_partition_tests {
    use super::VerifiedRequestContext;

    #[test]
    fn tenant_local_partition_binds_verified_tenant_and_child() {
        let first = VerifiedRequestContext::verified_for_test_in_tenant("a", "tenant-a");
        let same_tenant = VerifiedRequestContext::verified_for_test_in_tenant("b", "tenant-a");
        let other_tenant = VerifiedRequestContext::verified_for_test_in_tenant("a", "tenant-b");
        let digest = first
            .tenant_local_catalog_partition_digest("source-mcp")
            .unwrap();
        assert_eq!(
            digest,
            same_tenant
                .tenant_local_catalog_partition_digest("source-mcp")
                .unwrap()
        );
        assert_ne!(
            digest,
            other_tenant
                .tenant_local_catalog_partition_digest("source-mcp")
                .unwrap()
        );
        assert_ne!(
            digest,
            first
                .tenant_local_catalog_partition_digest("source-mcp-other")
                .unwrap()
        );
        assert!(first
            .tenant_local_catalog_partition_digest("invalid/name")
            .is_err());
    }
}

#[cfg(all(test, feature = "jobs"))]
mod job_context_tests {
    use super::VerifiedRequestContext;
    use medulla_jobs::JobAuthority;

    // spec: MEDULLA-IDENTITY-R761.1
    #[test]
    fn a_job_context_is_the_originators_with_the_runner_recorded() {
        let authority = JobAuthority {
            originator: "agent:alice".to_string(),
            tenant: "tenant:a".to_string(),
            scopes: vec!["kg:read".to_string(), "work:submit".to_string()],
            delegation: vec![],
            run: None,
        };
        let context = VerifiedRequestContext::acting_for_job(&authority, "engine:job-runner");
        // The principal, the effective agent and the tenant are the originator's.
        assert_eq!(context.principal(), "agent:alice");
        assert_eq!(context.agent_id(), "agent:alice");
        assert_eq!(context.tenant(), "tenant:a");
        // The scopes are exactly the record's scope set: the method gate admits what the
        // record names and nothing else.
        assert!(context.allows_action("kg:read"));
        assert!(context.allows_action("work:submit"));
        assert!(!context.allows_action("kg:write"));
        assert!(!context.allows_action("kg:admin"));
        // The delegation chain is the runner, then the originator.
        assert_eq!(
            context.claims().delegation,
            vec!["engine:job-runner".to_string(), "agent:alice".to_string()]
        );
        // The runner is kept as the acting host, the way a delegation keeps its signer.
        let host = context.acting_host().expect("the runner is recorded");
        assert_eq!(host.principal, "engine:job-runner");
        assert_eq!(host.agent_id, "engine:job-runner");
        // Each mint is a fresh operation to the replay ledger: a distinct idempotency key
        // and nonce per dispatch, so a retried claim never replays the first.
        let again = VerifiedRequestContext::acting_for_job(&authority, "engine:job-runner");
        assert_ne!(context.idempotency_key(), again.idempotency_key());
        assert_ne!(context.attempt_nonce(), again.attempt_nonce());
    }
}

/// Recognized Iceberg-REST bearer scope vocabulary (NE-048). Deliberately
/// narrower than the primitive capability-ledger scopes
/// [`VerifiedRequestContext::allows_action`] understands: an Iceberg-REST
/// bearer is minted from a THIRD-PARTY-issued OAuth2 token whose issuer this
/// deployment does not control, so this projection only ever honors the two
/// coarse aggregate scopes the served API already treats as stable
/// (mirroring [`VerifiedRequestContext::allows_method`]'s own
/// `kg:read`/`kg:write` interpretation) — never `kg:admin` or `*`, which stay
/// reserved for this deployment's OWN internally-minted identities (broker,
/// native-SQL, replicated-mutation). Granting admin-level authority to an
/// externally-issued Iceberg bearer would be a NEW privilege this surface
/// never had before NE-048, not a fix to the one it lost — out of scope here.
///
/// `claimed` is the bearer's own verified `scope`/`scp` claim, already parsed
/// into discrete tokens by `oidc::JwtValidator::validate_claims` (handling
/// both the space-delimited-string `scope` and `scp` shapes — see that
/// function). Fails closed rather than defaulting or partially granting:
///
/// * an empty claim (missing entirely, or present but empty) denies —
///   a bearer's own issuer choosing to grant it nothing is not this
///   deployment's cue to grant it `kg:read`+`kg:write` anyway;
/// * a claim containing ANY token outside `{kg:read, kg:write}` denies the
///   WHOLE bearer rather than silently dropping the unrecognized token and
///   granting whatever recognized remainder is left — an issuer minting a
///   scope this deployment does not understand needs a hard failure it can
///   act on, not an ambiguous partial grant (the "ambiguous mapping — deny"
///   posture).
#[cfg(feature = "oidc")]
pub fn iceberg_bearer_scopes(claimed: &HashSet<String>) -> Result<Vec<String>, String> {
    const RECOGNIZED: [&str; 2] = ["kg:read", "kg:write"];
    if claimed.is_empty() {
        return Err("scope claim is missing or empty".to_string());
    }
    if claimed
        .iter()
        .any(|scope| !RECOGNIZED.contains(&scope.as_str()))
    {
        return Err("scope claim contains an unrecognized scope".to_string());
    }
    Ok(RECOGNIZED
        .iter()
        .filter(|scope| claimed.contains(**scope))
        .map(|scope| scope.to_string())
        .collect())
}

/// The scope an identity provider gives to administrators. It is one half of the right
/// (MEDULLA-IDENTITY-R945); the other half is the capability the engine holds.
pub const ADMIN_SCOPE: &str = "kg:admin";

/// Whether `action` needs its own scope or the administrator right: `kg:read` and `kg:write` do
/// not cover it.
fn administers(action: &str) -> bool {
    matches!(
        medulla_capabilities::scopes::covered_by(action),
        Coverage::Nothing | Coverage::Admin
    )
}

/// Deployment policy used to turn signed v2 claims into a trusted context.
/// The explicit constructor is intentionally test/adapter friendly; production
/// builds resolve the same fields from environment configuration.
#[derive(Debug, Clone)]
pub struct RequestContextPolicy {
    pub expected_audience: String,
    pub expected_tenant: String,
    pub expected_policy_version: String,
}

impl RequestContextPolicy {
    /// Resolve the policy from configuration; `lookup` reads one variable.
    pub fn from_lookup(lookup: &dyn Fn(&str) -> Option<String>) -> Result<Self, String> {
        let configured = |name: &str| {
            lookup(name)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("secure request context requires {name}"))
        };
        let expected_tenant = configured("MEDULLA_TENANT")?;
        // MEDULLA-IDENTITY-R777: such a tenant would bear a name the engine keeps for itself.
        if medulla_types::tenant_identity::is_reserved(&expected_tenant)
            || medulla_types::tenant_identity::is_internal_form(&expected_tenant)
        {
            return Err(format!(
                "secure request context refuses MEDULLA_TENANT={expected_tenant}: the engine \
                 keeps this name for itself; choose another tenant name"
            ));
        }
        Ok(RequestContextPolicy {
            expected_audience: configured("MEDULLA_AUDIENCE")?,
            expected_tenant,
            expected_policy_version: configured("MEDULLA_POLICY_VERSION")?,
        })
    }

    /// The fixed policy every test context runs under.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture() -> Self {
        RequestContextPolicy {
            expected_audience: "medulla-test".to_string(),
            expected_tenant: "tenant-shared".to_string(),
            expected_policy_version: "policy-test".to_string(),
        }
    }
}

#[cfg(test)]
mod request_policy_tests {
    use super::RequestContextPolicy;

    // spec: MEDULLA-IDENTITY-R777
    #[test]
    fn the_configured_tenant_is_no_name_of_the_engine() {
        let configured = |tenant: &str| {
            let tenant = tenant.to_string();
            RequestContextPolicy::from_lookup(&move |name| {
                Some(match name {
                    "MEDULLA_TENANT" => tenant.clone(),
                    other => other.to_lowercase(),
                })
            })
        };
        assert_eq!(configured("acme").unwrap().expected_tenant, "acme");
        let internal = medulla_types::tenant_identity::tenant_scope_of("acme");
        for refused in ["__shard__", "__shard_control__", "__engine__", &internal] {
            let refusal = configured(refused).unwrap_err();
            assert!(refusal.contains("MEDULLA_TENANT"), "{refusal}");
        }
    }
}

#[cfg(test)]
mod explicit_scope_tests {
    use super::VerifiedRequestContext;

    // spec: MEDULLA-INGEST-WORKER-R913.3
    #[test]
    fn the_aggregate_scopes_do_not_cover_source_read() {
        let aggregate = VerifiedRequestContext::verified_for_test_with_scopes(
            "a",
            "tenant-a",
            &["kg:read", "kg:write"],
        );
        assert!(!aggregate.allows_method("source:read", false));
        assert!(!aggregate.allows_method("source:read", true));
        // Another read action is still covered by kg:read.
        assert!(aggregate.allows_method("graph:read", false));
        let own = VerifiedRequestContext::verified_for_test_with_scopes(
            "a",
            "tenant-a",
            &["kg:read", "source:read"],
        );
        assert!(own.allows_method("source:read", false));
        let admin =
            VerifiedRequestContext::verified_for_test_with_scopes("a", "tenant-a", &["kg:admin"]);
        assert!(admin.allows_method("source:read", false));
    }
}

#[cfg(test)]
mod administrator_tests {
    use super::*;
    use crate::carrier::CarrierAuthority;

    fn person(scopes: &[&str], capability: bool) -> VerifiedRequestContext {
        let claims = RequestContextClaims {
            principal: "person".to_string(),
            tenant: "tenant-a".to_string(),
            agent_id: "person".to_string(),
            scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
            ..RequestContextClaims::default()
        };
        VerifiedRequestContext::from_verified_claims(claims, "key".to_string()).judged(|agent| {
            assert_eq!(agent, "person");
            capability
        })
    }

    // spec: MEDULLA-IDENTITY-R945
    #[test]
    fn an_administrator_has_the_scope_and_the_capability() {
        const ADMINISTER: [&str; 7] = [
            "kg:admin",
            "graph:admin",
            "service:control",
            "security:admin",
            "admin:backup",
            "observe:read",
            "source:read",
        ];
        for scopes in [&["*"][..], &["kg:admin"], &["kg:read", "kg:admin"]] {
            let (without, with) = (person(scopes, false), person(scopes, true));
            assert!(!without.is_administrator() && with.is_administrator());
            for action in ADMINISTER {
                assert!(!without.allows_method(action, true), "{scopes:?} {action}");
                assert!(with.allows_method(action, true), "{scopes:?} {action}");
                let refusal = without.scope_refusal(action);
                assert!(refusal.contains("ADMIN_RIGHT_MISSING"), "{refusal}");
                assert!(refusal.contains("no administrator capability"), "{refusal}");
            }
            // An administrator who lacks a right that no aggregate scope holds is told that.
            let refusal = with.scope_refusal("identity:delegate");
            assert!(refusal.contains("lacks required scope"), "{refusal}");
            // The rest of the scope stays: the rights to each graph decide there.
            assert!(without.allows_method("node:write", true));
            let carrier = CarrierAuthority::from_verified(&without).unwrap();
            assert!(!carrier.is_admin() && carrier.can_read() && carrier.can_write());
            let refusal = carrier
                .require_admin("blob garbage collection")
                .unwrap_err();
            assert!(refusal.contains("ADMIN_RIGHT_MISSING"), "{refusal}");
            let admin = CarrierAuthority::from_verified(&with).unwrap();
            assert!(admin.require_admin("blob garbage collection").is_ok());
            assert_ne!(admin.visibility_key(), carrier.visibility_key());
            assert_ne!(admin.authority_digest(), carrier.authority_digest());
        }
        // A context repeats the names of its token, and a repeated name is no right.
        let named = person(&["kg:admin", "work:submit"], false);
        assert!(named.passes_on("kg:admin") && named.passes_on("work:submit"));
        assert!(!named.allows_action("kg:admin") && !named.is_administrator());
        for unnamed in [&["*"][..], &["kg:write", "work:submit"]] {
            assert!(!person(unnamed, false).passes_on("kg:admin"), "{unnamed:?}");
        }
        assert!(!named.passes_on("graph:admin"));

        let capable = person(&["kg:read", "kg:write"], true);
        assert!(!capable.is_administrator() && !capable.allows_method("graph:admin", true));
        let refusal = capable.require_administrator("a backup").unwrap_err();
        assert!(refusal.contains("no administrator scope"), "{refusal}");
        // An action a token names itself needs no administrator.
        assert!(person(&["service:control"], false).allows_method("service:control", true));
        assert!(!person(&["kg:*"], false).allows_action(ADMIN_SCOPE));
    }

    // spec: MEDULLA-IDENTITY-R945
    #[test]
    fn nobody_is_an_administrator_before_it_is_judged() {
        let claims = RequestContextClaims {
            scopes: vec!["*".to_string()],
            ..RequestContextClaims::default()
        };
        let context = VerifiedRequestContext::from_verified_claims(claims, "key".to_string());
        assert!(!context.is_administrator());
        // The owner of an engine without sign-in keeps every function.
        let owner = VerifiedRequestContext::anonymous_local(None);
        assert!(owner.is_administrator() && owner.judged(|_| false).is_administrator());
        // A principal a sandbox names is a person like every other.
        let guest = VerifiedRequestContext::sandbox_tenant(
            "sandbox:p",
            "sandbox:t",
            vec!["*".to_string()],
            "key".to_string(),
        );
        assert!(!guest.judged(|_| false).is_administrator());
    }

    /// The lines of `source` that are no test and no comment, each with its number.
    fn product_lines(source: &str) -> Vec<(usize, &str)> {
        let mut lines = Vec::new();
        let mut until: Option<String> = None;
        for (number, line) in source.lines().enumerate() {
            let code = line.trim_start();
            if let Some(end) = &until {
                if line == end.as_str() || line == format!("{end};") {
                    until = None;
                }
                continue;
            }
            if code.starts_with("#[cfg(") && code.contains("test") && !code.contains("not(") {
                until = Some(format!("{}}}", &line[..line.len() - code.len()]));
            } else if !code.starts_with("//") {
                lines.push((number + 1, line));
            }
        }
        lines
    }

    fn sources(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            // Tests and what builds them ask for what they like.
            if name.contains("test") || name.contains("fixture") || name.contains("harness") {
                continue;
            }
            if path.is_dir() {
                sources(&path, found);
            } else if name.ends_with(".rs") {
                found.push(path);
            }
        }
    }

    /// The scope of an administrator is read in one place, [`VerifiedRequestContext::judged`]. A
    /// line elsewhere that names it, or that takes the scope of everything for an answer, fails.
    // spec: MEDULLA-IDENTITY-R945
    #[test]
    fn nobody_else_asks_a_scope_for_the_administrator() {
        // Where the scope is a word of a list and no question: the two files of the verdict, the
        // tables of methods and scopes, and the scopes a job or a session records and holds.
        const LISTS: [&str; 9] = [
            "medulla-server-api-knob-config/src/authority_context.rs",
            "medulla-server-api-knob-config/src/carrier.rs",
            "medulla-capabilities/src/domains/",
            "medulla-capabilities/src/scopes.rs",
            "medulla-identity-core-types-store/src/store/modes.rs",
            "medulla-jobs/src/model.rs",
            "medulla-h-jobs-executor-quality/src/jobs/job_authority.rs",
            // `*` stands beside `cdc:read`, which is no right of an administrator.
            "medulla-h-graph/src/graph_ops/graph_change_feed.rs",
            "medulla-server/src/identity_mode_offline.rs",
        ];
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let mut files = Vec::new();
        sources(crates, &mut files);
        assert!(files.len() > 1000, "the sources are found: {}", files.len());
        let mut wrong = Vec::new();
        for file in files {
            let name = file.strip_prefix(crates).unwrap().to_string_lossy();
            if LISTS.iter().any(|list| name.starts_with(list)) {
                continue;
            }
            let source = std::fs::read_to_string(&file).unwrap();
            let lines = product_lines(&source);
            for (at, (number, line)) in lines.iter().enumerate() {
                let near = &lines[at.saturating_sub(3)..lines.len().min(at + 3)];
                let of_scopes = near.iter().any(|(_, line)| line.contains("scope"));
                let asks = line.contains("\"kg:admin\"")
                    || line.contains("ADMIN_SCOPE)") && line.contains("allows_action(ADMIN")
                    || of_scopes && line.contains("\"*\"");
                if asks {
                    wrong.push(format!("{name}:{number}: {}", line.trim()));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "ask `is_administrator()` or `is_admin()`, the one verdict of the request: {wrong:#?}"
        );
    }
}
