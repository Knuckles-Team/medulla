//! The machines of a proposal, a project mode and an assignment: every edge and every refusal.

use medulla_method_contract::transition_refused::{
    MachineDef, MachineEvent, MachineState, TransitionRefusalReason, TransitionRefused,
};
use medulla_source_types::delivery::DELIVERY_ASSIGNMENT_MACHINE;
use medulla_source_types::lifecycle::{ProjectMode, ProposalState};
use medulla_source_types::project_mode_machine::{ProjectModeEvent, PROJECT_MODE_MACHINE};
use medulla_source_types::proposal_machine::PROPOSAL_MACHINE;

/// Fires every event from every state. An edge enters its state; any other pair is refused by name.
fn every_pair<S, E>(
    machine: &MachineDef<S, E, &'static str>,
    apply: impl Fn(S, E) -> Result<S, TransitionRefused>,
) where
    S: MachineState + std::fmt::Debug,
    E: MachineEvent,
{
    for &state in machine.states {
        assert_eq!(machine.state_from_stored(state.stored()), Some(state));
        for &event in machine.events {
            let edge = (machine.edges.iter()).find(|e| e.from == state && e.event == event);
            match (edge, apply(state, event)) {
                (Some(edge), moved) => assert_eq!(moved, Ok(edge.to), "{}", edge.id),
                (None, moved) => {
                    let refused = moved.unwrap_err();
                    assert_eq!(refused.machine, machine.name);
                    assert_eq!(refused.from, state.stored());
                    assert_eq!(refused.event, event.name());
                    let ended = refused.reason == TransitionRefusalReason::TerminalState;
                    assert_eq!(ended, machine.is_terminal(state));
                }
            }
        }
    }
}

// spec: MEDULLA-SDLC-R017.6
#[test]
fn a_proposal_moves_by_a_decision_and_by_its_merge_only() {
    every_pair(&PROPOSAL_MACHINE, ProposalState::apply);
    assert_eq!(PROPOSAL_MACHINE.edges.len(), 3);
}

// spec: MEDULLA-SDLC-R019.7
#[test]
fn an_assignment_starts_once_and_ends_once() {
    every_pair(&DELIVERY_ASSIGNMENT_MACHINE, |state, event| {
        state.apply(event)
    });
    assert_eq!(DELIVERY_ASSIGNMENT_MACHINE.edges.len(), 3);
}

// spec: MEDULLA-SDLC-R012.8
#[test]
fn a_move_to_evolving_needs_its_approval() {
    every_pair(&PROJECT_MODE_MACHINE, |mode, event| mode.apply(event, true));
    assert_eq!(PROJECT_MODE_MACHINE.edges.len(), 6);
    for edge in PROJECT_MODE_MACHINE.edges {
        let moved = edge.from.apply(edge.event, false);
        if edge.event == ProjectModeEvent::ToEvolving {
            let reason = moved.unwrap_err().reason;
            assert_eq!(reason, TransitionRefusalReason::GuardFailed);
        } else {
            assert_eq!(moved, Ok(edge.to));
        }
    }
    let modes = [ProjectMode::Development, ProjectMode::Evolving];
    assert!(modes
        .iter()
        .all(|mode| ProjectMode::Reference.apply(mode.event(), true) == Ok(*mode)));
}
