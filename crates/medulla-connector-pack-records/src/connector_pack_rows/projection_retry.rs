//! MEDULLA-TYPED-PACKS-R096.2: per-pack projection retry state.
//!
//! The import outbox is ordered: a row that stays leased holds every later
//! row behind it. So the projection worker resolves every row in the sweep
//! that claims it, and a retryable projection failure moves THAT pack into
//! its own durable retry state on its head row instead: the head record, the
//! attempt count, the next-attempt time and the last refusal code. Retries
//! run from that state. When the attempts run out the state becomes a
//! recorded failure that keeps its code; the head stays not visible
//! and `AttachPack` refuses with that code at once. No further attempt is
//! scheduled then, but a new event of the pack or an administrator may still
//! have it projected.
//!
//! The lifecycle is `PackProjectionMachine` in `state-machines-v1.ttl`;
//! [`PACK_PROJECTION_MACHINE`] is the same edge table. The graph of a pack is
//! one instance of it, stored with the head and its import record and written
//! by [`ConnectorPackHeadRow::end_projection`] alone; the catalog of a pack is
//! another, stored with the statement it follows from. A projection that
//! applied never becomes a failed one.

use medulla_catalog_types::connector_pack::{PackImportRecord, PackProjectionState};
use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};
use serde::{Deserialize, Serialize};

use super::ConnectorPackHeadRow;

/// Where one head record's projection stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionPhase {
    /// Queued on the import outbox; not yet attempted.
    Pending,
    /// A retryable failure; another attempt is scheduled.
    Retrying,
    /// The projection applied; the head is visible.
    Applied,
    /// The attempts ran out or the failure is not retryable: nothing more is scheduled.
    Failed,
}

impl MachineState for ProjectionPhase {
    fn stored(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Retrying => "retrying",
            Self::Applied => "applied",
            Self::Failed => "failed",
        }
    }
}

/// The closed event set of `PackProjectionMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProjectionEvent {
    /// The projection committed.
    Apply,
    /// The projection failed with a retryable code.
    FailRetryable,
    /// The projection failed with a code that is not retryable.
    Refuse,
}

impl MachineEvent for ProjectionEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Apply => "Apply",
            Self::FailRetryable => "FailRetryable",
            Self::Refuse => "Refuse",
        }
    }
}

/// The guard of a retryable failure: the attempt just made is below the
/// `connector_pack.projection_max_attempts` knob.
pub const ATTEMPTS_LEFT: &str = "attempts_left";

/// `PackProjectionMachine`: the closed edge table. Every other pair is refused.
pub static PACK_PROJECTION_MACHINE: MachineDef<ProjectionPhase, ProjectionEvent, &'static str> =
    MachineDef {
        name: "PackProjectionMachine",
        states: &[
            ProjectionPhase::Pending,
            ProjectionPhase::Retrying,
            ProjectionPhase::Applied,
            ProjectionPhase::Failed,
        ],
        initial: ProjectionPhase::Pending,
        terminals: &[],
        events: &[
            ProjectionEvent::Apply,
            ProjectionEvent::FailRetryable,
            ProjectionEvent::Refuse,
        ],
        guards: &[ATTEMPTS_LEFT],
        edges: &[
            Edge {
                id: "P01",
                from: ProjectionPhase::Pending,
                event: ProjectionEvent::Apply,
                guard: None,
                to: ProjectionPhase::Applied,
            },
            Edge {
                id: "P02",
                from: ProjectionPhase::Pending,
                event: ProjectionEvent::FailRetryable,
                guard: Some(ATTEMPTS_LEFT),
                to: ProjectionPhase::Retrying,
            },
            Edge {
                id: "P03",
                from: ProjectionPhase::Pending,
                event: ProjectionEvent::FailRetryable,
                guard: None,
                to: ProjectionPhase::Failed,
            },
            Edge {
                id: "P04",
                from: ProjectionPhase::Pending,
                event: ProjectionEvent::Refuse,
                guard: None,
                to: ProjectionPhase::Failed,
            },
            Edge {
                id: "P05",
                from: ProjectionPhase::Retrying,
                event: ProjectionEvent::Apply,
                guard: None,
                to: ProjectionPhase::Applied,
            },
            Edge {
                id: "P06",
                from: ProjectionPhase::Retrying,
                event: ProjectionEvent::FailRetryable,
                guard: Some(ATTEMPTS_LEFT),
                to: ProjectionPhase::Retrying,
            },
            Edge {
                id: "P07",
                from: ProjectionPhase::Retrying,
                event: ProjectionEvent::FailRetryable,
                guard: None,
                to: ProjectionPhase::Failed,
            },
            Edge {
                id: "P08",
                from: ProjectionPhase::Retrying,
                event: ProjectionEvent::Refuse,
                guard: None,
                to: ProjectionPhase::Failed,
            },
            Edge {
                id: "P09",
                from: ProjectionPhase::Failed,
                event: ProjectionEvent::Apply,
                guard: None,
                to: ProjectionPhase::Applied,
            },
            Edge {
                id: "P10",
                from: ProjectionPhase::Failed,
                event: ProjectionEvent::FailRetryable,
                guard: None,
                to: ProjectionPhase::Failed,
            },
            Edge {
                id: "P11",
                from: ProjectionPhase::Failed,
                event: ProjectionEvent::Refuse,
                guard: None,
                to: ProjectionPhase::Failed,
            },
            Edge {
                id: "P12",
                from: ProjectionPhase::Applied,
                event: ProjectionEvent::Apply,
                guard: None,
                to: ProjectionPhase::Applied,
            },
        ],
    };

impl ProjectionPhase {
    /// The one transition function of `PackProjectionMachine`.
    pub fn apply(
        self,
        event: ProjectionEvent,
        attempts_left: bool,
    ) -> Result<Self, TransitionRefused> {
        transition(&PACK_PROJECTION_MACHINE, self, event, |guard| {
            guard == ATTEMPTS_LEFT && attempts_left
        })
        .map(|edge| edge.to)
    }
}

/// The durable retry state of one head record's projection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackProjectionRetry {
    /// The head record the state belongs to; a newer head starts afresh.
    pub record_id: String,
    /// Attempts made so far.
    pub attempt: u32,
    /// When the next attempt is due; meaningless once terminal.
    pub next_attempt_ms: u64,
    /// The last refusal code.
    pub code: String,
    /// What the code means, with the terms of the pack at fault.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Where the retry stands: `retrying` while attempts remain, `failed` once
    /// they do not.
    pub phase: ProjectionPhase,
}

impl PackProjectionRetry {
    /// Whether no further attempt is scheduled.
    pub fn is_terminal(&self) -> bool {
        self.phase == ProjectionPhase::Failed
    }
}

/// The retry knobs, read from the registry by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryKnobs {
    /// `connector_pack.projection_max_attempts`.
    pub max_attempts: u32,
    /// `connector_pack.projection_backoff_ms`: the first delay; each later
    /// attempt doubles it.
    pub backoff_ms: u64,
}

/// One attempt that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedAttempt {
    /// The refusal code.
    pub code: String,
    /// What went wrong, bounded and without control characters.
    pub detail: Option<String>,
    /// Whether another attempt may succeed.
    pub retryable: bool,
    /// When it failed.
    pub now_ms: u64,
    /// The knobs the next attempt follows.
    pub knobs: RetryKnobs,
}

impl FailedAttempt {
    /// A failure after which nothing more is scheduled.
    pub fn last(code: String, detail: Option<String>) -> Self {
        let knobs = RetryKnobs {
            max_attempts: 0,
            backoff_ms: 0,
        };
        Self {
            code,
            detail,
            retryable: false,
            now_ms: 0,
            knobs,
        }
    }
}

/// The state after one more failure of the work on `record_id`, which stood at `from`. `prior`
/// counts the attempts before; one of another record does not count.
pub(super) fn next_retry(
    from: ProjectionPhase,
    prior: Option<&PackProjectionRetry>,
    record_id: &str,
    failed: &FailedAttempt,
) -> Result<PackProjectionRetry, TransitionRefused> {
    let made = prior
        .filter(|state| state.record_id == record_id)
        .map_or(0, |state| state.attempt);
    let attempt = made.saturating_add(1);
    let event = if failed.retryable {
        ProjectionEvent::FailRetryable
    } else {
        ProjectionEvent::Refuse
    };
    let phase = from.apply(event, attempt < failed.knobs.max_attempts)?;
    let shift = attempt.saturating_sub(1).min(16);
    let delay = failed.knobs.backoff_ms.saturating_mul(1u64 << shift);
    Ok(PackProjectionRetry {
        record_id: record_id.to_string(),
        attempt,
        next_attempt_ms: failed.now_ms.saturating_add(delay),
        code: failed.code.clone(),
        detail: failed.detail.clone(),
        phase,
    })
}

/// How one attempt to project the graph of a pack ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionOutcome {
    /// The graph holds the pack at this version.
    Applied {
        /// The graph of the pack.
        graph: String,
        /// The version it holds the pack at.
        graph_version: u64,
    },
    /// The attempt failed.
    Failed(FailedAttempt),
}

impl ProjectionOutcome {
    /// The outcome as the head, its receipt and its import record show it.
    pub fn shown(&self) -> PackProjectionState {
        match self {
            Self::Applied {
                graph,
                graph_version,
            } => PackProjectionState::Applied {
                graph: graph.clone(),
                graph_version: *graph_version,
            },
            Self::Failed(failed) => PackProjectionState::Failed {
                code: failed.code.clone(),
                detail: failed.detail.clone(),
            },
        }
    }
}

impl ConnectorPackHeadRow {
    /// The retry state of the current record's graph, when an attempt failed.
    pub fn graph_retry(&self) -> Option<&PackProjectionRetry> {
        self.projection_retry
            .as_ref()
            .filter(|retry| retry.record_id == self.head.record_id)
            .filter(|_| self.projection_phase() != ProjectionPhase::Applied)
    }

    /// Where the graph of the current record stands. A pack that has no graph is at the end.
    pub fn projection_phase(&self) -> ProjectionPhase {
        let retry = self.projection_retry.as_ref();
        let retry = retry.filter(|retry| retry.record_id == self.head.record_id);
        match (&self.receipt.projection, retry) {
            (PackProjectionState::None | PackProjectionState::Applied { .. }, _) => {
                ProjectionPhase::Applied
            }
            (_, Some(retry)) => retry.phase,
            (PackProjectionState::Pending, None) => ProjectionPhase::Pending,
            (PackProjectionState::Failed { .. }, None) => ProjectionPhase::Failed,
        }
    }

    /// End one attempt to project the graph of the current record: the only writer of its state
    /// on the head, on the receipt and on `record`. An applied one turns the head visible.
    pub fn end_projection(
        &mut self,
        record: &mut PackImportRecord,
        outcome: &ProjectionOutcome,
    ) -> Result<(), TransitionRefused> {
        let from = self.projection_phase();
        match outcome {
            ProjectionOutcome::Applied { .. } => {
                from.apply(ProjectionEvent::Apply, false)?;
                self.projection_retry = None;
                self.head.visible_record_id = Some(self.head.record_id.clone());
            }
            ProjectionOutcome::Failed(failed) => {
                let prior = self.projection_retry.as_ref();
                let next = next_retry(from, prior, &self.head.record_id, failed)?;
                self.projection_retry = Some(next);
            }
        }
        record.projection = outcome.shown();
        self.receipt.projection = outcome.shown();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KNOBS: RetryKnobs = RetryKnobs {
        max_attempts: 3,
        backoff_ms: 100,
    };

    fn failed(code: &str, retryable: bool, now_ms: u64) -> FailedAttempt {
        FailedAttempt {
            code: code.into(),
            detail: None,
            retryable,
            now_ms,
            knobs: KNOBS,
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R096.2
    #[test]
    fn retries_back_off_and_end_in_a_failure_that_keeps_its_code() {
        let busy = "PACK_PROJECTION_STORE_BUSY";
        let next = |prior: Option<&PackProjectionRetry>, record: &str, failed: FailedAttempt| {
            let from = prior.filter(|state| state.record_id == record);
            let from = from.map_or(ProjectionPhase::Pending, |state| state.phase);
            next_retry(from, prior, record, &failed).unwrap()
        };
        let first = next(None, "r1", failed("BODY", true, 1000));
        assert_eq!((first.attempt, first.next_attempt_ms), (1, 1100));
        assert!(!first.is_terminal());
        let second = next(Some(&first), "r1", failed(busy, true, 2000));
        assert_eq!((second.attempt, second.next_attempt_ms), (2, 2200));
        let third = next(Some(&second), "r1", failed(busy, true, 3000));
        assert_eq!(third.attempt, 3);
        assert!(third.is_terminal(), "the knob's attempts are used up");
        assert_eq!(third.code, busy);
        // Another failure schedules nothing either; the state names the last code.
        let fourth = next(Some(&third), "r1", failed("X", true, 4000));
        assert!(fourth.is_terminal());
        assert_eq!(fourth.code, "X");
        // A newer head record starts afresh.
        assert_eq!(next(Some(&third), "r2", failed("X", true, 4000)).attempt, 1);
        // A failure that is not retryable is the last one at once.
        assert!(next(None, "r3", failed("BODY_MISSING", false, 0)).is_terminal());
    }

    // spec: MEDULLA-TYPED-PACKS-R096.2
    #[test]
    fn every_edge_of_the_projection_and_every_refusal() {
        use ProjectionEvent::{Apply, FailRetryable, Refuse};
        use ProjectionPhase::{Applied, Failed, Pending, Retrying};
        for from in [Pending, Retrying] {
            assert_eq!(from.apply(Apply, false), Ok(Applied));
            assert_eq!(from.apply(FailRetryable, true), Ok(Retrying));
            assert_eq!(from.apply(FailRetryable, false), Ok(Failed));
            assert_eq!(from.apply(Refuse, true), Ok(Failed));
        }
        for attempts_left in [true, false] {
            assert_eq!(Failed.apply(Apply, attempts_left), Ok(Applied));
            assert_eq!(Failed.apply(FailRetryable, attempts_left), Ok(Failed));
            assert_eq!(Failed.apply(Refuse, attempts_left), Ok(Failed));
            assert_eq!(Applied.apply(Apply, attempts_left), Ok(Applied));
            for event in [FailRetryable, Refuse] {
                let refused = Applied.apply(event, attempts_left).unwrap_err();
                assert_eq!(
                    (refused.from.as_str(), refused.event.as_str()),
                    ("applied", event.name())
                );
            }
        }
    }

    const MACHINES: &str = include_str!("../../../medulla-core/ontology/state-machines-v1.ttl");

    fn title(stored: &str) -> String {
        format!("{}{}", stored[..1].to_uppercase(), &stored[1..])
    }

    // spec: MEDULLA-TYPED-PACKS-R096.2
    #[test]
    fn the_ontology_describes_the_same_machine() {
        assert!(MACHINES.contains(":PackProjectionMachine a :StateMachine"));
        for state in PACK_PROJECTION_MACHINE.states {
            assert!(MACHINES.contains(&format!(
                ":PackProjectionMachine_{} a",
                title(state.stored())
            )));
        }
        for edge in PACK_PROJECTION_MACHINE.edges {
            let block = format!(
                ":PackProjectionMachine_{} a :PackProjectionTransition",
                edge.id
            );
            let start = MACHINES.find(&block).expect("edge declared");
            let text = &MACHINES[start..];
            let text = &text[..text.find(" .\n").unwrap()];
            assert!(text.contains(&format!(
                ":fromState :PackProjectionMachine_{}",
                title(edge.from.stored())
            )));
            assert!(text.contains(&format!(
                ":toState :PackProjectionMachine_{}",
                title(edge.to.stored())
            )));
            assert!(text.contains(&format!(
                ":firedBy :PackProjectionMachine_Event_{}",
                edge.event.name()
            )));
            assert_eq!(
                text.contains(":guardedBy :PackProjectionMachine_Guard_AttemptsLeft"),
                edge.guard.is_some(),
                "{}",
                edge.id
            );
        }
    }
}
