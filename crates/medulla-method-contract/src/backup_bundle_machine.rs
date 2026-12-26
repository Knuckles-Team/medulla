//! The machine of one backup bundle (`MEDULLA-DURABLE-KERNEL-R862.18`). Its state is a field of the
//! manifest, and a restore opens only a sealed bundle.

use serde::{Deserialize, Serialize};

use crate::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// The closed state set of the backup bundle machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupBundleState {
    /// The stores are being copied; the bundle is incomplete.
    #[default]
    Collecting,
    /// Every store is copied, checked and named with its digest.
    Sealed,
    /// The backup was refused; the bundle stays incomplete.
    Failed,
}

impl MachineState for BackupBundleState {
    fn stored(self) -> &'static str {
        match self {
            Self::Collecting => "collecting",
            Self::Sealed => "sealed",
            Self::Failed => "failed",
        }
    }
}

/// The closed event set of the backup bundle machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupBundleEvent {
    /// The last check of the bundle passed.
    Seal,
    /// A store can not be copied, or a check failed.
    Fail,
    /// The same backup is asked for again.
    Restart,
}

impl MachineEvent for BackupBundleEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Seal => "Seal",
            Self::Fail => "Fail",
            Self::Restart => "Restart",
        }
    }
}

/// The backup bundle machine has no guards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupBundleGuard {}

/// The backup bundle machine.
pub const BACKUP_BUNDLE_MACHINE: MachineDef<
    BackupBundleState,
    BackupBundleEvent,
    BackupBundleGuard,
> = MachineDef {
    name: "BackupBundleMachine",
    states: &[
        BackupBundleState::Collecting,
        BackupBundleState::Sealed,
        BackupBundleState::Failed,
    ],
    initial: BackupBundleState::Collecting,
    terminals: &[BackupBundleState::Sealed],
    events: &[
        BackupBundleEvent::Seal,
        BackupBundleEvent::Fail,
        BackupBundleEvent::Restart,
    ],
    guards: &[],
    edges: &[
        Edge {
            id: "B01",
            from: BackupBundleState::Collecting,
            event: BackupBundleEvent::Seal,
            guard: None,
            to: BackupBundleState::Sealed,
        },
        Edge {
            id: "B02",
            from: BackupBundleState::Collecting,
            event: BackupBundleEvent::Fail,
            guard: None,
            to: BackupBundleState::Failed,
        },
        Edge {
            id: "B03",
            from: BackupBundleState::Collecting,
            event: BackupBundleEvent::Restart,
            guard: None,
            to: BackupBundleState::Collecting,
        },
        Edge {
            id: "B04",
            from: BackupBundleState::Failed,
            event: BackupBundleEvent::Restart,
            guard: None,
            to: BackupBundleState::Collecting,
        },
    ],
};

impl BackupBundleState {
    /// The one transition function: the next state, or the typed refusal.
    pub fn apply(self, event: BackupBundleEvent) -> Result<Self, TransitionRefused> {
        transition(&BACKUP_BUNDLE_MACHINE, self, event, |guard| match guard {}).map(|edge| edge.to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transition_refused::TransitionRefusalReason;

    // spec: MEDULLA-DURABLE-KERNEL-R862.18
    #[test]
    fn every_edge_applies() {
        for edge in BACKUP_BUNDLE_MACHINE.edges {
            assert_eq!(edge.from.apply(edge.event), Ok(edge.to), "{}", edge.id);
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.18
    #[test]
    fn every_other_pair_is_refused() {
        let machine = &BACKUP_BUNDLE_MACHINE;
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
                assert_eq!(refused.machine, "BackupBundleMachine");
            }
        }
        assert_eq!(refused_pairs, 5);
    }
}
