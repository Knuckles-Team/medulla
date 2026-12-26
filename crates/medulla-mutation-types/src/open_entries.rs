//! The state of the entries a graph keeps of its open rows: of its work items that are not
//! finished (MEDULLA-DURABLE-KERNEL-R028.2.3) and of its capacity leases that hold or wait for
//! capacity (MEDULLA-PLACEMENT-R786.13).
//!
//! The state is stored beside the entries, in the transaction that writes them. A graph without
//! rows is complete, and its first write stores that. A graph that has rows and no state is
//! `Missing`: it gets its entries piece by piece while it opens, before it is served, and a kill
//! goes on at the piece it had reached.

use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// How the kept entries of a graph's open rows stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OpenEntriesState {
    /// The graph has rows and no entries.
    Missing,
    /// The entries are written piece by piece while the graph opens.
    Building,
    /// Every open row has an entry, and each of them can be read.
    Complete,
    /// Every open row has an entry, and at least one row is damaged.
    Blocked,
}

impl MachineState for OpenEntriesState {
    fn stored(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Building => "building",
            Self::Complete => "complete",
            Self::Blocked => "blocked",
        }
    }
}

/// An event of `OpenEntriesMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OpenEntriesEvent {
    /// The graph has no rows: it is new, or a clear or a replacement has emptied it.
    Empty,
    /// One piece of the rows was read, and others follow.
    ReadPiece,
    /// The rows that can change the answer were judged: the last piece, or a written row.
    ReadRows,
}

impl MachineEvent for OpenEntriesEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Empty => "Empty",
            Self::ReadPiece => "ReadPiece",
            Self::ReadRows => "ReadRows",
        }
    }
}

/// Guard of `OpenEntriesMachine`: an open row, or one that may be open, can not be read.
pub const ROW_DAMAGED: &str = "row_damaged";

/// `OpenEntriesMachine`: the closed edge table. Every other pair is refused.
pub static OPEN_ENTRIES_MACHINE: MachineDef<OpenEntriesState, OpenEntriesEvent, &'static str> =
    MachineDef {
        name: "OpenEntriesMachine",
        states: &[
            OpenEntriesState::Missing,
            OpenEntriesState::Building,
            OpenEntriesState::Complete,
            OpenEntriesState::Blocked,
        ],
        initial: OpenEntriesState::Missing,
        terminals: &[],
        events: &[
            OpenEntriesEvent::Empty,
            OpenEntriesEvent::ReadPiece,
            OpenEntriesEvent::ReadRows,
        ],
        guards: &[ROW_DAMAGED],
        edges: &[
            Edge {
                id: "O01",
                from: OpenEntriesState::Missing,
                event: OpenEntriesEvent::Empty,
                guard: None,
                to: OpenEntriesState::Complete,
            },
            Edge {
                id: "O02",
                from: OpenEntriesState::Building,
                event: OpenEntriesEvent::Empty,
                guard: None,
                to: OpenEntriesState::Complete,
            },
            Edge {
                id: "O03",
                from: OpenEntriesState::Complete,
                event: OpenEntriesEvent::Empty,
                guard: None,
                to: OpenEntriesState::Complete,
            },
            Edge {
                id: "O04",
                from: OpenEntriesState::Blocked,
                event: OpenEntriesEvent::Empty,
                guard: None,
                to: OpenEntriesState::Complete,
            },
            Edge {
                id: "O05",
                from: OpenEntriesState::Missing,
                event: OpenEntriesEvent::ReadPiece,
                guard: None,
                to: OpenEntriesState::Building,
            },
            Edge {
                id: "O06",
                from: OpenEntriesState::Building,
                event: OpenEntriesEvent::ReadPiece,
                guard: None,
                to: OpenEntriesState::Building,
            },
            Edge {
                id: "O07",
                from: OpenEntriesState::Missing,
                event: OpenEntriesEvent::ReadRows,
                guard: Some(ROW_DAMAGED),
                to: OpenEntriesState::Blocked,
            },
            Edge {
                id: "O08",
                from: OpenEntriesState::Missing,
                event: OpenEntriesEvent::ReadRows,
                guard: None,
                to: OpenEntriesState::Complete,
            },
            Edge {
                id: "O09",
                from: OpenEntriesState::Building,
                event: OpenEntriesEvent::ReadRows,
                guard: Some(ROW_DAMAGED),
                to: OpenEntriesState::Blocked,
            },
            Edge {
                id: "O10",
                from: OpenEntriesState::Building,
                event: OpenEntriesEvent::ReadRows,
                guard: None,
                to: OpenEntriesState::Complete,
            },
            Edge {
                id: "O11",
                from: OpenEntriesState::Complete,
                event: OpenEntriesEvent::ReadRows,
                guard: Some(ROW_DAMAGED),
                to: OpenEntriesState::Blocked,
            },
            Edge {
                id: "O12",
                from: OpenEntriesState::Complete,
                event: OpenEntriesEvent::ReadRows,
                guard: None,
                to: OpenEntriesState::Complete,
            },
            Edge {
                id: "O13",
                from: OpenEntriesState::Blocked,
                event: OpenEntriesEvent::ReadRows,
                guard: Some(ROW_DAMAGED),
                to: OpenEntriesState::Blocked,
            },
            Edge {
                id: "O14",
                from: OpenEntriesState::Blocked,
                event: OpenEntriesEvent::ReadRows,
                guard: None,
                to: OpenEntriesState::Complete,
            },
        ],
    };

impl OpenEntriesState {
    /// The one transition function of `OpenEntriesMachine`.
    pub fn apply(
        self,
        event: OpenEntriesEvent,
        row_damaged: bool,
    ) -> Result<Self, TransitionRefused> {
        transition(&OPEN_ENTRIES_MACHINE, self, event, |guard| {
            guard == ROW_DAMAGED && row_damaged
        })
        .map(|edge| edge.to)
    }

    /// The state a stored text names.
    pub fn from_stored(stored: &[u8]) -> Result<Self, String> {
        std::str::from_utf8(stored)
            .ok()
            .and_then(|text| OPEN_ENTRIES_MACHINE.state_from_stored(text))
            .ok_or_else(|| "the stored state of the open entries names no state".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::OpenEntriesEvent::{Empty, ReadPiece, ReadRows};
    use super::OpenEntriesState::{Blocked, Building, Complete, Missing};
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R028.2.3, MEDULLA-PLACEMENT-R786.13
    #[test]
    fn every_edge_of_the_open_entries() {
        for from in [Missing, Building, Complete, Blocked] {
            assert_eq!(from.apply(Empty, false), Ok(Complete));
            assert_eq!(from.apply(ReadRows, true), Ok(Blocked));
            assert_eq!(from.apply(ReadRows, false), Ok(Complete));
            // A graph that is served never goes back to being built.
            let piece = from.apply(ReadPiece, false);
            assert_eq!(
                piece.ok(),
                matches!(from, Missing | Building).then_some(Building)
            );
            assert_eq!(
                OpenEntriesState::from_stored(from.stored().as_bytes()),
                Ok(from)
            );
        }
        assert_eq!(OPEN_ENTRIES_MACHINE.edges.len(), 14);
        assert!(OpenEntriesState::from_stored(b"true").is_err());
    }
}
