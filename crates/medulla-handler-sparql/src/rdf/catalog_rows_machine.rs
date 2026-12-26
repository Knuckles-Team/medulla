//! `CatalogRowsMachine`: how the rows found for an envelope move until a commit writes them
//! (MEDULLA-TYPED-PACKS-R106.30).
//!
//! The state is kept in memory beside the rows and is never stored: what a crash leaves is either
//! nothing of the commit or all of it, and the envelope is evaluated anew when it comes again.
//! [`RowsState::apply`] is the only function that gives a new one.

use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// Where the rows found for one envelope stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum RowsState {
    /// Found over a version of the graph that others may have written since.
    EvaluatedEarly,
    /// Nothing the evaluation read, or looked for and did not find, was written since.
    Current,
    /// Something it read was written since: these rows are not to be written.
    Outdated,
    /// Found once more over what the envelopes before it leave.
    EvaluatedAgain,
    /// They are the operations of the commit.
    Written,
}

impl MachineState for RowsState {
    fn stored(self) -> &'static str {
        match self {
            Self::EvaluatedEarly => "evaluated_early",
            Self::Current => "current",
            Self::Outdated => "outdated",
            Self::EvaluatedAgain => "evaluated_again",
            Self::Written => "written",
        }
    }
}

/// An event of `CatalogRowsMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum RowsEvent {
    /// What was read is compared with what was written since.
    Compare,
    /// The envelope is evaluated once more.
    Evaluate,
    /// The commit takes the rows.
    Write,
}

impl MachineEvent for RowsEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Compare => "Compare",
            Self::Evaluate => "Evaluate",
            Self::Write => "Write",
        }
    }
}

/// The guard of `CatalogRowsMachine`: nothing that was read was written since.
pub(super) const READ_UNCHANGED: &str = "read_unchanged";

const fn edge(
    id: &'static str,
    from: RowsState,
    event: RowsEvent,
    guard: Option<&'static str>,
    to: RowsState,
) -> Edge<RowsState, RowsEvent, &'static str> {
    Edge {
        id,
        from,
        event,
        guard,
        to,
    }
}

/// `CatalogRowsMachine`: the closed edge table. Every other pair is refused.
static CATALOG_ROWS_MACHINE: MachineDef<RowsState, RowsEvent, &'static str> = {
    use RowsEvent::{Compare, Evaluate, Write};
    use RowsState::{Current, EvaluatedAgain, EvaluatedEarly, Outdated, Written};
    MachineDef {
        name: "CatalogRowsMachine",
        states: &[EvaluatedEarly, Current, Outdated, EvaluatedAgain, Written],
        initial: EvaluatedEarly,
        terminals: &[Written],
        events: &[Compare, Evaluate, Write],
        guards: &[READ_UNCHANGED],
        edges: &[
            edge(
                "E01",
                EvaluatedEarly,
                Compare,
                Some(READ_UNCHANGED),
                Current,
            ),
            edge("E02", EvaluatedEarly, Compare, None, Outdated),
            edge("E03", Current, Compare, Some(READ_UNCHANGED), Current),
            edge("E04", Current, Compare, None, Outdated),
            edge("E05", Outdated, Evaluate, None, EvaluatedAgain),
            edge(
                "E06",
                EvaluatedAgain,
                Compare,
                Some(READ_UNCHANGED),
                Current,
            ),
            edge("E07", EvaluatedAgain, Compare, None, Outdated),
            edge("E08", Current, Write, None, Written),
        ],
    }
};

impl RowsState {
    /// The one transition function of `CatalogRowsMachine`.
    pub(super) fn apply(
        self,
        event: RowsEvent,
        read_unchanged: bool,
    ) -> Result<Self, TransitionRefused> {
        transition(&CATALOG_ROWS_MACHINE, self, event, |guard| {
            guard == READ_UNCHANGED && read_unchanged
        })
        .map(|edge| edge.to)
    }
}

#[cfg(test)]
mod tests {
    use super::RowsEvent::{Compare, Evaluate, Write};
    use super::RowsState::{Current, EvaluatedAgain, EvaluatedEarly, Outdated, Written};
    use super::*;

    // spec: MEDULLA-TYPED-PACKS-R106.30
    #[test]
    fn only_rows_that_were_compared_are_written() {
        for from in [EvaluatedEarly, Current, EvaluatedAgain] {
            assert_eq!(from.apply(Compare, true), Ok(Current));
            assert_eq!(from.apply(Compare, false), Ok(Outdated));
        }
        assert_eq!(Outdated.apply(Evaluate, false), Ok(EvaluatedAgain));
        assert_eq!(Current.apply(Write, false), Ok(Written));
        for (from, event) in [
            (EvaluatedEarly, Write),
            (EvaluatedAgain, Write),
            (Outdated, Write),
            (Outdated, Compare),
            (EvaluatedEarly, Evaluate),
            (Current, Evaluate),
            (EvaluatedAgain, Evaluate),
            (Written, Compare),
            (Written, Evaluate),
            (Written, Write),
        ] {
            let refused = from.apply(event, true).unwrap_err();
            assert_eq!(refused.from, from.stored());
            assert_eq!(refused.event, event.name());
        }
    }
}
