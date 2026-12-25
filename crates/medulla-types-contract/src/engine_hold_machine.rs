//! The machine of an engine on its data directory: whether it serves, is held after a restore or a
//! copy, was released by a person, or was moved away (`MEDULLA-DURABLE-KERNEL-R862.20`).
//!
//! [`EngineHoldState::allows`] is the one table of what an engine may do in each state.

use serde::{Deserialize, Serialize};

use crate::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// The closed state set of the engine hold machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineHoldState {
    /// The engine runs on the directory it was started on.
    #[default]
    Serving,
    /// The store was restored or copied, so another engine can still run on the same data.
    Held,
    /// A person ended the hold.
    Released,
    /// The engine was moved to another directory, and none starts here.
    Retired,
}

impl MachineState for EngineHoldState {
    fn stored(self) -> &'static str {
        match self {
            Self::Serving => "serving",
            Self::Held => "held",
            Self::Released => "released",
            Self::Retired => "retired",
        }
    }
}

/// The closed event set of the engine hold machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineHoldEvent {
    /// The store was made from a bundle or from another data directory.
    Duplicate,
    /// An administrator ends the hold.
    Release,
    /// A move into the directory is complete.
    Arrive,
    /// The engine is moved to another directory.
    Retire,
}

impl MachineEvent for EngineHoldEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Duplicate => "Duplicate",
            Self::Release => "Release",
            Self::Arrive => "Arrive",
            Self::Retire => "Retire",
        }
    }
}

/// The guards of the engine hold machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineHoldGuard {
    /// No engine can run on the source any more, and the source was not held.
    SourceRetired,
}

/// The engine hold machine.
pub const ENGINE_HOLD_MACHINE: MachineDef<EngineHoldState, EngineHoldEvent, EngineHoldGuard> =
    MachineDef {
        name: "EngineHoldMachine",
        states: &[
            EngineHoldState::Serving,
            EngineHoldState::Held,
            EngineHoldState::Released,
            EngineHoldState::Retired,
        ],
        initial: EngineHoldState::Serving,
        terminals: &[],
        events: &[
            EngineHoldEvent::Duplicate,
            EngineHoldEvent::Release,
            EngineHoldEvent::Arrive,
            EngineHoldEvent::Retire,
        ],
        guards: &[EngineHoldGuard::SourceRetired],
        edges: &[
            Edge {
                id: "H01",
                from: EngineHoldState::Serving,
                event: EngineHoldEvent::Duplicate,
                guard: None,
                to: EngineHoldState::Held,
            },
            Edge {
                id: "H02",
                from: EngineHoldState::Released,
                event: EngineHoldEvent::Duplicate,
                guard: None,
                to: EngineHoldState::Held,
            },
            Edge {
                id: "H03",
                from: EngineHoldState::Retired,
                event: EngineHoldEvent::Duplicate,
                guard: None,
                to: EngineHoldState::Held,
            },
            Edge {
                id: "H04",
                from: EngineHoldState::Held,
                event: EngineHoldEvent::Duplicate,
                guard: None,
                to: EngineHoldState::Held,
            },
            Edge {
                id: "H05",
                from: EngineHoldState::Held,
                event: EngineHoldEvent::Release,
                guard: None,
                to: EngineHoldState::Released,
            },
            Edge {
                id: "H06",
                from: EngineHoldState::Held,
                event: EngineHoldEvent::Arrive,
                guard: Some(EngineHoldGuard::SourceRetired),
                to: EngineHoldState::Serving,
            },
            Edge {
                id: "H07",
                from: EngineHoldState::Serving,
                event: EngineHoldEvent::Retire,
                guard: None,
                to: EngineHoldState::Retired,
            },
            Edge {
                id: "H08",
                from: EngineHoldState::Released,
                event: EngineHoldEvent::Retire,
                guard: None,
                to: EngineHoldState::Retired,
            },
            Edge {
                id: "H09",
                from: EngineHoldState::Held,
                event: EngineHoldEvent::Retire,
                guard: None,
                to: EngineHoldState::Retired,
            },
        ],
    };

impl EngineHoldState {
    /// The one transition function: the next state, or the typed refusal. `holds` says whether a
    /// guard holds.
    pub fn apply(
        self,
        event: EngineHoldEvent,
        holds: impl Fn(EngineHoldGuard) -> bool,
    ) -> Result<Self, TransitionRefused> {
        transition(&ENGINE_HOLD_MACHINE, self, event, holds).map(|edge| edge.to)
    }
}

/// What an engine does by itself or hands to others, as far as a hold decides about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineWork {
    /// Open the data directory and answer reads and writes.
    Serve,
    /// Fire a schedule.
    Schedules,
    /// Run a queued job in the engine's own workers.
    Jobs,
    /// Hand work or a waiting event to a worker or a consumer that asks.
    HandOut,
    /// Send the committed changes to an external stream.
    ChangeStream,
    /// Start the assignments of a delivery again whose lease ended.
    DeliveryRecovery,
    /// Copy the batch records into the external archive and expire its segments.
    Archive,
    /// Export series into the lakehouse and report their lineage.
    LakeExport,
    /// Publish, retire or delete anything in an object store outside the data directory, which the
    /// engine that the store was copied from can still use.
    ObjectRoot,
}

impl EngineWork {
    /// Every kind of work, in declaration order.
    pub const ALL: [Self; 9] = [
        Self::Serve,
        Self::Schedules,
        Self::Jobs,
        Self::HandOut,
        Self::ChangeStream,
        Self::DeliveryRecovery,
        Self::Archive,
        Self::LakeExport,
        Self::ObjectRoot,
    ];
}

impl EngineHoldState {
    /// The one table of what an engine may do in each state.
    pub const fn work(self) -> &'static [EngineWork] {
        match self {
            Self::Serving | Self::Released => &EngineWork::ALL,
            Self::Held => &[EngineWork::Serve],
            Self::Retired => &[],
        }
    }

    /// Whether an engine in this state does `work`.
    pub fn allows(self, work: EngineWork) -> bool {
        self.work().contains(&work)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transition_refused::TransitionRefusalReason;

    // spec: MEDULLA-DURABLE-KERNEL-R862.20
    #[test]
    fn every_edge_applies() {
        for edge in ENGINE_HOLD_MACHINE.edges {
            assert_eq!(
                edge.from.apply(edge.event, |_| true),
                Ok(edge.to),
                "{}",
                edge.id
            );
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.20
    #[test]
    fn every_other_pair_is_refused() {
        let machine = &ENGINE_HOLD_MACHINE;
        let mut refused_pairs = 0;
        for &state in machine.states {
            for &event in machine.events {
                let leaves = |edge: &&Edge<_, _, _>| edge.from == state && edge.event == event;
                if machine.edges.iter().any(|edge| leaves(&edge)) {
                    continue;
                }
                refused_pairs += 1;
                let refused = state.apply(event, |_| true).unwrap_err();
                let reason = if machine.is_terminal(state) {
                    TransitionRefusalReason::TerminalState
                } else {
                    TransitionRefusalReason::IllegalTransition
                };
                assert_eq!(refused.reason, reason);
                assert_eq!(refused.from, state.stored());
                assert_eq!(refused.event, event.name());
                assert_eq!(refused.machine, "EngineHoldMachine");
            }
        }
        assert_eq!(refused_pairs, 7);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.20
    #[test]
    fn a_guard_that_does_not_hold_refuses_its_edge() {
        for edge in ENGINE_HOLD_MACHINE
            .edges
            .iter()
            .filter(|edge| edge.guard.is_some())
        {
            let refused = edge.from.apply(edge.event, |_| false).unwrap_err();
            assert_eq!(
                refused.reason,
                TransitionRefusalReason::GuardFailed,
                "{}",
                edge.id
            );
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.20
    #[test]
    fn a_held_engine_only_serves_and_a_retired_one_does_nothing() {
        for work in EngineWork::ALL {
            assert!(EngineHoldState::Serving.allows(work), "{work:?}");
            assert!(EngineHoldState::Released.allows(work), "{work:?}");
            assert!(!EngineHoldState::Retired.allows(work), "{work:?}");
            let serves = work == EngineWork::Serve;
            assert_eq!(EngineHoldState::Held.allows(work), serves, "{work:?}");
        }
    }
}
