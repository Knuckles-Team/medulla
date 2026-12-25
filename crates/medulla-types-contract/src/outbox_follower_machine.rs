//! `OutboxFollowerMachine`: how a worker follows one outbox stream (MEDULLA-DURABLE-KERNEL-R004.8).
//!
//! A worker asks for rows. While the stream has nothing to do it is quiet: only a committed write
//! or a deadline makes it ask again. After a row it could not settle it pauses. The clock ends a
//! pause. Whoever looks at the stream next fires the event, so a pause ends also when the worker
//! that began it is gone.

use crate::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// Whether the worker of a stream asks for rows or waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutboxFollowerState {
    /// The worker asks the stream for rows.
    Asking,
    /// The stream had nothing to do. The worker asks again after a write or at the deadline.
    Quiet,
    /// The worker stopped at a row and leaves the stream alone until the deadline.
    Paused,
    /// The pause has ended and the worker tries the row again.
    Retrying,
}

impl MachineState for OutboxFollowerState {
    fn stored(self) -> &'static str {
        match self {
            Self::Asking => "asking",
            Self::Quiet => "quiet",
            Self::Paused => "paused",
            Self::Retrying => "retrying",
        }
    }
}

/// An event of `OutboxFollowerMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutboxFollowerEvent {
    /// The worker stopped at a row that it could not settle.
    Stop,
    /// A worker looks at the clock.
    Elapse,
    /// The worker settled every row it had claimed.
    ReachEnd,
    /// The stream proved that it has nothing to do.
    FindNothing,
    /// A write to the scope of the stream was committed.
    Write,
}

impl MachineEvent for OutboxFollowerEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Stop => "Stop",
            Self::Elapse => "Elapse",
            Self::ReachEnd => "ReachEnd",
            Self::FindNothing => "FindNothing",
            Self::Write => "Write",
        }
    }
}

/// Guard of `OutboxFollowerMachine`: the deadline of the wait has passed.
pub const DEADLINE_PASSED: &str = "deadline_passed";

/// `OutboxFollowerMachine`: the closed edge table. Every other pair is refused.
pub static OUTBOX_FOLLOWER_MACHINE: MachineDef<
    OutboxFollowerState,
    OutboxFollowerEvent,
    &'static str,
> = MachineDef {
    name: "OutboxFollowerMachine",
    states: &[
        OutboxFollowerState::Asking,
        OutboxFollowerState::Quiet,
        OutboxFollowerState::Paused,
        OutboxFollowerState::Retrying,
    ],
    initial: OutboxFollowerState::Asking,
    terminals: &[],
    events: &[
        OutboxFollowerEvent::Stop,
        OutboxFollowerEvent::Elapse,
        OutboxFollowerEvent::ReachEnd,
        OutboxFollowerEvent::FindNothing,
        OutboxFollowerEvent::Write,
    ],
    guards: &[DEADLINE_PASSED],
    edges: &[
        Edge {
            id: "F01",
            from: OutboxFollowerState::Asking,
            event: OutboxFollowerEvent::Stop,
            guard: None,
            to: OutboxFollowerState::Paused,
        },
        Edge {
            id: "F02",
            from: OutboxFollowerState::Paused,
            event: OutboxFollowerEvent::Stop,
            guard: None,
            to: OutboxFollowerState::Paused,
        },
        Edge {
            id: "F03",
            from: OutboxFollowerState::Retrying,
            event: OutboxFollowerEvent::Stop,
            guard: None,
            to: OutboxFollowerState::Paused,
        },
        Edge {
            id: "F04",
            from: OutboxFollowerState::Paused,
            event: OutboxFollowerEvent::Elapse,
            guard: Some(DEADLINE_PASSED),
            to: OutboxFollowerState::Retrying,
        },
        Edge {
            id: "F05",
            from: OutboxFollowerState::Paused,
            event: OutboxFollowerEvent::Elapse,
            guard: None,
            to: OutboxFollowerState::Paused,
        },
        Edge {
            id: "F06",
            from: OutboxFollowerState::Asking,
            event: OutboxFollowerEvent::ReachEnd,
            guard: None,
            to: OutboxFollowerState::Asking,
        },
        Edge {
            id: "F07",
            from: OutboxFollowerState::Paused,
            event: OutboxFollowerEvent::ReachEnd,
            guard: None,
            to: OutboxFollowerState::Asking,
        },
        Edge {
            id: "F08",
            from: OutboxFollowerState::Retrying,
            event: OutboxFollowerEvent::ReachEnd,
            guard: None,
            to: OutboxFollowerState::Asking,
        },
        Edge {
            id: "F09",
            from: OutboxFollowerState::Asking,
            event: OutboxFollowerEvent::FindNothing,
            guard: None,
            to: OutboxFollowerState::Quiet,
        },
        Edge {
            id: "F10",
            from: OutboxFollowerState::Retrying,
            event: OutboxFollowerEvent::FindNothing,
            guard: None,
            to: OutboxFollowerState::Quiet,
        },
        Edge {
            id: "F11",
            from: OutboxFollowerState::Quiet,
            event: OutboxFollowerEvent::Write,
            guard: None,
            to: OutboxFollowerState::Asking,
        },
        Edge {
            id: "F12",
            from: OutboxFollowerState::Quiet,
            event: OutboxFollowerEvent::Elapse,
            guard: Some(DEADLINE_PASSED),
            to: OutboxFollowerState::Asking,
        },
        Edge {
            id: "F13",
            from: OutboxFollowerState::Quiet,
            event: OutboxFollowerEvent::Elapse,
            guard: None,
            to: OutboxFollowerState::Quiet,
        },
    ],
};

impl OutboxFollowerState {
    /// The one transition function of `OutboxFollowerMachine`.
    pub fn apply(
        self,
        event: OutboxFollowerEvent,
        deadline_passed: bool,
    ) -> Result<Self, TransitionRefused> {
        transition(&OUTBOX_FOLLOWER_MACHINE, self, event, |guard| {
            guard == DEADLINE_PASSED && deadline_passed
        })
        .map(|edge| edge.to)
    }
}

#[cfg(test)]
mod tests {
    use super::OutboxFollowerEvent::{Elapse, FindNothing, ReachEnd, Stop, Write};
    use super::OutboxFollowerState::{Asking, Paused, Quiet, Retrying};

    // spec: MEDULLA-DURABLE-KERNEL-R004.8
    // spec: MEDULLA-FEDERATED-QUERY-R004
    #[test]
    fn every_edge_of_a_follower_and_every_refusal() {
        let accepted = |passed| {
            [
                (Asking, Stop, Paused),
                (Asking, ReachEnd, Asking),
                (Asking, FindNothing, Quiet),
                (Quiet, Write, Asking),
                (Quiet, Elapse, if passed { Asking } else { Quiet }),
                (Paused, Stop, Paused),
                (Paused, ReachEnd, Asking),
                (Paused, Elapse, if passed { Retrying } else { Paused }),
                (Retrying, Stop, Paused),
                (Retrying, ReachEnd, Asking),
                (Retrying, FindNothing, Quiet),
            ]
        };
        for passed in [true, false] {
            for from in [Asking, Quiet, Paused, Retrying] {
                for event in [Stop, Elapse, ReachEnd, FindNothing, Write] {
                    let expected = accepted(passed)
                        .into_iter()
                        .find(|(state, fired, _)| (*state, *fired) == (from, event))
                        .map(|(_, _, to)| to);
                    assert_eq!(
                        from.apply(event, passed).ok(),
                        expected,
                        "{from:?} {event:?}"
                    );
                }
            }
        }
    }
}
