//! MEDULLA-INGEST-WORKER-R911.3 -- the ingest stage of a paper revision as one explicit
//! state machine (organization constitution Article XXXI).
//!
//! A paper revision moves through four stages in pipeline order. [`IngestStage::apply`] is
//! the one transition function: it is the only code that moves a stage, it returns the
//! typed [`TransitionRefused`] for every pair the edge table does not list, and the last
//! stage accepts no event.

use crate::ingest_throughput::IngestStage;
use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// An event of `IngestMachine`: the stage that just completed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IngestEvent {
    /// The paper revision was fetched.
    Fetched,
    /// Text was extracted from the fetched revision.
    Extracted,
    /// The extracted text was embedded.
    Embedded,
}

impl MachineState for IngestStage {
    fn stored(self) -> &'static str {
        match self {
            Self::Fetch => "fetch",
            Self::Extract => "extract",
            Self::Embed => "embed",
            Self::Index => "index",
        }
    }
}

impl MachineEvent for IngestEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Fetched => "Fetched",
            Self::Extracted => "Extracted",
            Self::Embedded => "Embedded",
        }
    }
}

/// `IngestMachine`: the closed edge table. Every other pair of state and event is refused.
pub static INGEST_MACHINE: MachineDef<IngestStage, IngestEvent, &'static str> = MachineDef {
    name: "IngestMachine",
    states: &[
        IngestStage::Fetch,
        IngestStage::Extract,
        IngestStage::Embed,
        IngestStage::Index,
    ],
    initial: IngestStage::Fetch,
    terminals: &[IngestStage::Index],
    events: &[
        IngestEvent::Fetched,
        IngestEvent::Extracted,
        IngestEvent::Embedded,
    ],
    guards: &[],
    edges: &[
        Edge {
            id: "I01",
            from: IngestStage::Fetch,
            event: IngestEvent::Fetched,
            guard: None,
            to: IngestStage::Extract,
        },
        Edge {
            id: "I02",
            from: IngestStage::Extract,
            event: IngestEvent::Extracted,
            guard: None,
            to: IngestStage::Embed,
        },
        Edge {
            id: "I03",
            from: IngestStage::Embed,
            event: IngestEvent::Embedded,
            guard: None,
            to: IngestStage::Index,
        },
    ],
};

impl IngestStage {
    /// The one transition function of `IngestMachine`.
    pub fn apply(self, event: IngestEvent) -> Result<Self, TransitionRefused> {
        transition(&INGEST_MACHINE, self, event, |_| false).map(|edge| edge.to)
    }

    /// The stage a paper revision is in after `completed` stages finished, reached by
    /// applying the pipeline events from the initial stage.
    pub fn after_completed(completed: usize) -> Result<Self, TransitionRefused> {
        const PIPELINE: [IngestEvent; 3] = [
            IngestEvent::Fetched,
            IngestEvent::Extracted,
            IngestEvent::Embedded,
        ];
        let mut stage = INGEST_MACHINE.initial;
        for event in PIPELINE.iter().copied().cycle().take(completed) {
            stage = stage.apply(event)?;
        }
        Ok(stage)
    }
}

/// How complete the text of a committed document is (MEDULLA-INGEST-WORKER-R922.1): the
/// `text_state` property of its `Document` node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocumentTextState {
    /// The readers extracted all the text the document holds.
    Extracted,
    /// Visual units are listed and the worker has not sent their text.
    AwaitingDerivation,
    /// Derived text of at least one unit is stored.
    Derived,
}

/// An event of `DocumentTextMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocumentTextEvent {
    /// The readers listed visual units of the document.
    UnitsListed,
    /// A batch of derived fragments was admitted.
    DerivedAdmitted,
}

impl MachineState for DocumentTextState {
    fn stored(self) -> &'static str {
        match self {
            Self::Extracted => "extracted",
            Self::AwaitingDerivation => "awaiting_derivation",
            Self::Derived => "derived",
        }
    }
}

impl MachineEvent for DocumentTextEvent {
    fn name(self) -> &'static str {
        match self {
            Self::UnitsListed => "UnitsListed",
            Self::DerivedAdmitted => "DerivedAdmitted",
        }
    }
}

/// `DocumentTextMachine`: the closed edge table. `Derived` accepts later batches for further
/// units, so no state is terminal.
pub static DOCUMENT_TEXT_MACHINE: MachineDef<DocumentTextState, DocumentTextEvent, &'static str> =
    MachineDef {
        name: "DocumentTextMachine",
        states: &[
            DocumentTextState::Extracted,
            DocumentTextState::AwaitingDerivation,
            DocumentTextState::Derived,
        ],
        initial: DocumentTextState::Extracted,
        terminals: &[],
        events: &[
            DocumentTextEvent::UnitsListed,
            DocumentTextEvent::DerivedAdmitted,
        ],
        guards: &[],
        edges: &[
            Edge {
                id: "D01",
                from: DocumentTextState::Extracted,
                event: DocumentTextEvent::UnitsListed,
                guard: None,
                to: DocumentTextState::AwaitingDerivation,
            },
            Edge {
                id: "D02",
                from: DocumentTextState::AwaitingDerivation,
                event: DocumentTextEvent::DerivedAdmitted,
                guard: None,
                to: DocumentTextState::Derived,
            },
            Edge {
                id: "D03",
                from: DocumentTextState::Derived,
                event: DocumentTextEvent::DerivedAdmitted,
                guard: None,
                to: DocumentTextState::Derived,
            },
        ],
    };

/// The one writer of a document's `text_state`.
pub struct DocumentTextMachine;

impl DocumentTextMachine {
    /// The state of a document the moment it commits.
    pub fn initial() -> DocumentTextState {
        DOCUMENT_TEXT_MACHINE.initial
    }

    /// The state `state` moves to on `event`, or `TRANSITION_REFUSED`.
    pub fn apply(
        state: DocumentTextState,
        event: DocumentTextEvent,
    ) -> Result<DocumentTextState, TransitionRefused> {
        transition(&DOCUMENT_TEXT_MACHINE, state, event, |_| false).map(|edge| edge.to)
    }

    /// The state stored as `stored`, if it is one of the three.
    pub fn parse(stored: &str) -> Option<DocumentTextState> {
        DOCUMENT_TEXT_MACHINE.state_from_stored(stored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_method_contract::transition_refused::TransitionRefusalReason;

    // spec: MEDULLA-INGEST-WORKER-R911.3
    #[test]
    fn every_legal_transition_applies() {
        for edge in INGEST_MACHINE.edges {
            assert_eq!(edge.from.apply(edge.event), Ok(edge.to), "{}", edge.id);
        }
        assert_eq!(IngestStage::after_completed(0), Ok(IngestStage::Fetch));
        assert_eq!(IngestStage::after_completed(3), Ok(IngestStage::Index));
    }

    // spec: MEDULLA-INGEST-WORKER-R911.3
    #[test]
    fn every_illegal_pair_is_refused_with_transition_refused() {
        let machine = &INGEST_MACHINE;
        let mut illegal = 0;
        for &state in machine.states {
            for &event in machine.events {
                if machine
                    .edges
                    .iter()
                    .any(|e| e.from == state && e.event == event)
                {
                    continue;
                }
                illegal += 1;
                let refused = state.apply(event).unwrap_err();
                let expected = if machine.is_terminal(state) {
                    TransitionRefusalReason::TerminalState
                } else {
                    TransitionRefusalReason::IllegalTransition
                };
                assert_eq!(refused.reason, expected);
                assert_eq!(refused.machine, "IngestMachine");
                assert_eq!(refused.from, state.stored());
                assert_eq!(refused.event, event.name());
                assert_eq!(refused.code().as_str(), "TRANSITION_REFUSED");
            }
        }
        assert_eq!(
            illegal,
            machine.states.len() * machine.events.len() - machine.edges.len()
        );
        assert!(IngestStage::after_completed(4).is_err());
    }

    /// Lines that assign a `stage` field outside the transition function.
    // spec: MEDULLA-INGEST-WORKER-R911.3
    #[test]
    fn no_writer_sets_stage_outside_apply() {
        for source in [
            include_str!("ingest_throughput.rs"),
            include_str!("../../medulla-ingestion-types/src/ingest_drain.rs"),
        ] {
            let production = source.split("#[cfg(test)]").next().unwrap();
            let writes: Vec<&str> = production
                .lines()
                .map(str::trim)
                .filter(|l| !l.starts_with("//") && l.contains(".stage = "))
                .collect();
            assert!(writes.is_empty(), "{writes:?}");
        }
        let own = include_str!("ingest_machine.rs");
        let production = own.split("#[cfg(test)]").next().unwrap();
        let writes: Vec<&str> = production
            .lines()
            .map(str::trim)
            .filter(|l| !l.starts_with("//") && l.starts_with("stage = "))
            .collect();
        assert_eq!(writes, vec!["stage = stage.apply(event)?;"]);
    }

    // spec: MEDULLA-INGEST-WORKER-R922.1
    #[test]
    fn document_text_machine_edges() {
        let machine = &DOCUMENT_TEXT_MACHINE;
        for edge in machine.edges {
            assert_eq!(
                DocumentTextMachine::apply(edge.from, edge.event),
                Ok(edge.to),
                "{}",
                edge.id
            );
        }
        assert_eq!(DocumentTextMachine::initial(), DocumentTextState::Extracted);
        let mut illegal = 0;
        for &state in machine.states {
            for &event in machine.events {
                if machine
                    .edges
                    .iter()
                    .any(|e| e.from == state && e.event == event)
                {
                    continue;
                }
                illegal += 1;
                let refused = DocumentTextMachine::apply(state, event).unwrap_err();
                assert_eq!(refused.reason, TransitionRefusalReason::IllegalTransition);
                assert_eq!(refused.machine, "DocumentTextMachine");
                assert_eq!(refused.from, state.stored());
                assert_eq!(refused.event, event.name());
                assert_eq!(refused.code().as_str(), "TRANSITION_REFUSED");
            }
        }
        // Extracted+DerivedAdmitted, AwaitingDerivation+UnitsListed and Derived+UnitsListed.
        assert_eq!(illegal, 3);
        assert!(machine.terminals.is_empty());
        for &state in machine.states {
            assert_eq!(DocumentTextMachine::parse(state.stored()), Some(state));
        }
        assert_eq!(DocumentTextMachine::parse("done"), None);
    }
}
