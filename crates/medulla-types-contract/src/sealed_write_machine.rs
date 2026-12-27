//! The machine of a write over several graphs or stores that was admitted and sealed, and that the
//! engine finishes when its caller can not (MEDULLA-DURABLE-KERNEL-R034.2).
//!
//! `Running` belongs to one worker, which holds the lock of the receipt. It is not stored as such:
//! an attempt is recorded in the audit log before it begins, so an attempt that a stop of the
//! process ended counts as failed at the next start.

use serde::{Deserialize, Serialize};

use crate::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// The closed state set of the sealed write machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SealedWriteState {
    /// The write was admitted and its plan is stored. Nobody works on it.
    #[default]
    Sealed,
    /// One worker of the engine finishes the write.
    Running,
    /// Every part of the write has its result, and the plan is erased.
    Done,
    /// The engine gave the write up. The receipt names what is written and what is missing.
    Refused,
}

impl MachineState for SealedWriteState {
    fn stored(self) -> &'static str {
        match self {
            Self::Sealed => "sealed",
            Self::Running => "running",
            Self::Done => "done",
            Self::Refused => "refused",
        }
    }
}

/// The closed event set of the sealed write machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealedWriteEvent {
    /// A worker takes the write under the lock of its receipt.
    Take,
    /// Every part of the write has its result.
    Finish,
    /// The attempt did not reach the end, or the process stopped in it.
    Fail,
    /// The last allowed attempt failed, or nothing is written and nobody repeated the write in time.
    GiveUp,
}

impl MachineEvent for SealedWriteEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Take => "Take",
            Self::Finish => "Finish",
            Self::Fail => "Fail",
            Self::GiveUp => "GiveUp",
        }
    }
}

/// The guards of the sealed write machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealedWriteGuard {
    /// The write has been tried less often than the configuration allows.
    AttemptsLeft,
}

/// The sealed write machine.
pub const SEALED_WRITE_MACHINE: MachineDef<SealedWriteState, SealedWriteEvent, SealedWriteGuard> =
    MachineDef {
        name: "SealedWriteMachine",
        states: &[
            SealedWriteState::Sealed,
            SealedWriteState::Running,
            SealedWriteState::Done,
            SealedWriteState::Refused,
        ],
        initial: SealedWriteState::Sealed,
        terminals: &[SealedWriteState::Done, SealedWriteState::Refused],
        events: &[
            SealedWriteEvent::Take,
            SealedWriteEvent::Finish,
            SealedWriteEvent::Fail,
            SealedWriteEvent::GiveUp,
        ],
        guards: &[SealedWriteGuard::AttemptsLeft],
        edges: &[
            Edge {
                id: "F01",
                from: SealedWriteState::Sealed,
                event: SealedWriteEvent::Take,
                guard: None,
                to: SealedWriteState::Running,
            },
            Edge {
                id: "F02",
                from: SealedWriteState::Running,
                event: SealedWriteEvent::Finish,
                guard: None,
                to: SealedWriteState::Done,
            },
            Edge {
                id: "F03",
                from: SealedWriteState::Running,
                event: SealedWriteEvent::Fail,
                guard: Some(SealedWriteGuard::AttemptsLeft),
                to: SealedWriteState::Sealed,
            },
            Edge {
                id: "F04",
                from: SealedWriteState::Running,
                event: SealedWriteEvent::GiveUp,
                guard: None,
                to: SealedWriteState::Refused,
            },
        ],
    };

impl SealedWriteState {
    /// The one transition function: the next state, or the typed refusal.
    pub fn apply(
        self,
        event: SealedWriteEvent,
        attempts_left: bool,
    ) -> Result<Self, TransitionRefused> {
        transition(&SEALED_WRITE_MACHINE, self, event, |guard| match guard {
            SealedWriteGuard::AttemptsLeft => attempts_left,
        })
        .map(|edge| edge.to)
    }

    /// The state after an attempt that did not reach the end.
    pub fn after_failure(self, attempts_left: bool) -> Result<Self, TransitionRefused> {
        let event = match attempts_left {
            true => SealedWriteEvent::Fail,
            false => SealedWriteEvent::GiveUp,
        };
        self.apply(event, attempts_left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transition_refused::TransitionRefusalReason;

    // spec: MEDULLA-DURABLE-KERNEL-R034.2
    #[test]
    fn every_edge_applies_and_every_other_pair_is_refused() {
        let machine = &SEALED_WRITE_MACHINE;
        for &state in machine.states {
            for &event in machine.events {
                let edge = machine
                    .edges
                    .iter()
                    .find(|edge| edge.from == state && edge.event == event);
                match edge {
                    Some(edge) => assert_eq!(state.apply(event, true), Ok(edge.to), "{}", edge.id),
                    None => assert!(state.apply(event, true).is_err(), "{state:?} {event:?}"),
                }
            }
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R034.2
    #[test]
    fn a_write_is_given_up_after_its_last_attempt() {
        let running = SealedWriteState::Running;
        assert_eq!(running.after_failure(true), Ok(SealedWriteState::Sealed));
        assert_eq!(running.after_failure(false), Ok(SealedWriteState::Refused));
        let refused = running.apply(SealedWriteEvent::Fail, false).unwrap_err();
        assert_eq!(refused.reason, TransitionRefusalReason::GuardFailed);
    }
}
