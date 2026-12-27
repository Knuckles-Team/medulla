//! Governed changes (EH-560): a reserved control-lease family whose approval
//! EG proves two-person.
//!
//! A generic `action.approval` control lease can be created and approved by
//! anyone holding lease-write, so EG cannot tell whether a second person
//! approved it. A governed change can: the proposal, the approval and the
//! consumption are EG transitions with EG-enforced rules --
//!
//! * **reserved kinds** -- every kind is `governed.<name>`, registered in
//!   [`GOVERNED_KINDS`] with its proposer and approver scopes; the generic
//!   `IssueControlLease` refuses the `governed.` prefix outright;
//! * **two-person** -- the approver holds the kind's EXACT approver scope,
//!   acts directly (never through a delegation chain) and shares no identity
//!   (principal, effective agent or delegation hop) with the proposer;
//! * **exact digest binding** -- a proposal names a `target` and the digest of
//!   the exact candidate; the approval names that digest, and the consumer
//!   must present the same kind, target and digest;
//! * **single use, bounded time** -- an approval is consumed at most once and
//!   only inside its window; nothing extends a window.
//!
//! Schema repair (`governed.schema-repair`) is the first consumer.

use std::collections::{BTreeMap, BTreeSet};

use medulla_types_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};
use serde::{Deserialize, Serialize};

use {
    medulla_identity_core_types::identity::AuditRecord,
    medulla_identity_core_types::identity::AuditTrail,
    medulla_identity_core_types::identity::IdentityEvent,
};

/// Prefix of every governed kind; reserved against generic control leases.
pub const GOVERNED_KIND_PREFIX: &str = "governed.";
/// The schema-repair kind (the first consumer).
pub const SCHEMA_REPAIR_KIND: &str = "governed.schema-repair";
/// The source-authority kind (MEDULLA-SRC-AUTH-R003): operator approval only;
/// connectors propose.
pub const SOURCE_AUTHORITY_KIND: &str = "governed.source-authority";
/// Prefix of the approval reference a source-authority attach names: the
/// governed change it spends, not a control lease (MEDULLA-SRC-AUTH-R003.3).
pub const GOVERNED_APPROVAL_REF_PREFIX: &str = "governed-change:";
/// Prefix of the graph node that records a governed approval as spent
/// (`approval-spent:<change_id>`).
pub const APPROVAL_SPENT_NODE_PREFIX: &str = "approval-spent:";

/// The approval reference naming governed change `change_id`.
pub fn governed_approval_ref(change_id: &str) -> String {
    format!("{GOVERNED_APPROVAL_REF_PREFIX}{change_id}")
}

/// The change id a governed approval reference names, if it is one.
pub fn governed_change_of_ref(approval_ref: &str) -> Option<&str> {
    approval_ref
        .strip_prefix(GOVERNED_APPROVAL_REF_PREFIX)
        .filter(|change_id| !change_id.is_empty())
}
/// Every governed kind: `(kind, proposer scope, approver scope)`.
pub const GOVERNED_KINDS: [(&str, &str, &str); 2] = [
    (
        SCHEMA_REPAIR_KIND,
        "governance:propose",
        "governance:approve-schema-repair",
    ),
    (
        SOURCE_AUTHORITY_KIND,
        "governance:propose",
        "governance:approve-source-authority",
    ),
];
/// Read scope for `get`/`list`.
pub const GOVERNANCE_READ_SCOPE: &str = "governance:read";
/// Longest proposal and approval windows (the control-lease span cap).
pub const MAX_GOVERNED_WINDOW_MS: u64 = medulla_types::lease_vocab::MAX_CONTROL_LEASE_SPAN_MS;
/// Most changes (live and recently ended) one ledger holds.
pub const MAX_GOVERNED_CHANGES: usize = 1024;
/// How long an ended change stays on record (its id cannot be reused).
pub const GOVERNED_RETENTION_MS: u64 = 24 * 60 * 60 * 1000;
const MAX_TEXT: usize = 1024;

/// The scopes a kind names, or `None` for an unregistered kind.
pub fn kind_scopes(kind: &str) -> Option<(&'static str, &'static str)> {
    GOVERNED_KINDS
        .iter()
        .find(|(name, _, _)| *name == kind)
        .map(|(_, propose, approve)| (*propose, *approve))
}

/// Who acted, stamped from the verified request context at the boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GovernedActor {
    pub agent_id: String,
    /// The actor's verified tenant, stamped from the verified request context.
    pub tenant: String,
    /// One-way ids of the principal, the effective agent and every
    /// delegation hop (sorted, unique) -- the two-person comparison set.
    pub parties: Vec<String>,
    pub delegated: bool,
    /// The actor's exact `governance:*` scopes.
    pub scopes: BTreeSet<String>,
}

impl GovernedActor {
    /// Build an actor from raw verified identities (hashed, never stored).
    pub fn from_identities<'a>(
        agent_id: &'a str,
        tenant: &str,
        identities: impl IntoIterator<Item = &'a str>,
        delegated: bool,
        scopes: BTreeSet<String>,
    ) -> Self {
        let mut parties: Vec<String> = identities
            .into_iter()
            .chain(std::iter::once(agent_id))
            .map(medulla_identity_types::rbac_elevation::party_id)
            .collect();
        parties.sort();
        parties.dedup();
        Self {
            agent_id: agent_id.to_string(),
            tenant: tenant.to_string(),
            parties,
            delegated,
            scopes,
        }
    }

    fn shares_party(&self, parties: &[String]) -> bool {
        self.parties
            .iter()
            .any(|party| parties.binary_search(party).is_ok())
    }
}

/// Where a change is in its one-way lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum GovernedStatus {
    Proposed,
    Approved,
    Consumed,
    Revoked,
    Expired,
}

// MEDULLA-IDENTITY-R720.1 — GovernedStatus::apply is the one assign site.
// GovernedChangeMachine: the row's edge table. The ontology test compares it with state-machines-v1.ttl.
/// An event of `GovernedChangeMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GovernedEvent {
    /// The `Approve` event.
    Approve,
    /// The `Revoke` event.
    Revoke,
    /// The `Lapse` event.
    Lapse,
    /// The `Consume` event.
    Consume,
}

impl MachineState for GovernedStatus {
    fn stored(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Approved => "approved",
            Self::Consumed => "consumed",
            Self::Revoked => "revoked",
            Self::Expired => "expired",
        }
    }
}

impl MachineEvent for GovernedEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Approve => "Approve",
            Self::Revoke => "Revoke",
            Self::Lapse => "Lapse",
            Self::Consume => "Consume",
        }
    }
}

/// Guard of `GovernedChangeMachine`: the digest matches and the approver is authorized.
pub const GOVERNED_CHANGE_GUARD_DIGEST_MATCHES_APPROVER_AUTHORIZED: &str =
    "DigestMatchesApproverAuthorized";
/// Guard of `GovernedChangeMachine`: the actor is authorized.
pub const GOVERNED_CHANGE_GUARD_ACTOR_AUTHORIZED: &str = "ActorAuthorized";
/// Guard of `GovernedChangeMachine`: the window has elapsed.
pub const GOVERNED_CHANGE_GUARD_WINDOW_ELAPSED: &str = "WindowElapsed";
/// Guard of `GovernedChangeMachine`: the digest matches and the approval window is live.
pub const GOVERNED_CHANGE_GUARD_DIGEST_MATCHES_WINDOW_LIVE: &str = "DigestMatchesWindowLive";

/// `GovernedChangeMachine`: the closed edge table. Every other pair of state and event is refused.
pub static GOVERNED_CHANGE_MACHINE: MachineDef<GovernedStatus, GovernedEvent, &'static str> =
    MachineDef {
        name: "GovernedChangeMachine",
        states: &[
            GovernedStatus::Proposed,
            GovernedStatus::Approved,
            GovernedStatus::Consumed,
            GovernedStatus::Revoked,
            GovernedStatus::Expired,
        ],
        initial: GovernedStatus::Proposed,
        terminals: &[
            GovernedStatus::Consumed,
            GovernedStatus::Revoked,
            GovernedStatus::Expired,
        ],
        events: &[
            GovernedEvent::Approve,
            GovernedEvent::Revoke,
            GovernedEvent::Lapse,
            GovernedEvent::Consume,
        ],
        guards: &[
            GOVERNED_CHANGE_GUARD_DIGEST_MATCHES_APPROVER_AUTHORIZED,
            GOVERNED_CHANGE_GUARD_ACTOR_AUTHORIZED,
            GOVERNED_CHANGE_GUARD_WINDOW_ELAPSED,
            GOVERNED_CHANGE_GUARD_DIGEST_MATCHES_WINDOW_LIVE,
        ],
        edges: &[
            Edge {
                id: "G01",
                from: GovernedStatus::Proposed,
                event: GovernedEvent::Approve,
                guard: Some(GOVERNED_CHANGE_GUARD_DIGEST_MATCHES_APPROVER_AUTHORIZED),
                to: GovernedStatus::Approved,
            },
            Edge {
                id: "G02",
                from: GovernedStatus::Proposed,
                event: GovernedEvent::Revoke,
                guard: Some(GOVERNED_CHANGE_GUARD_ACTOR_AUTHORIZED),
                to: GovernedStatus::Revoked,
            },
            Edge {
                id: "G03",
                from: GovernedStatus::Proposed,
                event: GovernedEvent::Lapse,
                guard: Some(GOVERNED_CHANGE_GUARD_WINDOW_ELAPSED),
                to: GovernedStatus::Expired,
            },
            Edge {
                id: "G04",
                from: GovernedStatus::Approved,
                event: GovernedEvent::Consume,
                guard: Some(GOVERNED_CHANGE_GUARD_DIGEST_MATCHES_WINDOW_LIVE),
                to: GovernedStatus::Consumed,
            },
            Edge {
                id: "G05",
                from: GovernedStatus::Approved,
                event: GovernedEvent::Revoke,
                guard: Some(GOVERNED_CHANGE_GUARD_ACTOR_AUTHORIZED),
                to: GovernedStatus::Revoked,
            },
            Edge {
                id: "G06",
                from: GovernedStatus::Approved,
                event: GovernedEvent::Lapse,
                guard: Some(GOVERNED_CHANGE_GUARD_WINDOW_ELAPSED),
                to: GovernedStatus::Expired,
            },
        ],
    };

impl GovernedStatus {
    /// The one transition function of `GovernedChangeMachine`. `guard_holds` answers each guard
    /// by name; an unguarded edge always holds.
    pub fn apply(
        self,
        event: GovernedEvent,
        guard_holds: impl Fn(&'static str) -> bool,
    ) -> Result<Self, TransitionRefused> {
        transition(&GOVERNED_CHANGE_MACHINE, self, event, guard_holds).map(|edge| edge.to)
    }
}

/// One governed change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GovernedChange {
    pub change_id: String,
    pub kind: String,
    pub target: String,
    pub digest: String,
    pub justification: String,
    pub proposer: String,
    pub proposer_parties: Vec<String>,
    /// The proposer's verified tenant (MEDULLA-SRC-AUTH-R003.3): a consumer of
    /// the change must act for this tenant. Empty when the store does not know it
    /// (MEDULLA-SRC-AUTH-R003.7).
    pub proposer_tenant: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approver: Option<String>,
    pub status: GovernedStatus,
    pub proposed_at_ms: u64,
    /// A proposal not approved by then expires unapproved.
    pub proposal_expires_at_ms: u64,
    /// The approved window's length, fixed at proposal.
    pub window_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_until_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at_ms: Option<u64>,
}

impl GovernedChange {
    /// Whether the record does not say for which tenant it was proposed. Such a change is never
    /// approved or consumed; it is withdrawn and proposed again.
    pub fn tenant_is_unknown(&self) -> bool {
        self.proposer_tenant.is_empty()
    }

    /// Move the change at `now_ms`. The machine refuses what its status does not allow.
    fn advance(&mut self, event: GovernedEvent, now_ms: u64) -> Result<(), GovernedRefusal> {
        self.status = self
            .status_at(now_ms)
            .apply(event, |_| true)
            .map_err(|_| GovernedRefusal::Conflict)?;
        Ok(())
    }

    /// The change as it stands at `now_ms`.
    fn at(&self, now_ms: u64) -> Self {
        GovernedChange {
            change_id: self.change_id.clone(),
            kind: self.kind.clone(),
            target: self.target.clone(),
            digest: self.digest.clone(),
            justification: self.justification.clone(),
            proposer: self.proposer.clone(),
            proposer_parties: self.proposer_parties.clone(),
            proposer_tenant: self.proposer_tenant.clone(),
            approver: self.approver.clone(),
            status: self.status_at(now_ms),
            proposed_at_ms: self.proposed_at_ms,
            proposal_expires_at_ms: self.proposal_expires_at_ms,
            window_ms: self.window_ms,
            approved_until_ms: self.approved_until_ms,
            ended_at_ms: self.ended_at_ms,
        }
    }

    /// The status at `now_ms` (expiry is decided here, on every read).
    pub fn status_at(&self, now_ms: u64) -> GovernedStatus {
        let expired = match self.status {
            GovernedStatus::Proposed => now_ms >= self.proposal_expires_at_ms,
            GovernedStatus::Approved => self.approved_until_ms.is_some_and(|until| now_ms >= until),
            GovernedStatus::Consumed | GovernedStatus::Revoked | GovernedStatus::Expired => false,
        };
        if expired {
            GovernedStatus::Expired
        } else {
            self.status
        }
    }
}

/// `propose`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GovernedProposal {
    pub change_id: String,
    pub kind: String,
    /// What the change applies to (for schema repair: the approved-source key).
    pub target: String,
    /// The digest of the exact candidate.
    pub digest: String,
    pub justification: String,
    /// How long the proposal waits for an approval.
    pub proposal_ttl_ms: u64,
    /// How long an approval stays consumable.
    pub window_ms: u64,
}

/// `approve`: approve the change whose candidate digest is `digest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GovernedApproval {
    pub change_id: String,
    pub digest: String,
}

/// What a consumer presents: the exact change it is about to apply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GovernedConsumption {
    pub change_id: String,
    pub kind: String,
    pub target: String,
    pub digest: String,
}

/// Every governed-change operation. Consumption is NOT a wire op: only the
/// engine path that applies the change (e.g. the approved schema attach)
/// consumes, through `IsolationLayer::try_consume_governed_change`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum GovernedChangeOp {
    Propose { request: GovernedProposal },
    Approve { request: GovernedApproval },
    Revoke { change_id: String },
    Get { change_id: String },
    List,
}

impl GovernedChangeOp {
    /// Whether the operation approves something in the name of its caller: no run does that for its
    /// person (MEDULLA-IDENTITY-R760.40).
    pub fn approves(&self) -> bool {
        matches!(self, Self::Approve { .. })
    }

    pub fn is_mutation(&self) -> bool {
        matches!(
            self,
            Self::Propose { .. } | Self::Approve { .. } | Self::Revoke { .. }
        )
    }

    /// The coarse capability gate. The kind's EXACT proposer/approver scope
    /// is checked by the ledger itself (an approval names only a change id,
    /// so its kind -- and its approver scope -- is known only there).
    pub fn authz_action(&self) -> &'static str {
        match self {
            Self::Propose { .. } => "governance:propose",
            Self::Approve { .. } | Self::Revoke { .. } | Self::Get { .. } | Self::List => {
                GOVERNANCE_READ_SCOPE
            }
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Propose { .. } => "propose",
            Self::Approve { .. } => "approve",
            Self::Revoke { .. } => "revoke",
            Self::Get { .. } => "get",
            Self::List => "list",
        }
    }
}

/// Why a governed op was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GovernedRefusal {
    InvalidRequest,
    /// The kind is not registered.
    UnknownKind,
    /// The actor lacks the kind's exact proposer/approver scope.
    NotAuthorized,
    Collision,
    Full,
    NotFound,
    /// The approver shares an identity with the proposer.
    SelfApproval,
    /// The approver acted through a delegation chain.
    DelegatedApprover,
    /// The approval or consumption names a different candidate.
    DigestMismatch,
    /// The change is not in a state this op may move it from (a replayed
    /// approval, a second consumption, an expired window).
    Conflict,
}

impl GovernedRefusal {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidRequest => {
                medulla_types_contract::contract::ServerErrorCode::GovernedInvalid.as_str()
            }
            Self::UnknownKind => {
                medulla_types_contract::contract::ServerErrorCode::GovernedUnknownKind.as_str()
            }
            Self::NotAuthorized => {
                medulla_types_contract::contract::ServerErrorCode::GovernedNotAuthorized.as_str()
            }
            Self::Collision => {
                medulla_types_contract::contract::ServerErrorCode::GovernedCollision.as_str()
            }
            Self::Full => {
                medulla_types_contract::contract::ServerErrorCode::GovernedLedgerFull.as_str()
            }
            Self::NotFound => {
                medulla_types_contract::contract::ServerErrorCode::GovernedNotFound.as_str()
            }
            Self::SelfApproval => {
                medulla_types_contract::contract::ServerErrorCode::GovernedSelfApproval.as_str()
            }
            Self::DelegatedApprover => {
                medulla_types_contract::contract::ServerErrorCode::GovernedDelegatedApprover
                    .as_str()
            }
            Self::DigestMismatch => {
                medulla_types_contract::contract::ServerErrorCode::GovernedDigestMismatch.as_str()
            }
            Self::Conflict => {
                medulla_types_contract::contract::ServerErrorCode::GovernedConflict.as_str()
            }
        }
    }
}

impl std::fmt::Display for GovernedRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: governed change refused ({self:?})", self.code())
    }
}

impl std::error::Error for GovernedRefusal {}

fn bounded(value: &str) -> Result<(), GovernedRefusal> {
    let clean = !value.trim().is_empty() && !value.chars().any(char::is_control);
    if clean && value.len() <= MAX_TEXT {
        Ok(())
    } else {
        Err(GovernedRefusal::InvalidRequest)
    }
}

impl GovernedProposal {
    fn validate(&self) -> Result<(), GovernedRefusal> {
        for field in [
            &self.change_id,
            &self.kind,
            &self.target,
            &self.digest,
            &self.justification,
        ] {
            bounded(field)?;
        }
        let windows = [self.proposal_ttl_ms, self.window_ms];
        if windows
            .iter()
            .any(|window| !(1_000..=MAX_GOVERNED_WINDOW_MS).contains(window))
        {
            return Err(GovernedRefusal::InvalidRequest);
        }
        Ok(())
    }
}

/// Every governed change of one authorization image, with its audit trail.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredLedger")]
pub struct GovernedLedger {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    changes: BTreeMap<String, GovernedChange>,
    /// Stored changes that this version cannot read, kept as they are. Their ids stay taken and
    /// every use of them is refused.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    unreadable: BTreeMap<String, serde_json::Value>,
    #[serde(skip_serializing_if = "AuditTrail::is_empty")]
    audit: AuditTrail,
}

/// The stored form: each change is read by itself, so one that cannot be read does not close the
/// policy image that holds it (MEDULLA-SRC-AUTH-R003.7).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredLedger {
    #[serde(default)]
    changes: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    unreadable: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    audit: AuditTrail,
}

impl From<StoredLedger> for GovernedLedger {
    fn from(stored: StoredLedger) -> Self {
        let mut ledger = Self {
            changes: BTreeMap::new(),
            unreadable: stored.unreadable,
            audit: stored.audit,
        };
        for (change_id, record) in stored.changes {
            let mut fields = record.clone();
            if let Some(fields) = fields.as_object_mut() {
                // A record without the field does not know its tenant.
                fields
                    .entry("proposer_tenant")
                    .or_insert_with(|| serde_json::Value::String(String::new()));
            }
            match serde_json::from_value::<GovernedChange>(fields) {
                Ok(change) => {
                    ledger.changes.insert(change_id, change);
                }
                Err(_) => {
                    ledger.unreadable.insert(change_id, record);
                }
            }
        }
        ledger
    }
}

impl GovernedLedger {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.unreadable.is_empty() && self.audit.is_empty()
    }

    /// The ids of stored changes that this version cannot read.
    pub fn unreadable_ids(&self) -> impl Iterator<Item = &str> {
        self.unreadable.keys().map(String::as_str)
    }

    /// The ids of changes that wait for a decision and do not know their tenant.
    pub fn undecidable_ids(&self, now_ms: u64) -> impl Iterator<Item = &str> {
        self.changes
            .values()
            .filter(move |change| {
                change.tenant_is_unknown()
                    && matches!(
                        change.status_at(now_ms),
                        GovernedStatus::Proposed | GovernedStatus::Approved
                    )
            })
            .map(|change| change.change_id.as_str())
    }

    /// A change that `actor` may see: one of its tenant, or its own one without a known tenant.
    /// `Err` for a stored change that cannot be read.
    pub fn view(
        &self,
        change_id: &str,
        actor: &GovernedActor,
        now_ms: u64,
    ) -> Result<Option<GovernedChange>, GovernedRefusal> {
        if self.unreadable.contains_key(change_id) {
            return Err(GovernedRefusal::Conflict);
        }
        let own = self
            .changes
            .get(change_id)
            .filter(|change| {
                change.tenant_is_unknown() && actor.shares_party(&change.proposer_parties)
            })
            .map(|change| change.at(now_ms));
        Ok(own.or_else(|| self.get(change_id, &actor.tenant, now_ms)))
    }

    /// Every change that `actor` may see, as it stands at `now_ms`.
    pub fn views(&self, actor: &GovernedActor, now_ms: u64) -> Vec<GovernedChange> {
        self.changes
            .keys()
            .filter_map(|id| self.view(id, actor, now_ms).ok().flatten())
            .collect()
    }

    /// The stored change `change_id` for a decision about it.
    fn decidable(&self, change_id: &str) -> Result<&GovernedChange, GovernedRefusal> {
        if self.unreadable.contains_key(change_id) {
            return Err(GovernedRefusal::Conflict);
        }
        self.changes.get(change_id).ok_or(GovernedRefusal::NotFound)
    }

    pub fn audit(&self) -> &AuditTrail {
        &self.audit
    }

    fn record(&mut self, actor: &str, event: IdentityEvent, change_id: &str, now_ms: u64) {
        self.audit.append(AuditRecord {
            at_ms: now_ms,
            actor: actor.to_string(),
            event,
            target: Some(change_id.to_string()),
            ip_prefix: None,
            detail: String::new(),
            tenant: None,
            authorization_digest: None,
        });
    }

    /// A change as it stands at `now_ms`, visible only to the tenant that proposed it
    /// (MEDULLA-SRC-AUTH-R003.3): another tenant's change answers exactly as an unknown id.
    pub fn get(&self, change_id: &str, tenant: &str, now_ms: u64) -> Option<GovernedChange> {
        self.changes
            .get(change_id)
            .filter(|change| !change.tenant_is_unknown() && change.proposer_tenant == tenant)
            .map(|change| change.at(now_ms))
    }

    /// Every change of `tenant` as it stands at `now_ms`.
    pub fn list(&self, tenant: &str, now_ms: u64) -> Vec<GovernedChange> {
        self.changes
            .keys()
            .filter_map(|id| self.get(id, tenant, now_ms))
            .collect()
    }

    /// Drop ended changes past retention, then check the bound.
    fn make_room(&mut self, now_ms: u64) -> Result<(), GovernedRefusal> {
        self.changes.retain(|_, change| {
            change
                .ended_at_ms
                .is_none_or(|ended| now_ms < ended.saturating_add(GOVERNED_RETENTION_MS))
        });
        if self.changes.len() + self.unreadable.len() >= MAX_GOVERNED_CHANGES {
            return Err(GovernedRefusal::Full);
        }
        Ok(())
    }

    pub fn propose(
        &mut self,
        actor: &GovernedActor,
        request: &GovernedProposal,
        now_ms: u64,
    ) -> Result<GovernedChange, GovernedRefusal> {
        request.validate()?;
        let (propose, _) = kind_scopes(&request.kind).ok_or(GovernedRefusal::UnknownKind)?;
        if !actor.scopes.contains(propose) {
            return Err(GovernedRefusal::NotAuthorized);
        }
        if self.changes.contains_key(&request.change_id)
            || self.unreadable.contains_key(&request.change_id)
        {
            return Err(GovernedRefusal::Collision);
        }
        self.make_room(now_ms)?;
        let change = GovernedChange {
            change_id: request.change_id.clone(),
            kind: request.kind.clone(),
            target: request.target.clone(),
            digest: request.digest.clone(),
            justification: request.justification.clone(),
            proposer: actor.agent_id.clone(),
            proposer_parties: actor.parties.clone(),
            proposer_tenant: actor.tenant.clone(),
            approver: None,
            status: GovernedStatus::Proposed,
            proposed_at_ms: now_ms,
            proposal_expires_at_ms: now_ms.saturating_add(request.proposal_ttl_ms),
            window_ms: request.window_ms,
            approved_until_ms: None,
            ended_at_ms: None,
        };
        self.changes
            .insert(change.change_id.clone(), change.clone());
        self.record(
            &actor.agent_id,
            IdentityEvent::ChangeProposed,
            &change.change_id,
            now_ms,
        );
        Ok(change)
    }

    pub fn approve(
        &mut self,
        actor: &GovernedActor,
        request: &GovernedApproval,
        now_ms: u64,
    ) -> Result<GovernedChange, GovernedRefusal> {
        let change = self.decidable(&request.change_id)?;
        let (_, approve) = kind_scopes(&change.kind).ok_or(GovernedRefusal::UnknownKind)?;
        if !actor.scopes.contains(approve) {
            return Err(GovernedRefusal::NotAuthorized);
        }
        if actor.delegated {
            return Err(GovernedRefusal::DelegatedApprover);
        }
        if actor.shares_party(&change.proposer_parties) {
            return Err(GovernedRefusal::SelfApproval);
        }
        if change.tenant_is_unknown() {
            return Err(GovernedRefusal::Conflict);
        }
        // The machine is consulted before the digest: a decided change refuses as a
        // conflict even when the request's digest is stale as well.
        change
            .status_at(now_ms)
            .apply(GovernedEvent::Approve, |_| true)
            .map_err(|_| GovernedRefusal::Conflict)?;
        if change.digest != request.digest {
            return Err(GovernedRefusal::DigestMismatch);
        }
        let change = self
            .changes
            .get_mut(&request.change_id)
            .ok_or(GovernedRefusal::NotFound)?;
        change.advance(GovernedEvent::Approve, now_ms)?;
        change.approver = Some(actor.agent_id.clone());
        change.approved_until_ms = Some(now_ms.saturating_add(change.window_ms));
        let approved = change.clone();
        self.record(
            &actor.agent_id,
            IdentityEvent::ChangeApproved,
            &approved.change_id,
            now_ms,
        );
        Ok(approved)
    }

    /// End a live change now. The proposer or any approver of the kind may.
    pub fn revoke(
        &mut self,
        actor: &GovernedActor,
        change_id: &str,
        now_ms: u64,
    ) -> Result<GovernedChange, GovernedRefusal> {
        let change = self.decidable(change_id)?;
        let (_, approve) = kind_scopes(&change.kind).ok_or(GovernedRefusal::UnknownKind)?;
        let party = actor.shares_party(&change.proposer_parties);
        if !party && !actor.scopes.contains(approve) {
            return Err(GovernedRefusal::NotAuthorized);
        }
        let change = self
            .changes
            .get_mut(change_id)
            .ok_or(GovernedRefusal::NotFound)?;
        change.advance(GovernedEvent::Revoke, now_ms)?;
        change.ended_at_ms = Some(now_ms);
        let revoked = change.clone();
        self.record(
            &actor.agent_id,
            IdentityEvent::ChangeRevoked,
            change_id,
            now_ms,
        );
        Ok(revoked)
    }

    /// Consume an approved change for exactly `consumption`: once, inside
    /// its window. The consumer is the engine path that applies it.
    pub fn consume(
        &mut self,
        consumption: &GovernedConsumption,
        consumer: &str,
        now_ms: u64,
    ) -> Result<GovernedChange, GovernedRefusal> {
        let change = self.decidable(&consumption.change_id)?;
        if change.tenant_is_unknown() {
            return Err(GovernedRefusal::Conflict);
        }
        let exact = change.kind == consumption.kind
            && change.target == consumption.target
            && change.digest == consumption.digest;
        if !exact {
            return Err(GovernedRefusal::DigestMismatch);
        }
        let change = self
            .changes
            .get_mut(&consumption.change_id)
            .ok_or(GovernedRefusal::NotFound)?;
        change.advance(GovernedEvent::Consume, now_ms)?;
        change.ended_at_ms = Some(now_ms);
        let consumed = change.clone();
        self.record(
            consumer,
            IdentityEvent::ChangeConsumed,
            &consumption.change_id,
            now_ms,
        );
        Ok(consumed)
    }
}

#[cfg(test)]
mod tests;
