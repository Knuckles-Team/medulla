//! How a codebase takes part in the learning loop, as one explicit state machine
//! (MEDULLA-SDLC-R012.8).
//!
//! [`ProjectMode::apply`] is the only writer of the `mode` of a `ProjectMode` node. A project
//! starts as `reference`. A person moves it, and a move to `evolving` needs an approval.

use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

use crate::lifecycle::ProjectMode;

impl MachineState for ProjectMode {
    fn stored(self) -> &'static str {
        self.name()
    }
}

/// An event of `ProjectModeMachine`: the mode a person sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProjectModeEvent {
    /// A person sets the mode `reference`.
    ToReference,
    /// A person sets the mode `development`.
    ToDevelopment,
    /// A person sets the mode `evolving`.
    ToEvolving,
}

impl MachineEvent for ProjectModeEvent {
    fn name(self) -> &'static str {
        match self {
            Self::ToReference => "ToReference",
            Self::ToDevelopment => "ToDevelopment",
            Self::ToEvolving => "ToEvolving",
        }
    }
}

/// Guard of `ProjectModeMachine`: the move is approved, or the knob
/// `sdlc.mode.evolving_requires_approval` asks for no approval.
pub const PROJECT_MODE_GUARD_APPROVED: &str = "Approved";

/// `ProjectModeMachine`: the closed edge table. Every other pair is refused.
pub static PROJECT_MODE_MACHINE: MachineDef<ProjectMode, ProjectModeEvent, &'static str> =
    MachineDef {
        name: "ProjectModeMachine",
        states: &[
            ProjectMode::Reference,
            ProjectMode::Development,
            ProjectMode::Evolving,
        ],
        initial: ProjectMode::Reference,
        terminals: &[],
        events: &[
            ProjectModeEvent::ToReference,
            ProjectModeEvent::ToDevelopment,
            ProjectModeEvent::ToEvolving,
        ],
        guards: &[PROJECT_MODE_GUARD_APPROVED],
        edges: &[
            Edge {
                id: "PM01",
                from: ProjectMode::Reference,
                event: ProjectModeEvent::ToDevelopment,
                guard: None,
                to: ProjectMode::Development,
            },
            Edge {
                id: "PM02",
                from: ProjectMode::Reference,
                event: ProjectModeEvent::ToEvolving,
                guard: Some(PROJECT_MODE_GUARD_APPROVED),
                to: ProjectMode::Evolving,
            },
            Edge {
                id: "PM03",
                from: ProjectMode::Development,
                event: ProjectModeEvent::ToReference,
                guard: None,
                to: ProjectMode::Reference,
            },
            Edge {
                id: "PM04",
                from: ProjectMode::Development,
                event: ProjectModeEvent::ToEvolving,
                guard: Some(PROJECT_MODE_GUARD_APPROVED),
                to: ProjectMode::Evolving,
            },
            Edge {
                id: "PM05",
                from: ProjectMode::Evolving,
                event: ProjectModeEvent::ToReference,
                guard: None,
                to: ProjectMode::Reference,
            },
            Edge {
                id: "PM06",
                from: ProjectMode::Evolving,
                event: ProjectModeEvent::ToDevelopment,
                guard: None,
                to: ProjectMode::Development,
            },
        ],
    };

impl ProjectMode {
    /// The one transition function of `ProjectModeMachine`.
    pub fn apply(self, event: ProjectModeEvent, approved: bool) -> Result<Self, TransitionRefused> {
        transition(&PROJECT_MODE_MACHINE, self, event, |_| approved).map(|edge| edge.to)
    }

    /// The event that asks for this mode.
    pub fn event(self) -> ProjectModeEvent {
        match self {
            Self::Reference => ProjectModeEvent::ToReference,
            Self::Development => ProjectModeEvent::ToDevelopment,
            Self::Evolving => ProjectModeEvent::ToEvolving,
        }
    }
}
