//! The review of a stored proposal as one explicit state machine (MEDULLA-SDLC-R017.6).
//!
//! [`ProposalState::apply`] is the only writer of the `status` of a `Proposal` node. A reviewer
//! approves or rejects an open proposal; the merge of its pull request lands an approved one
//! (MEDULLA-SDLC-R017.4). `Rejected` and `Landed` are terminal.

use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

use crate::lifecycle::ProposalState;

impl MachineState for ProposalState {
    fn stored(self) -> &'static str {
        // An open proposal is stored `proposed` (MEDULLA-SDLC-R017.3).
        match self {
            Self::Open => "proposed",
            other => other.name(),
        }
    }
}

/// An event of `ProposalMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProposalEvent {
    /// A reviewer approves the proposal.
    Approve,
    /// A reviewer rejects the proposal.
    Reject,
    /// The pull request that delivers the proposal merged.
    Land,
}

impl MachineEvent for ProposalEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Approve => "Approve",
            Self::Reject => "Reject",
            Self::Land => "Land",
        }
    }
}

/// `ProposalMachine`: the closed edge table. Every other pair is refused.
pub static PROPOSAL_MACHINE: MachineDef<ProposalState, ProposalEvent, &'static str> = MachineDef {
    name: "ProposalMachine",
    states: &[
        ProposalState::Open,
        ProposalState::Approved,
        ProposalState::Rejected,
        ProposalState::Landed,
    ],
    initial: ProposalState::Open,
    terminals: &[ProposalState::Rejected, ProposalState::Landed],
    events: &[
        ProposalEvent::Approve,
        ProposalEvent::Reject,
        ProposalEvent::Land,
    ],
    guards: &[],
    edges: &[
        Edge {
            id: "PR01",
            from: ProposalState::Open,
            event: ProposalEvent::Approve,
            guard: None,
            to: ProposalState::Approved,
        },
        Edge {
            id: "PR02",
            from: ProposalState::Open,
            event: ProposalEvent::Reject,
            guard: None,
            to: ProposalState::Rejected,
        },
        Edge {
            id: "PR03",
            from: ProposalState::Approved,
            event: ProposalEvent::Land,
            guard: None,
            to: ProposalState::Landed,
        },
    ],
};

impl ProposalState {
    /// The one transition function of `ProposalMachine`.
    pub fn apply(self, event: ProposalEvent) -> Result<Self, TransitionRefused> {
        transition(&PROPOSAL_MACHINE, self, event, |_| false).map(|edge| edge.to)
    }

    /// Parse a stored `status` value; `None` for a value the machine does not have.
    pub fn from_stored(stored: &str) -> Option<Self> {
        PROPOSAL_MACHINE.state_from_stored(stored)
    }
}
