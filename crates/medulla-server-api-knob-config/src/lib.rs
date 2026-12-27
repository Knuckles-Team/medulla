//! medulla-server-api-knob-config: the moved partition of `medulla-server-api`
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R076.3).
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use serde::{Deserialize, Serialize};

#[allow(missing_docs)]
pub mod authority_context;

#[allow(missing_docs)]
pub mod carrier;

/// The rows a write statement sees and changes (MEDULLA-IDENTITY-R760.9).
pub mod caller_rows;
/// The rows of the dashboard an operation keeps (MEDULLA-IDENTITY-R963).
pub mod judged_dashboard;
/// The rows of the media runtime, which no other writer touches (MEDULLA-IDENTITY-R760.10).
pub mod media_rows;
pub mod violation_rows;

pub mod client_session;

#[allow(missing_docs)]
pub mod http1;

#[allow(missing_docs)]
pub mod identity_view;

pub mod knob_config;

pub mod mutation_batch;

#[cfg(feature = "oidc")]
#[allow(missing_docs)]
pub mod oidc;

#[cfg(feature = "redb")]
#[allow(missing_docs)]
pub mod outbox_operator;

#[allow(missing_docs)]
pub mod request_replay;

/// Read scope: visible knowledge units and tenant placement (MEDULLA-IDENTITY-R023.3).
/// Moved down from medulla-server-api: the carrier's security read path consumes it
/// across the crate seam, and the knob/config split that moved the carrier left
/// this module behind (MEDULLA-CONTRACT-R076.3 crate-isolation repair).
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod read_scope;

mod rights_rows;
#[cfg(all(feature = "security", any(test, feature = "test-support")))]
pub mod ruled_graph;

/// What one verified request sees of one row (MEDULLA-IDENTITY-R944).
pub mod row_sight;

/// The rows of a graph one caller sees, judged one by one (MEDULLA-IDENTITY-R760.22).
pub mod rows_touched;
pub mod seen_rows;

#[allow(missing_docs)]
pub mod routed_write_coalescer;

pub mod server_context;

/// What a listener grants a connection before its person is known (MEDULLA-IDENTITY-R760.44).
pub mod front_door;
pub mod work_item_submitter;

#[allow(missing_docs)]
pub mod batch_compile;

/// Deserializes a field that must be present (an explicit `null` is allowed).
pub fn deserialize_required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(deserializer)
}

/// Privacy-safe request authority replicated with an ordinary Raft graph write.
/// The principal is already a one-way fingerprint; raw caller identity is never
/// copied into the consensus log or durable mutation ledger.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RaftMutationContext {
    /// Identifier of the replicated mutation batch carrying this context.
    pub batch_id: String,
    /// Identifier of the originating request inside the batch.
    pub request_id: u64,
    /// Authenticated transport nonce carried into the mutation envelope on the
    /// state-machine apply path. Internal control-plane entries leave this
    /// absent; replicated caller mutations must preserve it end to end.
    pub attempt_nonce: Option<medulla_types_contract::contract::Nonce>,
    /// Opaque tenant scope derived from the verified carrier. Raw tenant names are
    /// never copied into consensus or MutationBatch authority.
    pub tenant_scope: String,
    /// One-way fingerprint of the verified caller principal. Raw caller
    /// identity is never copied into the consensus log or durable mutation
    /// ledger; internal control-plane entries carry the opaque fingerprint
    /// from [`RaftMutationContext::internal_principal_fingerprint`].
    pub principal_fingerprint: String,
    /// True only when the verified leader boundary admitted the exact one-time
    /// identity bootstrap. Followers use this mandatory bit to apply the same
    /// atomic bootstrap transition rather than re-authorizing from opaque claims.
    pub identity_bootstrap: bool,
    /// Epoch of the placement fence this mutation was verified against.
    pub placement_epoch: u64,
    /// Durable fencing token gating the apply, serialized as an explicitly
    /// present value (`deserialize_required_option` rejects a null).
    #[serde(deserialize_with = "deserialize_required_option")]
    pub fencing_token: Option<u64>,
    /// Wall-clock creation time in milliseconds, recorded for replay audits.
    pub created_at_ms: u64,
    /// The verified principal of the counted write this entry replicates
    /// (MEDULLA-IDENTITY-R700.7). The proposer fills it; every replica applies the entry
    /// under it, so the write-day count is made from the log alone and needs no request
    /// scope on the state-machine task. `None` for a write that is not counted.
    #[serde(default)]
    pub write_principal: Option<String>,
    /// Whether the leader admitted governance records in this entry
    /// (MEDULLA-IDENTITY-R760.8). The proposer fills it from the verified writer and every
    /// replica applies the entry under it. An entry an older leader proposed names nothing and
    /// was judged there, so every replica applies it as it is.
    #[serde(default)]
    pub admits_records: Option<bool>,
}

/// The timing and placement fence attached to an already verified mutation.
/// Grouping these adjacent fields keeps the request-boundary constructor small
/// without changing the serialized authority shape.
pub struct RaftMutationTiming {
    /// Epoch of the placement fence attached to the verified mutation.
    pub placement_epoch: u64,
    /// Durable fencing token gating the apply (`None` when unguarded).
    pub fencing_token: Option<u64>,
    /// Wall-clock creation time in milliseconds.
    pub created_at_ms: u64,
}

impl RaftMutationContext {
    /// Construct caller authority only from the already-verified, privacy-safe
    /// carrier facts at the dispatch boundary.
    pub fn from_verified_request(
        batch_id: String,
        request_id: u64,
        attempt_nonce: Option<medulla_types_contract::contract::Nonce>,
        tenant_scope: &str,
        principal_fingerprint: String,
        identity_bootstrap: bool,
        timing: RaftMutationTiming,
    ) -> Result<Self, String> {
        let context = Self {
            batch_id,
            request_id,
            attempt_nonce,
            tenant_scope: tenant_scope.to_string(),
            principal_fingerprint,
            identity_bootstrap,
            placement_epoch: timing.placement_epoch,
            fencing_token: timing.fencing_token,
            created_at_ms: timing.created_at_ms,
            write_principal: None,
            admits_records: Some(
                medulla_kernel::kernel::dispatch_support::record_writes().admitted(),
            ),
        };
        context.validate()?;
        if context.tenant_scope == Self::internal_tenant_scope() {
            return Err(
                "verified Raft authority cannot claim the internal tenant scope".to_string(),
            );
        }
        Ok(context)
    }

    /// Construct engine-owned control-plane authority. The tenant and principal
    /// are fixed opaque digests, while the child batch id deterministically binds
    /// the operation to its graph and coordinator without persisting either raw id.
    pub fn internal(
        namespace: &str,
        graph: &str,
        coordinator_id: &str,
        request_id: u64,
        created_at_ms: u64,
    ) -> Self {
        Self {
            batch_id: crate::batch_compile::opaque_coordinator_key(
                namespace,
                graph,
                coordinator_id,
            ),
            request_id,
            attempt_nonce: None,
            tenant_scope: Self::internal_tenant_scope(),
            principal_fingerprint: Self::internal_principal_fingerprint(),
            identity_bootstrap: false,
            placement_epoch: 0,
            fencing_token: None,
            created_at_ms,
            write_principal: None,
            admits_records: Some(false),
        }
    }

    /// The same authority for an engine-owned entry whose writer the engine has judged.
    pub fn with_admitted_records(mut self, admits_records: bool) -> Self {
        self.admits_records = Some(admits_records);
        self
    }

    /// The same authority as a new proposal: one that names nothing writes no governance
    /// record. Every proposal passes here before it enters the log, so an entry of the log that
    /// names nothing is always one an older leader committed.
    pub fn proposed_now(mut self) -> Self {
        self.admits_records = Some(self.admits_records.unwrap_or(false));
        self
    }

    /// Whether this entry may write governance records (MEDULLA-IDENTITY-R760.8).
    pub fn record_writes(&self) -> medulla_mutation_types::governance_record::RecordWrites {
        medulla_mutation_types::governance_record::RecordWrites::of_system(
            self.admits_records.unwrap_or(true),
        )
        // The leader has judged the states when it accepted the request.
        .with_states(medulla_mutation_types::governance_record::StateWrites::AsStored)
    }

    /// The same authority naming `principal` as the counted writer the replicas record.
    pub fn with_write_principal(mut self, principal: Option<String>) -> Self {
        self.write_principal = principal;
        self
    }

    /// Opaque tenant scope of the internal control-plane authority; matches
    /// only replicated entries the engine itself proposes.
    pub fn internal_tenant_scope() -> String {
        crate::batch_compile::opaque_coordinator_key(
            "raft-internal-tenant",
            "control-plane",
            "authority",
        )
    }

    /// Opaque principal fingerprint of the internal control-plane authority.
    pub fn internal_principal_fingerprint() -> String {
        crate::batch_compile::opaque_coordinator_key(
            "principal:sha256",
            "epistemic-graph-raft-control-plane",
            "authority",
        )
    }

    /// True when this context is the internal control-plane authority: the
    /// opaque tenant scope and principal fingerprint both match, no caller
    /// nonce is carried and the identity-bootstrap bit is clear.
    pub fn is_internal(&self) -> bool {
        self.tenant_scope == Self::internal_tenant_scope()
            && self.principal_fingerprint == Self::internal_principal_fingerprint()
            && self.attempt_nonce.is_none()
            && !self.identity_bootstrap
    }

    /// Verify that this context carries a well-formed authority shape (a
    /// non-empty batch id and an opaque tenant scope), returning the first
    /// refusal reason as `Err`.
    pub fn validate(&self) -> Result<(), String> {
        if self.batch_id.trim().is_empty() {
            return Err("Raft mutation batch authority must not be empty".to_string());
        }
        if !opaque_scope_is_valid(&self.tenant_scope) {
            return Err("Raft mutation tenant authority must be an opaque scope".to_string());
        }
        let principal = self
            .principal_fingerprint
            .strip_prefix("principal:sha256:")
            .filter(|digest| lowercase_sha256_is_valid(digest));
        if principal.is_none() {
            return Err("Raft mutation principal authority must be an opaque digest".to_string());
        }
        if self.placement_epoch > 0 && self.fencing_token.is_none() {
            return Err("placed Raft mutation authority requires a fencing token".to_string());
        }
        Ok(())
    }
}

/// Whether an opaque scope string is well formed.
pub fn opaque_scope_is_valid(value: &str) -> bool {
    value.rsplit_once(':').is_some_and(|(namespace, digest)| {
        !namespace.is_empty() && lowercase_sha256_is_valid(digest)
    })
}

fn lowercase_sha256_is_valid(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;

#[cfg(test)]
mod record_writes_tests {
    use super::RaftMutationContext;

    // spec: MEDULLA-IDENTITY-R760.8
    #[test]
    fn an_old_log_entry_applies_and_a_new_proposal_without_the_statement_is_refused() {
        let named = RaftMutationContext::internal("test", "graph", "operation", 1, 1);
        assert!(!named.record_writes().admitted());
        // An entry of an older leader has no such field.
        let mut entry = serde_json::to_value(&named).unwrap();
        entry.as_object_mut().unwrap().remove("admits_records");
        let old: RaftMutationContext = serde_json::from_value(entry).unwrap();
        assert!(old.record_writes().admitted());
        // The same context proposed now, by an older node through this leader for example,
        // enters the log as refused, so it is never taken for an old entry.
        assert_eq!(old.proposed_now().admits_records, Some(false));
        let admitted = named.with_admitted_records(true).proposed_now();
        assert!(admitted.record_writes().admitted());
    }
}
