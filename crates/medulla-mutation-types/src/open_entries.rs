//! The state of the entries a graph keeps of its open rows: of its work items that are not
//! finished (MEDULLA-DURABLE-KERNEL-R028.2.3) and of its capacity leases that hold or wait for
//! capacity (MEDULLA-PLACEMENT-R786.13).
//!
//! The state is stored beside the entries, in the transaction that writes them; a graph without
//! one is `Missing`. The first reading of a graph and its result are one transaction, so there is
//! no state "being read": a kill leaves the graph as it was.

use medulla_types_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// How the kept entries of a graph's open rows stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OpenEntriesState {
    /// No entries: an earlier release wrote the graph, or its rows were replaced as a whole.
    Missing,
    /// Every open row has an entry, and each of them can be read.
    Complete,
    /// Every open row has an entry, and at least one row is damaged.
    Blocked,
}

impl MachineState for OpenEntriesState {
    fn stored(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Complete => "complete",
            Self::Blocked => "blocked",
        }
    }
}

/// An event of `OpenEntriesMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OpenEntriesEvent {
    /// The open rows were read; from Missing, every row of the graph.
    ReadRows,
    /// The rows of the graph were replaced as a whole.
    ReplaceRows,
}

impl MachineEvent for OpenEntriesEvent {
    fn name(self) -> &'static str {
        match self {
            Self::ReadRows => "ReadRows",
            Self::ReplaceRows => "ReplaceRows",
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
            OpenEntriesState::Complete,
            OpenEntriesState::Blocked,
        ],
        initial: OpenEntriesState::Missing,
        terminals: &[],
        events: &[OpenEntriesEvent::ReadRows, OpenEntriesEvent::ReplaceRows],
        guards: &[ROW_DAMAGED],
        edges: &[
            Edge {
                id: "O01",
                from: OpenEntriesState::Missing,
                event: OpenEntriesEvent::ReadRows,
                guard: Some(ROW_DAMAGED),
                to: OpenEntriesState::Blocked,
            },
            Edge {
                id: "O02",
                from: OpenEntriesState::Missing,
                event: OpenEntriesEvent::ReadRows,
                guard: None,
                to: OpenEntriesState::Complete,
            },
            Edge {
                id: "O03",
                from: OpenEntriesState::Complete,
                event: OpenEntriesEvent::ReadRows,
                guard: Some(ROW_DAMAGED),
                to: OpenEntriesState::Blocked,
            },
            Edge {
                id: "O04",
                from: OpenEntriesState::Complete,
                event: OpenEntriesEvent::ReadRows,
                guard: None,
                to: OpenEntriesState::Complete,
            },
            Edge {
                id: "O05",
                from: OpenEntriesState::Blocked,
                event: OpenEntriesEvent::ReadRows,
                guard: Some(ROW_DAMAGED),
                to: OpenEntriesState::Blocked,
            },
            Edge {
                id: "O06",
                from: OpenEntriesState::Blocked,
                event: OpenEntriesEvent::ReadRows,
                guard: None,
                to: OpenEntriesState::Complete,
            },
            Edge {
                id: "O07",
                from: OpenEntriesState::Missing,
                event: OpenEntriesEvent::ReplaceRows,
                guard: None,
                to: OpenEntriesState::Missing,
            },
            Edge {
                id: "O08",
                from: OpenEntriesState::Complete,
                event: OpenEntriesEvent::ReplaceRows,
                guard: None,
                to: OpenEntriesState::Missing,
            },
            Edge {
                id: "O09",
                from: OpenEntriesState::Blocked,
                event: OpenEntriesEvent::ReplaceRows,
                guard: None,
                to: OpenEntriesState::Missing,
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
    use super::OpenEntriesEvent::{ReadRows, ReplaceRows};
    use super::OpenEntriesState::{Blocked, Complete, Missing};
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R028.2.3, MEDULLA-PLACEMENT-R786.13
    #[test]
    fn every_edge_of_the_open_entries() {
        for from in [Missing, Complete, Blocked] {
            assert_eq!(from.apply(ReadRows, true), Ok(Blocked));
            assert_eq!(from.apply(ReadRows, false), Ok(Complete));
            assert_eq!(from.apply(ReplaceRows, false), Ok(Missing));
            assert_eq!(
                OpenEntriesState::from_stored(from.stored().as_bytes()),
                Ok(from)
            );
        }
        assert_eq!(OPEN_ENTRIES_MACHINE.edges.len(), 9);
        assert!(OpenEntriesState::from_stored(b"true").is_err());
    }
}
