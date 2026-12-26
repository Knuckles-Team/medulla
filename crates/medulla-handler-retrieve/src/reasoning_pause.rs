//! `ReasoningPauseMachine`: how the worker of the reasoning image waits after a stop
//! (MEDULLA-FEDERATED-QUERY-R004).
//!
//! A pause is ended by the clock. Whoever looks at the graph next fires the event, so a pause
//! ends also when the worker that began it is gone.

use medulla_method_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// Whether the reasoning image of a graph follows the graph or waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReasoningPauseState {
    /// The worker applies what the graph writes.
    Following,
    /// The worker stopped and leaves the graph alone until the deadline.
    Paused,
    /// The deadline has passed and the worker tries again.
    Retrying,
}

impl MachineState for ReasoningPauseState {
    fn stored(self) -> &'static str {
        match self {
            Self::Following => "following",
            Self::Paused => "paused",
            Self::Retrying => "retrying",
        }
    }
}

/// An event of `ReasoningPauseMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReasoningPauseEvent {
    /// The worker had to stop on the graph.
    Stop,
    /// A worker looks at the clock.
    Elapse,
    /// The worker reached the end of the rows.
    ReachEnd,
}

impl MachineEvent for ReasoningPauseEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Stop => "Stop",
            Self::Elapse => "Elapse",
            Self::ReachEnd => "ReachEnd",
        }
    }
}

/// Guard of `ReasoningPauseMachine`: the deadline of the pause has passed.
pub const DEADLINE_PASSED: &str = "deadline_passed";

/// `ReasoningPauseMachine`: the closed edge table. Every other pair is refused.
pub static REASONING_PAUSE_MACHINE: MachineDef<
    ReasoningPauseState,
    ReasoningPauseEvent,
    &'static str,
> = MachineDef {
    name: "ReasoningPauseMachine",
    states: &[
        ReasoningPauseState::Following,
        ReasoningPauseState::Paused,
        ReasoningPauseState::Retrying,
    ],
    initial: ReasoningPauseState::Following,
    terminals: &[],
    events: &[
        ReasoningPauseEvent::Stop,
        ReasoningPauseEvent::Elapse,
        ReasoningPauseEvent::ReachEnd,
    ],
    guards: &[DEADLINE_PASSED],
    edges: &[
        Edge {
            id: "R01",
            from: ReasoningPauseState::Following,
            event: ReasoningPauseEvent::Stop,
            guard: None,
            to: ReasoningPauseState::Paused,
        },
        Edge {
            id: "R02",
            from: ReasoningPauseState::Paused,
            event: ReasoningPauseEvent::Stop,
            guard: None,
            to: ReasoningPauseState::Paused,
        },
        Edge {
            id: "R03",
            from: ReasoningPauseState::Retrying,
            event: ReasoningPauseEvent::Stop,
            guard: None,
            to: ReasoningPauseState::Paused,
        },
        Edge {
            id: "R04",
            from: ReasoningPauseState::Paused,
            event: ReasoningPauseEvent::Elapse,
            guard: Some(DEADLINE_PASSED),
            to: ReasoningPauseState::Retrying,
        },
        Edge {
            id: "R05",
            from: ReasoningPauseState::Paused,
            event: ReasoningPauseEvent::Elapse,
            guard: None,
            to: ReasoningPauseState::Paused,
        },
        Edge {
            id: "R06",
            from: ReasoningPauseState::Following,
            event: ReasoningPauseEvent::ReachEnd,
            guard: None,
            to: ReasoningPauseState::Following,
        },
        Edge {
            id: "R07",
            from: ReasoningPauseState::Paused,
            event: ReasoningPauseEvent::ReachEnd,
            guard: None,
            to: ReasoningPauseState::Following,
        },
        Edge {
            id: "R08",
            from: ReasoningPauseState::Retrying,
            event: ReasoningPauseEvent::ReachEnd,
            guard: None,
            to: ReasoningPauseState::Following,
        },
    ],
};

impl ReasoningPauseState {
    /// The one transition function of `ReasoningPauseMachine`.
    pub fn apply(
        self,
        event: ReasoningPauseEvent,
        deadline_passed: bool,
    ) -> Result<Self, TransitionRefused> {
        transition(&REASONING_PAUSE_MACHINE, self, event, |guard| {
            guard == DEADLINE_PASSED && deadline_passed
        })
        .map(|edge| edge.to)
    }
}

#[cfg(test)]
mod tests {
    use super::ReasoningPauseEvent::{Elapse, ReachEnd, Stop};
    use super::ReasoningPauseState::{Following, Paused, Retrying};

    // spec: MEDULLA-FEDERATED-QUERY-R004
    #[test]
    fn every_edge_of_a_pause_and_every_refusal() {
        for passed in [true, false] {
            for from in [Following, Paused, Retrying] {
                assert_eq!(from.apply(Stop, passed), Ok(Paused));
                assert_eq!(from.apply(ReachEnd, passed), Ok(Following));
            }
            for from in [Following, Retrying] {
                assert_eq!(from.apply(Elapse, passed).unwrap_err().event, "Elapse");
            }
        }
        assert_eq!(Paused.apply(Elapse, false), Ok(Paused));
        assert_eq!(Paused.apply(Elapse, true), Ok(Retrying));
    }
}
