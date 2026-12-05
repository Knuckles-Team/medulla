//! The phase machine of the engine's semantic stage worker (MEDULLA-FEDERATED-QUERY-R756.1).
//!
//! `run_loop` calls [`WorkerPhase::next`] at every step, so the worker's position is one
//! explicit value and an impossible step is a typed refusal, never a silent state.

/// Where the worker is in one pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerPhase {
    /// Waiting on the wake.
    Idle,
    /// Reading targets and claiming leases.
    Claiming,
    /// Completing one claimed lease.
    Executing,
    /// Handing a finished generation to S6.
    Handoff,
    /// The generation under construction was abandoned because the source moved past its pinned
    /// revision, and the next generation, at the observed revision, is being started.
    Superseded,
}

/// What happened to the worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerEvent {
    /// The wake fired.
    Woken,
    /// A lease was claimed.
    Claimed,
    /// A lease was completed and acknowledged.
    Completed,
    /// A lease was refused and released.
    Refused,
    /// Nothing is left to claim.
    Drained,
    /// The source moved past the revision a building generation is pinned to.
    Superseded,
    /// The next generation, at the observed revision, is the head.
    Advanced,
}

/// An event that has no edge from the phase it arrived in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkerPhaseError {
    /// The phase the event arrived in.
    pub phase: WorkerPhase,
    /// The event.
    pub event: WorkerEvent,
}

impl std::fmt::Display for WorkerPhaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "semantic stage worker: no edge from {:?} on {:?}",
            self.phase, self.event
        )
    }
}

impl std::error::Error for WorkerPhaseError {}

impl WorkerPhase {
    /// The phase after `event`, or the refusal when `self` has no such edge.
    pub fn next(self, event: WorkerEvent) -> Result<WorkerPhase, WorkerPhaseError> {
        use WorkerEvent::{Advanced, Claimed, Completed, Drained, Refused, Superseded, Woken};
        use WorkerPhase::{Claiming, Executing, Handoff, Idle};
        match (self, event) {
            (Claiming, Superseded) => Ok(WorkerPhase::Superseded),
            (WorkerPhase::Superseded, Advanced) => Ok(Claiming),
            (Idle, Woken) => Ok(Claiming),
            (Claiming, Claimed) => Ok(Executing),
            (Claiming, Drained) => Ok(Handoff),
            (Executing, Completed) | (Executing, Refused) => Ok(Claiming),
            (Handoff, Drained) => Ok(Idle),
            (phase, event) => Err(WorkerPhaseError { phase, event }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R756.1
    #[test]
    fn only_declared_edges_are_legal() {
        use WorkerEvent::{Advanced, Claimed, Completed, Drained, Refused, Superseded, Woken};
        use WorkerPhase::{Claiming, Executing, Handoff, Idle};
        let legal = [
            (Claiming, Superseded, WorkerPhase::Superseded),
            (WorkerPhase::Superseded, Advanced, Claiming),
            (Idle, Woken, Claiming),
            (Claiming, Claimed, Executing),
            (Claiming, Drained, Handoff),
            (Executing, Completed, Claiming),
            (Executing, Refused, Claiming),
            (Handoff, Drained, Idle),
        ];
        for phase in [Idle, Claiming, Executing, Handoff, WorkerPhase::Superseded] {
            for event in [
                Woken, Claimed, Completed, Refused, Drained, Superseded, Advanced,
            ] {
                let declared = legal
                    .iter()
                    .find(|(from, on, _)| *from == phase && *on == event);
                match declared {
                    Some((_, _, to)) => assert_eq!(phase.next(event), Ok(*to)),
                    None => assert_eq!(
                        phase.next(event),
                        Err(WorkerPhaseError { phase, event }),
                        "{phase:?} + {event:?} must be refused"
                    ),
                }
            }
        }
    }
}
