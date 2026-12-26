//! The mutation-batch machine `MutationBatchMachine`
//! (MEDULLA-DURABLE-KERNEL-R874.10, organization constitution Article XXXI).
//!
//! [`MutationBatchStatus`] is the closed state set, [`MutationBatchEvent`] the closed event
//! set, [`MUTATION_BATCH_MACHINE`] the edge table and [`MutationBatchStatus::apply`] the one
//! transition function. A saga record starts `Prepared`; the commit event makes it
//! `Committed`, which is terminal. No production code writes any other status, so the
//! machine has no edge into another state.

use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

use super::MutationBatchStatus;

/// The closed event set of the mutation-batch machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MutationBatchEvent {
    /// The batch committed.
    Commit,
}

impl MachineEvent for MutationBatchEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Commit => "Commit",
        }
    }
}

impl MachineState for MutationBatchStatus {
    fn stored(self) -> &'static str {
        match self {
            Self::Prepared => "prepared",
            Self::Committed => "committed",
        }
    }
}

/// The mutation-batch machine has no guards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MutationBatchGuard {}

/// The mutation-batch machine: `Prepared` start; `Committed` is terminal.
pub const MUTATION_BATCH_MACHINE: MachineDef<
    MutationBatchStatus,
    MutationBatchEvent,
    MutationBatchGuard,
> = MachineDef {
    name: "MutationBatchMachine",
    states: &[
        MutationBatchStatus::Prepared,
        MutationBatchStatus::Committed,
    ],
    initial: MutationBatchStatus::Prepared,
    terminals: &[MutationBatchStatus::Committed],
    events: &[MutationBatchEvent::Commit],
    guards: &[],
    edges: &[Edge {
        id: "B01",
        from: MutationBatchStatus::Prepared,
        event: MutationBatchEvent::Commit,
        guard: None,
        to: MutationBatchStatus::Committed,
    }],
};

impl MutationBatchStatus {
    /// The one transition function: the next status, or the typed refusal.
    pub fn apply(self, event: MutationBatchEvent) -> Result<Self, TransitionRefused> {
        transition(&MUTATION_BATCH_MACHINE, self, event, |guard| match guard {}).map(|edge| edge.to)
    }

    /// The status of a one-shot commit: the initial status advanced by the commit event,
    /// so the record passes through `Prepared` without storing it.
    pub fn committed() -> Self {
        MUTATION_BATCH_MACHINE
            .initial
            .apply(MutationBatchEvent::Commit)
            .unwrap_or(Self::Committed)
    }
}
