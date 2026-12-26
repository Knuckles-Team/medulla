//! `PackCatalogMachine`: how the catalog of a connector moves (MEDULLA-TYPED-PACKS-R106.10).
//!
//! The state is stored on the head of the pack and shown by the overview.
//! [`PackCatalogProgress::apply`] is the only function that gives a new one.

use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

use super::overview::PackCatalogProgress;

impl MachineState for PackCatalogProgress {
    fn stored(self) -> &'static str {
        match self {
            Self::Undescribed => "undescribed",
            Self::Waiting => "waiting",
            Self::Written => "written",
            Self::Withdrawn => "withdrawn",
        }
    }
}

/// An event of `PackCatalogMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackCatalogEvent {
    /// A host states what it serves of the current pack.
    Describe,
    /// An import puts another pack in the place of the current one.
    ReplacePack,
    /// The graph holds a catalog derived from a pack and a statement.
    Write,
    /// The graph holds nothing of the connector, because nobody may import its pack.
    Withdraw,
}

impl MachineEvent for PackCatalogEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Describe => "Describe",
            Self::ReplacePack => "ReplacePack",
            Self::Write => "Write",
            Self::Withdraw => "Withdraw",
        }
    }
}

/// Guard of `PackCatalogMachine`: the host states what it stated last.
pub const SAME_STATEMENT: &str = "same_statement";
/// Guard of `PackCatalogMachine`: the catalog was derived from the current pack and the last statement.
pub const STATEMENT_CURRENT: &str = "statement_current";

/// `PackCatalogMachine`: the closed edge table. Every other pair is refused.
pub static PACK_CATALOG_MACHINE: MachineDef<PackCatalogProgress, PackCatalogEvent, &'static str> =
    MachineDef {
        name: "PackCatalogMachine",
        states: &[
            PackCatalogProgress::Undescribed,
            PackCatalogProgress::Waiting,
            PackCatalogProgress::Written,
            PackCatalogProgress::Withdrawn,
        ],
        initial: PackCatalogProgress::Undescribed,
        terminals: &[],
        events: &[
            PackCatalogEvent::Describe,
            PackCatalogEvent::ReplacePack,
            PackCatalogEvent::Write,
            PackCatalogEvent::Withdraw,
        ],
        guards: &[SAME_STATEMENT, STATEMENT_CURRENT],
        edges: &[
            Edge {
                id: "C01",
                from: PackCatalogProgress::Undescribed,
                event: PackCatalogEvent::Describe,
                guard: None,
                to: PackCatalogProgress::Waiting,
            },
            Edge {
                id: "C02",
                from: PackCatalogProgress::Waiting,
                event: PackCatalogEvent::Describe,
                guard: None,
                to: PackCatalogProgress::Waiting,
            },
            Edge {
                id: "C03",
                from: PackCatalogProgress::Written,
                event: PackCatalogEvent::Describe,
                guard: Some(SAME_STATEMENT),
                to: PackCatalogProgress::Written,
            },
            Edge {
                id: "C04",
                from: PackCatalogProgress::Written,
                event: PackCatalogEvent::Describe,
                guard: None,
                to: PackCatalogProgress::Waiting,
            },
            Edge {
                id: "C05",
                from: PackCatalogProgress::Withdrawn,
                event: PackCatalogEvent::Describe,
                guard: None,
                to: PackCatalogProgress::Waiting,
            },
            Edge {
                id: "C06",
                from: PackCatalogProgress::Waiting,
                event: PackCatalogEvent::ReplacePack,
                guard: None,
                to: PackCatalogProgress::Waiting,
            },
            Edge {
                id: "C07",
                from: PackCatalogProgress::Written,
                event: PackCatalogEvent::ReplacePack,
                guard: None,
                to: PackCatalogProgress::Waiting,
            },
            Edge {
                id: "C08",
                from: PackCatalogProgress::Withdrawn,
                event: PackCatalogEvent::ReplacePack,
                guard: None,
                to: PackCatalogProgress::Withdrawn,
            },
            Edge {
                id: "C09",
                from: PackCatalogProgress::Waiting,
                event: PackCatalogEvent::Write,
                guard: Some(STATEMENT_CURRENT),
                to: PackCatalogProgress::Written,
            },
            Edge {
                id: "C10",
                from: PackCatalogProgress::Waiting,
                event: PackCatalogEvent::Write,
                guard: None,
                to: PackCatalogProgress::Waiting,
            },
            Edge {
                id: "C11",
                from: PackCatalogProgress::Written,
                event: PackCatalogEvent::Write,
                guard: Some(STATEMENT_CURRENT),
                to: PackCatalogProgress::Written,
            },
            Edge {
                id: "C12",
                from: PackCatalogProgress::Written,
                event: PackCatalogEvent::Write,
                guard: None,
                to: PackCatalogProgress::Waiting,
            },
            Edge {
                id: "C13",
                from: PackCatalogProgress::Withdrawn,
                event: PackCatalogEvent::Write,
                guard: Some(STATEMENT_CURRENT),
                to: PackCatalogProgress::Written,
            },
            Edge {
                id: "C14",
                from: PackCatalogProgress::Withdrawn,
                event: PackCatalogEvent::Write,
                guard: None,
                to: PackCatalogProgress::Waiting,
            },
            Edge {
                id: "C15",
                from: PackCatalogProgress::Waiting,
                event: PackCatalogEvent::Withdraw,
                guard: None,
                to: PackCatalogProgress::Withdrawn,
            },
            Edge {
                id: "C16",
                from: PackCatalogProgress::Written,
                event: PackCatalogEvent::Withdraw,
                guard: None,
                to: PackCatalogProgress::Withdrawn,
            },
            Edge {
                id: "C17",
                from: PackCatalogProgress::Withdrawn,
                event: PackCatalogEvent::Withdraw,
                guard: None,
                to: PackCatalogProgress::Withdrawn,
            },
        ],
    };

impl PackCatalogProgress {
    /// The one transition function of `PackCatalogMachine`. `holds` answers the guard of the
    /// event: for a statement whether it is the last one again, for a written catalog whether it
    /// is the one of the current pack and statement.
    pub fn apply(self, event: PackCatalogEvent, holds: bool) -> Result<Self, TransitionRefused> {
        transition(&PACK_CATALOG_MACHINE, self, event, |guard| {
            holds
                && match event {
                    PackCatalogEvent::Describe => guard == SAME_STATEMENT,
                    PackCatalogEvent::Write => guard == STATEMENT_CURRENT,
                    PackCatalogEvent::ReplacePack | PackCatalogEvent::Withdraw => false,
                }
        })
        .map(|edge| edge.to)
    }
}

#[cfg(test)]
mod tests {
    use super::PackCatalogEvent::{Describe, ReplacePack, Withdraw, Write};
    use super::PackCatalogProgress::{Undescribed, Waiting, Withdrawn, Written};
    use super::*;

    // spec: MEDULLA-TYPED-PACKS-R106.10
    #[test]
    fn every_edge_of_the_catalog_and_every_refusal() {
        for (from, event, held, otherwise) in [
            (Undescribed, Describe, Waiting, Waiting),
            (Waiting, Describe, Waiting, Waiting),
            (Written, Describe, Written, Waiting),
            (Withdrawn, Describe, Waiting, Waiting),
            (Waiting, ReplacePack, Waiting, Waiting),
            (Written, ReplacePack, Waiting, Waiting),
            (Withdrawn, ReplacePack, Withdrawn, Withdrawn),
            (Waiting, Write, Written, Waiting),
            (Written, Write, Written, Waiting),
            (Withdrawn, Write, Written, Waiting),
            (Waiting, Withdraw, Withdrawn, Withdrawn),
            (Written, Withdraw, Withdrawn, Withdrawn),
            (Withdrawn, Withdraw, Withdrawn, Withdrawn),
        ] {
            assert_eq!(from.apply(event, true), Ok(held), "{from:?} {event:?}");
            assert_eq!(
                from.apply(event, false),
                Ok(otherwise),
                "{from:?} {event:?}"
            );
        }
        for event in [ReplacePack, Write, Withdraw] {
            let refused = Undescribed.apply(event, true).unwrap_err();
            assert_eq!(refused.from, "undescribed");
            assert_eq!(refused.event, event.name());
        }
    }
}
