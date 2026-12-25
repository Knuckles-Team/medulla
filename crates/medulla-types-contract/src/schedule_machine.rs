//! The schedule machine `ScheduleMachine` (MEDULLA-PLACEMENT-R751.756,
//! MEDULLA-PLACEMENT-R785.1, organization constitution Article XXXI).
//!
//! [`ScheduleState`] is the closed state set, [`ScheduleEvent`] the closed event set,
//! [`SCHEDULE_MACHINE`] the edge table and [`ScheduleState::apply`] the one transition
//! function. The machine lives in this leaf types crate so the stored schedule record
//! (`medulla-jobs`) and the served `ScheduleView` (`medulla-protocol-types`) carry the same
//! closed enum.

use serde::{Deserialize, Serialize};

use crate::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// The closed state set of the schedule machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ScheduleState {
    /// Its due windows fire.
    #[default]
    Enabled,
    /// A person paused it.
    Paused,
    /// It names no agent that is its owner, so it fires nothing until its owner is recorded.
    AwaitingOwner,
}

impl MachineState for ScheduleState {
    fn stored(self) -> &'static str {
        match self {
            Self::Enabled => "enabled",
            Self::Paused => "paused",
            Self::AwaitingOwner => "awaiting_owner",
        }
    }
}

/// The closed event set of the schedule machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleEvent {
    /// Its owner pauses it.
    Pause,
    /// Its owner resumes it.
    Resume,
    /// The record names no agent that is its owner.
    OwnerLost,
    /// The record names the agent that is its owner.
    OwnerRecorded,
}

impl MachineEvent for ScheduleEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Pause => "Pause",
            Self::Resume => "Resume",
            Self::OwnerLost => "OwnerLost",
            Self::OwnerRecorded => "OwnerRecorded",
        }
    }
}

/// The closed guard set of the schedule machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleGuard {
    /// The schedule was enabled before it waited for its owner.
    WasEnabled,
}

/// The schedule machine: `Enabled` start, no terminal state. Pausing a paused schedule and
/// resuming an enabled one are illegal transitions; the served methods answer them
/// idempotently before calling the machine. A schedule that waits for its owner goes back to the
/// state it had before.
pub const SCHEDULE_MACHINE: MachineDef<ScheduleState, ScheduleEvent, ScheduleGuard> = MachineDef {
    name: "ScheduleMachine",
    states: &[
        ScheduleState::Enabled,
        ScheduleState::Paused,
        ScheduleState::AwaitingOwner,
    ],
    initial: ScheduleState::Enabled,
    terminals: &[],
    events: &[
        ScheduleEvent::Pause,
        ScheduleEvent::Resume,
        ScheduleEvent::OwnerLost,
        ScheduleEvent::OwnerRecorded,
    ],
    guards: &[ScheduleGuard::WasEnabled],
    edges: &[
        Edge {
            id: "S01",
            from: ScheduleState::Enabled,
            event: ScheduleEvent::Pause,
            guard: None,
            to: ScheduleState::Paused,
        },
        Edge {
            id: "S02",
            from: ScheduleState::Paused,
            event: ScheduleEvent::Resume,
            guard: None,
            to: ScheduleState::Enabled,
        },
        Edge {
            id: "S03",
            from: ScheduleState::Enabled,
            event: ScheduleEvent::OwnerLost,
            guard: None,
            to: ScheduleState::AwaitingOwner,
        },
        Edge {
            id: "S04",
            from: ScheduleState::Paused,
            event: ScheduleEvent::OwnerLost,
            guard: None,
            to: ScheduleState::AwaitingOwner,
        },
        Edge {
            id: "S05",
            from: ScheduleState::AwaitingOwner,
            event: ScheduleEvent::OwnerRecorded,
            guard: Some(ScheduleGuard::WasEnabled),
            to: ScheduleState::Enabled,
        },
        Edge {
            id: "S06",
            from: ScheduleState::AwaitingOwner,
            event: ScheduleEvent::OwnerRecorded,
            guard: None,
            to: ScheduleState::Paused,
        },
        Edge {
            id: "S07",
            from: ScheduleState::AwaitingOwner,
            event: ScheduleEvent::Pause,
            guard: None,
            to: ScheduleState::AwaitingOwner,
        },
    ],
};

impl ScheduleState {
    /// The one transition function: the next state, or the typed refusal. `before_wait` is the
    /// state a schedule that waits for its owner had before.
    pub fn apply(
        self,
        event: ScheduleEvent,
        before_wait: Option<Self>,
    ) -> Result<Self, TransitionRefused> {
        transition(&SCHEDULE_MACHINE, self, event, |guard| match guard {
            ScheduleGuard::WasEnabled => before_wait == Some(Self::Enabled),
        })
        .map(|edge| edge.to)
    }
}
