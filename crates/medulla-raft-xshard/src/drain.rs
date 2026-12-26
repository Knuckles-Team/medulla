//! Bounded shard/Raft drain contract (NE-167).
//!
//! This is deliberately a small, side-effect-free state machine.  It does not
//! start workers, move data, or choose a replica count.  The live shard/Raft
//! owner supplies observations and applies the resulting membership change;
//! this module makes the ordering and safety gates explicit so that an
//! orchestrator cannot mistake a request for an observed drain.
//!
//! The durable operation identity is `(operation_id, revision, fence)`.  Every
//! acknowledgement carries that complete identity.  A caller with an old
//! revision or fence receives [`DrainError::StaleIdentity`] and cannot advance
//! the operation.

use std::collections::BTreeSet;
use std::fmt;

use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};
use serde::{Deserialize, Serialize};

use medulla_direct_state::direct_state::GroupId;
use medulla_raft::raft::NodeId;

/// Bound operation ids so a malformed/replayed request cannot grow the durable
/// drain journal without limit.
const MAX_OPERATION_ID_BYTES: usize = 128;

/// The identity that fences one drain attempt from every prior or subsequent
/// attempt for the same shard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrainIdentity {
    /// Stable caller-visible id for the drain request.
    pub operation_id: String,
    /// Monotonic revision of the shard/Raft membership view.
    pub revision: u64,
    /// Opaque fencing value issued by the authoritative membership owner.
    pub fence: u64,
}

impl DrainIdentity {
    /// Build a valid identity.  Zero is never a usable revision or fence: it is
    /// reserved for an absent/uninitialized value during restart recovery.
    pub fn new(
        operation_id: impl Into<String>,
        revision: u64,
        fence: u64,
    ) -> Result<Self, DrainError> {
        let operation_id = operation_id.into();
        if operation_id.is_empty()
            || operation_id.len() > MAX_OPERATION_ID_BYTES
            || revision == 0
            || fence == 0
        {
            return Err(DrainError::InvalidIdentity);
        }
        Ok(Self {
            operation_id,
            revision,
            fence,
        })
    }
}

/// The pre-commit membership and safety contract for one node drain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShardDrainPlan {
    pub identity: DrainIdentity,
    /// The Raft group whose durable shard is being drained.
    pub group_id: GroupId,
    /// The local durable shard index owned by `group_id`.
    pub shard_id: u32,
    /// The node that must leave this group after the drain observation.
    pub target_node: NodeId,
    /// Voters before the drain.  This is retained for rollback and replay.
    pub original_voters: BTreeSet<NodeId>,
    /// Exact voter set expected after the one planned shrink.
    pub voters_after: BTreeSet<NodeId>,
    /// The authoritative writer that must remain available throughout the
    /// operation.  Leader transfer is a separate, explicit operation.
    pub authoritative_writer: NodeId,
    /// Minimum voters required to retain a Raft quorum after the shrink.
    pub quorum_required: usize,
    /// PDB-equivalent floor: the minimum number of observed healthy voters.
    pub minimum_healthy_voters: usize,
}

impl ShardDrainPlan {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        identity: DrainIdentity,
        group_id: GroupId,
        shard_id: u32,
        target_node: NodeId,
        original_voters: BTreeSet<NodeId>,
        voters_after: BTreeSet<NodeId>,
        authoritative_writer: NodeId,
        quorum_required: usize,
        minimum_healthy_voters: usize,
    ) -> Result<Self, DrainError> {
        let plan = Self {
            identity,
            group_id,
            shard_id,
            target_node,
            original_voters,
            voters_after,
            authoritative_writer,
            quorum_required,
            minimum_healthy_voters,
        };
        plan.validate()?;
        Ok(plan)
    }

    pub fn validate(&self) -> Result<(), DrainError> {
        if !self.voter_sets_are_nonempty()
            || !self.quorum_and_health_floor_valid()
            || !self.authoritative_writer_preserved()
            || !self.target_removed_cleanly()
            || !self.voters_after_is_subset_of_original()
        {
            return Err(DrainError::InvalidPlan);
        }
        Ok(())
    }

    fn voter_sets_are_nonempty(&self) -> bool {
        !self.original_voters.is_empty() && !self.voters_after.is_empty()
    }

    fn quorum_and_health_floor_valid(&self) -> bool {
        self.quorum_required != 0
            && self.minimum_healthy_voters != 0
            && self.quorum_required <= self.original_voters.len()
            && self.voters_after.len() >= self.quorum_required
            && self.voters_after.len() >= self.minimum_healthy_voters
    }

    fn authoritative_writer_preserved(&self) -> bool {
        self.original_voters.contains(&self.authoritative_writer)
            && self.voters_after.contains(&self.authoritative_writer)
    }

    /// The target must be a current voter being removed by this plan, never the
    /// writer, and absent from the post-drain voter set.
    fn target_removed_cleanly(&self) -> bool {
        self.original_voters.contains(&self.target_node)
            && self.target_node != self.authoritative_writer
            && !self.voters_after.contains(&self.target_node)
    }

    fn voters_after_is_subset_of_original(&self) -> bool {
        self.voters_after
            .iter()
            .all(|node| self.original_voters.contains(node))
    }

    fn validates_voter_observation(
        &self,
        voters: &BTreeSet<NodeId>,
        authoritative_writer: NodeId,
        healthy_voters: usize,
    ) -> Result<(), DrainError> {
        if voters != &self.voters_after {
            return Err(DrainError::VoterSetMismatch);
        }
        if authoritative_writer != self.authoritative_writer
            || !voters.contains(&self.authoritative_writer)
        {
            return Err(DrainError::AuthoritativeWriterNotPreserved);
        }
        if voters.len() < self.quorum_required {
            return Err(DrainError::QuorumSafety);
        }
        if healthy_voters < self.minimum_healthy_voters {
            return Err(DrainError::HealthyVoterFloor);
        }
        Ok(())
    }
}

/// Durable phase of a drain operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrainPhase {
    Proposed,
    AdmissionStopRequested,
    AdmissionStopped,
    DrainObserved,
    ShrinkRequested,
    ShrinkCommitted,
    Completed,
    RollbackRequired,
    RolledBack,
    /// A restart saw an in-flight pre-shrink operation.  No old observation or
    /// command may resume it; a new fenced operation must be planned.
    RecoveryRequired,
}

// MEDULLA-PLACEMENT-R783.4 — the drain edge table; every phase write fires one of its events.
// ShardDrainMachine: the row's edge table. The ontology test compares it with state-machines-v1.ttl.
/// An event of `ShardDrainMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DrainMachineEvent {
    /// The `RequestAdmissionStop` event.
    RequestAdmissionStop,
    /// The `ConfirmAdmissionStopped` event.
    ConfirmAdmissionStopped,
    /// The `ObserveDrain` event.
    ObserveDrain,
    /// The `RequestShrink` event.
    RequestShrink,
    /// The `CommitShrink` event.
    CommitShrink,
    /// The `Complete` event.
    Complete,
    /// The `ReportPostShrinkFailure` event.
    ReportPostShrinkFailure,
    /// The `CommitRollback` event.
    CommitRollback,
    /// The `Restart` event.
    Restart,
}

impl MachineState for DrainPhase {
    fn stored(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::AdmissionStopRequested => "admission_stop_requested",
            Self::AdmissionStopped => "admission_stopped",
            Self::DrainObserved => "drain_observed",
            Self::ShrinkRequested => "shrink_requested",
            Self::ShrinkCommitted => "shrink_committed",
            Self::Completed => "completed",
            Self::RollbackRequired => "rollback_required",
            Self::RolledBack => "rolled_back",
            Self::RecoveryRequired => "recovery_required",
        }
    }
}

impl MachineEvent for DrainMachineEvent {
    fn name(self) -> &'static str {
        match self {
            Self::RequestAdmissionStop => "RequestAdmissionStop",
            Self::ConfirmAdmissionStopped => "ConfirmAdmissionStopped",
            Self::ObserveDrain => "ObserveDrain",
            Self::RequestShrink => "RequestShrink",
            Self::CommitShrink => "CommitShrink",
            Self::Complete => "Complete",
            Self::ReportPostShrinkFailure => "ReportPostShrinkFailure",
            Self::CommitRollback => "CommitRollback",
            Self::Restart => "Restart",
        }
    }
}

/// Guard of `ShardDrainMachine`: the shard no longer accepts writes.
pub const SHARD_DRAIN_GUARD_ADMISSION_NOT_ACCEPTING: &str = "AdmissionNotAccepting";
/// Guard of `ShardDrainMachine`: admission is stopped, no work is outstanding, the writer is the planned authoritative writer and healthy voters reach the planned minimum.
pub const SHARD_DRAIN_GUARD_DRAIN_SAFE: &str = "DrainSafe";
/// Guard of `ShardDrainMachine`: the observed voters, writer and healthy voters validate against the plan.
pub const SHARD_DRAIN_GUARD_VOTER_OBSERVATION_VALID: &str = "VoterObservationValid";
/// Guard of `ShardDrainMachine`: the restored voters equal the original voters, keep the planned writer, reach quorum and the healthy-voter minimum.
pub const SHARD_DRAIN_GUARD_ROLLBACK_SAFE: &str = "RollbackSafe";

/// `ShardDrainMachine`: the closed edge table. Every other pair of state and event is refused.
pub static SHARD_DRAIN_MACHINE: MachineDef<DrainPhase, DrainMachineEvent, &'static str> =
    MachineDef {
        name: "ShardDrainMachine",
        states: &[
            DrainPhase::Proposed,
            DrainPhase::AdmissionStopRequested,
            DrainPhase::AdmissionStopped,
            DrainPhase::DrainObserved,
            DrainPhase::ShrinkRequested,
            DrainPhase::ShrinkCommitted,
            DrainPhase::Completed,
            DrainPhase::RollbackRequired,
            DrainPhase::RolledBack,
            DrainPhase::RecoveryRequired,
        ],
        initial: DrainPhase::Proposed,
        terminals: &[DrainPhase::Completed, DrainPhase::RolledBack],
        events: &[
            DrainMachineEvent::RequestAdmissionStop,
            DrainMachineEvent::ConfirmAdmissionStopped,
            DrainMachineEvent::ObserveDrain,
            DrainMachineEvent::RequestShrink,
            DrainMachineEvent::CommitShrink,
            DrainMachineEvent::Complete,
            DrainMachineEvent::ReportPostShrinkFailure,
            DrainMachineEvent::CommitRollback,
            DrainMachineEvent::Restart,
        ],
        guards: &[
            SHARD_DRAIN_GUARD_ADMISSION_NOT_ACCEPTING,
            SHARD_DRAIN_GUARD_DRAIN_SAFE,
            SHARD_DRAIN_GUARD_VOTER_OBSERVATION_VALID,
            SHARD_DRAIN_GUARD_ROLLBACK_SAFE,
        ],
        edges: &[
            Edge {
                id: "DR01",
                from: DrainPhase::Proposed,
                event: DrainMachineEvent::RequestAdmissionStop,
                guard: None,
                to: DrainPhase::AdmissionStopRequested,
            },
            Edge {
                id: "DR02",
                from: DrainPhase::AdmissionStopRequested,
                event: DrainMachineEvent::ConfirmAdmissionStopped,
                guard: Some(SHARD_DRAIN_GUARD_ADMISSION_NOT_ACCEPTING),
                to: DrainPhase::AdmissionStopped,
            },
            Edge {
                id: "DR03",
                from: DrainPhase::AdmissionStopped,
                event: DrainMachineEvent::ObserveDrain,
                guard: Some(SHARD_DRAIN_GUARD_DRAIN_SAFE),
                to: DrainPhase::DrainObserved,
            },
            Edge {
                id: "DR04",
                from: DrainPhase::DrainObserved,
                event: DrainMachineEvent::RequestShrink,
                guard: None,
                to: DrainPhase::ShrinkRequested,
            },
            Edge {
                id: "DR05",
                from: DrainPhase::ShrinkRequested,
                event: DrainMachineEvent::CommitShrink,
                guard: Some(SHARD_DRAIN_GUARD_VOTER_OBSERVATION_VALID),
                to: DrainPhase::ShrinkCommitted,
            },
            Edge {
                id: "DR06",
                from: DrainPhase::ShrinkCommitted,
                event: DrainMachineEvent::Complete,
                guard: None,
                to: DrainPhase::Completed,
            },
            Edge {
                id: "DR07",
                from: DrainPhase::ShrinkCommitted,
                event: DrainMachineEvent::ReportPostShrinkFailure,
                guard: None,
                to: DrainPhase::RollbackRequired,
            },
            Edge {
                id: "DR08",
                from: DrainPhase::RollbackRequired,
                event: DrainMachineEvent::CommitRollback,
                guard: Some(SHARD_DRAIN_GUARD_ROLLBACK_SAFE),
                to: DrainPhase::RolledBack,
            },
            Edge {
                id: "DR09",
                from: DrainPhase::ShrinkCommitted,
                event: DrainMachineEvent::Restart,
                guard: None,
                to: DrainPhase::RollbackRequired,
            },
            Edge {
                id: "DR10",
                from: DrainPhase::AdmissionStopRequested,
                event: DrainMachineEvent::Restart,
                guard: None,
                to: DrainPhase::RecoveryRequired,
            },
            Edge {
                id: "DR11",
                from: DrainPhase::AdmissionStopped,
                event: DrainMachineEvent::Restart,
                guard: None,
                to: DrainPhase::RecoveryRequired,
            },
            Edge {
                id: "DR12",
                from: DrainPhase::DrainObserved,
                event: DrainMachineEvent::Restart,
                guard: None,
                to: DrainPhase::RecoveryRequired,
            },
            Edge {
                id: "DR13",
                from: DrainPhase::ShrinkRequested,
                event: DrainMachineEvent::Restart,
                guard: None,
                to: DrainPhase::RecoveryRequired,
            },
        ],
    };

impl DrainPhase {
    /// The one transition function of `ShardDrainMachine`. `guard_holds` answers each guard
    /// by name; an unguarded edge always holds.
    pub fn apply(
        self,
        event: DrainMachineEvent,
        guard_holds: impl Fn(&'static str) -> bool,
    ) -> Result<Self, TransitionRefused> {
        transition(&SHARD_DRAIN_MACHINE, self, event, guard_holds).map(|edge| edge.to)
    }
}

impl DrainPhase {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::RolledBack)
    }
}

/// Bounded failure reasons retained with the operation rather than arbitrary
/// operator text.  This keeps replay deterministic and the journal compact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrainFailure {
    PostShrinkApplyFailed,
    AuthoritativeWriterUnavailable,
    QuorumSafetyLost,
    HealthyVoterFloorLost,
    AdmissionStillOpen,
    WorkStillInFlight,
}

/// Events are acknowledgements/observations from the live owner.  They are not
/// commands that perform side effects.  Each variant carries the complete
/// [`DrainIdentity`] so stale events can never be accepted accidentally.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "event")]
pub enum DrainEvent {
    AdmissionStopRequested {
        identity: DrainIdentity,
    },
    AdmissionStopped {
        identity: DrainIdentity,
        /// Must be false.  A request to stop admission is not an observation
        /// until the owner confirms new work is rejected.
        accepting: bool,
        /// Existing work may remain in flight while admission is stopped.
        in_flight: u64,
    },
    DrainObserved {
        identity: DrainIdentity,
        /// Explicitly repeats the admission gate at the drain observation.
        admission_stopped: bool,
        /// Must be zero.  This is the distinction between a drain request and
        /// an observed, safe-to-shrink drain.
        outstanding_work: u64,
        authoritative_writer: NodeId,
        healthy_voters: usize,
    },
    ShrinkRequested {
        identity: DrainIdentity,
    },
    ShrinkCommitted {
        identity: DrainIdentity,
        voters_after: BTreeSet<NodeId>,
        authoritative_writer: NodeId,
        healthy_voters: usize,
    },
    Completed {
        identity: DrainIdentity,
    },
    PostShrinkFailure {
        identity: DrainIdentity,
        reason: DrainFailure,
    },
    RollbackCommitted {
        identity: DrainIdentity,
        restored_voters: BTreeSet<NodeId>,
        authoritative_writer: NodeId,
        healthy_voters: usize,
    },
}

impl DrainEvent {
    fn identity(&self) -> &DrainIdentity {
        match self {
            Self::AdmissionStopRequested { identity }
            | Self::AdmissionStopped { identity, .. }
            | Self::DrainObserved { identity, .. }
            | Self::ShrinkRequested { identity }
            | Self::ShrinkCommitted { identity, .. }
            | Self::Completed { identity }
            | Self::PostShrinkFailure { identity, .. }
            | Self::RollbackCommitted { identity, .. } => identity,
        }
    }
}

/// Typed state machine for a one-node shard/Raft drain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShardDrain {
    pub plan: ShardDrainPlan,
    pub phase: DrainPhase,
    pub failure: Option<DrainFailure>,
}

impl ShardDrain {
    pub fn propose(plan: ShardDrainPlan) -> Result<Self, DrainError> {
        plan.validate()?;
        Ok(Self {
            plan,
            phase: DrainPhase::Proposed,
            failure: None,
        })
    }

    pub fn identity(&self) -> &DrainIdentity {
        &self.plan.identity
    }

    /// Replay a bounded event sequence from the durable plan.  Replay uses the
    /// same identity and phase gates as live acknowledgements; a truncated,
    /// reordered, or stale journal therefore fails closed instead of yielding a
    /// plausible but unsafe completed state.
    pub fn replay(
        plan: ShardDrainPlan,
        events: impl IntoIterator<Item = DrainEvent>,
    ) -> Result<Self, DrainError> {
        let mut drain = Self::propose(plan)?;
        for event in events {
            drain.apply(event)?;
        }
        // Replay is the restart path, not a live command-folding helper.  Do
        // not return an in-flight state that a caller could accidentally treat
        // as safe to continue.
        drain.recover_after_restart();
        Ok(drain)
    }

    /// Apply one observed lifecycle event.  Identity is checked before phase,
    /// so an old ack is always reported as stale rather than accidentally being
    /// interpreted as a valid event for the current phase.
    pub fn apply(&mut self, event: DrainEvent) -> Result<(), DrainError> {
        if event.identity() != &self.plan.identity {
            return Err(DrainError::StaleIdentity);
        }

        match event {
            DrainEvent::AdmissionStopRequested { .. } => apply_admission_stop_requested(self),
            DrainEvent::AdmissionStopped { accepting, .. } => {
                apply_admission_stopped(self, accepting)
            }
            DrainEvent::DrainObserved {
                admission_stopped,
                outstanding_work,
                authoritative_writer,
                healthy_voters,
                ..
            } => apply_drain_observed(
                self,
                admission_stopped,
                outstanding_work,
                authoritative_writer,
                healthy_voters,
            ),
            DrainEvent::ShrinkRequested { .. } => apply_shrink_requested(self),
            DrainEvent::ShrinkCommitted {
                voters_after,
                authoritative_writer,
                healthy_voters,
                ..
            } => apply_shrink_committed(self, voters_after, authoritative_writer, healthy_voters),
            DrainEvent::Completed { .. } => apply_completed(self),
            DrainEvent::PostShrinkFailure { reason, .. } => apply_post_shrink_failure(self, reason),
            DrainEvent::RollbackCommitted {
                restored_voters,
                authoritative_writer,
                healthy_voters,
                ..
            } => apply_rollback_committed(
                self,
                restored_voters,
                authoritative_writer,
                healthy_voters,
            ),
        }
    }

    /// Reconcile a deserialized state after process restart.  Any in-flight
    /// pre-shrink phase is made unusable until a new fenced operation is
    /// planned.  A committed shrink is different: the side effect may already
    /// be durable, so recovery requires an explicit rollback observation.
    pub fn recover_after_restart(&mut self) -> DrainPhase {
        // Restart moves only an in-flight phase (DR09 to DR13); every other phase has no
        // Restart edge and stays as it is.
        let was_committed = self.phase == DrainPhase::ShrinkCommitted;
        if self.step(DrainMachineEvent::Restart).is_ok() && was_committed {
            self.failure = Some(DrainFailure::PostShrinkApplyFailed);
        }
        self.phase
    }

    /// The phase `event` leads to, or the drain error of a refused event. The caller
    /// checks the edge guard (its typed drain error) and then stores the phase.
    fn next_phase(&self, event: DrainMachineEvent) -> Result<DrainPhase, DrainError> {
        self.phase
            .apply(event, |_| true)
            .map_err(|_refused| self.refusal_error())
    }

    /// The drain error of an event the current phase refuses.
    fn refusal_error(&self) -> DrainError {
        match self.phase {
            DrainPhase::RecoveryRequired => DrainError::RecoveryRequired,
            DrainPhase::RollbackRequired => DrainError::RollbackRequired,
            _ => DrainError::UnexpectedPhase,
        }
    }

    /// The one writer of `phase`: applies `event` through `ShardDrainMachine` and stores the
    /// phase it leads to. Every other function reads the phase or previews it with
    /// `next_phase`; none assigns it.
    fn step(&mut self, event: DrainMachineEvent) -> Result<DrainPhase, TransitionRefused> {
        let next = self.phase.apply(event, |_| true)?;
        self.phase = next;
        Ok(next)
    }
}

// One free function per `DrainEvent` variant, called from `ShardDrain::apply`'s
// dispatch match. Kept OUTSIDE `impl ShardDrain` (rather than as further
// inherent methods) so decomposing `apply`'s cognitive complexity does not
// itself push `ShardDrain`'s inherent method count over the KISS
// `methods_per_class` cap; a free function in this module has the same access
// to `ShardDrain`'s private fields/methods as a method would.

fn apply_admission_stop_requested(drain: &mut ShardDrain) -> Result<(), DrainError> {
    drain
        .step(DrainMachineEvent::RequestAdmissionStop)
        .map_err(|_refused| drain.refusal_error())?;
    Ok(())
}

fn apply_admission_stopped(drain: &mut ShardDrain, accepting: bool) -> Result<(), DrainError> {
    drain.next_phase(DrainMachineEvent::ConfirmAdmissionStopped)?;
    if accepting {
        return Err(DrainError::AdmissionMustBeStopped);
    }
    drain
        .step(DrainMachineEvent::ConfirmAdmissionStopped)
        .map_err(|_refused| drain.refusal_error())?;
    Ok(())
}

fn apply_drain_observed(
    drain: &mut ShardDrain,
    admission_stopped: bool,
    outstanding_work: u64,
    authoritative_writer: NodeId,
    healthy_voters: usize,
) -> Result<(), DrainError> {
    drain.next_phase(DrainMachineEvent::ObserveDrain)?;
    if !admission_stopped {
        return Err(DrainError::AdmissionMustBeStopped);
    }
    if outstanding_work != 0 {
        return Err(DrainError::WorkStillInFlight);
    }
    if authoritative_writer != drain.plan.authoritative_writer {
        return Err(DrainError::AuthoritativeWriterNotPreserved);
    }
    if healthy_voters < drain.plan.minimum_healthy_voters {
        return Err(DrainError::HealthyVoterFloor);
    }
    drain
        .step(DrainMachineEvent::ObserveDrain)
        .map_err(|_refused| drain.refusal_error())?;
    Ok(())
}

fn apply_shrink_requested(drain: &mut ShardDrain) -> Result<(), DrainError> {
    drain
        .step(DrainMachineEvent::RequestShrink)
        .map_err(|_refused| drain.refusal_error())?;
    Ok(())
}

fn apply_shrink_committed(
    drain: &mut ShardDrain,
    voters_after: BTreeSet<NodeId>,
    authoritative_writer: NodeId,
    healthy_voters: usize,
) -> Result<(), DrainError> {
    drain.next_phase(DrainMachineEvent::CommitShrink)?;
    drain
        .plan
        .validates_voter_observation(&voters_after, authoritative_writer, healthy_voters)?;
    drain
        .step(DrainMachineEvent::CommitShrink)
        .map_err(|_refused| drain.refusal_error())?;
    Ok(())
}

fn apply_completed(drain: &mut ShardDrain) -> Result<(), DrainError> {
    drain
        .step(DrainMachineEvent::Complete)
        .map_err(|_refused| drain.refusal_error())?;
    Ok(())
}

fn apply_post_shrink_failure(
    drain: &mut ShardDrain,
    reason: DrainFailure,
) -> Result<(), DrainError> {
    drain
        .step(DrainMachineEvent::ReportPostShrinkFailure)
        .map_err(|_refused| DrainError::UnexpectedPhase)?;
    drain.failure = Some(reason);
    Ok(())
}

fn apply_rollback_committed(
    drain: &mut ShardDrain,
    restored_voters: BTreeSet<NodeId>,
    authoritative_writer: NodeId,
    healthy_voters: usize,
) -> Result<(), DrainError> {
    drain.next_phase(DrainMachineEvent::CommitRollback)?;
    if restored_voters != drain.plan.original_voters {
        return Err(DrainError::VoterSetMismatch);
    }
    if authoritative_writer != drain.plan.authoritative_writer
        || !restored_voters.contains(&drain.plan.authoritative_writer)
    {
        return Err(DrainError::AuthoritativeWriterNotPreserved);
    }
    if restored_voters.len() < drain.plan.quorum_required {
        return Err(DrainError::QuorumSafety);
    }
    if healthy_voters < drain.plan.minimum_healthy_voters {
        return Err(DrainError::HealthyVoterFloor);
    }
    drain
        .step(DrainMachineEvent::CommitRollback)
        .map_err(|_refused| drain.refusal_error())?;
    Ok(())
}

/// Errors are intentionally small and stable: callers can make a policy
/// decision without parsing operator text, and replay remains deterministic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrainError {
    InvalidIdentity,
    InvalidPlan,
    StaleIdentity,
    UnexpectedPhase,
    AdmissionMustBeStopped,
    WorkStillInFlight,
    AuthoritativeWriterNotPreserved,
    QuorumSafety,
    HealthyVoterFloor,
    VoterSetMismatch,
    RecoveryRequired,
    RollbackRequired,
}

impl fmt::Display for DrainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidIdentity => "invalid drain identity",
            Self::InvalidPlan => "invalid shard drain plan",
            Self::StaleIdentity => "stale drain revision or fence",
            Self::UnexpectedPhase => "drain event is invalid for the current phase",
            Self::AdmissionMustBeStopped => "admission must be stopped before draining",
            Self::WorkStillInFlight => "drain still has outstanding work",
            Self::AuthoritativeWriterNotPreserved => {
                "authoritative writer is unavailable or was not preserved"
            }
            Self::QuorumSafety => "shrink would violate the quorum floor",
            Self::HealthyVoterFloor => "observed healthy voters are below the safety floor",
            Self::VoterSetMismatch => "observed voter set does not match the fenced plan",
            Self::RecoveryRequired => "restart recovery requires a new fenced operation",
            Self::RollbackRequired => "rollback must complete before another drain event",
        };
        f.write_str(message)
    }
}

impl std::error::Error for DrainError {}

#[cfg(test)]
mod tests {
    // MEDULLA-PLACEMENT-R783.4 — the shard drain machine.
    use super::{DrainMachineEvent, DrainPhase, SHARD_DRAIN_MACHINE};
    use medulla_method_contract::transition_refused::{
        MachineEvent, MachineState, TransitionRefusalReason,
    };

    fn drain_edge_case(id: &str, from: DrainPhase, event: DrainMachineEvent, to: DrainPhase) {
        let edge = SHARD_DRAIN_MACHINE
            .edges
            .iter()
            .find(|e| e.id == id)
            .unwrap();
        assert_eq!((edge.from, edge.event, edge.to), (from, event, to));
        // Only this edge's guard holds, so a sibling edge on the same event cannot fire.
        assert_eq!(from.apply(event, |g| Some(g) == edge.guard), Ok(to));
        if edge.guard.is_some() {
            let refused = from.apply(event, |_| false).unwrap_err();
            assert_eq!(refused.reason, TransitionRefusalReason::GuardFailed);
        }
    }

    /// Every (state, event) pair with no edge.
    fn drain_illegal_pairs() -> Vec<(DrainPhase, DrainMachineEvent)> {
        let machine = &SHARD_DRAIN_MACHINE;
        let mut out = Vec::new();
        for &state in machine.states {
            for &event in machine.events {
                if !machine
                    .edges
                    .iter()
                    .any(|e| e.from == state && e.event == event)
                {
                    out.push((state, event));
                }
            }
        }
        out
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr01_proposed_request_admission_stop() {
        drain_edge_case(
            "DR01",
            DrainPhase::Proposed,
            DrainMachineEvent::RequestAdmissionStop,
            DrainPhase::AdmissionStopRequested,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr02_admission_stop_requested_confirm_admission_stopped() {
        drain_edge_case(
            "DR02",
            DrainPhase::AdmissionStopRequested,
            DrainMachineEvent::ConfirmAdmissionStopped,
            DrainPhase::AdmissionStopped,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr03_admission_stopped_observe_drain() {
        drain_edge_case(
            "DR03",
            DrainPhase::AdmissionStopped,
            DrainMachineEvent::ObserveDrain,
            DrainPhase::DrainObserved,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr04_drain_observed_request_shrink() {
        drain_edge_case(
            "DR04",
            DrainPhase::DrainObserved,
            DrainMachineEvent::RequestShrink,
            DrainPhase::ShrinkRequested,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr05_shrink_requested_commit_shrink() {
        drain_edge_case(
            "DR05",
            DrainPhase::ShrinkRequested,
            DrainMachineEvent::CommitShrink,
            DrainPhase::ShrinkCommitted,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr06_shrink_committed_complete() {
        drain_edge_case(
            "DR06",
            DrainPhase::ShrinkCommitted,
            DrainMachineEvent::Complete,
            DrainPhase::Completed,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr07_shrink_committed_report_post_shrink_failure() {
        drain_edge_case(
            "DR07",
            DrainPhase::ShrinkCommitted,
            DrainMachineEvent::ReportPostShrinkFailure,
            DrainPhase::RollbackRequired,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr08_rollback_required_commit_rollback() {
        drain_edge_case(
            "DR08",
            DrainPhase::RollbackRequired,
            DrainMachineEvent::CommitRollback,
            DrainPhase::RolledBack,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr09_shrink_committed_restart() {
        drain_edge_case(
            "DR09",
            DrainPhase::ShrinkCommitted,
            DrainMachineEvent::Restart,
            DrainPhase::RollbackRequired,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr10_admission_stop_requested_restart() {
        drain_edge_case(
            "DR10",
            DrainPhase::AdmissionStopRequested,
            DrainMachineEvent::Restart,
            DrainPhase::RecoveryRequired,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr11_admission_stopped_restart() {
        drain_edge_case(
            "DR11",
            DrainPhase::AdmissionStopped,
            DrainMachineEvent::Restart,
            DrainPhase::RecoveryRequired,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr12_drain_observed_restart() {
        drain_edge_case(
            "DR12",
            DrainPhase::DrainObserved,
            DrainMachineEvent::Restart,
            DrainPhase::RecoveryRequired,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn edge_dr13_shrink_requested_restart() {
        drain_edge_case(
            "DR13",
            DrainPhase::ShrinkRequested,
            DrainMachineEvent::Restart,
            DrainPhase::RecoveryRequired,
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn every_illegal_pair_is_refused() {
        let machine = &SHARD_DRAIN_MACHINE;
        let pairs = drain_illegal_pairs();
        assert!(!pairs.is_empty());
        for (state, event) in pairs {
            let refused = state.apply(event, |_| true).unwrap_err();
            let expected = if machine.is_terminal(state) {
                TransitionRefusalReason::TerminalState
            } else {
                TransitionRefusalReason::IllegalTransition
            };
            assert_eq!(refused.reason, expected, "{state:?} {event:?}");
        }
        for &terminal in machine.terminals {
            for &event in machine.events {
                assert!(terminal.apply(event, |_| true).is_err());
            }
        }
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn refusal_carries_machine_from_event() {
        let refused = DrainPhase::Proposed
            .apply(DrainMachineEvent::ConfirmAdmissionStopped, |_| true)
            .unwrap_err();
        assert_eq!(refused.machine, "ShardDrainMachine");
        assert_eq!(refused.from, DrainPhase::Proposed.stored());
        assert_eq!(refused.event, "ConfirmAdmissionStopped");
        assert_eq!(refused.code().as_str(), "TRANSITION_REFUSED");
    }

    /// Lines that assign the state field directly (`.<field> = <Type>::`), outside the
    /// file's `#[cfg(test)] mod tests`.
    fn direct_state_writes<'a>(source: &'a str, field: &str, ty: &str) -> Vec<&'a str> {
        let needle = format!(".{field} = {ty}::");
        let mut out = Vec::new();
        let mut previous = "";
        for line in source.lines().map(str::trim) {
            if previous == "#[cfg(test)]" && line.starts_with("mod tests") {
                break;
            }
            previous = line;
            if !line.starts_with("//") && line.contains(&needle) {
                out.push(line);
            }
        }
        out
    }

    // spec: MEDULLA-PLACEMENT-R783.10

    #[test]
    fn every_legal_transition_applies() {
        let machine = &SHARD_DRAIN_MACHINE;
        assert!(!machine.edges.is_empty());
        for edge in machine.edges {
            // Only this edge's guard holds, so a sibling edge on the same event cannot fire.
            assert_eq!(
                edge.from.apply(edge.event, |g| Some(g) == edge.guard),
                Ok(edge.to),
                "{}",
                edge.id
            );
        }
    }

    // spec: MEDULLA-PLACEMENT-R783.10

    #[test]
    fn every_illegal_pair_is_refused_with_transition_refused() {
        let pairs = drain_illegal_pairs();
        assert!(!pairs.is_empty());
        for (state, event) in pairs {
            let refused = state.apply(event, |_| true).unwrap_err();
            assert_eq!(refused.machine, "ShardDrainMachine");
            assert_eq!(refused.from, state.stored());
            assert_eq!(refused.event, event.name());
            assert_eq!(refused.code().as_str(), "TRANSITION_REFUSED");
        }
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn no_writer_sets_state_outside_apply() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/drain.rs");
        let source = std::fs::read_to_string(path).expect("writer source");
        let writes = direct_state_writes(&source, "phase", "DrainPhase");
        assert!(
            writes.is_empty(),
            "direct state writes in src/drain.rs: {writes:?}"
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.4

    #[test]
    fn every_transition_and_refusal_is_covered() {
        let machine = &SHARD_DRAIN_MACHINE;
        assert_eq!(machine.edges.len(), 13);
        assert_eq!(machine.states.len(), 10);
        let mut ids: Vec<_> = machine.edges.iter().map(|e| e.id).collect();
        ids.dedup();
        assert_eq!(ids.len(), machine.edges.len(), "edge ids are unique");
        for edge in machine.edges {
            assert!(
                !machine.is_terminal(edge.from),
                "{} leaves a terminal state",
                edge.id
            );
        }
        for &state in machine.states {
            assert_eq!(machine.state_from_stored(state.stored()), Some(state));
            for &event in machine.events {
                let legal = state.apply(event, |_| true).is_ok();
                let has_edge = machine.edges_from(state).any(|e| e.event == event);
                assert_eq!(legal, has_edge, "{state:?} {event:?}");
            }
        }
    }

    use super::*;

    fn voters(nodes: &[NodeId]) -> BTreeSet<NodeId> {
        nodes.iter().copied().collect()
    }

    fn identity() -> DrainIdentity {
        DrainIdentity::new("drain-1", 7, 99).expect("test identity")
    }

    fn plan() -> ShardDrainPlan {
        ShardDrainPlan::new(
            identity(),
            4,
            4,
            3,
            voters(&[1, 2, 3]),
            voters(&[1, 2]),
            1,
            2,
            2,
        )
        .expect("test plan")
    }

    fn drain_at_shrink_commit() -> ShardDrain {
        let id = identity();
        let mut drain = ShardDrain::propose(plan()).expect("propose");
        drain
            .apply(DrainEvent::AdmissionStopRequested {
                identity: id.clone(),
            })
            .expect("request admission stop");
        drain
            .apply(DrainEvent::AdmissionStopped {
                identity: id.clone(),
                accepting: false,
                in_flight: 2,
            })
            .expect("admission stopped");
        drain
            .apply(DrainEvent::DrainObserved {
                identity: id.clone(),
                admission_stopped: true,
                outstanding_work: 0,
                authoritative_writer: 1,
                healthy_voters: 3,
            })
            .expect("drain observed");
        drain
            .apply(DrainEvent::ShrinkRequested {
                identity: id.clone(),
            })
            .expect("request shrink");
        drain
            .apply(DrainEvent::ShrinkCommitted {
                identity: id,
                voters_after: voters(&[1, 2]),
                authoritative_writer: 1,
                healthy_voters: 2,
            })
            .expect("shrink committed");
        drain
    }

    #[test]
    fn happy_path_requires_observed_zero_work_before_shrink() {
        let id = identity();
        let mut drain = ShardDrain::propose(plan()).expect("propose");
        drain
            .apply(DrainEvent::AdmissionStopRequested {
                identity: id.clone(),
            })
            .expect("request admission stop");
        drain
            .apply(DrainEvent::AdmissionStopped {
                identity: id.clone(),
                accepting: false,
                in_flight: 1,
            })
            .expect("admission stopped");
        drain
            .apply(DrainEvent::DrainObserved {
                identity: id.clone(),
                admission_stopped: true,
                outstanding_work: 0,
                authoritative_writer: 1,
                healthy_voters: 2,
            })
            .expect("zero-work observation");
        drain
            .apply(DrainEvent::ShrinkRequested {
                identity: id.clone(),
            })
            .expect("request shrink");
        drain
            .apply(DrainEvent::ShrinkCommitted {
                identity: id.clone(),
                voters_after: voters(&[1, 2]),
                authoritative_writer: 1,
                healthy_voters: 2,
            })
            .expect("commit shrink");
        drain
            .apply(DrainEvent::Completed { identity: id })
            .expect("complete");
        assert_eq!(drain.phase, DrainPhase::Completed);
    }

    #[test]
    fn stale_ack_cannot_advance_current_revision_or_fence() {
        let mut drain = ShardDrain::propose(plan()).expect("propose");
        let stale = DrainIdentity::new("drain-1", 6, 98).expect("stale identity");
        let error = drain
            .apply(DrainEvent::AdmissionStopRequested { identity: stale })
            .expect_err("stale event denied");
        assert_eq!(error, DrainError::StaleIdentity);
        assert_eq!(drain.phase, DrainPhase::Proposed);
    }

    #[test]
    fn replay_rejects_reordered_or_stale_events() {
        let id = identity();
        let recovered = ShardDrain::replay(
            plan(),
            [DrainEvent::AdmissionStopRequested {
                identity: id.clone(),
            }],
        )
        .expect("partial replay is represented as recovery-required");
        assert_eq!(recovered.phase, DrainPhase::RecoveryRequired);

        let error = ShardDrain::replay(
            plan(),
            [DrainEvent::AdmissionStopped {
                identity: id.clone(),
                accepting: false,
                in_flight: 0,
            }],
        )
        .expect_err("replay cannot skip admission-stop request");
        assert_eq!(error, DrainError::UnexpectedPhase);

        let stale = DrainIdentity::new("drain-1", 6, 99).expect("stale identity");
        let error = ShardDrain::replay(
            plan(),
            [DrainEvent::AdmissionStopRequested { identity: stale }],
        )
        .expect_err("replay cannot accept an old revision");
        assert_eq!(error, DrainError::StaleIdentity);
    }

    #[test]
    fn writer_quorum_and_health_gates_are_fail_closed() {
        let mut drain = drain_at_shrink_commit();
        let id = identity();
        drain
            .apply(DrainEvent::PostShrinkFailure {
                identity: id.clone(),
                reason: DrainFailure::QuorumSafetyLost,
            })
            .expect("failure moves to rollback");
        assert_eq!(drain.phase, DrainPhase::RollbackRequired);

        let error = drain
            .apply(DrainEvent::RollbackCommitted {
                identity: id,
                restored_voters: voters(&[1, 2, 3]),
                authoritative_writer: 2,
                healthy_voters: 3,
            })
            .expect_err("writer replacement is not implicit");
        assert_eq!(error, DrainError::AuthoritativeWriterNotPreserved);
        assert_eq!(drain.phase, DrainPhase::RollbackRequired);
    }

    #[test]
    fn restart_pre_shrink_is_recovery_required_and_committed_shrink_requires_rollback() {
        let id = identity();
        let mut pre_shrink = ShardDrain::propose(plan()).expect("propose");
        pre_shrink
            .apply(DrainEvent::AdmissionStopRequested {
                identity: id.clone(),
            })
            .expect("request admission stop");
        assert_eq!(
            pre_shrink.recover_after_restart(),
            DrainPhase::RecoveryRequired
        );
        let error = pre_shrink
            .apply(DrainEvent::AdmissionStopped {
                identity: id,
                accepting: false,
                in_flight: 0,
            })
            .expect_err("recovery cannot resume old operation");
        assert_eq!(error, DrainError::RecoveryRequired);

        let mut committed = drain_at_shrink_commit();
        assert_eq!(
            committed.recover_after_restart(),
            DrainPhase::RollbackRequired
        );
        let id = identity();
        committed
            .apply(DrainEvent::RollbackCommitted {
                identity: id,
                restored_voters: voters(&[1, 2, 3]),
                authoritative_writer: 1,
                healthy_voters: 3,
            })
            .expect("rollback after restart");
        assert_eq!(committed.phase, DrainPhase::RolledBack);
    }

    #[test]
    fn invalid_plan_cannot_remove_authoritative_writer_or_break_quorum() {
        let writer_target = ShardDrainPlan::new(
            identity(),
            4,
            4,
            1,
            voters(&[1, 2, 3]),
            voters(&[2, 3]),
            1,
            2,
            2,
        )
        .expect_err("leader removal needs an explicit transfer operation");
        assert_eq!(writer_target, DrainError::InvalidPlan);

        let quorum_break = ShardDrainPlan::new(
            identity(),
            4,
            4,
            3,
            voters(&[1, 2, 3]),
            voters(&[1]),
            1,
            2,
            1,
        )
        .expect_err("quorum floor");
        assert_eq!(quorum_break, DrainError::InvalidPlan);
    }

    #[test]
    fn invalid_plan_rejects_empty_voter_sets_and_non_subset_after_set() {
        let empty_after = ShardDrainPlan::new(
            identity(),
            4,
            4,
            3,
            voters(&[1, 2, 3]),
            BTreeSet::new(),
            1,
            2,
            0,
        )
        .expect_err("voters_after must be non-empty");
        assert_eq!(empty_after, DrainError::InvalidPlan);

        // voters_after contains a node that was never in original_voters.
        let not_subset = ShardDrainPlan::new(
            identity(),
            4,
            4,
            3,
            voters(&[1, 2, 3]),
            voters(&[1, 9]),
            1,
            2,
            2,
        )
        .expect_err("voters_after must be a subset of original_voters");
        assert_eq!(not_subset, DrainError::InvalidPlan);
    }
}
