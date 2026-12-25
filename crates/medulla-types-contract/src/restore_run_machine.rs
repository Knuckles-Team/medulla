//! The machine of one restore into a data directory (`MEDULLA-DURABLE-KERNEL-R862.1`). Its state is
//! the last line of the marker file in the directory, so a run that was killed shows how far it came.

use serde::{Deserialize, Serialize};

use crate::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// The closed state set of the restore run machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreRunState {
    /// The run creates the store files; some can be missing.
    #[default]
    Begun,
    /// Every store file is complete and durable; the hold is not confirmed yet.
    Installed,
    /// The run was refused, and its files are being removed.
    Undoing,
    /// The restored engine is held; only the marker file is left to remove.
    Held,
}

impl MachineState for RestoreRunState {
    fn stored(self) -> &'static str {
        match self {
            Self::Begun => "begun",
            Self::Installed => "installed",
            Self::Undoing => "undoing",
            Self::Held => "held",
        }
    }
}

/// The closed event set of the restore run machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreRunEvent {
    /// The last store file, and the replay of the archive, is complete.
    Install,
    /// The engine record says that the engine is held.
    Hold,
    /// The run is refused.
    Undo,
    /// A later run takes the directory over from a run that was killed.
    Restart,
}

impl MachineEvent for RestoreRunEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Install => "Install",
            Self::Hold => "Hold",
            Self::Undo => "Undo",
            Self::Restart => "Restart",
        }
    }
}

/// The restore run machine has no guards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreRunGuard {}

/// The restore run machine.
pub const RESTORE_RUN_MACHINE: MachineDef<RestoreRunState, RestoreRunEvent, RestoreRunGuard> =
    MachineDef {
        name: "RestoreRunMachine",
        states: &[
            RestoreRunState::Begun,
            RestoreRunState::Installed,
            RestoreRunState::Undoing,
            RestoreRunState::Held,
        ],
        initial: RestoreRunState::Begun,
        terminals: &[RestoreRunState::Held],
        events: &[
            RestoreRunEvent::Install,
            RestoreRunEvent::Hold,
            RestoreRunEvent::Undo,
            RestoreRunEvent::Restart,
        ],
        guards: &[],
        edges: &[
            Edge {
                id: "Q01",
                from: RestoreRunState::Begun,
                event: RestoreRunEvent::Install,
                guard: None,
                to: RestoreRunState::Installed,
            },
            Edge {
                id: "Q02",
                from: RestoreRunState::Installed,
                event: RestoreRunEvent::Hold,
                guard: None,
                to: RestoreRunState::Held,
            },
            Edge {
                id: "Q03",
                from: RestoreRunState::Begun,
                event: RestoreRunEvent::Undo,
                guard: None,
                to: RestoreRunState::Undoing,
            },
            Edge {
                id: "Q04",
                from: RestoreRunState::Installed,
                event: RestoreRunEvent::Undo,
                guard: None,
                to: RestoreRunState::Undoing,
            },
            Edge {
                id: "Q05",
                from: RestoreRunState::Begun,
                event: RestoreRunEvent::Restart,
                guard: None,
                to: RestoreRunState::Begun,
            },
            Edge {
                id: "Q06",
                from: RestoreRunState::Installed,
                event: RestoreRunEvent::Restart,
                guard: None,
                to: RestoreRunState::Begun,
            },
            Edge {
                id: "Q07",
                from: RestoreRunState::Undoing,
                event: RestoreRunEvent::Restart,
                guard: None,
                to: RestoreRunState::Begun,
            },
        ],
    };

impl RestoreRunState {
    /// The one transition function: the next state, or the typed refusal.
    pub fn apply(self, event: RestoreRunEvent) -> Result<Self, TransitionRefused> {
        transition(&RESTORE_RUN_MACHINE, self, event, |guard| match guard {}).map(|edge| edge.to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transition_refused::TransitionRefusalReason;

    // spec: MEDULLA-DURABLE-KERNEL-R862.1
    #[test]
    fn every_edge_applies() {
        for edge in RESTORE_RUN_MACHINE.edges {
            assert_eq!(edge.from.apply(edge.event), Ok(edge.to), "{}", edge.id);
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.1
    #[test]
    fn every_other_pair_is_refused() {
        let machine = &RESTORE_RUN_MACHINE;
        let mut refused_pairs = 0;
        for &state in machine.states {
            for &event in machine.events {
                let leaves = |edge: &&Edge<_, _, _>| edge.from == state && edge.event == event;
                if machine.edges.iter().any(|edge| leaves(&edge)) {
                    continue;
                }
                refused_pairs += 1;
                let refused = state.apply(event).unwrap_err();
                let reason = if machine.is_terminal(state) {
                    TransitionRefusalReason::TerminalState
                } else {
                    TransitionRefusalReason::IllegalTransition
                };
                assert_eq!(refused.reason, reason);
                assert_eq!(refused.from, state.stored());
                assert_eq!(refused.event, event.name());
                assert_eq!(refused.machine, "RestoreRunMachine");
            }
        }
        assert_eq!(refused_pairs, 9);
    }
}
