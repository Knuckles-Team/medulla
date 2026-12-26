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

use ScopeClass::{Admin, Approver, Domain, ServiceOnly, User};

/// One registered scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScopeEntry {
    pub scope: &'static str,
    pub class: ScopeClass,
    /// Who declares it: `engine` (capability ledger) or a domain app.
    pub owner: &'static str,
}

const fn entry(scope: &'static str, class: ScopeClass, owner: &'static str) -> ScopeEntry {
    ScopeEntry {
        scope,
        class,
        owner,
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

/// The registry, sorted by scope.
pub const SCOPES: &[ScopeEntry] = &[
    // MEDULLA-UNIFIED-DATA-PLANE-R700.3: register and submit typed actions.
    // MEDULLA-UNIFIED-DATA-PLANE-R792: list the registered actions.
    entry("actions:read", User, "engine"),
    entry("actions:write", User, "engine"),
    entry("admin:backup", Admin, "engine"),
    entry("admin:cluster", Admin, "engine"),
    entry("admin:cluster-read", ServiceOnly, "engine"),
    entry("admin:connector-pack", Admin, "engine"),
    entry("admin:decision-eval", Admin, "engine"),
    entry("admin:decision-fit", Admin, "engine"),
    entry("admin:decision-log", Admin, "engine"),
    entry("admin:fleet-catalog", Admin, "engine"),
    // MEDULLA-IDENTITY-R760.34: a line of the log holds the content of a row.
    entry("admin:ledger", Admin, "engine"),
    entry("admin:outbox", Admin, "engine"),
    entry("admin:policy-evolution-store", Admin, "engine"),
    entry("admin:sqlite-file", Admin, "engine"),
    entry("agent:assemble-read", User, "engine"),
    entry("agent:belief-write", User, "engine"),
    entry("agent:claim-read", User, "engine"),
    entry("agent:claim-write", User, "engine"),
    entry("agent:component-read", User, "engine"),
    entry("agent:component-write", User, "engine"),
    entry("agent:decision-evaluate", User, "engine"),
    entry("agent:decision-read", User, "engine"),
    entry("agent:decision-write", User, "engine"),
    entry("agent:feature-ledger-read", User, "engine"),
    entry("agent:feature-ledger-write", User, "engine"),
    entry("agent:graph-read", User, "engine"),
    entry("agent:graph-write", User, "engine"),
    entry("agent:library-read", User, "engine"),
    entry("agent:library-write", User, "engine"),
    // MEDULLA-DECISION-ENGINE-R653.3: the Loops reads and the single loop-state writer.
    entry("agent:loop-read", User, "engine"),
    entry("agent:loop-write", User, "engine"),
    entry("agent:pack-control", User, "engine"),
    entry("agent:pack-read", User, "engine"),
    entry("agent:template-read", User, "engine"),
    entry("agent:template-write", User, "engine"),
    entry("analytics:worker", ServiceOnly, "engine"),
    entry("approvals:decide", Approver, "graph-os"),
    entry("approvals:read", Approver, "graph-os"),
    entry("architecture:read", User, "engine"),
    entry("architecture:write", User, "engine"),
    entry("asr:transcribe", User, "engine"),
    // MEDULLA-FEDERATED-QUERY-R724: sees a tenant's total schema boundary count.
    entry("audit:operator", Admin, "engine"),
    entry("blob:admin", Admin, "engine"),
    entry("blob:read", User, "engine"),
    entry("blob:write", User, "engine"),
    entry("broker:ack", ServiceOnly, "engine"),
    entry("broker:admin", ServiceOnly, "engine"),
    entry("broker:consume", ServiceOnly, "engine"),
    entry("broker:publish", ServiceOnly, "engine"),
    entry("bus:read", User, "engine"),
    entry("bus:write", User, "engine"),
    entry("capacity:admin", ServiceOnly, "engine"),
    entry("capacity:lease", ServiceOnly, "engine"),
    entry("capacity:read", ServiceOnly, "engine"),
    entry("capacity:throttle", ServiceOnly, "engine"),
    // MEDULLA-TYPED-PACKS-R805.1: approve or reject a data-product access request.
    entry("catalog:access-decide", Domain, "engine"),
    entry("catalog:access-request", User, "engine"),
    entry("catalog:data-product", Domain, "engine"),
    entry("cdc:admin", Admin, "engine"),
    entry("cdc:read", User, "engine"),
    entry("cep:admin", Admin, "engine"),
    entry("cep:read", User, "engine"),
    entry("channel:admin", Admin, "engine"),
    entry("channel:read", User, "engine"),
    entry("channel:write", User, "engine"),
    // MEDULLA-IDENTITY-R004.1: web interface chat history, rows owned by the verified subject.
    entry("chats:own", User, "graph-os"),
    entry("classification:write", User, "engine"),
    entry("cluster:placement-read", User, "engine"),
    entry("cluster:topology-read", User, "engine"),
    entry("compute:datascience", ServiceOnly, "engine"),
    entry("compute:finance", ServiceOnly, "engine"),
    entry("compute:graph-algo", ServiceOnly, "engine"),
    // MEDULLA-IDENTITY-R004.1: user-class reads of blast radius and the cached cluster hierarchy.
    entry("compute:graph-read", User, "engine"),
    entry("compute:numeric", ServiceOnly, "engine"),
    entry("compute:parse", ServiceOnly, "engine"),
    entry("compute:semantic", ServiceOnly, "engine"),
    entry("compute:solve", ServiceOnly, "engine"),
    entry("compute:vision", ServiceOnly, "engine"),
    entry("connector:write-back", ServiceOnly, "engine"),
    entry("connector:write-back-read", ServiceOnly, "engine"),
    // MEDULLA-CONTRACT-R054: the served contract read (method descriptors +
    // scope registry).
    entry("contract:read", User, "engine"),
    entry("dashboard:write", User, "engine"),
    entry("decide:commit", ServiceOnly, "graph-os"),
    entry("distcompute:read", User, "engine"),
    // Catalog-admin (typed-packs research, MEDULLA-DECISION-ENGINE-R097.700), as catalog:data-product.
    entry("domain:pack", Domain, "engine"),
    entry("edge:read", User, "engine"),
    entry("edge:write", User, "engine"),
    // MEDULLA-IDENTITY-R023.16: the tenant observer event log; append is service-only.
    entry("events:read", User, "engine"),
    entry("events:write", ServiceOnly, "engine"),
    entry("explain:read", User, "engine"),
    entry("federation:admin", Admin, "engine"),
    entry("federation:read", User, "engine"),
    entry("finance:admin", Admin, "finance"),
    entry("finance:alerts", Domain, "finance"),
    entry("finance:approve-live-order", Approver, "finance"),
    entry("finance:backfill", Domain, "finance"),
    entry("finance:propose-order", Domain, "finance"),
    entry("finance:read", Domain, "finance"),
    entry("finance:records", Domain, "finance"),
    entry("finance:track", Domain, "finance"),
    entry("fleet:control", Admin, "graph-os"),
    entry("fleet:events", ServiceOnly, "graph-os"),
    entry("fleet:read", User, "graph-os"),
    entry("gap:read", User, "engine"),
    entry("gap:write", User, "engine"),
    entry("glossary:write", User, "engine"),
    entry("governance:approve-schema-repair", Approver, "engine"),
    entry("governance:approve-source-authority", Approver, "engine"),
    entry("governance:propose", Domain, "engine"),
    entry("governance:read", User, "engine"),
    entry("graph:admin", Admin, "engine"),
    entry("graph:read", User, "engine"),
    entry("graph:write", User, "engine"),
    entry("graphlearn:read", User, "engine"),
    entry("graphlearn:write", User, "engine"),
    entry("harness:edit", User, "engine"),
    entry("host:issue-start", ServiceOnly, "graph-os"),
    entry("identity:admin", Admin, "engine"),
    entry("identity:authenticate", ServiceOnly, "engine"),
    // MEDULLA-IDENTITY-R744: a host that signs a request acting under an agent-run delegation.
    entry("identity:delegate", ServiceOnly, "engine"),
    entry("identity:provision", ServiceOnly, "engine"),
    entry("identity:read", Admin, "engine"),
    entry("identity:self", User, "engine"),
    // MEDULLA-UNIFIED-DATA-PLANE-R760.3: served incidents.
    entry("incident:read", User, "engine"),
    entry("incident:write", User, "engine"),
    entry("ingest:read", User, "engine"),
    entry("ingest:write", User, "engine"),
    entry("jobs:read", User, "engine"),
    entry("jobs:write", User, "engine"),
    entry("kg:admin", Admin, "engine"),
    entry("kg:read", User, "engine"),
    entry("kg:write", User, "engine"),
    // MEDULLA-DECISION-ENGINE-R708.3: resolve a knowledge flag and run the curation cycle.
    // MEDULLA-DECISION-ENGINE-R710.3: approve a friction group.
    entry("knowledge:approve", User, "engine"),
    entry("knowledge:curate", User, "engine"),
    // MEDULLA-DECISION-ENGINE-R708.3: raise a knowledge flag.
    entry("knowledge:flag", User, "engine"),
    entry("kv:read", User, "engine"),
    entry("kv:shared:write", User, "engine"),
    entry("kv:write", User, "engine"),
    entry("lane:cleanup", ServiceOnly, "engine"),
    entry("lane:quota", ServiceOnly, "engine"),
    entry("lane:read", User, "engine"),
    entry("lane:reserve", ServiceOnly, "engine"),
    entry("lease:read", ServiceOnly, "engine"),
    entry("lease:write", ServiceOnly, "engine"),
    entry("ledger:admin", Admin, "engine"),
    entry("ledger:write", User, "engine"),
    // MEDULLA-SDLC-R002.3, R002.8: release and deployment records and their reads.
    entry("lifecycle:read", User, "engine"),
    entry("lifecycle:write", User, "engine"),
    entry("loops:control", Admin, "graph-os"),
    entry("loops:read", User, "graph-os"),
    entry("matview:admin", Admin, "engine"),
    entry("matview:read", User, "engine"),
    entry("mcp:admin", Admin, "graph-os"),
    entry("mcp:delegate", User, "graph-os"),
    entry("mcp:discover", User, "graph-os"),
    entry("memory:events", ServiceOnly, "engine"),
    entry("memory:read", User, "engine"),
    entry("memory:write", User, "engine"),
    entry("mining:read", User, "engine"),
    entry("mining:write", User, "engine"),
    entry("modality:read", User, "engine"),
    entry("modality:write", User, "engine"),
    entry("node:admin", Admin, "engine"),
    entry("node:read", User, "engine"),
    entry("node:write", User, "engine"),
    entry("observation:state", User, "engine"),
    // MEDULLA-OBSERVE-R006.1: the runtime introspection read.
    // MEDULLA-OBSERVE-R010.1: the on-demand stack profile.
    entry("observe:profile", Admin, "engine"),
    entry("observe:read", Admin, "engine"),
    // MEDULLA-INGEST-WORKER-R002.14: revise a proposed ontology.
    entry("ontology:propose", User, "engine"),
    entry("ops:admin", Admin, "graph-os"),
    entry("ops:read", Admin, "graph-os"),
    entry("owl:read", User, "engine"),
    entry("participant:read", User, "engine"),
    entry("participant:write", User, "engine"),
    entry("policy:capture-write", Domain, "engine"),
    entry("policy:read", User, "graph-os"),
    entry("profile:write", User, "engine"),
    entry("quality:write", User, "engine"),
    entry("quantum:run", User, "engine"),
    entry("query:cypher", User, "engine"),
    entry("query:decide", User, "engine"),
    entry("query:graphql", User, "engine"),
    entry("query:nl", User, "engine"),
    // MEDULLA-FEDERATED-QUERY-R058.7: record a certified NL correction (`NlQueryCorrect`).
    entry("query:nl:certify", User, "engine"),
    entry("query:read", User, "engine"),
    entry("query:retrieval", User, "engine"),
    entry("query:source-verify", User, "engine"),
    entry("query:sql", User, "engine"),
    entry("query:stream", User, "engine"),
    entry("query:unified", User, "engine"),
    entry("query:write", User, "engine"),
    entry("rbac:approve-elevation", Approver, "engine"),
    entry("rbac:elevation", User, "engine"),
    entry("rbac:elevation-read", User, "engine"),
    entry("rdf:read", User, "engine"),
    entry("rdf:write", User, "engine"),
    entry("reasoning:read", User, "engine"),
    entry("reasoning:run", User, "engine"),
    entry("reasoning:write", User, "engine"),
    entry("record:retire", Admin, "engine"),
    entry("registry:read", User, "engine"),
    entry("registry:write", User, "engine"),
    entry("replication:read", User, "engine"),
    entry("resource:host", ServiceOnly, "engine"),
    entry("resource:read", User, "engine"),
    entry("resource:reserve", ServiceOnly, "engine"),
    entry("retention:run", Admin, "engine"),
    entry("retrieval:feedback", User, "engine"),
    // MEDULLA-IDENTITY-R736: start, pause, resume and cancel a harness run.
    entry("runs:control", User, "engine"),
    entry("scene:read", User, "engine"),
    entry("scene:write", User, "engine"),
    entry("scheduler:admin", Admin, "engine"),
    entry("scheduler:read", User, "engine"),
    entry("schema:projections", User, "engine"),
    entry("security:admin", Admin, "engine"),
    entry("security:audit", Admin, "engine"),
    // AuditAppend: binds to the calling service's verified claims
    // (MEDULLA-DURABLE-KERNEL-R031); a human never writes the operation audit.
    entry("security:audit-write", ServiceOnly, "engine"),
    entry("security:bootstrap", ServiceOnly, "engine"),
    entry("security:check", ServiceOnly, "engine"),
    entry("security:read", User, "graph-os"),
    entry("semantic:binding-read", User, "engine"),
    entry("semantic:binding-write", User, "engine"),
    entry("semantic:source-admit", ServiceOnly, "engine"),
    entry("semantic:stage-claim", ServiceOnly, "engine"),
    entry("semantic:stage-complete", ServiceOnly, "engine"),
    entry("semantic:stage-read", User, "engine"),
    entry("service:admin", Admin, "engine"),
    entry("service:control", User, "engine"),
    // MEDULLA-IDENTITY-R736: browse and search the harness session index.
    entry("sessions:read", User, "engine"),
    // MEDULLA-IDENTITY-R736: add a skill evaluation case.
    entry("skills:author", User, "engine"),
    // MEDULLA-IDENTITY-R736: run, report, calibrate, ablate and decide a canary of a skill.
    entry("skills:eval", User, "engine"),
    // MEDULLA-IDENTITY-R739: review a skill promotion; platform or team review is the reviewer's
    // graph role, not a second scope.
    entry("skills:review", User, "engine"),
    // MEDULLA-FEDERATED-QUERY-R085.2: the native source-query approval issuer.
    entry("source:approve-query", ServiceOnly, "engine"),
    entry("source:ingest", User, "engine"),
    // MEDULLA-INGEST-WORKER-R003.17.1: the stored quarantine evidence read.
    entry("source:quarantine:read", User, "engine"),
    // MEDULLA-INGEST-WORKER-R913.3: the ontology slice read.
    entry("source:read", User, "engine"),
    entry("source:sync", User, "engine"),
    // MEDULLA-INGEST-WORKER-R003.17.1: the stored transcript read.
    entry("source:transcript:read", User, "engine"),
    entry("sparql:read", User, "engine"),
    entry("statechart:write", User, "engine"),
    entry("stewardship:write", User, "engine"),
    entry("stream:admin", Admin, "engine"),
    entry("stream:read", User, "engine"),
    entry("stream:write", User, "engine"),
    entry("swarm:read", User, "graph-os"),
    entry("task:enqueue", User, "engine"),
    entry("task:work", User, "engine"),
    entry("telemetry:derive", ServiceOnly, "telemetry"),
    entry("telemetry:read", User, "graph-os"),
    // MEDULLA-IDENTITY-R737: user class, so a human principal ingests spans of its own sessions.
    entry("telemetry:write", User, "telemetry"),
    entry("timeseries:read", User, "engine"),
    entry("timeseries:write", ServiceOnly, "engine"),
    entry("trace:read", User, "engine"),
    entry("trace:read-content", User, "engine"),
    entry("txn:control", User, "engine"),
    entry("txn:read", User, "engine"),
    entry("txn:write", User, "engine"),
    entry("udf:admin", Admin, "engine"),
    entry("udf:exec", User, "engine"),
    entry("usage:read", User, "graph-os"),
    entry("usage:write", ServiceOnly, "engine"),
    entry("validation:read", User, "engine"),
    entry("viz:render", User, "engine"),
    // MEDULLA-IDENTITY-R743: the door's webhook subscription operations (memory event delivery);
    // domain class, so a person or a service may hold it.
    entry("webhook:manage", Domain, "graph-os"),
    entry("webui:admin", Admin, "graph-os"),
    entry("webui:maintainer", User, "graph-os"),
    entry("webui:reader", User, "graph-os"),
    entry("webui:user", User, "graph-os"),
    entry("work:claim", User, "engine"),
    entry("work:claim-capability", ServiceOnly, "engine"),
    entry("work:delegate", User, "engine"),
    entry("work:offer-write", User, "engine"),
    entry("work:read", User, "engine"),
    entry("work:submit", User, "engine"),
    entry("work:write", User, "engine"),
    // MEDULLA-DURABLE-KERNEL-R074.2: registering a worker and renewing its lease.
    entry("worker:register", User, "engine"),
    entry("workflow:read", User, "engine"),
    // MEDULLA-DECISION-ENGINE-R166.3: the workflow registry.
    entry("workflow:registry", User, "engine"),
    entry("workflow:write", User, "engine"),
    // MEDULLA-IDENTITY-R004.1: web interface workspace files under the configured root.
    entry("workspace:read", User, "graph-os"),
    entry("workspace:write", User, "graph-os"),
    // MEDULLA-IDENTITY-R723: the workstream operations served by the door.
    entry("workstream:read", User, "graph-os"),
    entry("workstream:write", User, "graph-os"),
];

/// The registry entry of `scope`.
pub fn scope_entry(scope: &str) -> Option<&'static ScopeEntry> {
    SCOPES
        .binary_search_by(|entry| entry.scope.cmp(scope))
        .ok()
        .map(|index| &SCOPES[index])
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
}

/// The class name as published (`user`, `domain`, `service-only`,
/// `approver`, `admin`).
pub fn class_name(class: ScopeClass) -> &'static str {
    match class {
        User => "user",
        Domain => "domain",
        ServiceOnly => "service-only",
        Approver => "approver",
        Admin => "admin",
    }
}

#[cfg(test)]
mod tests;
