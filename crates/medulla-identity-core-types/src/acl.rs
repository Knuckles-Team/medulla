//! Identity / ACL wire types. They live here (not in `medulla-core::isolation`)
//! because `protocol::Method::RegisterIdentity` carries an `AgentRole` over the
//! wire, and `protocol` is below `isolation` in the DAG. `medulla-core::isolation`
//! re-exports both so its `IsolationLayer` and all call sites are unchanged.

use serde::{Deserialize, Serialize};

use crate::identity::{validate_principal_id, IdentityRefusal};
use medulla_identity_core_types_relations::segment::ShareScope;
use medulla_types_contract::contract::Digest256;

/// Identity and policy claims carried by a verified request-context envelope.
///
/// This is the wire representation only.  Callers must not treat a deserialized
/// value as trusted until the server has verified the envelope MAC, deployment
/// audience/tenant/policy version, request binding, and delegation chain.  The
/// server exposes a separate, non-constructible `VerifiedRequestContext` wrapper
/// after those checks succeed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RequestContextClaims {
    /// Authenticated subject that originated the request.
    pub principal: String,
    /// Tenant security boundary selected by the deployment.
    pub tenant: String,
    /// Intended service audience.
    pub audience: String,
    /// Effective agent identity used for ACL/RBAC decisions.
    pub agent_id: String,
    /// Identity-provider roles asserted for policy evaluation/audit.
    pub roles: Vec<String>,
    /// Fine-grained capabilities asserted for policy evaluation/audit.
    pub scopes: Vec<String>,
    /// Exact policy bundle/version under which the context was issued.
    pub policy_version: String,
    /// Ordered delegation path from `principal` to `agent_id` (inclusive).
    /// Empty means no delegation and therefore requires principal == agent_id.
    pub delegation: Vec<String>,
    /// Target node id this envelope was minted for (ADR-3 / W1.9 node-bound
    /// envelopes — ``reports/wave1/ADR-scale-trio.md``). `None` for a client
    /// that predates node binding, or one that has not yet learned a target
    /// node id; a single-node deployment never needs to set this. When
    /// `Some(id)`, the server exact-matches it against the receiving node's
    /// own identity before dispatch (`medulla_server::auth::validate_context_claims`)
    /// — a mismatch means the envelope was captured and replayed against a
    /// different cluster member. `#[serde(default)]` so an envelope minted by
    /// a client that has never heard of this claim deserializes exactly as
    /// before (absent, not a hard error).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Advisory QoS admission-priority class this request declares (W2.4 —
    /// engine-native QoS lanes). One of the agent-utilities `PriorityClass`
    /// wire values `"interactive"` / `"orchestration"` / `"hydration"` /
    /// `"background_ingestion"`; any other or absent value is treated as the
    /// orchestration default (high, never starved — matching au's
    /// untagged-context semantics). Mapped to a [`crate`]-independent admission
    /// class by the server's QoS scheduler (`medulla_server::qos::QosClass`).
    ///
    /// It is **MAC-covered** (appended to `build_envelope_v2_bytes` as a
    /// distinct tag-`2` optional trailer, after the tag-`1` node trailer) so a
    /// noisy principal cannot forge a higher class to defeat the admission
    /// ordering — the priority is bound to the signed envelope exactly like
    /// every other claim. `#[serde(default)]` + presence-gated encoding keep an
    /// envelope minted by a client that predates this claim byte-for-byte
    /// identical to before (absent, not a hard error) — fully additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    /// The agent-run delegation this request acts under (MEDULLA-IDENTITY-R744): the id of a
    /// `DelegationKind::AgentRun` record of the tenant. When present the engine verifies the
    /// delegation at the dispatch chokepoint and runs the request as the delegation's principal,
    /// bounded to the delegation's operations, with the signing host recorded as the actor on
    /// behalf of that principal. It is **MAC-covered** (a distinct tag-`3` optional trailer of
    /// `build_envelope_v2_bytes`, after the node and priority trailers), so a captured envelope
    /// cannot gain or drop a delegation. Absent encodes byte-for-byte as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation_id: Option<String>,
}

/// Role of an agent in the system hierarchy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AgentRole {
    /// System-level (can do anything).
    System,
    /// Manager agent with subordinates.
    Manager { subordinates: Vec<String> },
    /// Regular agent.
    Agent,
}

/// Agent identity for ACL checks.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentIdentity {
    pub agent_id: String,
    pub role: AgentRole,
    /// Teams this agent belongs to.
    pub teams: Vec<String>,
    /// RBAC role names this agent holds (CONCEPT:MEDULLA-KG.compute.feature). Expanded transitively
    /// through the role hierarchy by the policy evaluator. The field is mandatory in
    /// every current wire and durable identity image; an omitted authorization claim
    /// is rejected during deserialization instead of being synthesized as no roles.
    pub roles: Vec<String>,
}

/// The access `CheckAccess` asks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AccessCheck {
    Read,
    Write,
}

/// `CheckAccess`'s answer: would `agent_id`'s request of `access` on `graph`
/// be admitted right now, by the same isolation/RBAC decision EG applies to
/// that principal's own requests. An unregistered or revoked principal is
/// `allowed: false`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AccessDecision {
    pub agent_id: String,
    pub graph: String,
    pub access: AccessCheck,
    pub allowed: bool,
}

// ── RBAC role model (CONCEPT:MEDULLA-KG.compute.feature) ─────────────────────────────────────────
// Durable, serde-serializable role/grant records layered ON TOP of the per-agent
// RLS/ACL. They persist exactly like `AgentIdentity` (in-memory in the
// `IsolationLayer`, replayable/serializable), and the pure-Rust evaluator lives in
// `medulla-core::rbac` (behind the `security` feature). These TYPES are unconditional so
// the wire `Method::RbacAdmin` can carry them below the `isolation` layer in the DAG.

/// An action a grant permits or denies over a resource (CONCEPT:MEDULLA-KG.compute.feature).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum RbacAction {
    Read,
    Write,
    Admin,
}

/// Whether a [`Grant`] permits or forbids the action (CONCEPT:MEDULLA-KG.compute.feature).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum GrantEffect {
    Allow,
    Deny,
}

/// What a [`Grant`] applies to (CONCEPT:MEDULLA-KG.compute.feature). Ordered by [`specificity`] so the
/// evaluator can implement "most-specific-resource wins": a named graph beats a
/// label, which beats a glob pattern, which beats "all".
///
/// [`specificity`]: ResourceSelector::specificity
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ResourceSelector {
    /// Every resource (least specific).
    All,
    /// A glob over the graph name — a single optional leading and/or trailing `*`
    /// wildcard (e.g. `agent:*`, `*:private`, `*log*`).
    Pattern(String),
    /// A node label.
    Label(String),
    /// One named graph (most specific).
    Graph(String),
}

impl ResourceSelector {
    /// Higher = more specific. Used to break ties in the evaluator.
    pub fn specificity(&self) -> u8 {
        match self {
            ResourceSelector::All => 0,
            ResourceSelector::Pattern(_) => 1,
            ResourceSelector::Label(_) => 2,
            ResourceSelector::Graph(_) => 3,
        }
    }

    /// Does this selector apply to `ctx`?
    pub fn matches(&self, ctx: &ResourceContext) -> bool {
        match self {
            ResourceSelector::All => true,
            ResourceSelector::Graph(g) => *g == ctx.graph,
            ResourceSelector::Label(l) => ctx.label.as_deref() == Some(l.as_str()),
            ResourceSelector::Pattern(p) => glob_match(p, &ctx.graph),
        }
    }
}

/// A minimal single-`*` glob (leading and/or trailing wildcard) over `text`. A
/// pattern with no `*` is an exact match; `*` alone matches everything.
fn glob_match(pattern: &str, text: &str) -> bool {
    match (pattern.strip_prefix('*'), pattern.strip_suffix('*')) {
        // `*mid*` — contains.
        (Some(rest), Some(_)) => {
            let inner = rest.strip_suffix('*').unwrap_or(rest);
            inner.is_empty() || text.contains(inner)
        }
        // `*suffix` — ends-with.
        (Some(suffix), None) => text.ends_with(suffix),
        // `prefix*` — starts-with.
        (None, Some(prefix)) => text.starts_with(prefix),
        // no wildcard — exact.
        (None, None) => pattern == text,
    }
}

/// The concrete resource an access decision is about (CONCEPT:MEDULLA-KG.compute.feature). The
/// `IsolationLayer` builds this from the requested graph (and, where available, a
/// node label) before consulting the RBAC evaluator.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResourceContext {
    pub graph: String,
    pub label: Option<String>,
}

impl ResourceContext {
    /// Convenience for the common graph-only context.
    pub fn graph(graph: impl Into<String>) -> Self {
        ResourceContext {
            graph: graph.into(),
            label: None,
        }
    }
}

/// A durable RBAC role with an optional set of parent roles forming a hierarchy
/// (CONCEPT:MEDULLA-KG.compute.feature). A role transitively inherits every grant of its parents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct Role {
    pub name: String,
    #[serde(default)]
    pub parents: Vec<String>,
}

impl Role {
    pub fn new(name: impl Into<String>) -> Self {
        Role {
            name: name.into(),
            parents: Vec::new(),
        }
    }

    pub fn with_parents(name: impl Into<String>, parents: Vec<String>) -> Self {
        Role {
            name: name.into(),
            parents,
        }
    }
}

/// A grant binding a role to an (`resource`, `action`, `effect`) triple
/// (CONCEPT:MEDULLA-KG.compute.feature).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct Grant {
    pub role: String,
    pub resource: ResourceSelector,
    pub action: RbacAction,
    pub effect: GrantEffect,
}

/// A single administrative mutation of the RBAC policy (CONCEPT:MEDULLA-KG.compute.feature), carried by
/// `Method::RbacAdmin`. Unconditional so it sits below the `isolation` layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum RbacAdminOp {
    AddRole(Role),
    RemoveRole(String),
    AddGrant(Grant),
    RemoveGrant(Grant),
    /// Record a resource grant: a principal or role may call one operation of one
    /// protocol resource until the grant expires (MEDULLA-IDENTITY-R704.1).
    GrantResource(ResourceGrant),
    /// Remove a resource grant by its id; an unknown id changes nothing.
    RevokeResource {
        /// The `rgrant:` id of the grant to remove.
        grant_id: String,
    },
    /// Share one node: set its scope and grantees, or promote it to the commons
    /// (MEDULLA-IDENTITY-R023.13.3). Served by the share transition, never by the
    /// RBAC image.
    ShareGrant(ShareGrant),
    /// Withdraw every share of one node (MEDULLA-IDENTITY-R023.13.3).
    ShareRevoke(ShareRevoke),
    /// Apply a graph ownership plan: replace each planned principal's complete role set in one
    /// transaction and store the rollback record (MEDULLA-IDENTITY-R700.3).
    ApplyOwnership(ApplyOwnership),
    /// Restore the prior role sets recorded by an applied plan (MEDULLA-IDENTITY-R700.3).
    RollbackOwnership(RollbackOwnership),
    /// Read-only: list the current roles + grants.
    List,
}

/// Longest `resource_ref` or `operation` of a resource grant, in bytes.
pub const MAX_RESOURCE_GRANT_FIELD_BYTES: usize = 256;
/// Most entries in the `scope_ceiling` of a resource grant.
pub const MAX_RESOURCE_GRANT_SCOPES: usize = 64;

/// Who a resource grant is for (MEDULLA-IDENTITY-R704.1).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ResourceGrantSubject {
    /// One principal.
    Principal(String),
    /// Every holder of one role.
    Role(String),
}

impl ResourceGrantSubject {
    fn kind_bytes(&self) -> &'static [u8] {
        match self {
            Self::Principal(_) => b"principal",
            Self::Role(_) => b"role",
        }
    }

    fn id(&self) -> &str {
        match self {
            Self::Principal(id) | Self::Role(id) => id,
        }
    }
}

/// The protocol a granted resource speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ResourceProtocol {
    /// A tool of a Model Context Protocol server.
    Mcp,
    /// A skill of an agent-to-agent peer.
    A2a,
    /// A knowledge set of the engine, read by `Discover` and `ContextCompile`
    /// (MEDULLA-FEDERATED-QUERY-R704.4).
    Knowledge,
    /// A host reached over a secure shell session (MEDULLA-IDENTITY-R704.3).
    Ssh,
    /// A database reached over its wire protocol (MEDULLA-IDENTITY-R704.4).
    Database,
    /// A web application or HTTP service (MEDULLA-IDENTITY-R704.5).
    Web,
    /// A remote desktop session (MEDULLA-IDENTITY-R704.6).
    Rdp,
}

impl ResourceProtocol {
    fn as_bytes(self) -> &'static [u8] {
        match self {
            Self::Mcp => b"mcp",
            Self::A2a => b"a2a",
            Self::Knowledge => b"knowledge",
            Self::Ssh => b"ssh",
            Self::Database => b"database",
            Self::Web => b"web",
            Self::Rdp => b"rdp",
        }
    }
}

/// One resource grant: the subject may call `operation` of the protocol resource
/// `resource_ref`, within `scope_ceiling`, from `granted_at_ms` until `expires_at_ms`
/// (MEDULLA-IDENTITY-R704.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ResourceGrant {
    /// `rgrant:` and the framed digest of the subject, resource, protocol, operation and
    /// grant time.
    pub grant_id: String,
    /// Who may call the operation.
    pub subject: ResourceGrantSubject,
    /// The resource the operation belongs to.
    pub resource_ref: String,
    /// The protocol the resource speaks.
    pub protocol: ResourceProtocol,
    /// The operation the grant allows.
    pub operation: String,
    /// The scopes the call may carry at most, sorted and unique.
    pub scope_ceiling: Vec<String>,
    /// When the grant was made, in unix milliseconds.
    pub granted_at_ms: u64,
    /// When the grant ends, in unix milliseconds.
    pub expires_at_ms: u64,
}

/// The engine's answer to `Method::CheckResourceAccess` (MEDULLA-IDENTITY-R704.2).
///
/// The decision is a reply, not an error, so the caller sees why a call is refused. A caller
/// may cache an allow until `revocation_revision` moves or `expires_at_ms` passes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ResourceAccessDecision {
    /// Whether the call is allowed.
    pub allow: bool,
    /// The grant that allows it; `None` on a refusal.
    pub grant_id: Option<String>,
    /// The scopes the call may carry at most; empty on a refusal.
    pub scope_ceiling: Vec<String>,
    /// When the allowing grant ends, in unix milliseconds; `None` on a refusal.
    pub expires_at_ms: Option<u64>,
    /// The policy revision the decision was made at.
    pub revocation_revision: u64,
    /// Why the call is refused: `RESOURCE_UNKNOWN`, `RESOURCE_GRANT_MISSING` or
    /// `GRANT_EXPIRED`; `None` on an allow.
    pub reason_code: Option<String>,
}

/// A bounded, non-empty field without whitespace or control characters.
fn resource_grant_field(value: &str) -> Result<(), IdentityRefusal> {
    if value.is_empty()
        || value.len() > MAX_RESOURCE_GRANT_FIELD_BYTES
        || value.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(IdentityRefusal::InvalidRequest);
    }
    Ok(())
}

impl ResourceGrant {
    /// Build a grant, deriving its id. Refuses `InvalidRequest` for a subject id that is not a
    /// valid principal id, an empty, long or whitespace-bearing `resource_ref` or `operation`,
    /// a `scope_ceiling` of more than 64 entries or one that is not sorted and unique, or an
    /// expiry that is not after the grant time.
    pub fn new(
        subject: ResourceGrantSubject,
        resource_ref: String,
        protocol: ResourceProtocol,
        operation: String,
        scope_ceiling: Vec<String>,
        granted_at_ms: u64,
        expires_at_ms: u64,
    ) -> Result<Self, IdentityRefusal> {
        let grant_id =
            Self::derive_id(&subject, &resource_ref, protocol, &operation, granted_at_ms)?;
        let grant = Self {
            grant_id,
            subject,
            resource_ref,
            protocol,
            operation,
            scope_ceiling,
            granted_at_ms,
            expires_at_ms,
        };
        grant.validate()?;
        Ok(grant)
    }

    /// Check every field and that `grant_id` is the id the other fields derive. A grant that
    /// arrives over the wire is checked here before it is stored.
    pub fn validate(&self) -> Result<(), IdentityRefusal> {
        validate_principal_id(self.subject.id())?;
        resource_grant_field(&self.resource_ref)?;
        resource_grant_field(&self.operation)?;
        let sorted_unique = self.scope_ceiling.windows(2).all(|pair| pair[0] < pair[1]);
        if self.scope_ceiling.len() > MAX_RESOURCE_GRANT_SCOPES
            || !sorted_unique
            || self.expires_at_ms <= self.granted_at_ms
        {
            return Err(IdentityRefusal::InvalidRequest);
        }
        let derived = Self::derive_id(
            &self.subject,
            &self.resource_ref,
            self.protocol,
            &self.operation,
            self.granted_at_ms,
        )?;
        if derived != self.grant_id {
            return Err(IdentityRefusal::InvalidRequest);
        }
        Ok(())
    }

    fn derive_id(
        subject: &ResourceGrantSubject,
        resource_ref: &str,
        protocol: ResourceProtocol,
        operation: &str,
        granted_at_ms: u64,
    ) -> Result<String, IdentityRefusal> {
        let digest = Digest256::framed(
            b"eg/resource-grant/v1",
            &[
                subject.kind_bytes(),
                subject.id().as_bytes(),
                resource_ref.as_bytes(),
                protocol.as_bytes(),
                operation.as_bytes(),
                &granted_at_ms.to_be_bytes(),
            ],
        )
        .map_err(|_| IdentityRefusal::InvalidRequest)?;
        Ok(format!("rgrant:{}", digest.to_hex()))
    }
}

/// The writer that stands for every member of the tenant in a share without named grantees.
pub const EVERY_MEMBER: &str = "*";

/// The most grantees one `ShareGrant` names.
pub const MAX_SHARE_GRANTEES: usize = 64;

/// The unvalidated wire form of a [`ShareGrant`]; deserializing a `ShareGrant`
/// runs it through [`ShareGrant::checked`].
#[derive(Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ShareGrantWire {
    node_id: String,
    scope: ShareScope,
    #[serde(default)]
    commons: bool,
    grantees: Vec<String>,
    #[serde(default)]
    writers: Vec<String>,
}

/// Share one node: with nobody, with every member of the owner's tenant, or with the named
/// `grantees` only, who read it. The `writers` among them may change it, too; removing it and sharing
/// it on stay with the owner. An empty list on a node shared with names withdraws the last of them and
/// opens it to nobody.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields, try_from = "ShareGrantWire")]
pub struct ShareGrant {
    pub node_id: String,
    pub scope: ShareScope,
    #[serde(default)]
    pub commons: bool,
    pub grantees: Vec<String>,
    /// The grantees that may change the node, its links and its vector (MEDULLA-IDENTITY-R760.35).
    /// `*` alone, without grantees, is every member of the tenant (MEDULLA-IDENTITY-R760.45).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub writers: Vec<String>,
}

impl TryFrom<ShareGrantWire> for ShareGrant {
    type Error = IdentityRefusal;

    fn try_from(wire: ShareGrantWire) -> Result<Self, Self::Error> {
        Self::checked(wire.node_id, wire.scope, wire.commons, wire.grantees)?
            .with_writers(wire.writers)
    }
}

impl ShareGrant {
    /// A validated grant that is not a commons share.
    pub fn new(
        node_id: String,
        scope: ShareScope,
        grantees: Vec<String>,
    ) -> Result<Self, IdentityRefusal> {
        Self::checked(node_id, scope, false, grantees)
    }

    /// A validated commons share: tenant scope, no named grantees.
    pub fn commons(node_id: String) -> Result<Self, IdentityRefusal> {
        Self::checked(node_id, ShareScope::Tenant, true, Vec::new())
    }

    fn checked(
        node_id: String,
        scope: ShareScope,
        commons: bool,
        mut grantees: Vec<String>,
    ) -> Result<Self, IdentityRefusal> {
        validate_principal_id(&node_id)?;
        if grantees.len() > MAX_SHARE_GRANTEES {
            return Err(IdentityRefusal::InvalidRequest);
        }
        grantees
            .iter()
            .try_for_each(|grantee| validate_principal_id(grantee))?;
        if grantees.iter().any(|grantee| grantee == EVERY_MEMBER) {
            return Err(IdentityRefusal::InvalidRequest);
        }
        let open = grantees.is_empty();
        let allowed = match scope {
            ShareScope::Placement => false,
            ShareScope::Private => open && !commons,
            ShareScope::Tenant => !commons || open,
        };
        if !allowed {
            return Err(IdentityRefusal::InvalidRequest);
        }
        grantees.sort();
        grantees.dedup();
        Ok(Self {
            node_id,
            scope,
            commons,
            grantees,
            writers: Vec::new(),
        })
    }

    /// The same share, in which `writers` may change the node. Each of them is a grantee; a share
    /// with the whole tenant names [`EVERY_MEMBER`] or nobody.
    pub fn with_writers(mut self, mut writers: Vec<String>) -> Result<Self, IdentityRefusal> {
        let open = self.scope == ShareScope::Tenant && !self.commons && self.grantees.is_empty();
        let known = |writer: &String| {
            if open {
                writer == EVERY_MEMBER
            } else {
                self.grantees.contains(writer)
            }
        };
        if !writers.iter().all(known) {
            return Err(IdentityRefusal::InvalidRequest);
        }
        writers.sort();
        writers.dedup();
        self.writers = writers;
        Ok(self)
    }
}

/// Withdraw every share of one node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ShareRevoke {
    pub node_id: String,
}

impl ShareRevoke {
    pub fn new(node_id: String) -> Result<Self, IdentityRefusal> {
        validate_principal_id(&node_id)?;
        Ok(Self { node_id })
    }
}

/// Apply one graph's ownership plan (MEDULLA-IDENTITY-R700.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ApplyOwnership {
    pub graph: String,
    pub plan: Vec<crate::identity::GrantPlanEntry>,
    pub plan_digest: String,
    pub signals_digest: String,
}

/// Roll back one applied ownership plan (MEDULLA-IDENTITY-R700.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RollbackOwnership {
    pub graph: String,
    pub plan_digest: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-IDENTITY-R700.3
    #[test]
    fn ownership_ops_round_trip() {
        use crate::identity::{
            plan_digest, GrantPlanEntry, OwnershipDisposition, OWNERSHIP_SCHEMA_VERSION,
        };
        let plan = vec![GrantPlanEntry {
            schema_version: OWNERSHIP_SCHEMA_VERSION,
            principal: "usr:a".to_string(),
            disposition: OwnershipDisposition::Owner,
            full_role_set: std::collections::BTreeSet::from(["graph:g:owner".to_string()]),
        }];
        let digest = plan_digest(&plan);
        for op in [
            RbacAdminOp::ApplyOwnership(ApplyOwnership {
                graph: "g".to_string(),
                plan,
                plan_digest: digest.clone(),
                signals_digest: "0".repeat(64),
            }),
            RbacAdminOp::RollbackOwnership(RollbackOwnership {
                graph: "g".to_string(),
                plan_digest: digest,
            }),
        ] {
            let json = serde_json::to_string(&op).unwrap();
            assert_eq!(serde_json::from_str::<RbacAdminOp>(&json).unwrap(), op);
            let packed = rmp_serde::to_vec_named(&op).unwrap();
            assert_eq!(rmp_serde::from_slice::<RbacAdminOp>(&packed).unwrap(), op);
        }
    }

    #[test]
    fn share_ops_round_trip() {
        // spec: MEDULLA-IDENTITY-R023.13.1
        let grant = ShareGrant::new(
            "node-1".into(),
            ShareScope::Tenant,
            vec!["usr:b".into(), "usr:a".into(), "usr:b".into()],
        )
        .unwrap();
        assert_eq!(grant.grantees, vec!["usr:a", "usr:b"]);
        let revoke = ShareRevoke::new("node-1".into()).unwrap();
        let json = serde_json::to_string(&grant).unwrap();
        assert_eq!(serde_json::from_str::<ShareGrant>(&json).unwrap(), grant);
        let json = serde_json::to_string(&revoke).unwrap();
        assert_eq!(serde_json::from_str::<ShareRevoke>(&json).unwrap(), revoke);
        let packed = rmp_serde::to_vec_named(&grant).unwrap();
        assert_eq!(rmp_serde::from_slice::<ShareGrant>(&packed).unwrap(), grant);
        let packed = rmp_serde::to_vec_named(&revoke).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<ShareRevoke>(&packed).unwrap(),
            revoke
        );
        assert!(ShareGrant::commons("node-1".into()).unwrap().commons);
        let refused = |text: &str| serde_json::from_str::<ShareGrant>(text).is_err();
        assert!(refused(r#"{"node_id":"n","scope":"world","grantees":[]}"#));
        assert!(refused(
            r#"{"node_id":"n","scope":"private","grantees":["a"]}"#
        ));
        assert!(refused(
            r#"{"node_id":"n","scope":"tenant","commons":true,"grantees":["a"]}"#
        ));
        assert!(refused(
            r#"{"node_id":"n","scope":"private","commons":true,"grantees":[]}"#
        ));
        assert!(refused(
            r#"{"node_id":"n","scope":"placement","grantees":[]}"#
        ));
        assert!(refused(r#"{"node_id":"","scope":"tenant","grantees":[]}"#));
        assert!(refused(
            r#"{"node_id":"n","scope":"tenant","grantees":["a b"]}"#
        ));
        let many = vec!["usr:x".to_string(); 65]
            .into_iter()
            .enumerate()
            .map(|(i, g)| format!("{g}{i}"))
            .collect::<Vec<_>>();
        assert_eq!(
            ShareGrant::new("n".into(), ShareScope::Tenant, many),
            Err(IdentityRefusal::InvalidRequest)
        );
        assert!(ShareRevoke::new(String::new()).is_err());
    }

    #[test]
    fn selector_specificity_ordering() {
        assert!(
            ResourceSelector::Graph("g".into()).specificity()
                > ResourceSelector::Label("L".into()).specificity()
        );
        assert!(
            ResourceSelector::Label("L".into()).specificity()
                > ResourceSelector::Pattern("a*".into()).specificity()
        );
        assert!(
            ResourceSelector::Pattern("a*".into()).specificity()
                > ResourceSelector::All.specificity()
        );
    }

    #[test]
    fn selector_matches() {
        let ctx = ResourceContext {
            graph: "agent:worker1".into(),
            label: Some("Doc".into()),
        };
        assert!(ResourceSelector::All.matches(&ctx));
        assert!(ResourceSelector::Graph("agent:worker1".into()).matches(&ctx));
        assert!(!ResourceSelector::Graph("agent:other".into()).matches(&ctx));
        assert!(ResourceSelector::Label("Doc".into()).matches(&ctx));
        assert!(!ResourceSelector::Label("Other".into()).matches(&ctx));
        assert!(ResourceSelector::Pattern("agent:*".into()).matches(&ctx));
        assert!(ResourceSelector::Pattern("*worker1".into()).matches(&ctx));
        assert!(ResourceSelector::Pattern("*worker*".into()).matches(&ctx));
        assert!(!ResourceSelector::Pattern("team:*".into()).matches(&ctx));
    }

    #[test]
    fn agent_identity_requires_roles_on_deserialize() {
        let json = r#"{"agent_id":"a","role":"Agent","teams":[]}"#;
        assert!(serde_json::from_str::<AgentIdentity>(json).is_err());
    }

    #[test]
    fn request_context_requires_roles_on_deserialize() {
        let json = r#"{
            "principal":"principal:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "tenant":"tenant:sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "audience":"graph-os",
            "agent_id":"agent:sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "scopes":[],
            "policy_version":"current",
            "delegation":[]
        }"#;
        assert!(serde_json::from_str::<RequestContextClaims>(json).is_err());
    }

    #[test]
    fn absent_node_claim_deserializes_as_none_for_pre_binding_clients() {
        // ADR-3 / W1.9: a client that predates node binding (or one of the
        // non-Python `clients/{js,go}` bindings this change deliberately
        // leaves untouched) never sends a `node` key at all. `deny_unknown_fields`
        // must not reject that shape, and the field must come back `None`.
        let json = r#"{
            "principal":"principal:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "tenant":"tenant:sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "audience":"graph-os",
            "agent_id":"agent:sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "roles":[],
            "scopes":[],
            "policy_version":"current",
            "delegation":[]
        }"#;
        let claims: RequestContextClaims = serde_json::from_str(json).unwrap();
        assert_eq!(claims.node, None);
    }

    #[test]
    fn present_node_claim_roundtrips() {
        let json = r#"{
            "principal":"p",
            "tenant":"t",
            "audience":"a",
            "agent_id":"p",
            "roles":[],
            "scopes":[],
            "policy_version":"v",
            "delegation":[],
            "node":"node-a"
        }"#;
        let claims: RequestContextClaims = serde_json::from_str(json).unwrap();
        assert_eq!(claims.node.as_deref(), Some("node-a"));
    }

    #[test]
    fn grant_roundtrips() {
        let g = Grant {
            role: "reader".into(),
            resource: ResourceSelector::Graph("g".into()),
            action: RbacAction::Read,
            effect: GrantEffect::Allow,
        };
        let s = serde_json::to_string(&g).unwrap();
        let back: Grant = serde_json::from_str(&s).unwrap();
        assert_eq!(g, back);
    }
}
