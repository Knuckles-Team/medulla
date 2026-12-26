//! `JoinedImportMachine`: an import that shares a durable commit (MEDULLA-TYPED-PACKS-R041.6).

use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// Where an import stands that shares a durable commit with others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JoinedImportState {
    /// Nobody commits the import yet.
    Waiting,
    /// A commit took the import.
    Committing,
    /// The import has its answer.
    Answered,
}

impl MachineState for JoinedImportState {
    fn stored(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Committing => "committing",
            Self::Answered => "answered",
        }
    }
}

/// An event of `JoinedImportMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JoinedImportEvent {
    /// A commit takes the import.
    Take,
    /// The commit ended with the answer of the import.
    Answer,
    /// The commit ended without an answer, by a panic; the import is told to repeat.
    Abandon,
}

impl MachineEvent for JoinedImportEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Take => "Take",
            Self::Answer => "Answer",
            Self::Abandon => "Abandon",
        }
    }
}

/// `JoinedImportMachine`: the closed edge table. Every other pair is refused.
pub static JOINED_IMPORT_MACHINE: MachineDef<JoinedImportState, JoinedImportEvent, &'static str> =
    MachineDef {
        name: "JoinedImportMachine",
        states: &[
            JoinedImportState::Waiting,
            JoinedImportState::Committing,
            JoinedImportState::Answered,
        ],
        initial: JoinedImportState::Waiting,
        terminals: &[JoinedImportState::Answered],
        events: &[
            JoinedImportEvent::Take,
            JoinedImportEvent::Answer,
            JoinedImportEvent::Abandon,
        ],
        guards: &[],
        edges: &[
            Edge {
                id: "J01",
                from: JoinedImportState::Waiting,
                event: JoinedImportEvent::Take,
                guard: None,
                to: JoinedImportState::Committing,
            },
            Edge {
                id: "J02",
                from: JoinedImportState::Committing,
                event: JoinedImportEvent::Answer,
                guard: None,
                to: JoinedImportState::Answered,
            },
            Edge {
                id: "J03",
                from: JoinedImportState::Committing,
                event: JoinedImportEvent::Abandon,
                guard: None,
                to: JoinedImportState::Answered,
            },
        ],
    };

impl JoinedImportState {
    /// The one transition function of `JoinedImportMachine`.
    pub fn apply(self, event: JoinedImportEvent) -> Result<Self, TransitionRefused> {
        transition(&JOINED_IMPORT_MACHINE, self, event, |_| false).map(|edge| edge.to)
    }
}

#[cfg(test)]
mod tests {
    use super::JoinedImportEvent::{Abandon, Answer, Take};
    use super::JoinedImportState::{Answered, Committing, Waiting};

    // spec: MEDULLA-TYPED-PACKS-R041.6
    #[test]
    fn every_edge_of_a_joined_import_and_every_refusal() {
        for (from, event, to) in [
            (Waiting, Take, Some(Committing)),
            (Waiting, Answer, None),
            (Waiting, Abandon, None),
            (Committing, Take, None),
            (Committing, Answer, Some(Answered)),
            (Committing, Abandon, Some(Answered)),
            (Answered, Take, None),
            (Answered, Answer, None),
            (Answered, Abandon, None),
        ] {
            assert_eq!(from.apply(event).ok(), to, "{from:?} {event:?}");
        }
    }
}
