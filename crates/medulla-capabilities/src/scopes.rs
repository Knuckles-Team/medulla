//! The scope registry: every scope the engine or a domain app authorizes,
//! with its class.
//!
//! This table is the ONE source of truth for scope names. Every capability
//! ledger action and every op-level action must be registered here (the rot
//! test `every_authorized_action_is_registered` fails otherwise); the contract
//! generator publishes it as `contract/scopes.json` (and the packaged
//! `medulla/contract/scopes.json`), from which agent-utilities
//! GENERATES its session-scope allowlist. A hand-maintained list anywhere
//! else is drift.
//!
//! Class rules (enforced by the identity store, `medulla_identity_types::identity`):
//! * `user` / `domain` -- humans and services;
//! * `service-only` -- infrastructure a service executes on a caller's
//!   behalf; never reachable by a human (DECISIONS 2026-09-24 domain scopes);
//! * `approver` -- humans only, only through the scope's built-in group;
//! * `admin` -- humans only.

use {
    medulla_identity_core_types::identity::ScopeClass,
    medulla_identity_core_types::identity::ScopeClassifier,
};

use Coverage::{Kg, KgWrite, Nothing};
use ScopeClass::{Approver, Domain, ServiceOnly, User};

/// One registered scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScopeEntry {
    pub scope: &'static str,
    pub class: ScopeClass,
    /// Who declares it: `engine` (capability ledger) or a domain app.
    pub owner: &'static str,
    /// The aggregate scopes that hold it.
    pub covered_by: Coverage,
}

/// Which aggregate scopes hold a right without naming it. Its own name, a domain wildcard and `*`
/// always do (MEDULLA-IDENTITY-R760.36).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    /// `kg:write`, for a read `kg:read` too, and `kg:admin`.
    Kg,
    /// `kg:write` and `kg:admin`, but never `kg:read`: it changes something the engine holds in
    /// memory only, so its method is no write of the graph.
    KgWrite,
    /// `kg:admin` alone: administration, and every right to decide, approve or delegate.
    Admin,
    /// None of them: it releases money, lets one identity act for another, or widens what one
    /// call may see or drop, and is asked by its own name.
    Nothing,
}

impl Coverage {
    /// The aggregate scopes that hold the right, as the catalogue publishes them.
    pub fn names(self) -> &'static [&'static str] {
        match self {
            Self::Kg => &["kg:read", "kg:write", "kg:admin"],
            Self::KgWrite => &["kg:write", "kg:admin"],
            Self::Admin => &["kg:admin"],
            Self::Nothing => &[],
        }
    }
}

const fn entry(
    scope: &'static str,
    class: ScopeClass,
    owner: &'static str,
    covered_by: Coverage,
) -> ScopeEntry {
    ScopeEntry {
        scope,
        class,
        owner,
        covered_by,
    }
}

/// Approver-class scopes and the one built-in group that confers each.
pub const APPROVER_GROUPS: &[(&str, &str)] = &[
    ("rbac:approve-elevation", "elevation-approvers"),
    ("finance:approve-live-order", "live-order-approvers"),
    ("governance:approve-schema-repair", "schema-approvers"),
    (
        "governance:approve-source-authority",
        "source-authority-approvers",
    ),
    ("approvals:decide", "action-approvers"),
    ("approvals:read", "action-approvers"),
];

/// The rights to approve something. No delegation holds one of them, so no run approves in the
/// name of its person (MEDULLA-IDENTITY-R760.40).
pub const APPROVING: &[&str] = &[
    "approvals:decide",
    "catalog:access-decide",
    "finance:approve-live-order",
    "governance:approve-schema-repair",
    "governance:approve-source-authority",
    "knowledge:approve",
    "rbac:approve-elevation",
    "skills:review",
];

/// The registry, sorted by scope.
pub const SCOPES: &[ScopeEntry] = &[
    // MEDULLA-UNIFIED-DATA-PLANE-R700.3: register and submit typed actions.
    // MEDULLA-UNIFIED-DATA-PLANE-R792: list the registered actions.
    entry("actions:read", User, "engine", Kg),
    entry("actions:write", User, "engine", Kg),
    entry("admin:backup", ScopeClass::Admin, "engine", Coverage::Admin),
    entry(
        "admin:cluster",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("admin:cluster-read", ServiceOnly, "engine", Coverage::Admin),
    entry(
        "admin:connector-pack",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "admin:decision-catalog",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "admin:decision-eval",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "admin:decision-fit",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "admin:decision-head",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "admin:decision-log",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "admin:decision-policy",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "admin:fleet-catalog",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    // MEDULLA-IDENTITY-R760.34: a line of the log holds the content of a row.
    entry("admin:ledger", ScopeClass::Admin, "engine", Coverage::Admin),
    entry(
        "admin:model-policy-register",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("admin:outbox", ScopeClass::Admin, "engine", Coverage::Admin),
    entry(
        "admin:policy-capability",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "admin:policy-evaluation-write",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "admin:policy-evolution-store",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "admin:sqlite-file",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "admin:training-run-write",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("agent:assemble-read", User, "engine", Kg),
    entry("agent:belief-write", User, "engine", Kg),
    entry("agent:claim-read", User, "engine", Kg),
    entry("agent:claim-write", User, "engine", Kg),
    entry("agent:component-read", User, "engine", Kg),
    entry("agent:component-write", User, "engine", Kg),
    entry("agent:decision-evaluate", User, "engine", Kg),
    entry("agent:decision-read", User, "engine", Kg),
    entry("agent:decision-write", User, "engine", Kg),
    entry("agent:feature-ledger-read", User, "engine", Kg),
    entry("agent:feature-ledger-write", User, "engine", Kg),
    entry("agent:graph-read", User, "engine", Kg),
    entry("agent:graph-write", User, "engine", Kg),
    entry("agent:library-read", User, "engine", Kg),
    entry("agent:library-write", User, "engine", Kg),
    // MEDULLA-DECISION-ENGINE-R653.3: the Loops reads and the single loop-state writer.
    entry("agent:loop-read", User, "engine", Kg),
    entry("agent:loop-write", User, "engine", Kg),
    entry("agent:pack-control", User, "engine", Kg),
    entry("agent:pack-read", User, "engine", Kg),
    entry("agent:template-read", User, "engine", Kg),
    entry("agent:template-write", User, "engine", Kg),
    entry("analytics:worker", ServiceOnly, "engine", Kg),
    entry("approvals:decide", Approver, "graph-os", Coverage::Admin),
    entry("approvals:read", Approver, "graph-os", Coverage::Admin),
    entry("architecture:read", User, "engine", Kg),
    entry("architecture:write", User, "engine", Kg),
    entry("asr:transcribe", User, "engine", Kg),
    // MEDULLA-FEDERATED-QUERY-R724: sees a tenant's total schema boundary count.
    entry(
        "audit:operator",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("blob:admin", ScopeClass::Admin, "engine", Coverage::Admin),
    entry("blob:read", User, "engine", Kg),
    entry("blob:write", User, "engine", Kg),
    entry("broker:ack", ServiceOnly, "engine", Kg),
    entry("broker:admin", ServiceOnly, "engine", Coverage::Admin),
    entry("broker:consume", ServiceOnly, "engine", Kg),
    entry("broker:publish", ServiceOnly, "engine", Kg),
    entry("bus:read", User, "engine", Kg),
    entry("bus:write", User, "engine", Kg),
    entry("capacity:admin", ServiceOnly, "engine", Coverage::Admin),
    entry("capacity:lease", ServiceOnly, "engine", Kg),
    entry("capacity:read", ServiceOnly, "engine", Kg),
    entry("capacity:read:aggregate", ServiceOnly, "engine", Nothing),
    entry("capacity:throttle", ServiceOnly, "engine", Kg),
    // MEDULLA-TYPED-PACKS-R805.1: approve or reject a data-product access request.
    entry("catalog:access-decide", Domain, "engine", Coverage::Admin),
    entry("catalog:access-request", User, "engine", Kg),
    entry("catalog:data-product", Domain, "engine", Kg),
    entry(
        "catalog:usage:principals",
        ScopeClass::Admin,
        "engine",
        Nothing,
    ),
    entry("cdc:admin", ScopeClass::Admin, "engine", Coverage::Admin),
    entry("cdc:read", User, "engine", Kg),
    entry("cep:admin", ScopeClass::Admin, "engine", Coverage::Admin),
    entry("cep:read", User, "engine", Kg),
    entry(
        "channel:admin",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("channel:read", User, "engine", Kg),
    entry("channel:write", User, "engine", Kg),
    // MEDULLA-IDENTITY-R004.1: web interface chat history, rows owned by the verified subject.
    entry("chats:own", User, "graph-os", Kg),
    entry("classification:write", User, "engine", Kg),
    entry("cluster:placement-read", User, "engine", Kg),
    entry("cluster:topology-read", User, "engine", Kg),
    entry("compute:datascience", ServiceOnly, "engine", Kg),
    entry("compute:finance", ServiceOnly, "engine", Kg),
    entry("compute:graph-algo", ServiceOnly, "engine", Kg),
    // MEDULLA-IDENTITY-R004.1: user-class reads of blast radius and the cached cluster hierarchy.
    entry("compute:graph-read", User, "engine", Kg),
    entry("compute:numeric", ServiceOnly, "engine", Kg),
    entry("compute:parse", ServiceOnly, "engine", Kg),
    entry("compute:semantic", ServiceOnly, "engine", Kg),
    entry("compute:solve", ServiceOnly, "engine", Kg),
    entry("compute:vision", ServiceOnly, "engine", Kg),
    // A host asks which catalog authority it is bound to.
    entry("connector:catalog-attest", ServiceOnly, "engine", Kg),
    entry("connector:write-back", ServiceOnly, "engine", Kg),
    entry("connector:write-back-read", ServiceOnly, "engine", Kg),
    // MEDULLA-CONTRACT-R054: the served contract read (method descriptors +
    // scope registry).
    entry("contract:read", User, "engine", Kg),
    entry("dashboard:write", User, "engine", Kg),
    entry("decide:commit", ServiceOnly, "graph-os", Kg),
    entry("distcompute:read", User, "engine", Kg),
    // Catalog-admin (typed-packs research, MEDULLA-DECISION-ENGINE-R097.700), as catalog:data-product.
    entry("domain:pack", Domain, "engine", Kg),
    entry("edge:read", User, "engine", Kg),
    entry("edge:write", User, "engine", Kg),
    // MEDULLA-IDENTITY-R023.16: the tenant observer event log; append is service-only.
    entry("events:read", User, "engine", Kg),
    entry("events:write", ServiceOnly, "engine", Kg),
    entry("explain:read", User, "engine", Kg),
    entry(
        "federation:admin",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("federation:read", User, "engine", Kg),
    entry(
        "finance:admin",
        ScopeClass::Admin,
        "finance",
        Coverage::Admin,
    ),
    entry("finance:alerts", Domain, "finance", Kg),
    entry("finance:approve-live-order", Approver, "finance", Nothing),
    entry("finance:backfill", Domain, "finance", Kg),
    entry("finance:propose-order", Domain, "finance", Kg),
    entry("finance:read", Domain, "finance", Kg),
    entry("finance:records", Domain, "finance", Kg),
    entry("finance:track", Domain, "finance", Kg),
    entry(
        "fleet:control",
        ScopeClass::Admin,
        "graph-os",
        Coverage::Admin,
    ),
    entry("fleet:events", ServiceOnly, "graph-os", Kg),
    entry("fleet:read", User, "graph-os", Kg),
    entry("gap:read", User, "engine", Kg),
    entry("gap:write", User, "engine", Kg),
    entry("glossary:write", User, "engine", Kg),
    entry(
        "governance:approve-schema-repair",
        Approver,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "governance:approve-source-authority",
        Approver,
        "engine",
        Coverage::Admin,
    ),
    entry("governance:propose", Domain, "engine", Kg),
    entry("governance:read", User, "engine", Kg),
    entry("graph:admin", ScopeClass::Admin, "engine", Coverage::Admin),
    entry("graph:read", User, "engine", Kg),
    entry("graph:write", User, "engine", Kg),
    entry("graphlearn:read", User, "engine", Kg),
    entry("graphlearn:write", User, "engine", Kg),
    entry("harness:edit", User, "engine", Kg),
    entry("host:issue-start", ServiceOnly, "graph-os", Kg),
    entry(
        "identity:admin",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("identity:authenticate", ServiceOnly, "engine", Kg),
    // MEDULLA-IDENTITY-R744: a host that signs a request acting under an agent-run delegation.
    entry("identity:delegate", ServiceOnly, "engine", Nothing),
    entry("identity:provision", ServiceOnly, "engine", Kg),
    entry(
        "identity:read",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("identity:self", User, "engine", Kg),
    // MEDULLA-UNIFIED-DATA-PLANE-R760.3: served incidents.
    entry("incident:read", User, "engine", Kg),
    entry("incident:write", User, "engine", Kg),
    entry("ingest:read", User, "engine", Kg),
    entry("ingest:write", User, "engine", Kg),
    entry("jobs:read", User, "engine", Kg),
    entry("jobs:write", User, "engine", Kg),
    entry("kg:admin", ScopeClass::Admin, "engine", Coverage::Admin),
    entry("kg:read", User, "engine", Kg),
    entry("kg:write", User, "engine", Kg),
    // MEDULLA-DECISION-ENGINE-R708.3: resolve a knowledge flag and run the curation cycle.
    // MEDULLA-DECISION-ENGINE-R710.3: approve a friction group.
    entry("knowledge:approve", User, "engine", Coverage::Admin),
    entry("knowledge:curate", User, "engine", Kg),
    // MEDULLA-DECISION-ENGINE-R708.3: raise a knowledge flag.
    entry("knowledge:flag", User, "engine", Kg),
    entry("kv:read", User, "engine", Kg),
    entry("kv:shared:write", User, "engine", Coverage::Admin),
    entry("kv:write", User, "engine", Kg),
    entry("lane:cleanup", ServiceOnly, "engine", Kg),
    entry("lane:quota", ServiceOnly, "engine", Kg),
    entry("lane:read", User, "engine", Kg),
    entry("lane:reserve", ServiceOnly, "engine", Kg),
    entry("lease:read", ServiceOnly, "engine", Kg),
    entry("lease:write", ServiceOnly, "engine", Kg),
    entry("ledger:admin", ScopeClass::Admin, "engine", Coverage::Admin),
    entry("ledger:write", User, "engine", Kg),
    // MEDULLA-SDLC-R002.3, R002.8: release and deployment records and their reads.
    entry("lifecycle:read", User, "engine", Kg),
    entry("lifecycle:write", User, "engine", Kg),
    entry(
        "loops:control",
        ScopeClass::Admin,
        "graph-os",
        Coverage::Admin,
    ),
    entry("loops:read", User, "graph-os", Kg),
    entry(
        "matview:admin",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("matview:read", User, "engine", Kg),
    entry("mcp:admin", ScopeClass::Admin, "graph-os", Coverage::Admin),
    entry("mcp:delegate", User, "graph-os", Coverage::Admin),
    entry("mcp:discover", User, "graph-os", Kg),
    entry("memory:events", ServiceOnly, "engine", Kg),
    entry("memory:read", User, "engine", Kg),
    entry("memory:write", User, "engine", Kg),
    entry("mining:read", User, "engine", Kg),
    entry("mining:write", User, "engine", Kg),
    entry("modality:read", User, "engine", Kg),
    entry("modality:write", User, "engine", Kg),
    entry("node:admin", ScopeClass::Admin, "engine", Coverage::Admin),
    entry("node:read", User, "engine", Kg),
    entry("node:write", User, "engine", Kg),
    entry("observation:state", User, "engine", Kg),
    // MEDULLA-OBSERVE-R006.1: the runtime introspection read.
    // MEDULLA-OBSERVE-R010.1: the on-demand stack profile.
    entry(
        "observe:profile",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("observe:read", ScopeClass::Admin, "engine", Coverage::Admin),
    // MEDULLA-INGEST-WORKER-R002.14: revise a proposed ontology.
    entry("ontology:propose", User, "engine", Kg),
    entry("ops:admin", ScopeClass::Admin, "graph-os", Coverage::Admin),
    entry("ops:read", ScopeClass::Admin, "graph-os", Coverage::Admin),
    entry("owl:read", User, "engine", Kg),
    entry("participant:read", User, "engine", Kg),
    entry("participant:write", User, "engine", Kg),
    entry("policy:capture-write", Domain, "engine", Kg),
    entry("policy:read", User, "graph-os", Kg),
    entry("profile:write", User, "engine", Kg),
    entry("quality:write", User, "engine", Kg),
    entry("quantum:run", User, "engine", Kg),
    entry("query:cypher", User, "engine", Kg),
    entry("query:decide", User, "engine", Kg),
    entry("query:graphql", User, "engine", Kg),
    entry("query:nl", User, "engine", Kg),
    // MEDULLA-FEDERATED-QUERY-R058.7: record a certified NL correction (`NlQueryCorrect`).
    entry("query:nl:certify", User, "engine", Coverage::Admin),
    entry("query:read", User, "engine", Kg),
    entry("query:retrieval", User, "engine", Kg),
    entry("query:source-verify", User, "engine", Kg),
    entry("query:sql", User, "engine", Kg),
    entry("query:stream", User, "engine", Kg),
    entry("query:unified", User, "engine", Kg),
    entry("query:write", User, "engine", Kg),
    entry(
        "rbac:approve-elevation",
        Approver,
        "engine",
        Coverage::Admin,
    ),
    entry("rbac:elevation", User, "engine", Coverage::Admin),
    entry("rbac:elevation-read", User, "engine", Kg),
    entry("rdf:read", User, "engine", Kg),
    entry("rdf:write", User, "engine", Kg),
    entry("reasoning:read", User, "engine", Kg),
    entry("reasoning:run", User, "engine", Kg),
    entry("reasoning:write", User, "engine", Kg),
    entry(
        "record:retire",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("registry:read", User, "engine", Kg),
    entry("registry:write", User, "engine", Kg),
    entry("replication:read", User, "engine", Kg),
    // Raising the budget of an enrichment releases money: a person asks it by its own name.
    entry(
        "repository:enrichment:budget:top_up",
        ScopeClass::Admin,
        "engine",
        Nothing,
    ),
    entry(
        "repository:enrichment:submit",
        ServiceOnly,
        "engine",
        Nothing,
    ),
    // MEDULLA-IDENTITY-R760.37: end a running query of one's own.
    entry("request:cancel", User, "engine", KgWrite),
    entry("resource:host", ServiceOnly, "engine", Kg),
    entry("resource:read", User, "engine", Kg),
    entry("resource:read:aggregate", ServiceOnly, "engine", Nothing),
    entry("resource:reserve", ServiceOnly, "engine", Kg),
    entry(
        "retention:run",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("retrieval:feedback", User, "engine", Kg),
    // MEDULLA-IDENTITY-R736: start, pause, resume and cancel a harness run.
    entry("runs:control", User, "engine", Coverage::Admin),
    entry("scene:read", User, "engine", Kg),
    entry("scene:write", User, "engine", Kg),
    entry(
        "scheduler:admin",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("scheduler:read", User, "engine", Kg),
    entry("schema:projections", User, "engine", Kg),
    entry(
        "security:admin",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry(
        "security:audit",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    // AuditAppend: binds to the calling service's verified claims
    // (MEDULLA-DURABLE-KERNEL-R031); a human never writes the operation audit.
    entry(
        "security:audit-write",
        ServiceOnly,
        "engine",
        Coverage::Admin,
    ),
    entry("security:bootstrap", ServiceOnly, "engine", Coverage::Admin),
    entry("security:check", ServiceOnly, "engine", Coverage::Admin),
    entry("security:read", User, "graph-os", Coverage::Admin),
    entry("semantic:binding-read", User, "engine", Kg),
    entry("semantic:binding-write", User, "engine", Kg),
    entry("semantic:source-admit", ServiceOnly, "engine", Kg),
    entry("semantic:stage-claim", ServiceOnly, "engine", Kg),
    entry("semantic:stage-complete", ServiceOnly, "engine", Kg),
    entry("semantic:stage-read", User, "engine", Kg),
    entry(
        "service:admin",
        ScopeClass::Admin,
        "engine",
        Coverage::Admin,
    ),
    entry("service:control", User, "engine", Coverage::Admin),
    // MEDULLA-IDENTITY-R760.37: the state of the whole installation.
    entry("service:read", User, "engine", Coverage::Admin),
    // MEDULLA-IDENTITY-R736: browse and search the harness session index.
    entry("sessions:read", User, "engine", Kg),
    // MEDULLA-IDENTITY-R736: add a skill evaluation case.
    entry("skills:author", User, "engine", Kg),
    // MEDULLA-IDENTITY-R736: run, report, calibrate, ablate and decide a canary of a skill.
    entry("skills:eval", User, "engine", Kg),
    // MEDULLA-IDENTITY-R739: review a skill promotion; platform or team review is the reviewer's
    // graph role, not a second scope.
    entry("skills:review", User, "engine", Kg),
    // MEDULLA-FEDERATED-QUERY-R085.2: the native source-query approval issuer.
    entry(
        "source:approve-query",
        ServiceOnly,
        "engine",
        Coverage::Admin,
    ),
    entry("source:ingest", User, "engine", Kg),
    // MEDULLA-INGEST-WORKER-R003.17.1: the stored quarantine evidence read.
    entry("source:quarantine:read", User, "engine", Kg),
    // MEDULLA-INGEST-WORKER-R913.3: the ontology slice read.
    entry("source:read", User, "engine", Coverage::Admin),
    entry("source:reconcile-empty", ServiceOnly, "engine", Nothing),
    entry(
        "source:reconcile:override",
        ScopeClass::Admin,
        "engine",
        Nothing,
    ),
    entry("source:sync", User, "engine", Kg),
    // MEDULLA-INGEST-WORKER-R003.17.1: the stored transcript read.
    entry("source:transcript:read", User, "engine", Kg),
    entry("sparql:read", User, "engine", Kg),
    entry("statechart:write", User, "engine", Kg),
    entry("stewardship:write", User, "engine", Coverage::Admin),
    entry("stream:admin", ScopeClass::Admin, "engine", Coverage::Admin),
    entry("stream:read", User, "engine", Kg),
    entry("stream:write", User, "engine", Kg),
    entry("swarm:read", User, "graph-os", Kg),
    entry("task:enqueue", User, "engine", Kg),
    entry("task:work", User, "engine", Kg),
    entry("telemetry:derive", ServiceOnly, "telemetry", Kg),
    entry("telemetry:read", User, "graph-os", Kg),
    // MEDULLA-IDENTITY-R737: user class, so a human principal ingests spans of its own sessions.
    entry("telemetry:write", User, "telemetry", Kg),
    entry("timeseries:read", User, "engine", Kg),
    entry("timeseries:write", ServiceOnly, "engine", Kg),
    entry("trace:read", User, "engine", Kg),
    entry("trace:read-content", User, "engine", Kg),
    entry("txn:control", User, "engine", Coverage::Admin),
    entry("txn:read", User, "engine", Kg),
    entry("txn:write", User, "engine", Kg),
    entry("udf:admin", ScopeClass::Admin, "engine", Coverage::Admin),
    entry("udf:exec", User, "engine", KgWrite),
    entry("usage:read", User, "graph-os", Kg),
    entry("usage:write", ServiceOnly, "engine", Kg),
    entry("validation:read", User, "engine", Kg),
    entry("viz:render", User, "engine", Kg),
    // MEDULLA-IDENTITY-R743: the door's webhook subscription operations (memory event delivery);
    // domain class, so a person or a service may hold it.
    entry("webhook:manage", Domain, "graph-os", Kg),
    entry(
        "webui:admin",
        ScopeClass::Admin,
        "graph-os",
        Coverage::Admin,
    ),
    entry("webui:maintainer", User, "graph-os", Kg),
    entry("webui:reader", User, "graph-os", Kg),
    entry("webui:user", User, "graph-os", Kg),
    entry("work:claim", User, "engine", Kg),
    entry("work:claim-capability", ServiceOnly, "engine", Kg),
    entry("work:delegate", User, "engine", Coverage::Admin),
    entry("work:offer-write", User, "engine", Kg),
    entry("work:read", User, "engine", Kg),
    entry("work:submit", User, "engine", Kg),
    entry("work:write", User, "engine", Kg),
    // MEDULLA-DURABLE-KERNEL-R074.2: registering a worker and renewing its lease.
    entry("worker:register", User, "engine", KgWrite),
    entry("workflow:read", User, "engine", Kg),
    // MEDULLA-DECISION-ENGINE-R166.3: the workflow registry.
    entry("workflow:registry", User, "engine", Kg),
    entry("workflow:write", User, "engine", Kg),
    // MEDULLA-IDENTITY-R004.1: web interface workspace files under the configured root.
    entry("workspace:read", User, "graph-os", Kg),
    entry("workspace:write", User, "graph-os", Kg),
    // MEDULLA-IDENTITY-R723: the workstream operations served by the door.
    entry("workstream:read", User, "graph-os", Kg),
    entry("workstream:write", User, "graph-os", Kg),
];

/// The registry entry of `scope`.
pub fn scope_entry(scope: &str) -> Option<&'static ScopeEntry> {
    SCOPES
        .binary_search_by(|entry| entry.scope.cmp(scope))
        .ok()
        .map(|index| &SCOPES[index])
}

/// Which aggregate scopes hold `scope`. A right nobody registered is held by its own name only.
pub fn covered_by(scope: &str) -> Coverage {
    scope_entry(scope).map_or(Nothing, |entry| entry.covered_by)
}

/// The right that holds `scope` beside its own name (MEDULLA-IDENTITY-R760.37): who may interfere
/// with the installation may look at it, and who reads every identity reads their own.
pub fn held_by(scope: &str) -> Option<&'static str> {
    match scope {
        "service:read" => Some("service:control"),
        "identity:self" => Some("identity:read"),
        _ => None,
    }
}

/// The registry as the identity store consumes it.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScopeRegistry;

impl ScopeClassifier for ScopeRegistry {
    fn class_of(&self, scope: &str) -> Option<ScopeClass> {
        scope_entry(scope).map(|entry| entry.class)
    }

    fn approver_group_of(&self, scope: &str) -> Option<&'static str> {
        APPROVER_GROUPS
            .iter()
            .find(|(approver, _)| *approver == scope)
            .map(|(_, group)| *group)
    }

    fn approves(&self, scope: &str) -> bool {
        let domain = scope
            .strip_suffix('*')
            .filter(|domain| domain.ends_with(':'));
        APPROVING
            .iter()
            .any(|right| *right == scope || domain.is_some_and(|domain| right.starts_with(domain)))
    }
}

/// The class name as published (`user`, `domain`, `service-only`,
/// `approver`, `admin`).
pub fn class_name(class: ScopeClass) -> &'static str {
    match class {
        User => "user",
        Domain => "domain",
        ServiceOnly => "service-only",
        Approver => "approver",
        ScopeClass::Admin => "admin",
    }
}

#[cfg(test)]
mod tests;
