//! Verified carrier and graph-read authority: tenant, actor and row-level visibility derived from a [`VerifiedRequestContext`].

use crate::authority_context::{AdminRightMissing, VerifiedRequestContext, ADMIN_SCOPE};
use medulla_graph_core::graph::GraphCore;
use medulla_graph_core::graph::GraphView;
use medulla_graph_core::rls::Reader;
#[cfg(feature = "security")]
use medulla_isolation::isolation::principal_rows::ReadPrincipal;
use medulla_isolation::isolation::IsolationLayer;
use medulla_types_contract::contract::{Digest256, Nonce};
use std::sync::Arc;

/// Verified ownership carried into stores that are not naturally graph-scoped.
///
/// A method body's `tenant`, `actor`, namespace, cursor, or job id is never an
/// authority claim.  This object can only be derived from the verified v2 request
/// context and supplies stable opaque tenant/actor keys for durable ownership.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CarrierAuthority {
    tenant_scope: String,
    actor_scope: String,
    /// The verified tenant id and principal persistence id exactly as the Agent
    /// Library keys a tenant's decision log and its principal-visible records (EH-066).
    log_owner: (String, String),
    owner_scope: String,
    agent_id: String,
    /// Digest of the verified delegation chain. Owner scope intentionally
    /// remains the durable tenant/principal catalog key; foreign executions
    /// bind this effective actor/delegation identity separately.
    delegation_digest: Digest256,
    /// Digest of the verified authority fields used to open a request-scoped
    /// foreign execution. It excludes attempt nonce/idempotency so each phase
    /// can use a fresh authenticated envelope while retaining the same grant.
    authority_digest: Digest256,
    /// Per-request replay identity copied from the already-verified envelope.
    /// Stable carrier ownership fields above remain independent of this
    /// attempt-scoped value, but self-routed stores still need both pieces to
    /// compile the kernel-owned mutation envelope.
    attempt_nonce: Option<Nonce>,
    idempotency_key: String,
    /// The persistence id of the host that signed the request when it acts under an agent-run
    /// delegation (MEDULLA-IDENTITY-R744); the actor above is then the delegation's principal.
    acting_host_scope: Option<String>,
    /// The run of an agent the request belongs to, when it acts under a delegation.
    acting_run: Option<crate::authority_context::AgentRun>,
    /// Whether a service or an agent signed the request, not a person.
    loop_principal: bool,
    /// What a carrier without the administrator right lacks; `None` for an administrator.
    admin_missing: Option<AdminRightMissing>,
    /// Whether the person reads or one of the agents.
    reader: Reader,
    can_read: bool,
    can_write: bool,
    /// Whether the verified token may list the components of its tenant.
    reads_components: bool,
    /// The verified token's scopes, sorted (MEDULLA-FEDERATED-QUERY-R724).
    scopes: Vec<String>,
    /// The verified request principal, as knowledge units name their owner.
    #[cfg(feature = "security")]
    principal: String,
    /// The verified identity actor: the identity store decides from it, against
    /// its current state, whether its SQL relations are visible.
    #[cfg(feature = "security")]
    identity_actor: medulla_identity_core_types::identity::IdentityActor,
}

impl CarrierAuthority {
    /// A verified carrier for `agent` in the deployment's one tenant (the owner-scoped
    /// catalog test fixtures).
    #[cfg(all(
        any(test, feature = "test-support"),
        any(feature = "federation", feature = "wasm-udf")
    ))]
    pub fn verified_for_test(agent: &str) -> Self {
        Self::from_verified(&VerifiedRequestContext::verified_for_test(agent))
            .expect("verified test carrier")
    }

    pub fn from_verified(context: &VerifiedRequestContext) -> Result<Self, String> {
        let tenant = context.tenant().trim();
        let principal = context.principal().trim();
        let agent_id = context.agent_id().trim();
        if tenant.is_empty() || principal.is_empty() || agent_id.is_empty() {
            medulla_kernel::metrics::process().access_denied();
            return Err(
                "ACCESS_DENIED: verified data carrier is missing tenant, principal, or actor"
                    .to_string(),
            );
        }
        let tenant_scope = tenant_scope_of(tenant);
        let actor_scope = if opaque_scope(principal, "principal:sha256") {
            principal.to_string()
        } else {
            context.principal_persistence_id()
        };
        let owner_scope = crate::batch_compile::opaque_coordinator_key(
            "carrier-owner",
            &tenant_scope,
            &actor_scope,
        );
        let delegation_fields = context
            .claims()
            .delegation
            .iter()
            .map(String::as_bytes)
            .collect::<Vec<_>>();
        let delegation_digest = Digest256::framed(b"eg/carrier-delegation/v1", &delegation_fields)?;
        // Roles and scopes are set-like claims. Canonicalize their order before
        // deriving the phase binding so equivalent verified contexts have one
        // authority digest while the effective actor and delegation remain
        // explicit inputs.
        let mut roles = context.claims().roles.clone();
        roles.sort();
        let mut sorted_scopes = context.claims().scopes.clone();
        sorted_scopes.sort();
        let acting_host_scope = context.acting_host().map(|host| {
            crate::mutation_batch::identity_metadata::principal_persistence_id(&host.principal)
        });
        let mut authority_fields: Vec<&[u8]> = vec![
            tenant.as_bytes(),
            principal.as_bytes(),
            agent_id.as_bytes(),
            tenant_scope.as_bytes(),
            actor_scope.as_bytes(),
            delegation_digest.as_bytes(),
            context.claims().policy_version.as_bytes(),
        ];
        authority_fields.extend(roles.iter().map(String::as_bytes));
        authority_fields.extend(sorted_scopes.iter().map(String::as_bytes));
        if let Some(host) = acting_host_scope.as_deref() {
            // Bound only when present, so a request that acts as itself keeps its digest.
            authority_fields.push(b"eg/carrier-acting-host/v1");
            authority_fields.push(host.as_bytes());
        }
        if context.is_administrator() {
            // A phase opened by an administrator does not go on after the right is withdrawn.
            authority_fields.push(b"eg/carrier-administrator/v1");
        }
        let reader = context.reader().key();
        if context.reader() != Reader::Person {
            authority_fields.push(b"eg/carrier-reader/v1");
            authority_fields.push(reader.as_bytes());
        }
        let authority_digest = Digest256::framed(b"eg/carrier-authority/v1", &authority_fields)?;
        let scopes = &context.claims().scopes;
        // The right as it was decided for the request (MEDULLA-IDENTITY-R945), no word of the token.
        let admin = context.is_administrator();
        let admin_missing = (!admin).then(|| context.administrator_missing());
        let covers = |verb: &str| {
            scopes
                .iter()
                .any(|scope| scope == verb || scope == "*" || scope == ADMIN_SCOPE)
        };
        // Coarse per-verb capability, independent of `admin`: every existing
        // carrier-minting site (SigV4, KV-cache, native SQL, broker, ...) mints
        // BOTH `kg:read` and `kg:write` unconditionally, so these two remain
        // `true` for all of them exactly as before this field existed. The
        // Iceberg-REST bearer path (`auth::authenticated_iceberg_bearer`,
        // NE-048) is the first minting site whose scopes are NOT hardcoded --
        // they are projected from the verified bearer's own claim -- so a
        // `kg:read`-only bearer now yields `can_write() == false` here, closing
        // the P0 privilege escalation where every Iceberg-REST bearer silently
        // received write authority regardless of what it was actually issued.
        let can_read = admin || covers("kg:read");
        let can_write = admin || covers("kg:write");
        Ok(Self {
            log_owner: (
                context.tenant().to_string(),
                context.principal_persistence_id(),
            ),
            tenant_scope,
            actor_scope,
            owner_scope,
            agent_id: agent_id.to_string(),
            delegation_digest,
            authority_digest,
            attempt_nonce: context.attempt_nonce(),
            idempotency_key: context.idempotency_key().to_string(),
            acting_host_scope,
            acting_run: context.acting_host().and_then(|host| host.run.clone()),
            loop_principal: context.is_loop_principal(),
            admin_missing,
            reader: context.reader(),
            can_read,
            can_write,
            reads_components: context.allows_method("agent:component-read", false),
            scopes: sorted_scopes,
            #[cfg(feature = "security")]
            principal: context.principal().to_string(),
            #[cfg(feature = "security")]
            identity_actor: crate::identity_view::identity_actor(context),
        })
    }

    /// The verified token's scopes, sorted.
    pub fn scopes(&self) -> &[String] {
        &self.scopes
    }

    pub fn tenant_scope(&self) -> &str {
        &self.tenant_scope
    }

    pub fn actor_scope(&self) -> &str {
        &self.actor_scope
    }

    pub fn owner_scope(&self) -> &str {
        &self.owner_scope
    }

    /// `(verified tenant id, principal persistence id)` — the keys of the caller's
    /// decision log and of the records only it may see (EH-066).
    pub fn log_owner(&self) -> (&str, &str) {
        (&self.log_owner.0, &self.log_owner.1)
    }

    pub fn agent_id(&self) -> &str {
        &self.agent_id
    }

    /// The verified effective actor for a request. This is deliberately kept
    /// separate from `actor_scope`, which is the durable principal catalog key.
    pub fn effective_actor_scope(&self) -> &str {
        &self.agent_id
    }

    /// The persistence id of the host acting on behalf of [`Self::actor_scope`] under an
    /// agent-run delegation, or `None` when the request acts as itself.
    pub fn acting_host_scope(&self) -> Option<&str> {
        self.acting_host_scope.as_deref()
    }

    /// The run of an agent this request belongs to: it acts for its principal under a delegation
    /// (MEDULLA-IDENTITY-R744). A background job of a person is none.
    pub fn acting_run(&self) -> Option<&crate::authority_context::AgentRun> {
        self.acting_run.as_ref()
    }

    /// Whether the verified submitter is a service or an agent rather than a person.
    pub fn is_loop_principal(&self) -> bool {
        self.loop_principal
    }

    /// Who reads, for the rows kept for one agent.
    pub fn reader(&self) -> &Reader {
        &self.reader
    }
    pub fn delegation_digest(&self) -> Digest256 {
        self.delegation_digest
    }

    pub fn authority_digest(&self) -> Digest256 {
        self.authority_digest
    }

    /// The authenticated transport nonce for the request that minted this
    /// carrier. Auxiliary mutation stores use this exact value when they
    /// compile their kernel replay identity; it is never derived from a
    /// caller-controlled method field.
    pub fn attempt_nonce(&self) -> Option<Nonce> {
        self.attempt_nonce
    }

    /// Stable caller-supplied idempotency key from the verified envelope.
    /// Self-routed stores use it as the operation replay key rather than
    /// inventing a second key from request metadata.
    pub fn idempotency_key(&self) -> &str {
        &self.idempotency_key
    }

    /// Collision-proof tenant+actor namespace for a caller-controlled local name.
    pub fn namespace(&self, domain: &str, local: &str) -> String {
        crate::batch_compile::opaque_coordinator_key(domain, &self.owner_scope, local)
    }

    pub fn owns(&self, tenant_scope: &str, actor_scope: &str) -> bool {
        self.tenant_scope == tenant_scope && self.actor_scope == actor_scope
    }

    /// Whether the request may administer (MEDULLA-IDENTITY-R945).
    pub fn is_admin(&self) -> bool {
        self.admin_missing.is_none()
    }

    /// Every field of this authority that decides which tables and rows a read may see, as
    /// one string: two authorities with equal keys see exactly the same projection. Attempt
    /// nonces, idempotency keys and delegation digests are per request and are not part of it.
    pub fn visibility_key(&self) -> String {
        format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}{}",
            self.tenant_scope,
            self.actor_scope,
            self.owner_scope,
            self.agent_id,
            self.is_admin(),
            self.can_read,
            self.scopes.join(","),
            self.reader.key(),
            self.identity_actor_key()
        )
    }

    /// The verified identity actor's part of [`Self::visibility_key`], with its separator.
    #[cfg(feature = "security")]
    fn identity_actor_key(&self) -> String {
        format!("\u{1f}{:?}", self.identity_actor)
    }

    /// Without the `security` feature there is no identity actor, so it adds nothing to the key.
    #[cfg(not(feature = "security"))]
    fn identity_actor_key(&self) -> String {
        String::new()
    }

    /// The row filter of a session of this carrier: the rule of [`GraphReadAuthority::filter_view`].
    /// The tenants the session reaches are read from `complete`, the view before any row is hidden.
    #[cfg(feature = "security")]
    pub fn row_filter<'a>(
        &'a self,
        isolation: &'a IsolationLayer,
        complete: &GraphView,
    ) -> impl Fn(&mut GraphView) + 'a {
        let tenant = self.log_owner().0;
        let reach = (!isolation.is_system(&self.agent_id))
            .then(|| crate::read_scope::tenant_reach(complete, tenant));
        let held = medulla_graph_core::rls::markings_of_scopes(self.scopes());
        move |view: &mut GraphView| {
            view.narrow_also_by_now(|view| {
                isolation.filter_rows(&self.agent_id, view, Some(&self.read_principal()));
                if let Some(reach) = reach.as_ref() {
                    crate::read_scope::narrow_to_tenants(view, tenant, reach);
                }
                medulla_graph_core::row_markings::withhold_marked_rows(view, &held);
            });
            view.reader = format!(
                "{}\0{}\0{held:?}\0{}\0{}",
                isolation.read_key(&self.agent_id),
                self.tenant_scope,
                self.principal,
                self.reader.key()
            );
        }
    }

    /// The principal the carrier reads for (MEDULLA-IDENTITY-R023.3).
    #[cfg(feature = "security")]
    pub(crate) fn read_principal(&self) -> ReadPrincipal {
        crate::read_scope::read_principal(&self.principal, self.log_owner().0, self.reader.clone())
    }

    /// The verified identity actor, for the identity store's own check.
    #[cfg(feature = "security")]
    pub fn identity_actor(&self) -> &medulla_identity_core_types::identity::IdentityActor {
        &self.identity_actor
    }

    /// Whether the verified token may read the full provenance of a schema source
    /// (importer principals, approval lease ids, shadow-report digests): the
    /// `security:admin` scope, its `security:*` wildcard, or an administrator
    /// (MEDULLA-TYPED-PACKS-R813.4). Every other scope reads the redacted view.
    pub fn reads_schema_provenance(&self) -> bool {
        self.is_admin()
            || self
                .scopes
                .iter()
                .any(|scope| scope == "security:admin" || scope == "security:*")
    }

    /// Whether the token may read the components of its tenant, by the rule of the served
    /// component reads (MEDULLA-TYPED-PACKS-R106.17).
    pub fn reads_agent_components(&self) -> bool {
        self.reads_components
    }

    /// Coarse read capability (`kg:read` or admin). See the field's doc
    /// comment in [`Self::from_verified`] for why this is `true` for every
    /// pre-existing carrier-minting site and only meaningfully varies for the
    /// Iceberg-REST bearer path (NE-048).
    pub fn can_read(&self) -> bool {
        self.can_read
    }

    /// Coarse write capability (`kg:write` or admin). See [`Self::can_read`].
    pub fn can_write(&self) -> bool {
        self.can_write
    }

    /// Require the administrator right for `domain`, which has no owner for each row.
    pub fn require_admin(&self, domain: &str) -> Result<(), String> {
        let Some(missing) = self.admin_missing else {
            return Ok(());
        };
        medulla_kernel::metrics::process().access_denied();
        Err(missing.refusal(domain))
    }
}

/// The opaque carrier tenant scope of `tenant`: the scope itself when `tenant`
/// already is one (the replicated apply context carries only the scope), else
/// its one-way digest.
use medulla_types::tenant_identity::tenant_scope_of;

/// The one owner scope every blob holder of a memory snapshot is registered
/// under (MEDULLA-DURABLE-KERNEL-R085.4). It is the document owner's scope: the
/// document of one tenant, never the writing caller or the consuming service
/// actor, so the router and the `memory_snapshot_synced` consumer produce the
/// same holder row and two documents never share an owner scope.
pub fn memory_snapshot_owner_scope(tenant: &str, doc_id: &str) -> String {
    crate::batch_compile::opaque_coordinator_key(
        "memory-snapshot-owner",
        &tenant_scope_of(tenant),
        doc_id,
    )
}

fn opaque_scope(value: &str, namespace: &str) -> bool {
    value
        .strip_prefix(namespace)
        .and_then(|rest| rest.strip_prefix(':'))
        .is_some_and(|digest| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        })
}

/// Any carrier that has not produced a verified [`CarrierAuthority`] is denied
/// before touching engine state (A18). Each auxiliary surface must first attempt
/// to authenticate the caller through its OWN protocol-appropriate mechanism —
/// SigV4 for the S3-compatible REST surface, the `eg2.` envelope for SPARQL
/// mutations, the bearer/JWT guard for the KV-cache surface, ... — and mint a
/// `CarrierAuthority` only on success (mirroring how `pgwire`/`mysql-wire`/
/// `bolt-wire` bind a server-owned tenant+actor authority only after their own
/// cryptographic proof succeeds). This function's only job is to ask whether
/// that succeeded; it cannot itself authenticate anything, since a per-request
/// credential is never available at this layer.
pub fn unauthenticated_carrier_denied(carrier: Option<&CarrierAuthority>) -> bool {
    carrier.is_none()
}

/// The single row-level authority carried by every served graph read.
///
/// The actor is derived from [`VerifiedRequestContext`], never from the unsigned
/// display fields on the request envelope.  When row isolation is active, the
/// authority projects a detached graph containing only visible nodes, edges whose
/// two endpoints are visible, and embeddings belonging to visible nodes.  Passing
/// that projection to primitive/algorithm handlers closes existence, count,
/// batch, semantic, topology, and path side channels at the lowest shared read
/// boundary instead of relying on every response serializer to remember a filter.
#[derive(Clone)]
pub struct GraphReadAuthority {
    carrier: Option<CarrierAuthority>,
    /// The verified request principal (the delegating subject), which the
    /// knowledge-unit visibility rules and the read audit name
    /// (MEDULLA-IDENTITY-R023.3, R023.5). Distinct from `actor`, the agent that
    /// carries the request.
    principal: String,
    /// Whether what is read outlives the request ([`Self::closed`]).
    closed: bool,
    #[cfg(feature = "security")]
    actor: String,
    #[cfg(feature = "security")]
    isolation: Arc<IsolationLayer>,
    /// The graph this authority reads, attached once per request so the tenant reach can be
    /// resolved from the same stored tenant-tree rows for a point read as for a list.
    #[cfg(feature = "security")]
    source: Arc<std::sync::OnceLock<Arc<GraphCore>>>,
    /// The tenants the reader's reach carries, resolved once per request from
    /// the stored tenant tree's recorded ids (MEDULLA-IDENTITY-R765.1/.2).
    #[cfg(feature = "security")]
    reach: Arc<std::sync::OnceLock<std::collections::BTreeSet<String>>>,
}

impl GraphReadAuthority {
    /// Build a read authority after request verification and graph ACL checks.
    /// The context is already verified before this constructor is reachable.
    pub fn from_verified(
        context: &VerifiedRequestContext,
        isolation: &IsolationLayer,
    ) -> Result<Self, String> {
        let carrier = Some(CarrierAuthority::from_verified(context)?);
        #[cfg(feature = "security")]
        {
            let actor = context.agent_id().trim().to_string();
            if actor.is_empty() {
                medulla_kernel::metrics::process().access_denied();
                return Err(
                    "ACCESS_DENIED: verified row-level graph read has no actor identity"
                        .to_string(),
                );
            }
            Ok(Self {
                carrier,
                principal: context.principal().to_string(),
                closed: false,
                actor,
                isolation: Arc::new(isolation.clone()),
                source: Arc::default(),
                reach: Arc::default(),
            })
        }
        #[cfg(not(feature = "security"))]
        {
            let _ = isolation;
            Ok(Self {
                carrier,
                principal: context.principal().to_string(),
                closed: false,
            })
        }
    }

    /// The revision of the stored roles, grants and identities this authority judges by. `None`
    /// when they have no store, so that nothing tells whether they changed.
    pub fn policy_revision(&self) -> Option<u64> {
        #[cfg(feature = "security")]
        {
            Some(self.isolation.policy_revision()).filter(|revision| *revision != 0)
        }
        #[cfg(not(feature = "security"))]
        {
            Some(0)
        }
    }

    /// Whether `isolation` still holds the policy this authority judges by.
    pub fn stands_in(&self, isolation: &IsolationLayer) -> bool {
        #[cfg(feature = "security")]
        {
            self.policy_revision() == Some(isolation.policy_revision())
        }
        #[cfg(not(feature = "security"))]
        {
            let _ = isolation;
            true
        }
    }

    /// This authority for a read whose result outlives the request, as a decision, a learned
    /// artefact or a bundle does: it holds no marking and names no principal, so nothing of a
    /// marked row but its id, and no row a principal keeps to itself, enters it, for a holder either
    /// (MEDULLA-IDENTITY-R944). Owner, sharing, source, stewardship and tenant count as ever.
    #[must_use]
    pub fn closed(mut self) -> Self {
        self.closed = true;
        self
    }

    /// Whether this authority holds nothing beyond the request ([`Self::closed`]).
    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }

    /// Attach the graph this authority reads, once per request, so a point read resolves the
    /// tenant reach from the same stored tenant-tree rows a list does.
    #[cfg(feature = "security")]
    pub fn attach_source(&self, core: &Arc<GraphCore>) {
        let _ = self.source.set(Arc::clone(core));
    }

    /// The same authority with the tenants it reaches resolved again from the rows its graph has
    /// now, for a read that stands for one version of them (MEDULLA-FEDERATED-QUERY-R768.5).
    #[cfg(feature = "security")]
    pub fn reaching_anew(&self) -> Self {
        let anew = Self {
            reach: Arc::default(),
            ..self.clone()
        };
        anew.tenant_reach_scopes();
        anew
    }

    /// The tenants the reader may read besides its own, as canonical tenant
    /// scopes: its sharing ancestors from the stored tenant tree, recorded
    /// tenant ids only (MEDULLA-IDENTITY-R765.1/.2). This is the reach the plan
    /// scope carries, the same set `filter_view` and a point read resolve.
    #[cfg(feature = "security")]
    pub fn tenant_reach_scopes(&self) -> Vec<String> {
        let Some(carrier) = self.carrier.as_ref() else {
            return Vec::new();
        };
        let reach = match (self.reach.get(), self.source.get()) {
            (Some(reach), _) => reach,
            (None, Some(core)) => self
                .reach
                .get_or_init(|| crate::read_scope::tenant_reach_of(core, carrier.log_owner().0)),
            (None, None) => return Vec::new(),
        };
        let own = carrier.log_owner().0;
        reach
            .iter()
            .map(|tenant| tenant.as_str())
            .filter(|tenant| !medulla_types::tenant_identity::same_tenant(tenant, own))
            .map(medulla_types::tenant_identity::tenant_scope_of)
            .collect()
    }

    /// Without row-level security there is no tenant tree to attach.
    #[cfg(not(feature = "security"))]
    pub fn attach_source(&self, _core: &Arc<GraphCore>) {}

    /// Without row-level security there is no tenant tree to resolve.
    #[cfg(not(feature = "security"))]
    pub fn tenant_reach_scopes(&self) -> Vec<String> {
        Vec::new()
    }

    /// The verified request principal (MEDULLA-IDENTITY-R023.3).
    pub fn verified_principal(&self) -> &str {
        &self.principal
    }

    /// Who reads, for the rows kept for one agent. A read that names nobody, or whose result
    /// outlives the request, is of an unknown reader.
    pub fn reader(&self) -> &Reader {
        self.carrier.as_ref().filter(|_| !self.closed).map_or(
            &medulla_graph_core::rls::UNKNOWN_READER,
            CarrierAuthority::reader,
        )
    }

    /// Verified tenant+actor authority for non-graph legs fused into a graph read.
    pub fn carrier(&self) -> Option<&CarrierAuthority> {
        self.carrier.as_ref()
    }

    /// Effective actor for graph ACL checks on secondary/cross-graph reads.
    pub fn actor(&self) -> Option<&str> {
        #[cfg(feature = "security")]
        {
            (!self.actor.is_empty()).then_some(self.actor.as_str())
        }
        #[cfg(not(feature = "security"))]
        {
            None
        }
    }

    /// Return the non-empty actor bound to this verified read authority.
    /// Optional transport identity exists only before authorization; served
    /// handlers use this strict accessor before cache, RLS, admission, or state
    /// ownership logic.
    pub fn verified_actor(&self) -> Result<&str, String> {
        #[cfg(feature = "security")]
        let actor = self.actor.as_str();
        #[cfg(not(feature = "security"))]
        let actor = match self.carrier.as_ref() {
            Some(carrier) => carrier.agent_id(),
            None => {
                medulla_kernel::metrics::process().access_denied();
                return Err("ACCESS_DENIED: verified row-level actor is required".to_string());
            }
        };
        if actor.trim().is_empty() {
            medulla_kernel::metrics::process().access_denied();
            Err("ACCESS_DENIED: verified row-level actor is required".to_string())
        } else {
            Ok(actor)
        }
    }

    /// Whether per-row projection is required for this request.
    pub fn is_active(&self) -> bool {
        #[cfg(feature = "security")]
        {
            true
        }
        #[cfg(not(feature = "security"))]
        {
            false
        }
    }

    /// Whether THIS caller is actually subject to row-level security. `is_active`
    /// is a build-level answer (the row-visibility predicate exists whenever
    /// `security` is compiled in); this is the per-caller one: every non-`System`
    /// caller's reads are row-filtered (`filter_view`/`can_see_row` apply the
    /// predicate), while a `System` agent sees every row (`IsolationLayer::is_system`
    /// is the first branch of `can_see_row`), so serving it an unscoped result
    /// leaks nothing. `false` when `security` is off (no row-level predicate
    /// exists at all).
    pub fn row_level_security_active(&self) -> bool {
        #[cfg(feature = "security")]
        {
            !self.isolation.is_system(&self.actor)
        }
        #[cfg(not(feature = "security"))]
        {
            false
        }
    }

    /// Why a way that applies no query policy refuses this caller in `core`, the complete graph
    /// `graph`; `None` for the System identity and where no policy binds
    /// (MEDULLA-FEDERATED-QUERY-R706.13).
    pub fn policy_refusal(&self, core: &GraphCore, graph: &str) -> Option<String> {
        use medulla_exec_incremental::policy_doors;
        if !core.names_policy() || !self.row_level_security_active() {
            return None;
        }
        let tenant = self.carrier().map_or(graph, CarrierAuthority::tenant_scope);
        policy_doors::refusal(core, tenant, self.actor().unwrap_or_default())
    }

    /// The verified caller as a writer of node rows; `None` when it carries no tenant.
    pub fn row_writer(&self) -> Option<crate::caller_rows::RowWriter<'_>> {
        #[cfg(feature = "security")]
        {
            self.carrier
                .as_ref()
                .map(|carrier| crate::caller_rows::RowWriter {
                    isolation: &self.isolation,
                    agent: &self.actor,
                    principal: Some(carrier.actor_scope()),
                    tenant: carrier.log_owner().0,
                    scopes: carrier.scopes(),
                    in_agent_run: carrier.acting_run().is_some(),
                    reader: self.reader(),
                })
        }
        #[cfg(not(feature = "security"))]
        {
            None
        }
    }

    /// The ids of the rows of `core` a write statement of this caller does not see: the ones a
    /// query hides, and the ones a query answers without their content.
    pub fn hidden_rows(
        &self,
        core: &GraphCore,
        graph_name: &str,
    ) -> std::collections::HashSet<String> {
        let mut view = core.analysis_snapshot();
        let all: Vec<String> = view.node_map.keys().cloned().collect();
        self.filter_view(&mut view);
        let mut hidden: std::collections::HashSet<String> = all
            .into_iter()
            .filter(|id| !view.node_map.contains_key(id))
            .collect();
        // A row whose markings the caller lacks stands in the view as a notice.
        hidden.extend(
            view.node_properties
                .iter()
                .filter(|(_, blob)| medulla_graph_core::rls::is_withheld(blob))
                .map(|(id, _)| id.clone()),
        );
        hidden.extend(crate::read_scope::withheld_rows(
            &view,
            &crate::read_scope::ReadCaller::from_authority(Some(self), graph_name),
        ));
        hidden
    }

    /// [`Self::hidden_rows`] for the rows of `ids` alone. Its cost follows these rows and not the
    /// graph; `core` is the complete graph (MEDULLA-IDENTITY-R760.22).
    pub fn hidden_among(
        &self,
        core: &Arc<GraphCore>,
        graph_name: &str,
        ids: Vec<String>,
    ) -> Result<std::collections::HashSet<String>, String> {
        let seen = crate::seen_rows::SeenRows::of(Some(self), core, graph_name)?;
        Ok(ids.into_iter().filter(|id| !seen.sees(id)).collect())
    }

    /// Resolve the tenants the reader reaches from the link rows of `core`, unless this request
    /// has resolved them already.
    pub(crate) fn resolve_reach(&self, core: &GraphCore) {
        #[cfg(feature = "security")]
        if let Some(carrier) = self.carrier.as_ref() {
            self.reach
                .get_or_init(|| crate::read_scope::tenant_reach_of(core, carrier.log_owner().0));
        }
        #[cfg(not(feature = "security"))]
        let _ = core;
    }

    /// Apply the same lowest-level visibility predicate used by SQL/Cypher/RDF.
    pub fn filter_view(&self, view: &mut GraphView) {
        #[cfg(feature = "security")]
        {
            // The tenant tree is policy, not user data: its rows are read from the view as it
            // stands before the row rules narrow it, since an untagged `TenantParent` link is
            // default-denied to a non-System reader and the tree would otherwise be empty.
            let tenant_reach = (!self.isolation.is_system(&self.actor))
                .then_some(self.carrier.as_ref())
                .flatten()
                .map(|carrier| {
                    let tenant = carrier.log_owner().0;
                    self.reach
                        .get_or_init(|| crate::read_scope::tenant_reach(view, tenant))
                });
            view.narrow_also_by_now(|view| self.narrow_rows(view, tenant_reach));
            view.reader = self.view_cache_key();
        }
        #[cfg(not(feature = "security"))]
        view.narrow_also_by_now(|view| self.withhold_marked_rows(view));
    }

    /// [`Self::filter_view`] by the rows of one image. The reader reaches the tenants
    /// `tenant_reach`; `None` for the engine's own identity.
    #[cfg(feature = "security")]
    fn narrow_rows(
        &self,
        view: &mut GraphView,
        tenant_reach: Option<&std::collections::BTreeSet<String>>,
    ) {
        self.isolation
            .filter_rows(&self.actor, view, self.read_principal().as_ref());
        // The engine's own System principal reads every tenant; any other reader sees
        // only its own tenant's rows and those its tenant tree reaches.
        if let (Some(reach), Some(carrier)) = (tenant_reach, self.carrier.as_ref()) {
            crate::read_scope::narrow_to_tenants(view, carrier.log_owner().0, reach);
        }
        // MEDULLA-IDENTITY-R944: the markings are asked last, for every row that is left. The
        // notice of a withheld row says neither whose the row is nor of which tenant.
        self.withhold_marked_rows(view);
    }

    /// Remove from `view`, a view of `core` that other rules have narrowed, the rows of the
    /// tenants the reader does not reach: the tenant leg of [`Self::filter_view`], for a read
    /// whose row rules a policy lease decides. `core` is the complete graph, since the rows of the
    /// tenant tree may be gone from the view.
    pub fn narrow_to_reached_tenants(&self, core: &GraphCore, view: &mut GraphView) {
        #[cfg(feature = "security")]
        if let Some(carrier) = self
            .carrier
            .as_ref()
            .filter(|_| !self.isolation.is_system(&self.actor))
        {
            let tenant = carrier.log_owner().0;
            let reach = self
                .reach
                .get_or_init(|| crate::read_scope::tenant_reach_of(core, tenant));
            crate::read_scope::narrow_to_tenants(view, tenant, reach);
        }
        #[cfg(not(feature = "security"))]
        let _ = (core, view);
    }

    /// The verified principal the request reads for (MEDULLA-IDENTITY-R023.3).
    #[cfg(feature = "security")]
    fn read_principal(&self) -> Option<ReadPrincipal> {
        self.carrier
            .as_ref()
            .filter(|_| !self.closed)
            .map(CarrierAuthority::read_principal)
    }

    /// Whether another principal keeps the row to itself, also when the same agent carries both.
    #[cfg(feature = "security")]
    fn kept_by_another(&self, id: &str, blob: &[u8]) -> bool {
        medulla_isolation::isolation::principal_rows::blob_kept_from(
            id,
            blob,
            || self.read_principal(),
            &self.actor,
        )
    }

    /// Whether the caller sees the row at all: what [`Self::filter_view`] decides before it asks
    /// for the markings, for one row and without a view. `rights` keeps what the graph says about
    /// rights for the other rows of the same read.
    pub(crate) fn row_admitted(
        &self,
        core: &GraphCore,
        rights: &crate::rights_rows::Rights,
        id: &str,
        blob: &[u8],
    ) -> bool {
        #[cfg(feature = "security")]
        {
            self.isolation.admits_row(
                &self.actor,
                blob,
                core.is_schema_node(id),
                &mut || rights.groups(core, &|agent| self.isolation.is_system(agent)),
                || rights.stewards(core, &self.actor, id),
            ) && self.tenant_admits_blob(blob)
                && !self.kept_by_another(id, blob)
        }
        #[cfg(not(feature = "security"))]
        {
            let _ = (core, rights, id, blob);
            true
        }
    }

    /// The key a cached projection or filtered view is stored under. It takes everything
    /// [`Self::filter_view`] decides by: the actor with its rights, the tenant it reads as and the
    /// tenants it reaches, the markings the request holds and the principal it reads for. A copy
    /// that differs in one of them is not read (MEDULLA-IDENTITY-R943). An answer made from the
    /// copy is kept under the same key.
    #[cfg(feature = "security")]
    pub fn view_cache_key(&self) -> String {
        let markings: Vec<String> = self.held_markings().into_iter().collect();
        format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
            self.isolation.read_key(&self.actor),
            self.carrier
                .as_ref()
                .map_or("", CarrierAuthority::tenant_scope),
            markings.join("\0"),
            self.principal,
            if self.closed { "closed" } else { "" },
            self.reader().key(),
            self.reach_key(),
        )
    }

    /// The reached tenants as a part of [`Self::view_cache_key`]. Without a graph to read the tree
    /// from, the view is filtered by the tree of its own graph.
    #[cfg(feature = "security")]
    fn reach_key(&self) -> String {
        if self.isolation.is_system(&self.actor) {
            return String::new();
        }
        if self.reach.get().is_none() && self.source.get().is_none() {
            return "own tree".to_string();
        }
        let mut reached = self.tenant_reach_scopes();
        reached.sort_unstable();
        reached.join("\0")
    }

    /// The part of the id of a kept stored-query result that names its reader: the digest of
    /// [`Self::view_cache_key`]. Only a request with the same rights has the same one.
    #[cfg(feature = "security")]
    pub fn result_reader(&self) -> String {
        Digest256::sha256(self.view_cache_key().as_bytes()).to_hex()
    }

    /// perf/row-visibility-index (B-sweep) — the `FilteredViewCache`-aware
    /// equivalent of a caller's own `core.analysis_snapshot()` + `self.filter_view(&mut
    /// view)` pair, for a call site that wants a PLAIN (no write-set overlay)
    /// RLS-filtered read of the current graph. Mirrors `Method::CypherQuery`'s
    /// probe-then-build shape (`src/server/handlers/query.rs`) using THIS
    /// authority's own actor: a hit returns the SAME shared `Arc<GraphView>` a
    /// concurrent request for this actor at this version already built; a miss
    /// builds+filters exactly as before and publishes the result for the next
    /// caller. `version` is read BEFORE the snapshot is taken — a safe LOWER
    /// bound (an under-estimate only risks one extra rebuild, never a stale
    /// serve — see `medulla_server::handlers::query::rls_snapshot`'s doc for the
    /// full argument), since [`GraphReadAuthority`] does not hold the topology
    /// lock across both reads the way `GraphCore::analysis_snapshot_versioned`
    /// does.
    ///
    /// Callers that overlay buffered writes onto the view before use (a staged
    /// transaction's own read-your-own-writes path) MUST NOT use this — the
    /// cached entry is a pure function of (actor, version) alone and is shared
    /// across every caller at that version; mutating it would corrupt another
    /// caller's cached read. Build an owned snapshot via
    /// `core.analysis_snapshot()` + [`Self::filter_view`] instead for that case,
    /// exactly as today.
    #[cfg(feature = "security")]
    pub fn cached_filter_view(&self, core: &Arc<GraphCore>) -> Arc<GraphView> {
        let probe_version = core.version();
        self.resolve_reach(core);
        let reader = self.view_cache_key();
        if let Some(cached) = core.cached_filtered_view(&reader, probe_version) {
            return cached;
        }
        let generation = core.filtered_view_cache_generation();
        let mut fresh = core.analysis_snapshot();
        self.filter_view(&mut fresh);
        let fresh = Arc::new(fresh);
        core.put_cached_filtered_view(reader, probe_version, generation, fresh.clone());
        fresh
    }

    /// Whether the row `node_id` is there for this caller, without building a projection: also a
    /// row whose content the request may not read. An answer that gives or uses content asks
    /// [`Self::row_readable`].
    pub fn row_exists(&self, core: &GraphCore, node_id: &str) -> bool {
        crate::row_sight::RowReads::new(core, self).exists(node_id)
    }

    /// Whether the caller may read the content of the row `node_id`, without building a
    /// projection.
    pub fn row_readable(&self, core: &GraphCore, node_id: &str) -> bool {
        self.sight_of(core, node_id) == Some(crate::row_sight::RowSight::Full)
    }

    fn sight_of(&self, core: &GraphCore, node_id: &str) -> Option<crate::row_sight::RowSight> {
        crate::row_sight::RowReads::new(core, self).sight_of(node_id)
    }

    /// [`Self::readable_image`] against the graph this authority reads. Without an attached graph
    /// the row can not be judged as it is now, and nothing is read.
    pub fn readable_feed_image(
        &self,
        node_id: &str,
        target: Option<&str>,
        image: &[u8],
    ) -> Option<Vec<u8>> {
        #[cfg(feature = "security")]
        {
            self.source
                .get()
                .and_then(|core| self.readable_image(core, node_id, target, image))
        }
        #[cfg(not(feature = "security"))]
        {
            let _ = (node_id, target);
            Some(image.to_vec())
        }
    }

    /// What the caller reads of the stored image of a changed row, for a change feed. `target`
    /// is the other end when the row is an edge. The image is judged by itself and by the row as
    /// it is now, and the stricter answer holds: an image from before a marking was given holds
    /// the content the marking protects.
    pub fn readable_image(
        &self,
        core: &GraphCore,
        node_id: &str,
        target: Option<&str>,
        image: &[u8],
    ) -> Option<Vec<u8>> {
        use crate::row_sight::RowSight;
        use medulla_graph_core::row_markings::relation_only;
        let Some(target) = target else {
            let now = self.sight_of(core, node_id).unwrap_or(RowSight::Full);
            return match (self.row_sight(core, node_id, image), now) {
                (RowSight::Hidden, _) | (_, RowSight::Hidden) => None,
                (RowSight::IdOnly(withheld), _) | (_, RowSight::IdOnly(withheld)) => {
                    Some(withheld.notice())
                }
                (RowSight::Full, RowSight::Full) => Some(image.to_vec()),
            };
        };
        if !self.row_admitted(core, &Default::default(), node_id, image) {
            return None;
        }
        let ends = [node_id, target].map(|end| self.sight_of(core, end));
        if ends.contains(&Some(RowSight::Hidden)) {
            return None;
        }
        #[cfg(feature = "security")]
        if let Some(record) =
            medulla_isolation::isolation::principal_rows::record_of_edge(node_id, target, image)
        {
            if matches!(self.sight_of(core, &record), None | Some(RowSight::Hidden)) {
                return None;
            }
        }
        let content = ends
            .iter()
            .all(|end| matches!(end, None | Some(RowSight::Full)))
            && medulla_graph_core::row_markings::withheld_by_markings(image, &self.held_markings())
                .is_none();
        Some(if content {
            image.to_vec()
        } else {
            relation_only(image)
        })
    }

    /// Return the original core when RLS is inactive, otherwise a detached,
    /// fully filtered core safe for arbitrary primitive/algorithm reads.
    ///
    /// D-OP-1 / D-OB-20: the filtered core is expensive to build (sort + clone every
    /// visible node/edge, copy every visible embedding — `O(V log V + E log E +
    /// V*d)`), so it is cached per (actor, `GraphCore::version()`) and reused across
    /// repeat calls between writes — see `crate::rls_projection_cache` for the full
    /// rationale. A cache hit returns byte-identical content to a fresh rebuild for
    /// the same (actor, version) pair (proven by
    /// `alice_and_bob_same_tenant_shared_graph_cannot_observe_each_others_rows` and
    /// `project_core_reflects_a_mutation_after_the_previous_projection_was_cached`,
    /// both below) — this amortizes the existing guarantee, it does not relax it.
    pub fn project_core(&self, core: &Arc<GraphCore>) -> Arc<GraphCore> {
        if !self.is_active() {
            return core.clone();
        }
        // `is_active()` is only ever `true` when the `security` feature is compiled
        // in (see its own doc), so the actor field + cache accessors this delegates
        // to — both `security`-gated — are always present past this point. Split
        // into its own `#[cfg]`-gated method rather than inlining `self.actor` here
        // directly: this function itself is NOT `#[cfg]`-gated (it must exist and
        // type-check in a `not(security)` build too, where it is simply dead code
        // behind the early return above).
        self.project_core_active(core)
    }

    /// The cache-checking half of [`Self::project_core`], split out because it
    /// touches the `security`-only `actor` field and cache accessors — see that
    /// method's doc. Only ever called when `is_active()` is `true`.
    #[cfg(feature = "security")]
    fn project_core_active(&self, core: &Arc<GraphCore>) -> Arc<GraphCore> {
        // The key names the tenants that are reached. Building the view would resolve them, and
        // the next read would then ask with another key and build it once more.
        self.resolve_reach(core);
        let actor = self.view_cache_key();
        let current_version = core.version();
        if let Some(cached) = core.cached_projection(&actor, current_version) {
            medulla_kernel::metrics::process().projection_cache_hit();
            return cached;
        }

        // U-142/U-143/U-145 (BUG-130): capture the whole-image generation BEFORE the
        // (potentially slow, unlocked) rebuild starts, not after. A whole-image
        // replacement/clear (`GraphCore::replace_snapshot`/`clear`/`hibernate`) that
        // lands while this build is in flight bumps the generation; `put_cached_projection`
        // then refuses to publish this now-stale result. See
        // `GraphCore::projection_cache_generation`'s doc.
        let generation = core.projection_cache_generation();
        // D-EGP-1 (t1-grounding-0802): time the rebuild a miss triggers — see
        // `medulla_kernel::metrics::KernelMetrics::projection_cache_miss` for why this is the decisive
        // measurement for the RLS-cache-thrash hypothesis.
        let build_started = std::time::Instant::now();
        let projected = self.build_projection(core);
        medulla_kernel::metrics::process()
            .projection_cache_miss(build_started.elapsed().as_secs_f64());
        core.put_cached_projection(actor, current_version, generation, projected.clone());
        projected
    }

    /// Unreachable in practice (`is_active()` is always `false` without `security`,
    /// so `project_core` already returned above) — exists only so `project_core`
    /// type-checks in a `not(security)` build.
    #[cfg(not(feature = "security"))]
    fn project_core_active(&self, core: &Arc<GraphCore>) -> Arc<GraphCore> {
        core.clone()
    }

    /// The single-row sibling of [`Self::filter_view`] (which `build_projection`
    /// uses in bulk): may this authority's actor read the content of `properties_msgpack`? A row
    /// whose markings the request lacks is not readable.
    ///
    /// `build_projection`'s RAM-only `analysis_snapshot()` can never discover a
    /// node `EvictLRU` fully evicted from the live topology (its id is gone from
    /// `topo.node_map`, not merely its properties — see
    /// `GraphCore::evict_resident_nodes`), so a point read that falls back to the
    /// RAW core's `read_through` for such a node (`Method::GetNodeProperties`)
    /// must re-derive the SAME visibility decision `filter_view` would have made,
    /// on exactly that one row, rather than serving it unfiltered.
    ///
    /// `is_schema` (BUG A3, 2026-08-12) is the caller-supplied, DERIVED
    /// TBox/ABox answer for this exact node id (`GraphCore::is_schema_node`) —
    /// this function has no id, only a blob, so it cannot look it up itself;
    /// `row_visibility`'s own `.schema` is always `false` (it no longer
    /// decodes a `_schema` property, which nothing clears on axiom deletion).
    /// See `IsolationLayer::filter_view` for the bulk-path sibling of this
    /// same derivation.
    #[cfg(feature = "security")]
    pub fn can_see_node(&self, properties_msgpack: &[u8], is_schema: bool) -> bool {
        self.agent_admitted(&self.actor, properties_msgpack, is_schema)
            && self.tenant_admits_blob(properties_msgpack)
            && !self.kept_by_another("", properties_msgpack)
            && medulla_graph_core::row_markings::withheld_by_markings(
                properties_msgpack,
                &self.held_markings(),
            )
            .is_none()
    }

    /// Whether the row rules let the agent `other`, who need not be the caller, read this row.
    #[cfg(feature = "security")]
    pub fn agent_reads(&self, other: &str, properties_msgpack: &[u8]) -> bool {
        self.agent_admitted(other, properties_msgpack, false)
            && Reader::Unknown.sees_blob(properties_msgpack)
    }

    /// Without `security` every agent reads every row.
    #[cfg(not(feature = "security"))]
    pub fn agent_reads(&self, _other: &str, _properties_msgpack: &[u8]) -> bool {
        true
    }

    /// Whether the caller may save over the memory document whose stored head is
    /// `properties_msgpack` (MEDULLA-DURABLE-KERNEL-R085.12).
    #[cfg(feature = "security")]
    pub fn may_save_document(&self, properties_msgpack: &[u8]) -> bool {
        self.isolation
            .may_save_document(&self.actor, properties_msgpack)
    }

    /// Without `security` every caller writes every document.
    #[cfg(not(feature = "security"))]
    pub fn may_save_document(&self, _properties_msgpack: &[u8]) -> bool {
        true
    }

    /// The source access gate of a governed source record, the row rules for any other row
    /// (MEDULLA-IDENTITY-R944): what the bulk filter decides for the same row, but for the
    /// stewardship, which goes by the id of the row. The source groups a reference names are read
    /// from the attached graph; without one a group admits nobody.
    #[cfg(feature = "security")]
    fn agent_admitted(&self, agent: &str, properties_msgpack: &[u8], is_schema: bool) -> bool {
        let admitted = || {
            self.isolation.admits_row(
                agent,
                properties_msgpack,
                is_schema,
                &mut || {
                    self.source.get().map_or_else(Arc::default, |core| {
                        Arc::new(crate::rights_rows::source_groups(core, &|agent| {
                            self.isolation.is_system(agent)
                        }))
                    })
                },
                || false,
            )
        };
        let older = self.source.get().is_some_and(|core| core.is_superseded());
        admitted() && (!older || medulla_semantic_index::unreadable::at_present(admitted))
    }

    /// The tenant leg of the point-read gate, the single-row sibling of the one in
    /// [`Self::filter_view`]: a row stamped with another tenant is not readable by a
    /// non-System reader, whichever spelling of the tenant the stamp carries. An unstamped
    /// row is left to the row rules.
    #[cfg(feature = "security")]
    pub(crate) fn tenant_admits_blob(&self, properties_msgpack: &[u8]) -> bool {
        if self.isolation.is_system(&self.actor) {
            return true;
        }
        let Some(carrier) = self.carrier.as_ref() else {
            return true;
        };
        let owner = medulla_types::msgpack::decode_property_value(properties_msgpack)
            .ok()
            .and_then(|value| {
                value
                    .get(medulla_types::tenant_identity::NODE_TENANT_PROPERTY)
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            });
        let tenant = carrier.log_owner().0;
        owner.is_none_or(|owner| {
            // Most rows are of the reader's own tenant, and those need no reach.
            if medulla_types::tenant_identity::same_tenant(&owner, tenant) {
                return true;
            }
            let unresolved = std::collections::BTreeSet::new();
            let reach = match (self.reach.get(), self.source.get()) {
                (Some(reach), _) => reach,
                (None, Some(core)) => self
                    .reach
                    .get_or_init(|| crate::read_scope::tenant_reach_of(core, tenant)),
                (None, None) => &unresolved,
            };
            crate::read_scope::tenant_admits(&owner, tenant, reach)
        })
    }

    /// Unreachable in practice (`is_active()` is always `false` without
    /// `security`, so the projection is never bypassed) — exists only so callers
    /// type-check in a `not(security)` build, mirroring `project_core_active`.
    #[cfg(not(feature = "security"))]
    pub fn can_see_node(&self, _properties_msgpack: &[u8], _is_schema: bool) -> bool {
        true
    }

    /// The actual (expensive) materialization [`Self::project_core_active`] caches. Kept as
    /// its own method so the cache lookup/store bracketing it stays visually obvious
    /// at the call site and so a cache bypass (e.g. a future forced-fresh caller) has
    /// a name to call directly.
    ///
    /// D-EGP-1 (t1-grounding-0802): uses `add_node_no_ledger`/`add_edge_no_ledger`
    /// rather than the ordinary `add_node`/`add_edge`. Construction used to go
    /// through the ordinary mutation helpers, which append synthetic `ADD_*`
    /// records that this method then threw away wholesale (`ledger.lock().clear()`)
    /// because the original ledger cannot be safely row-filtered from its
    /// unstructured string representation, so active RLS serves no ledger rather
    /// than a fabricated or cross-row history. Every one of those records was a
    /// `HexLedger`-formatted (per-byte `write!`) copy of the node/edge's full
    /// property blob — on a live pod this measured as the DOMINANT cost of a cache
    /// miss (`medulla_projection_cache_miss_build_seconds`: 2.4-15s per
    /// miss on a 27,969-node graph). The `_no_ledger` variants skip the format +
    /// hex-encode + ledger-mutex-push entirely; there is no longer a ledger to
    /// clear, and the resulting `GraphCore` is byte-for-byte identical in every
    /// OTHER respect (node_map/graph/node_properties/edge_properties/bloom).
    #[cfg(feature = "security")]
    fn build_projection(&self, core: &Arc<GraphCore>) -> Arc<GraphCore> {
        // An answer made from the copy names the version of the graph it was made from. Read before
        // the snapshot, so it is never too new.
        let version = core.version();
        let mut view = core.analysis_snapshot();
        self.filter_view(&mut view);
        let mut projected = GraphCore::copy_of_version(version);
        projected.kept_until_ms = view.kept_until_ms;
        projected.hidden_units = view.hidden_units;
        projected.tenant_reach = view.tenant_reach.clone();

        // Stable ordering makes serialized projections and adversarial tests
        // deterministic even though the source maps are concurrent hash maps.
        let mut node_ids: Vec<String> = view.node_map.keys().cloned().collect();
        node_ids.sort();
        for node_id in &node_ids {
            let properties = view
                .node_properties
                .get(node_id)
                .map(|value| value.as_ref().clone())
                .unwrap_or_default();
            projected.add_node_no_ledger(node_id.clone(), properties);
            // BUG A3 follow-up (2026-08-12): a fresh `GraphCore::new()` starts
            // with an EMPTY `schema_refs`, so without this, a schema node that
            // legitimately survived `filter_view` above (via the SOURCE
            // core's real TBox membership) would fail RLS again on the very
            // next `analysis_snapshot()` taken of THIS projected core — every
            // read surface that calls `rls.filter_view` a second time against
            // an already-projected core (SQL/UQL, `handlers/query.rs`) would
            // silently re-hide it, exactly reproducing BUG A3's symptom one
            // layer downstream of the fix in `medulla_isolation::isolation`. Mirror the
            // SOURCE core's TBox membership onto the projection for every node
            // that survived filtering; a single ref is enough (the projection
            // is a throwaway, read-only snapshot — never mutated further, so
            // exact refcount fidelity does not matter here).
            if core.is_schema_node(node_id) {
                projected.mark_schema_ref(node_id);
            }
        }

        let mut edge_keys: Vec<(String, String)> = view.edge_properties.keys().cloned().collect();
        edge_keys.sort();
        for (source, target) in edge_keys {
            if let Some(properties) = view.edge_properties.get(&(source.clone(), target.clone())) {
                for property in properties {
                    // Both endpoints survived `filter_view`; failure would indicate
                    // an internally inconsistent snapshot, so simply omit that edge
                    // rather than reintroducing a topology side channel.
                    let _ = projected.add_edge_no_ledger(
                        source.clone(),
                        target.clone(),
                        property.as_ref().clone(),
                    );
                }
            }
        }

        // Semantic search is a row read too. Rebuild only the visible portion so
        // ANN candidates cannot reveal hidden ids or alter result cardinality via a
        // post-hoc serializer filter.
        {
            let source = core.semantic_store.read();
            let mut target = projected.semantic_store.write();
            *target = if source.is_unreadable() {
                source.clone()
            } else {
                source.without_vectors()
            };
            // The embedding of a row is its content: a row whose markings the request lacks has
            // none here, so no neighbour and no score comes from it.
            let held = self.held_markings();
            let withheld = |id: &str| crate::row_sight::lacks_marking(core, id, &held);
            for node_id in node_ids
                .iter()
                .filter(|id| !source.is_unreadable() && !withheld(id))
            {
                if let Some(embedding) = source.get_embedding(node_id) {
                    // `target` starts empty and every embedding copied here comes
                    // from the SAME already-valid, uniform-dimension `source`, so
                    // this cannot legitimately mismatch (CONCEPT:MEDULLA-KG.compute.rank-dim-mismatch-guard,
                    // BUG-007). `build_projection` returns `Arc<GraphCore>` (not a
                    // Result), so a surprise here degrades gracefully — the node is
                    // logged and simply absent from this read's kNN candidates —
                    // rather than panicking a read path over a should-never-happen.
                    if let Err(error) = target.add_embedding(node_id.clone(), embedding) {
                        tracing::warn!(
                            node_id = node_id.as_str(),
                            %error,
                            "RLS projection dropped a node's embedding — source store had an unexpected dimension"
                        );
                    }
                }
            }
            target.keep_awaiting_of(&source, |id| projected.has_node(id) && !withheld(id));
        }

        Arc::new(projected)
    }
}

#[cfg(test)]
mod memory_snapshot_owner_tests {
    use super::memory_snapshot_owner_scope;

    // spec: MEDULLA-DURABLE-KERNEL-R085.4
    #[test]
    fn one_holder_identity_per_document_whoever_writes_it() {
        let scope = memory_snapshot_owner_scope("tenant-a", "doc-1");
        // The router (a caller) and the consumer (the service actor) of one
        // tenant derive the same scope: the holder row is idempotent.
        assert_eq!(scope, memory_snapshot_owner_scope("tenant-a", "doc-1"));
        assert_ne!(scope, memory_snapshot_owner_scope("tenant-b", "doc-1"));
        assert_ne!(scope, memory_snapshot_owner_scope("tenant-a", "doc-2"));
        assert!(scope.starts_with("memory-snapshot-owner:"));
    }
}

#[cfg(all(test, feature = "security"))]
mod reader_key_tests {
    use super::*;

    /// A row judged by its content alone asks its source first, as the copy of the graph does: the
    /// scope the row names opens no record its source closes.
    // spec: MEDULLA-IDENTITY-R944
    #[test]
    fn the_source_of_a_row_decides_before_the_scope_it_names() {
        let context = VerifiedRequestContext::verified_for_test_with_scopes("a", "tenant-a", &[]);
        let reader = GraphReadAuthority::from_verified(&context, &IsolationLayer::new()).unwrap();
        let row = |readers: &[&str]| {
            rmp_serde::to_vec_named(&serde_json::json!({
                "type": "Doc", "_shared_scope": "org", "source_access_public": false,
                "source_access_read_roles": readers,
            }))
            .unwrap()
        };
        let sees = |readers: &[&str]| {
            assert_eq!(
                reader.can_see_node(&row(readers), false),
                reader.agent_reads("a", &row(readers))
            );
            reader.can_see_node(&row(readers), false)
        };
        assert!(!sees(&["somebody"]) && !sees(&[]));
        assert!(sees(&["a"]));
        // A group opens a row only where its members can be read.
        assert!(!sees(&["group:g"]));
        let core = Arc::new(GraphCore::new());
        let group = serde_json::json!({"type": "SourceGroup", "group_id": "g",
            "members": ["a"], "_owner_id": "system"});
        core.add_node(
            "source_group:g".into(),
            rmp_serde::to_vec_named(&group).unwrap(),
        );
        reader.attach_source(&core);
        assert!(
            !sees(&["group:g"]),
            "nobody of the source brought the group in"
        );
    }

    /// The same reader has one key for one set of reached tenants.
    // spec: MEDULLA-IDENTITY-R943
    #[test]
    fn the_key_names_the_tenants_the_reader_reaches() {
        let context = VerifiedRequestContext::verified_for_test_with_scopes("a", "acme", &[]);
        let isolation = IsolationLayer::new();
        let core = Arc::new(GraphCore::new());
        let key = || {
            let reader = GraphReadAuthority::from_verified(&context, &isolation).unwrap();
            reader.attach_source(&core);
            reader.view_cache_key()
        };
        let alone = key();
        let link = serde_json::json!({"node_type": "TenantParent", "tenant": "acme",
            "parent": "parent", "shared": true});
        core.add_node("link".into(), rmp_serde::to_vec_named(&link).unwrap());
        let reaching = key();
        assert_ne!(alone, reaching);
        assert_eq!(reaching, key());
        core.remove_node("link".to_string());
        assert_eq!(alone, key());
    }

    /// Two requests that differ in one part of the reader never meet under one key: one agent
    /// carries several principals, and each has a copy of its own.
    // spec: MEDULLA-IDENTITY-R943
    #[test]
    fn the_tenant_the_markings_and_the_principal_are_each_in_the_key() {
        let isolation = IsolationLayer::new();
        let key = |context: VerifiedRequestContext| {
            let authority = GraphReadAuthority::from_verified(&context, &isolation).unwrap();
            authority.view_cache_key()
        };
        let scoped = VerifiedRequestContext::verified_for_test_with_scopes;
        let plain = key(scoped("a", "tenant-a", &["marking:one"]));
        assert_eq!(plain, key(scoped("a", "tenant-a", &["marking:one"])));
        for other in [
            scoped("a", "tenant-b", &["marking:one"]),
            scoped("a", "tenant-a", &["marking:two"]),
            scoped("a", "tenant-a", &[]),
            scoped("b", "tenant-a", &["marking:one"]),
            VerifiedRequestContext::verified_for_test_as_principal(
                "a",
                "tenant-a",
                &["marking:one"],
            ),
        ] {
            assert_ne!(plain, key(other));
        }
    }
}
