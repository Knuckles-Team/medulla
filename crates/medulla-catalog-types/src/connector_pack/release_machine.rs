//! `PackReleaseMachine`: how a release of a connector pack moves (MEDULLA-TYPED-PACKS-R107.2).
//!
//! The release that serves and the ones held behind a change request follow the same machine.
//! The status of a held one is stored on the head of the pack.

use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};
use serde::{Deserialize, Serialize};

/// The closed set of release statuses: the states of `PackReleaseMachine`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ReleaseStatus {
    /// Stored behind a change request; not served.
    Pending,
    /// The version queries resolve through.
    Active,
    /// Another release took its place.
    Superseded,
    /// The change request was rejected; never served.
    Rejected,
}

/// The closed set of events that move a release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReleaseEvent {
    /// The release serves from now on.
    Activate,
    /// Its change request was rejected.
    Reject,
    /// Another release takes its place, whether it served or was held.
    Supersede,
}

impl MachineState for ReleaseStatus {
    fn stored(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Superseded => "superseded",
            Self::Rejected => "rejected",
        }
    }
}

impl MachineEvent for ReleaseEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Activate => "Activate",
            Self::Reject => "Reject",
            Self::Supersede => "Supersede",
        }
    }
}

/// `PackReleaseMachine`: the closed edge table. Every other pair is refused.
pub static PACK_RELEASE_MACHINE: MachineDef<ReleaseStatus, ReleaseEvent, &'static str> =
    MachineDef {
        name: "PackReleaseMachine",
        states: &[
            ReleaseStatus::Pending,
            ReleaseStatus::Active,
            ReleaseStatus::Superseded,
            ReleaseStatus::Rejected,
        ],
        initial: ReleaseStatus::Pending,
        terminals: &[ReleaseStatus::Superseded, ReleaseStatus::Rejected],
        events: &[
            ReleaseEvent::Activate,
            ReleaseEvent::Reject,
            ReleaseEvent::Supersede,
        ],
        guards: &[],
        edges: &[
            Edge {
                id: "P01",
                from: ReleaseStatus::Pending,
                event: ReleaseEvent::Activate,
                guard: None,
                to: ReleaseStatus::Active,
            },
            Edge {
                id: "P02",
                from: ReleaseStatus::Pending,
                event: ReleaseEvent::Reject,
                guard: None,
                to: ReleaseStatus::Rejected,
            },
            Edge {
                id: "P03",
                from: ReleaseStatus::Active,
                event: ReleaseEvent::Supersede,
                guard: None,
                to: ReleaseStatus::Superseded,
            },
            Edge {
                id: "P04",
                from: ReleaseStatus::Pending,
                event: ReleaseEvent::Supersede,
                guard: None,
                to: ReleaseStatus::Superseded,
            },
        ],
    };

impl ReleaseStatus {
    /// The one transition function of `PackReleaseMachine`.
    pub fn apply(self, event: ReleaseEvent) -> Result<Self, TransitionRefused> {
        transition(&PACK_RELEASE_MACHINE, self, event, |_| false).map(|edge| edge.to)
    }
}
