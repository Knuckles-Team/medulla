//! Declared results of the `security` contract domain.

use serde::{Deserialize, Serialize};

#[cfg(feature = "security")]
use super::observer::{ObserverAppended, ObserverPage};

use {
    medulla_identity_core_types::acl::AccessDecision,
    medulla_identity_core_types::acl::AgentIdentity, medulla_identity_core_types::acl::Grant,
    medulla_identity_core_types::acl::Role,
};

/// Outcome of walking a graph's tamper-evident hash-chained audit log
/// (CONCEPT:MEDULLA-KG.sharding.row-level-security, `Method::AuditVerify`). `ok` is true when every entry's stored
/// hash matches the recomputed chain hash AND the sequence is contiguous from 0;
/// `first_broken_seq` carries the position of the first detected break.
#[cfg(feature = "security")]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AuditReport {
    pub graph: String,
    pub ok: bool,
    pub entries: u64,
    pub first_broken_seq: Option<u64>,
    pub detail: String,
    /// Entries of the caller tenant's read-audit chain for this graph
    /// ([`AuditChain::Read`], MEDULLA-IDENTITY-R023.5). That chain has its own
    /// sequence, so a scan of it is bounded by this count, never by `entries`.
    #[serde(default)]
    pub read_entries: u64,
}

/// Which audit chain of a graph an operation reads (MEDULLA-IDENTITY-R023.5).
///
/// `Graph` is the graph's own chain: its mutations and the operation events
/// appended in its mutation scope. `Read` is the caller tenant's read-audit
/// chain for the graph. It lives in a scope of its own, so a read-audit line
/// never advances the graph's version. The two chains number their entries
/// independently, so a sequence number means nothing without its chain.
#[cfg(feature = "security")]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AuditChain {
    Graph,
    Read,
}

/// Commit-before-ack reference for one operation audit event. An idempotent
/// retry returns the original sequence and hash.
///
/// `reservation_seq` is the sequence of the reservation this event belongs
/// to (its own, for a reservation). `outcome_seq` is the sequence of the
/// terminal outcome linked to that reservation, and is absent while the
/// reservation is still pending -- which is how a caller that was interrupted
/// between reserving and recording the outcome finds, by replaying its
/// reservation, that the outcome is still owed.
#[cfg(feature = "security")]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AuditAppendReceipt {
    pub graph: String,
    pub seq: u64,
    pub entry_sha256: String,
    pub replayed: bool,
    pub reservation_seq: u64,
    pub outcome_seq: Option<u64>,
}

/// The largest page `AuditList` answers, and its default (MEDULLA-IDENTITY-R023.14).
#[cfg(feature = "security")]
pub const AUDIT_LIST_MAX_LIMIT: u32 = 500;

/// One operation-audit record of a listing: its sequence, entry hash and privacy-safe line.
#[cfg(feature = "security")]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AuditListRecord {
    pub seq: u64,
    pub entry_sha256: String,
    pub event_line: String,
}

/// One page of operation-audit records of the caller's tenant, ascending by sequence.
/// `next_after_seq` is the sequence to resume after, or `None` on the last page.
#[cfg(feature = "security")]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AuditListPage {
    pub graph: String,
    pub records: Vec<AuditListRecord>,
    pub next_after_seq: Option<u64>,
}

/// One operation event bound to a verified hash chain. `chain_verified` is
/// false when any entry in the graph's chain fails verification.
#[cfg(feature = "security")]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AuditEventProof {
    pub graph: String,
    pub seq: u64,
    pub entry_sha256: String,
    pub previous_sha256: String,
    pub event_line: String,
    pub chain_verified: bool,
    pub chain_entries: u64,
}

/// Which side of its parent a Merkle audit-path sibling sits on (provenance
/// anchoring, CONCEPT:MEDULLA-KG.sharding.row-level-security). The verifier folds the running hash with each
/// step's sibling on the side named here — RFC 6962 §2.1.1 Merkle audit path
/// semantics.
#[cfg(feature = "security")]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum MerkleSide {
    Left,
    Right,
}

/// One Merkle audit-path step, wire-encoded: a hex-encoded sibling subtree hash
/// plus which side it sits on. See [`MerkleInclusionReport`].
#[cfg(feature = "security")]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct MerkleProofStep {
    pub sibling_sha256: String,
    pub side: MerkleSide,
}

/// Result of `Method::AuditProveInclusion` (provenance anchoring, CONCEPT:MEDULLA-KG.sharding.row-level-security): a
/// Merkle inclusion proof for one node against a prior provenance anchor,
/// ALREADY VERIFIED server-side. `verified` is the tamper signal: `false`
/// whenever the node's CURRENT durable content does not re-hash to the leaf
/// folded into `anchored_root_sha256` at anchor time — including when the node
/// was altered by an otherwise-ordinary later write, not just raw byte-level
/// tampering. `included == false` only means `node_id` was never part of that
/// anchor's window (a different anchor, a non-provenance node, or a node created
/// after this anchor ran) — not itself evidence of tampering.
#[cfg(feature = "security")]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct MerkleInclusionReport {
    pub graph: String,
    pub node_id: String,
    pub anchor_seq: u64,
    pub window_size: usize,
    pub included: bool,
    pub verified: bool,
    pub anchored_root_sha256: String,
    pub computed_root_sha256: String,
    pub proof: Vec<MerkleProofStep>,
    pub detail: String,
}

/// Materialized result of a `Method::GetLedger` call (BUG A1, 2026-08-12: `GetLedger`
/// returned an empty list even after real mutations had committed). The prior wire
/// shape was a bare `Vec<String>`, which made "the ledger is genuinely empty" and
/// "the ledger could not be read for this request's scope" indistinguishable — both
/// serialized to `[]`, so a caller (e.g. the meristem harness's
/// `flush_ledger_to_backend`, a real production sync path) could not tell "nothing to
/// sync" from "I silently read nothing". Root cause: the terminal handler
/// unconditionally reads through the row-level-security PROJECTED core (built by
/// `GraphReadAuthority::project_core` / `build_projection`, which constructs its
/// detached copy via `add_node_no_ledger`/`add_edge_no_ledger` and therefore never
/// carries a ledger — see that function's own doc), even though `GetLedger` is
/// authorized by its own dedicated `admin:ledger` RBAC action (`medulla_capabilities`)
/// enforced upstream in `dispatch.rs` before any handler runs at all — the row
/// projection was a redundant SECOND gate that, instead of narrowing visibility,
/// destroyed the data outright. Because `security` (and therefore
/// `GraphReadAuthority::is_active()`) is compiled into the default `full` build,
/// this fired on every request in production, unconditionally.
///
/// `populated: true` means `entries` reflects the graph's REAL, authoritative
/// ledger (however many entries — legitimately empty when nothing has mutated
/// since the last flush/clear: that is a genuine `[]`, not a lie). `populated:
/// false` means the ledger could not be read for this request's scope; `entries`
/// is always empty in that case and callers MUST NOT treat it as "nothing to
/// sync". Any future call site that cannot certify it is reading the
/// authoritative (non-projected) core must answer `not_populated_for_scope()`
/// explicitly rather than silently returning a `populated: true` empty list —
/// that explicit branch is what stops this exact regression from shipping silent
/// a second time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct LedgerReadResult {
    pub populated: bool,
    pub entries: Vec<String>,
    /// BUG A1 follow-up (2026-08-12): the mutation ledger is a purely
    /// IN-MEMORY, capped ring (100k entries, drop-oldest-half — see
    /// `GraphTxn::push_ledger` in `medulla_graph_core::graph`) — NOT a durable change
    /// log. A cold-tenant idle
    /// offload/hibernate cycle, `MAX_RESIDENT_GRAPHS` eviction + lazy
    /// rehydrate, a process restart, or simply exceeding the cap can all
    /// empty or truncate `entries` while the underlying mutations remain
    /// fully durable in redb — a typed `populated: true` alone does not
    /// prove `entries` is COMPLETE. `watermark`
    /// (`GraphCore::ledger_watermark`) is the 0-based sequence of the
    /// OLDEST entry `entries` can vouch for: `0` on a graph that has never
    /// dropped anything (from THIS in-memory instance's point of view); a
    /// caller that tracks watermark across reads can detect it advancing
    /// (or a previously-nonzero watermark resetting to a lower value after
    /// an eviction/restart) as proof that history was silently dropped,
    /// rather than inferring completeness from `entries` merely being
    /// nonzero.
    pub watermark: u64,
}

impl LedgerReadResult {
    /// The ledger was read from the authoritative core; `entries` is its real
    /// content (possibly, legitimately, empty), and `watermark` is the
    /// sequence of the oldest entry it can vouch for (see the field's doc).
    pub fn populated(entries: Vec<String>, watermark: u64) -> Self {
        Self {
            populated: true,
            entries,
            watermark,
        }
    }

    /// The ledger could not be read for this request's scope. `entries` is
    /// always empty here and must never be read as "nothing to sync";
    /// `watermark` is meaningless (`0`) in this case.
    pub fn not_populated_for_scope() -> Self {
        Self {
            populated: false,
            entries: Vec::new(),
            watermark: 0,
        }
    }
}

/// `RbacAdmin` op `RemoveGrant`: whether the grant was present.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RbacGrantRemoval {
    pub removed: bool,
}

/// `RbacAdmin` op `ApplyOwnership`: the graph, the applied plan digest and how many principals
/// changed (MEDULLA-IDENTITY-R700.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OwnershipApplied {
    pub graph: String,
    pub plan_digest: String,
    pub principals: u32,
}

/// `RbacAdmin` op `List`: the whole current RBAC policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RbacPolicyListing {
    pub roles: Vec<Role>,
    pub grants: Vec<Grant>,
}

method_results! {
    visit_security;
    GetLedger(GetLedger) => Json<LedgerReadResult>;
    #[cfg(feature = "security")]
    AuditVerify(AuditVerify) => Raw<AuditReport>;
    #[cfg(feature = "security")]
    AuditAppend(AuditAppend) => Raw<AuditAppendReceipt>;
    #[cfg(feature = "security")]
    AuditReadEvent(AuditReadEvent) => Raw<AuditEventProof>;
    #[cfg(feature = "security")]
    AuditList(AuditList) => Raw<AuditListPage>;
    #[cfg(feature = "security")]
    ObserverAppend(ObserverAppend) => Raw<ObserverAppended>;
    #[cfg(feature = "security")]
    ObserverList(ObserverList) => Raw<ObserverPage>;
    #[cfg(feature = "security")]
    AuditProveInclusion(AuditProveInclusion) => Raw<MerkleInclusionReport>;
    RegisterIdentity(RegisterIdentity) => Text<String>;
    RbacAddRole(RbacAdmin / "AddRole") => Text<String>;
    RbacRemoveRole(RbacAdmin / "RemoveRole") => Text<String>;
    RbacAddGrant(RbacAdmin / "AddGrant") => Text<String>;
    RbacRemoveGrant(RbacAdmin / "RemoveGrant") => Json<RbacGrantRemoval>;
    RbacGrantResource(RbacAdmin / "GrantResource") => Text<String>;
    RbacRevokeResource(RbacAdmin / "RevokeResource") => Text<String>;
    RbacShareGrant(RbacAdmin / "ShareGrant") => Text<String>;
    RbacShareRevoke(RbacAdmin / "ShareRevoke") => Text<String>;
    RbacApplyOwnership(RbacAdmin / "ApplyOwnership") => Json<OwnershipApplied>;
    RbacRollbackOwnership(RbacAdmin / "RollbackOwnership") => Text<String>;
    RbacList(RbacAdmin / "List") => Json<RbacPolicyListing>;
    // EH-404: every write answers the lease as it now stands; `list` answers
    // the caller's visible leases with their status at the engine's clock.
    RbacElevationRequest(RbacElevation / "request") => Json<medulla_identity_types::rbac_elevation::ElevationLease>;
    RbacElevationApprove(RbacElevation / "approve") => Json<medulla_identity_types::rbac_elevation::ElevationLease>;
    RbacElevationRevoke(RbacElevation / "revoke") => Json<medulla_identity_types::rbac_elevation::ElevationLease>;
    RbacElevationList(RbacElevation / "list") => Json<Vec<medulla_identity_types::rbac_elevation::ElevationLease>>;
    // `null` when no identity is registered for the agent; an identity holding no
    // roles is a present identity with an empty `roles` list.
    GetIdentity(GetIdentity) => Json<Option<AgentIdentity>>;
    GetDelegationRecord(GetDelegationRecord) => Json<medulla_identity_core_types::identity::DelegationState>;
    GraphOwnershipPlan(GraphOwnershipPlan) => Json<medulla_identity_core_types::identity::GraphOwnershipPlanReply>;
    CheckAccess(CheckAccess) => Json<AccessDecision>;
    CheckResourceAccess(CheckResourceAccess) => Json<medulla_identity_core_types::acl::ResourceAccessDecision>;
    // Every identity op answers one tagged reply; no reply variant can
    // carry a hash, token or sealed secret.
    Identity(Identity) => Json<medulla_identity_core_types::identity::IdentityReply<medulla_identity_core_types::acl::RequestContextClaims>>;
    // EH-560: every write answers the governed change as it now stands.
    GovernedPropose(GovernedChange / "propose") => Json<medulla_mutation_types_harness_metrics::governed_change::GovernedChange>;
    GovernedApprove(GovernedChange / "approve") => Json<medulla_mutation_types_harness_metrics::governed_change::GovernedChange>;
    GovernedRevoke(GovernedChange / "revoke") => Json<medulla_mutation_types_harness_metrics::governed_change::GovernedChange>;
    GovernedGet(GovernedChange / "get") => Json<Option<medulla_mutation_types_harness_metrics::governed_change::GovernedChange>>;
    GovernedList(GovernedChange / "list") => Json<Vec<medulla_mutation_types_harness_metrics::governed_change::GovernedChange>>;
    // MEDULLA-CONTRACT-R054: the served contract page (descriptors + scopes).
    DescribeContract(DescribeContract) => Json<medulla_types_contract::contract_catalog::DescribeContractPage>;
    // MEDULLA-OBSERVE-R006.1: one page of one runtime-registry section.
    Introspect(Introspect) => Json<medulla_types_contract::introspect::IntrospectPage>;
    // MEDULLA-OBSERVE-R010.1: folded stacks or one task dump.
    Profile(Profile) => Json<medulla_types_contract::introspect::ProfileReport>;
}
