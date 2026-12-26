//! The machine of the object root of one graph: whether its versions belong to a live graph, or the
//! graph was deleted and its name is free for a new one.

use serde::{Deserialize, Serialize};

use crate::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// The closed state set of the object root machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectRootState {
    /// The versions belong to the graph that has the name.
    #[default]
    Live,
    /// The graph was deleted; a graph that is created under the name begins anew.
    Retired,
}

impl MachineState for ObjectRootState {
    fn stored(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Retired => "retired",
        }
    }
}

/// The closed event set of the object root machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectRootEvent {
    /// A graph is created under the name.
    Begin,
    /// A version is published.
    Commit,
    /// The graph is deleted.
    Retire,
}

impl MachineEvent for ObjectRootEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Begin => "Begin",
            Self::Commit => "Commit",
            Self::Retire => "Retire",
        }
    }
}

/// The object root machine has no guards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectRootGuard {}

/// The object root machine.
pub const OBJECT_ROOT_MACHINE: MachineDef<ObjectRootState, ObjectRootEvent, ObjectRootGuard> =
    MachineDef {
        name: "ObjectRootMachine",
        states: &[ObjectRootState::Live, ObjectRootState::Retired],
        initial: ObjectRootState::Live,
        terminals: &[],
        events: &[
            ObjectRootEvent::Begin,
            ObjectRootEvent::Commit,
            ObjectRootEvent::Retire,
        ],
        guards: &[],
        edges: &[
            Edge {
                id: "J01",
                from: ObjectRootState::Live,
                event: ObjectRootEvent::Begin,
                guard: None,
                to: ObjectRootState::Live,
            },
            Edge {
                id: "J02",
                from: ObjectRootState::Live,
                event: ObjectRootEvent::Commit,
                guard: None,
                to: ObjectRootState::Live,
            },
            Edge {
                id: "J03",
                from: ObjectRootState::Live,
                event: ObjectRootEvent::Retire,
                guard: None,
                to: ObjectRootState::Retired,
            },
            Edge {
                id: "J04",
                from: ObjectRootState::Retired,
                event: ObjectRootEvent::Begin,
                guard: None,
                to: ObjectRootState::Live,
            },
            Edge {
                id: "J05",
                from: ObjectRootState::Retired,
                event: ObjectRootEvent::Retire,
                guard: None,
                to: ObjectRootState::Retired,
            },
        ],
    };

impl ObjectRootState {
    /// The one transition function: the next state, or the typed refusal.
    pub fn apply(self, event: ObjectRootEvent) -> Result<Self, TransitionRefused> {
        transition(&OBJECT_ROOT_MACHINE, self, event, |guard| match guard {}).map(|edge| edge.to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transition_refused::TransitionRefusalReason;

    // spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002
    #[test]
    fn every_edge_applies() {
        for edge in OBJECT_ROOT_MACHINE.edges {
            assert_eq!(edge.from.apply(edge.event), Ok(edge.to), "{}", edge.id);
        }
    }

    // spec: MEDULLA-OBJECT-STORAGE-BACKEND-R002
    #[test]
    fn every_other_pair_is_refused() {
        let machine = &OBJECT_ROOT_MACHINE;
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
                assert_eq!(refused.machine, "ObjectRootMachine");
            }
        }
        assert_eq!(refused_pairs, 1);
    }
}
