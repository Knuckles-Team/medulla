//! The `AnalyticsJob` record + its state machine (CONCEPT:INT-P2-1).
//!
//! A durable, resumable analytics run. Everything a caller needs to reason about
//! WITHOUT re-reading the underlying data: who ran it and why (tenant/actor/
//! purpose), what it ran against (an immutable snapshot HANDLE — a graph name +
//! OCC version, never a copy of rows), what it ran (algorithm + params + code/env
//! versions), how it is governed (policy/quota/priority/deadline/retry), and where
//! it is in its lifecycle (state + checkpoint/progress).

use crate::job_machine::{JobFacts, JobStage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Opaque job identifier. Consensus submissions derive it from their immutable
/// MutationBatch identity; direct crate-local submissions use a monotonic id.
pub type JobId = String;

/// An IMMUTABLE handle to the input a job ran against: a graph name plus the OCC
/// `GraphCore::version()` pinned at submit time. NOT a copy of rows — re-reading the
/// same `(graph, version)` later (via an `AS OF` query) reproduces the exact input a
/// job saw, the same way the engine's own bitemporal `AS OF` queries do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub struct InputSnapshotHandle {
    pub graph: String,
    pub version: u64,
    /// Opaque immutable dataset identity. It is not a path, query, or caller label.
    #[serde(default)]
    pub dataset_ref: String,
    /// Digest of the actual input records, closing result-ref collisions between
    /// different datasets read at the same graph version.
    #[serde(default)]
    pub content_digest: String,
}

impl InputSnapshotHandle {
    pub fn new(graph: impl Into<String>, version: u64) -> Self {
        Self {
            graph: graph.into(),
            version,
            dataset_ref: String::new(),
            content_digest: String::new(),
        }
    }

    pub fn with_dataset(
        mut self,
        dataset_ref: impl Into<String>,
        content_digest: impl Into<String>,
    ) -> Self {
        self.dataset_ref = dataset_ref.into();
        self.content_digest = content_digest.into();
        self
    }
}

/// Hard resource envelope enforced by the worker scheduler and executor.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResourceBudget {
    pub cpu_ms: Option<u64>,
    pub memory_bytes: Option<u64>,
    pub io_bytes: Option<u64>,
    pub output_bytes: Option<u64>,
}

/// Placement constraints used by a distributed worker pool.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobPlacement {
    pub pool: String,
    pub region: String,
    pub required_capabilities: Vec<String>,
}

/// Algorithm + reproducibility lineage: WHAT ran, with WHICH knobs, on WHICH build.
///
/// `params_digest` is a caller-supplied stable digest of the algorithm's own
/// parameters (e.g. `sha256(canonical_json(params))`) rather than the params
/// themselves, so this struct stays small and hashable regardless of how large a
/// given family's parameter set is. Two jobs with byte-identical
/// `(family, algorithm, params_digest, code_version, env_version)` over the SAME
/// `InputSnapshotHandle` are, by construction, the same computation — see
/// [`AnalyticsJob::result_ref`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub struct AlgoVersion {
    /// Compute family, e.g. `"mining.association"`, `"mining.cluster"`.
    pub family: String,
    /// The specific algorithm within the family, e.g. `"fpgrowth"`.
    pub algorithm: String,
    /// Stable digest of the algorithm's own parameters (hex).
    pub params_digest: String,
    /// The engine build that ran it (e.g. `CARGO_PKG_VERSION`, or a git sha).
    pub code_version: String,
    /// The runtime/feature-set fingerprint the algorithm ran under.
    pub env_version: String,
}

/// Tenancy/governance metadata carried on every job (CONCEPT:INT-P2-1).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JobPolicy {
    pub tenant: String,
    pub actor: String,
    pub purpose: String,
    /// Relative scheduling priority; higher runs first. Advisory — the reference
    /// runner in this crate does not itself schedule, a caller-supplied executor
    /// (e.g. the facade's async task pool) is expected to honor it.
    pub priority: i32,
    /// Soft CPU-time budget in milliseconds, if the caller wants one enforced.
    pub quota_cpu_ms: Option<u64>,
    /// Wall-clock deadline (Unix ms). A job whose deadline has passed while still
    /// `Running` is a candidate for the caller's own deadline-sweep — this crate
    /// only stores the field; see [`AnalyticsJob::deadline_exceeded`].
    pub deadline_unix_ms: Option<i64>,
    /// Digest of the authorization decision used when the input was admitted.
    #[serde(default)]
    pub policy_fingerprint: String,
    #[serde(default)]
    pub resources: ResourceBudget,
    #[serde(default)]
    pub placement: JobPlacement,
    /// The authority of the principal whose action caused the job, captured at enqueue
    /// (MEDULLA-PLACEMENT-R790.1). Absent only on a housekeeping job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authority: Option<JobAuthority>,
    /// The housekeeping marker (MEDULLA-PLACEMENT-R790.2): a job that is the engine's own
    /// housekeeping. It carries no originator record; the one job runner executes it as the
    /// engine maintenance principal (MEDULLA-IDENTITY-R760.3).
    #[serde(default)]
    pub housekeeping: bool,
}

/// The authority a job runs under: its originator, tenant, the scope set the job needs and the
/// delegation chain, captured when the job is enqueued (MEDULLA-PLACEMENT-R790.1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobAuthority {
    /// The verified principal whose action caused the job.
    pub originator: String,
    /// The originator's tenant.
    pub tenant: String,
    /// The scopes the job needs: a sorted subset of the originator's scopes.
    pub scopes: Vec<String>,
    /// The ordered delegation path from the originator to the acting agent.
    pub delegation: Vec<String>,
    /// The run of an agent the job was enqueued in, so that the job reads and writes as that agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<JobRun>,
}

/// The run of an agent a job belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobRun {
    pub run_id: String,
    pub agent: String,
    /// Whether the host only stated the run, to an engine without sign-in.
    #[serde(default)]
    pub stated: bool,
}

/// Why a job authority could not be captured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobAuthorityRefusal {
    /// The originator or tenant is empty.
    NoOriginator,
    /// A needed scope is not one the originator holds (`ACCESS_DENIED`).
    ScopeNotHeld(String),
}

impl JobAuthority {
    /// Capture the authority of `originator` for a job that needs `needed` scopes out of the
    /// `held` ones. The stored scope set is sorted and de-duplicated.
    pub fn capture(
        originator: &str,
        tenant: &str,
        held: &[String],
        needed: &[String],
        delegation: Vec<String>,
    ) -> Result<Self, JobAuthorityRefusal> {
        if originator.is_empty() || tenant.is_empty() {
            return Err(JobAuthorityRefusal::NoOriginator);
        }
        if let Some(missing) = needed.iter().find(|scope| !held.contains(scope)) {
            return Err(JobAuthorityRefusal::ScopeNotHeld(missing.clone()));
        }
        let mut scopes = needed.to_vec();
        scopes.sort();
        scopes.dedup();
        Ok(Self {
            originator: originator.to_string(),
            tenant: tenant.to_string(),
            scopes,
            delegation,
            run: None,
        })
    }

    /// Re-check the record against the originator's CURRENT grants (MEDULLA-IDENTITY-R761.1).
    /// The runner reads what the originator holds now before minting the job context; this
    /// verdict is the pure half of that check. `registered` says the originator is still
    /// registered in the engine's identity plane, `held` the scopes its current identity
    /// still substantiates. A job never runs with a scope the originator no longer holds:
    /// unregistered or holding none of the recorded scopes is [`JobAuthorityVerdict::Revoked`],
    /// holding some but not all is [`JobAuthorityVerdict::Narrowed`], and only a full hold
    /// (or an empty recorded set) mints.
    pub fn recheck(&self, registered: bool, held: &[String]) -> JobAuthorityVerdict {
        if !registered {
            return JobAuthorityVerdict::Revoked;
        }
        if self.scopes.is_empty() {
            return JobAuthorityVerdict::Mint;
        }
        let covered = self
            .scopes
            .iter()
            .filter(|scope| current_holds(held, scope))
            .count();
        if covered == 0 {
            JobAuthorityVerdict::Revoked
        } else if covered == self.scopes.len() {
            JobAuthorityVerdict::Mint
        } else {
            JobAuthorityVerdict::Narrowed
        }
    }
}

/// The verdict of the runner's re-check of a job's authority record
/// (MEDULLA-IDENTITY-R761.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobAuthorityVerdict {
    /// The originator is registered and holds every recorded scope: mint the job context.
    Mint,
    /// The originator is no longer registered, or holds none of the recorded scopes: the job
    /// ends failed with `JOB_AUTHORITY_REVOKED`.
    Revoked,
    /// The originator holds some but not all of the recorded scopes: the job ends failed with
    /// `JOB_AUTHORITY_NARROWED`.
    Narrowed,
}

/// Whether the originator's current grants `held` cover one recorded scope, under the same
/// scope vocabulary the dispatch gate uses (`*` global, an exact scope, a `domain:*` wildcard
/// covering an exact scope of its domain). A recorded wildcard is covered only by the same
/// wildcard or the global one: holding one exact scope of a domain does not restore the
/// domain's whole wildcard.
fn current_holds(held: &[String], scope: &str) -> bool {
    held.iter().any(|current| {
        current == "*"
            || current == scope
            || current.strip_suffix(":*").is_some_and(|domain| {
                !domain.is_empty() && scope.starts_with(&format!("{domain}:"))
            })
    })
}

/// Renewable, fenced ownership of one durable job attempt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerLease {
    pub worker_ref: String,
    pub epoch: u64,
    pub acquired_at_ms: i64,
    pub expires_at_ms: i64,
}

/// Retry policy + counter for a job's failure path.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RetryPolicy {
    /// Maximum number of run attempts (including the first). `0` or `1` ⇒ no retry.
    pub max_attempts: u32,
    /// Backoff between attempts, in milliseconds (advisory; the executor sleeps).
    pub backoff_ms: u64,
    /// Attempts made so far (starts at `0`, incremented by [`crate::store::JobStore::fail`]).
    pub attempts_made: u32,
}

impl RetryPolicy {
    /// Whether another attempt is allowed after the current one failed.
    pub fn retries_remaining(&self) -> bool {
        self.attempts_made < self.max_attempts.max(1)
    }
}

/// Resumable progress marker (CONCEPT:INT-P2-1): a monotonic `[0,1]` fraction, an
/// opaque progress label (not a lifecycle: nothing reads it to decide anything, MEDULLA-CQ-ORCH-R811.6), and an OPAQUE resumable-state blob the job kind defines
/// the shape of (this crate never interprets it). Persisted with the job record, so
/// a restart reads back exactly the last checkpoint a running job wrote.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub progress: f64,
    pub label: String,
    #[serde(default)]
    pub state_blob: Option<Vec<u8>>,
    pub updated_at_ms: i64,
}

/// The job lifecycle (CONCEPT:INT-P2-1) as the payload of `AnalyticsJobMachine`
/// (MEDULLA-CQ-ORCH-R811.1): exactly one variant per [`JobStage`], and the data its stage owns.
/// The lease belongs to `Running`, `Publishing` and `CancelRequested`; `not_before_ms` belongs
/// to `Backoff`; no flag beside the state decides an edge.
/// `Submitted -> Running -> Publishing(typed result) -> Succeeded`, with a failed attempt
/// waiting in `Backoff` before it is claimed again, `CancelRequested` asking the lease holder
/// to stop, and expired leases returning `Running`/`Publishing` work to `Submitted` under a
/// higher fencing epoch. `Succeeded` is impossible until both the typed result and its
/// evidence-bearing claim batch are durable. A `Failed` job never revives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum JobState {
    /// Queued for a worker. A reclaim (J13, J14) carries the checkpoint of the lapsed attempt
    /// here, and the next claim resumes from it; a job never attempted carries none.
    Submitted {
        checkpoint: Option<Checkpoint>,
    },
    Running {
        lease: WorkerLease,
        checkpoint: Checkpoint,
    },
    /// Compute finished and its typed result is durable, but the evidence-bearing
    /// claims have not yet committed. This is deliberately non-terminal.
    Publishing {
        lease: WorkerLease,
        result_ref: String,
        checkpoint: Checkpoint,
    },
    /// The lease holder is asked to stop and confirms with `ConfirmCancel`.
    CancelRequested {
        lease: WorkerLease,
        checkpoint: Checkpoint,
    },
    /// A failed attempt waits until `not_before_ms` before a worker claims it again.
    Backoff {
        not_before_ms: i64,
        checkpoint: Option<Checkpoint>,
    },
    Succeeded {
        result_ref: String,
        checkpoint: Checkpoint,
    },
    Failed {
        reason: String,
        checkpoint: Option<Checkpoint>,
    },
    Cancelled {
        checkpoint: Option<Checkpoint>,
    },
}

impl JobState {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            JobState::Succeeded { .. } | JobState::Failed { .. } | JobState::Cancelled { .. }
        )
    }

    /// The machine state of this payload: one exhaustive match, one stage per variant.
    pub fn stage(&self) -> JobStage {
        match self {
            JobState::Submitted { .. } => JobStage::Submitted,
            JobState::Running { .. } => JobStage::Running,
            JobState::Publishing { .. } => JobStage::Publishing,
            JobState::CancelRequested { .. } => JobStage::CancelRequested,
            JobState::Backoff { .. } => JobStage::Backoff,
            JobState::Succeeded { .. } => JobStage::Succeeded,
            JobState::Failed { .. } => JobStage::Failed,
            JobState::Cancelled { .. } => JobStage::Cancelled,
        }
    }

    /// The worker lease this state carries: only `Running`, `Publishing` and `CancelRequested` hold one.
    pub fn lease(&self) -> Option<&WorkerLease> {
        match self {
            JobState::Running { lease, .. }
            | JobState::Publishing { lease, .. }
            | JobState::CancelRequested { lease, .. } => Some(lease),
            _ => None,
        }
    }

    /// The lease of a leased state, for a renewal. A renewal is a data update of the state,
    /// never an event.
    pub fn lease_mut(&mut self) -> Option<&mut WorkerLease> {
        match self {
            JobState::Running { lease, .. }
            | JobState::Publishing { lease, .. }
            | JobState::CancelRequested { lease, .. } => Some(lease),
            _ => None,
        }
    }

    /// The most recent checkpoint, if this state carries one.
    pub fn checkpoint(&self) -> Option<&Checkpoint> {
        match self {
            JobState::Running { checkpoint, .. }
            | JobState::Publishing { checkpoint, .. }
            | JobState::CancelRequested { checkpoint, .. }
            | JobState::Succeeded { checkpoint, .. } => Some(checkpoint),
            JobState::Submitted { checkpoint }
            | JobState::Backoff { checkpoint, .. }
            | JobState::Failed { checkpoint, .. }
            | JobState::Cancelled { checkpoint } => checkpoint.as_ref(),
        }
    }

    /// The checkpoint of this state for an in-place data update; a checkpoint write is not an
    /// event and never assigns the state.
    pub fn checkpoint_mut(&mut self) -> Option<&mut Checkpoint> {
        match self {
            JobState::Running { checkpoint, .. }
            | JobState::Publishing { checkpoint, .. }
            | JobState::CancelRequested { checkpoint, .. }
            | JobState::Succeeded { checkpoint, .. } => Some(checkpoint),
            JobState::Submitted { checkpoint }
            | JobState::Backoff { checkpoint, .. }
            | JobState::Failed { checkpoint, .. }
            | JobState::Cancelled { checkpoint } => checkpoint.as_mut(),
        }
    }

    /// Whether a cancellation was requested of the lease holder.
    pub fn cancel_requested(&self) -> bool {
        matches!(self, JobState::CancelRequested { .. })
    }

    /// The guard facts this state carries: its lease expiry and, in `Backoff`, `not_before_ms`.
    /// The caller adds who is acting and the retry budget.
    pub fn facts(&self) -> JobFacts {
        JobFacts {
            lease_expires_at_ms: self.lease().map(|lease| lease.expires_at_ms),
            not_before_ms: match self {
                JobState::Backoff { not_before_ms, .. } => *not_before_ms,
                _ => 0,
            },
            ..JobFacts::default()
        }
    }
}

/// The durable analytics-job record (CONCEPT:INT-P2-1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnalyticsJob {
    pub job_id: JobId,
    pub input_snapshot: InputSnapshotHandle,
    pub policy: JobPolicy,
    pub algo: AlgoVersion,
    /// Opaque/pseudonymized executor payload. Raw source labels, query text,
    /// filesystem paths and identities are forbidden here.
    #[serde(default)]
    pub input_payload: Option<Vec<u8>>,
    pub retry: RetryPolicy,
    /// The one stored state of the job. Its only writer is [`AnalyticsJob::transition`]; the
    /// lease, the cancel request and the backoff time are part of the state, not fields beside it.
    pub state: JobState,
    /// Monotonic source for lease fencing; never decreases on reassignment.
    #[serde(default)]
    pub lease_epoch: u64,
    /// Most recent authenticated worker reference. Retained after lease release so
    /// a lost terminal RPC response can be retried idempotently by the same slot.
    #[serde(default)]
    pub last_worker_ref: String,
    /// The routing premises of each claim, newest last, at most 8 kept
    /// (MEDULLA-PLACEMENT-R004.5). Rewritten with the job record in the claim transaction.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routing: Vec<medulla_decision_types::decision::statistical::placement::RoutingDecision>,
    /// Durable typed result dataset. Populated before entering ``Publishing`` and
    /// retained after success so analytics output is never discarded.
    #[serde(default)]
    pub output: Option<crate::result::TypedJobResult>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

impl AnalyticsJob {
    /// The deterministic result reference (CONCEPT:INT-P2-1 determinism): a pure
    /// function of the input snapshot + full algorithm lineage, NOT of `job_id`. Two
    /// jobs (e.g. an original run and a retry submitted as a fresh `job_id`) that ran
    /// the same algorithm+params over the same snapshot converge on the SAME
    /// `result_ref` — the basis for idempotent result commit (see `claim.rs`).
    pub fn result_ref(&self) -> String {
        compute_result_ref(&self.input_snapshot, &self.algo)
    }

    /// Whether `policy.deadline_unix_ms` has passed as of `now_unix_ms`. Advisory —
    /// this crate never auto-fails a job on deadline; a caller's sweep does.
    pub fn deadline_exceeded(&self, now_unix_ms: i64) -> bool {
        matches!(self.policy.deadline_unix_ms, Some(d) if now_unix_ms >= d)
    }
}

/// Compute the deterministic `result_ref` for an `(input_snapshot, algo)` pair
/// (CONCEPT:INT-P2-1). Exposed standalone (not just as `AnalyticsJob::result_ref`) so
/// a caller can compute the WOULD-BE result_ref before submitting — e.g. to check
/// "has this exact computation already been committed?" without running it again.
pub fn compute_result_ref(snapshot: &InputSnapshotHandle, algo: &AlgoVersion) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"eg-jobs.result_ref.v2\0");
    hasher.update(snapshot.graph.as_bytes());
    hasher.update([0u8]);
    hasher.update(snapshot.version.to_le_bytes());
    hasher.update([0u8]);
    hasher.update(snapshot.dataset_ref.as_bytes());
    hasher.update([0u8]);
    hasher.update(snapshot.content_digest.as_bytes());
    hasher.update([0u8]);
    hasher.update(algo.family.as_bytes());
    hasher.update([0u8]);
    hasher.update(algo.algorithm.as_bytes());
    hasher.update([0u8]);
    hasher.update(algo.params_digest.as_bytes());
    hasher.update([0u8]);
    hasher.update(algo.code_version.as_bytes());
    hasher.update([0u8]);
    hasher.update(algo.env_version.as_bytes());
    let digest = hasher.finalize();
    format!("eg:job_result:{}", hex::encode(&digest[..16]))
}

/// Stable hex digest of a canonicalized JSON value — the standard way a caller
/// derives `AlgoVersion::params_digest` from its actual (arbitrarily-shaped)
/// parameter set without this crate needing to know that shape.
pub fn digest_params(params: &serde_json::Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"eg-jobs.params_digest.v1\0");
    // The canonical form sorts keys at every depth, so two equal parameter sets digest
    // alike whatever order the caller wrote and whatever map the build of `serde_json` uses.
    hasher.update(medulla_types_contract::contract::canonical_json(params).as_bytes());
    let digest = hasher.finalize();
    hex::encode(&digest[..16])
}

#[cfg(test)]
mod authority_tests {
    use super::*;

    fn held() -> Vec<String> {
        ["node:read", "node:write", "work:submit"]
            .map(String::from)
            .to_vec()
    }

    // spec: MEDULLA-PLACEMENT-R790.1
    #[test]
    fn a_job_authority_is_a_subset_of_the_originators_scopes_and_round_trips() {
        let needed = ["work:submit", "node:read", "node:read"]
            .map(String::from)
            .to_vec();
        let authority = JobAuthority::capture("alice", "acme", &held(), &needed, vec![]).unwrap();
        assert_eq!(authority.scopes, vec!["node:read", "work:submit"]);
        let policy = JobPolicy {
            authority: Some(authority.clone()),
            ..JobPolicy::default()
        };
        let bytes = serde_json::to_vec(&policy).unwrap();
        let back: JobPolicy = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(back.authority, Some(authority));
        let wider = ["kg:admin"].map(String::from).to_vec();
        assert_eq!(
            JobAuthority::capture("alice", "acme", &held(), &wider, vec![]),
            Err(JobAuthorityRefusal::ScopeNotHeld("kg:admin".into()))
        );
        assert_eq!(
            JobAuthority::capture("", "acme", &held(), &[], vec![]),
            Err(JobAuthorityRefusal::NoOriginator)
        );
        let bare = serde_json::to_string(&JobPolicy::default()).unwrap();
        assert!(
            !bare.contains("authority"),
            "an absent record leaves old bytes unchanged"
        );
    }

    // spec: MEDULLA-IDENTITY-R761.1
    #[test]
    fn a_recheck_verdicts_the_originators_current_grants() {
        let recorded = ["node:read", "work:submit"].map(String::from).to_vec();
        let authority = JobAuthority::capture("alice", "acme", &held(), &recorded, vec![]).unwrap();
        // A full hold mints; an unregistered originator is revoked whatever it holds.
        assert_eq!(authority.recheck(true, &held()), JobAuthorityVerdict::Mint);
        assert_eq!(
            authority.recheck(false, &held()),
            JobAuthorityVerdict::Revoked
        );
        // Holding none of the recorded scopes is revoked; holding some is narrowed.
        assert_eq!(authority.recheck(true, &[]), JobAuthorityVerdict::Revoked);
        assert_eq!(
            authority.recheck(true, &["node:read".to_string()]),
            JobAuthorityVerdict::Narrowed
        );
        // The dispatch gate's wildcard vocabulary: `*` covers everything, `node:*` covers the
        // node scope but not the work one.
        assert_eq!(
            authority.recheck(true, &["*".to_string()]),
            JobAuthorityVerdict::Mint
        );
        assert_eq!(
            authority.recheck(true, &["node:*".to_string()]),
            JobAuthorityVerdict::Narrowed
        );
        // An empty recorded set has nothing to revoke: it mints while registered.
        let bare = JobAuthority::capture("alice", "acme", &held(), &[], vec![]).unwrap();
        assert_eq!(bare.recheck(true, &[]), JobAuthorityVerdict::Mint);
        assert_eq!(bare.recheck(false, &[]), JobAuthorityVerdict::Revoked);
    }
}

#[cfg(test)]
mod digest_form_tests {
    use super::*;

    /// The literal is the first 16 bytes of SHA-256 over the domain tag and Python
    /// `json.dumps(v, sort_keys=True, separators=(",", ":"), ensure_ascii=False)`, computed
    /// outside Rust.
    #[test]
    fn params_digest_is_the_sorted_key_digest_whatever_the_key_order() {
        let first: serde_json::Value =
            serde_json::from_str(r#"{"b":{"z":1,"a":"é"},"a":[1,{"y":null,"x":2.5}]}"#).unwrap();
        let second: serde_json::Value =
            serde_json::from_str(r#"{"a":[1,{"x":2.5,"y":null}],"b":{"a":"é","z":1}}"#).unwrap();
        let expected = "4fa74fd2b9a37db9689b657d9f5b4713";
        assert_eq!(digest_params(&first), expected);
        assert_eq!(digest_params(&second), expected);
    }
}
