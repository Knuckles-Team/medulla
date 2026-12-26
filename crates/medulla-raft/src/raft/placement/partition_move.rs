//! MEDULLA-PLACEMENT-R783.5 — `PartitionMoveMachine`, the online partition move edge table.
//!
//! The machine runs over the state KIND ([`PartitionKind`], the discriminant of
//! [`PartitionState`]). `Moving` carries its target group as payload, so the target comes in
//! with the event ([`PartitionMove`]) and goes out in the next `PlacementEntry`; no field is
//! added to the entry. The one transition function is [`super::PlacementEntry::apply`], and it
//! is the only place a partition's state changes.

use medulla_method_contract::transition_refused::{Edge, MachineDef, MachineEvent, MachineState};

use super::PartitionState;
use crate::raft::GroupId;

/// The kind (discriminant) of a [`PartitionState`]: the state set of `PartitionMoveMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartitionKind {
    /// Steady state.
    Active,
    /// The snapshot and catch-up window before the fenced cutover.
    Moving,
}

impl PartitionState {
    /// The kind of this state, with the move target dropped.
    pub fn kind(self) -> PartitionKind {
        match self {
            Self::Active => PartitionKind::Active,
            Self::Moving { .. } => PartitionKind::Moving,
        }
    }
}

impl MachineState for PartitionKind {
    fn stored(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Moving => "moving",
        }
    }
}

/// The kind of a [`PartitionMove`]: the event set of `PartitionMoveMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartitionMoveEvent {
    /// Mark the partition as moving to a target group.
    StartMove,
    /// Flip the owning group to the target and advance the epoch.
    FenceCutover,
    /// Restore the pre-cutover route.
    AbortMove,
}

impl MachineEvent for PartitionMoveEvent {
    fn name(self) -> &'static str {
        match self {
            Self::StartMove => "StartMove",
            Self::FenceCutover => "FenceCutover",
            Self::AbortMove => "AbortMove",
        }
    }
}

/// An event with its payload: the move target and the facts the guards read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartitionMove {
    /// Start (or replay the start of) a move to `target`.
    StartMove {
        /// The group the partition moves to.
        target: GroupId,
    },
    /// Cut over to `target` at the freshly allocated `epoch`.
    FenceCutover {
        /// The group that becomes the owner.
        target: GroupId,
        /// The new routing epoch.
        epoch: u64,
    },
    /// Roll back a move that has not cut over.
    AbortMove {
        /// The group that must still own the partition.
        source: GroupId,
        /// The move target being abandoned.
        target: GroupId,
        /// The epoch the entry must still have.
        original_epoch: u64,
    },
}

impl PartitionMove {
    /// The payload-free event kind.
    pub fn event(self) -> PartitionMoveEvent {
        match self {
            Self::StartMove { .. } => PartitionMoveEvent::StartMove,
            Self::FenceCutover { .. } => PartitionMoveEvent::FenceCutover,
            Self::AbortMove { .. } => PartitionMoveEvent::AbortMove,
        }
    }
}

/// Guard of `PartitionMoveMachine`: the target is not the owning group.
pub const GUARD_TARGET_NOT_OWNER: &str = "TargetNotOwner";
/// Guard of `PartitionMoveMachine`: the target equals the move target.
pub const GUARD_TARGET_IS_MOVE_TARGET: &str = "TargetIsMoveTarget";
/// Guard of `PartitionMoveMachine`: the partition is moving to the requested target.
pub const GUARD_MOVING_TO_REQUESTED_TARGET: &str = "MovingToRequestedTarget";
/// Guard of `PartitionMoveMachine`: the source still owns the partition at the original epoch
/// and the move target matches.
pub const GUARD_SOURCE_OWNS_AT_ORIGINAL_EPOCH: &str = "SourceOwnsAtOriginalEpoch";

/// `PartitionMoveMachine`: the closed edge table. Every other pair of state and event is refused.
pub static PARTITION_MOVE_MACHINE: MachineDef<PartitionKind, PartitionMoveEvent, &'static str> =
    MachineDef {
        name: "PartitionMoveMachine",
        states: &[PartitionKind::Active, PartitionKind::Moving],
        initial: PartitionKind::Active,
        terminals: &[],
        events: &[
            PartitionMoveEvent::StartMove,
            PartitionMoveEvent::FenceCutover,
            PartitionMoveEvent::AbortMove,
        ],
        guards: &[
            GUARD_TARGET_NOT_OWNER,
            GUARD_TARGET_IS_MOVE_TARGET,
            GUARD_MOVING_TO_REQUESTED_TARGET,
            GUARD_SOURCE_OWNS_AT_ORIGINAL_EPOCH,
        ],
        edges: &[
            Edge {
                id: "P01",
                from: PartitionKind::Active,
                event: PartitionMoveEvent::StartMove,
                guard: Some(GUARD_TARGET_NOT_OWNER),
                to: PartitionKind::Moving,
            },
            Edge {
                id: "P02",
                from: PartitionKind::Moving,
                event: PartitionMoveEvent::StartMove,
                guard: Some(GUARD_TARGET_IS_MOVE_TARGET),
                to: PartitionKind::Moving,
            },
            Edge {
                id: "P03",
                from: PartitionKind::Moving,
                event: PartitionMoveEvent::FenceCutover,
                guard: Some(GUARD_MOVING_TO_REQUESTED_TARGET),
                to: PartitionKind::Active,
            },
            Edge {
                id: "P04",
                from: PartitionKind::Moving,
                event: PartitionMoveEvent::AbortMove,
                guard: Some(GUARD_SOURCE_OWNS_AT_ORIGINAL_EPOCH),
                to: PartitionKind::Active,
            },
        ],
    };

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raft::placement::{PartitionKey, PlacementEntry};
    use medulla_method_contract::transition_refused::TransitionRefusalReason;

    fn entry(group: GroupId, epoch: u64, state: PartitionState) -> PlacementEntry {
        PlacementEntry {
            key: PartitionKey::whole("tenant"),
            group,
            epoch,
            state,
        }
    }

    // spec: MEDULLA-PLACEMENT-R783.5
    #[test]
    fn edge_p01_active_start_move() {
        let active = entry(7, 11, PartitionState::Active);
        let moving = active
            .apply(PartitionMove::StartMove { target: 9 })
            .unwrap();
        assert_eq!(moving.state, PartitionState::Moving { target: 9 });
        assert_eq!((moving.group, moving.epoch), (7, 11), "no epoch bump");
        let refused = active
            .apply(PartitionMove::StartMove { target: 7 })
            .unwrap_err();
        assert_eq!(refused.reason, TransitionRefusalReason::GuardFailed);
    }

    // spec: MEDULLA-PLACEMENT-R783.5
    #[test]
    fn edge_p02_moving_start_move_replays() {
        let moving = entry(7, 11, PartitionState::Moving { target: 9 });
        let replay = moving
            .apply(PartitionMove::StartMove { target: 9 })
            .unwrap();
        assert_eq!(replay, moving, "the replay writes nothing");
        let refused = moving
            .apply(PartitionMove::StartMove { target: 10 })
            .unwrap_err();
        assert_eq!(refused.reason, TransitionRefusalReason::GuardFailed);
    }

    // spec: MEDULLA-PLACEMENT-R783.5
    #[test]
    fn edge_p03_moving_fence_cutover() {
        let moving = entry(7, 11, PartitionState::Moving { target: 9 });
        let cut = moving
            .apply(PartitionMove::FenceCutover {
                target: 9,
                epoch: 12,
            })
            .unwrap();
        assert_eq!(
            (cut.group, cut.epoch, cut.state),
            (9, 12, PartitionState::Active)
        );
        let refused = moving
            .apply(PartitionMove::FenceCutover {
                target: 8,
                epoch: 12,
            })
            .unwrap_err();
        assert_eq!(refused.reason, TransitionRefusalReason::GuardFailed);
    }

    // spec: MEDULLA-PLACEMENT-R783.5
    #[test]
    fn edge_p04_moving_abort_move() {
        let moving = entry(7, 11, PartitionState::Moving { target: 9 });
        let abort = |source, target, original_epoch| PartitionMove::AbortMove {
            source,
            target,
            original_epoch,
        };
        let back = moving.apply(abort(7, 9, 11)).unwrap();
        assert_eq!(
            (back.group, back.epoch, back.state),
            (7, 11, PartitionState::Active)
        );
        for bad in [abort(6, 9, 11), abort(7, 9, 10), abort(7, 8, 11)] {
            let refused = moving.apply(bad).unwrap_err();
            assert_eq!(refused.reason, TransitionRefusalReason::GuardFailed);
        }
    }

    // spec: MEDULLA-PLACEMENT-R783.5
    #[test]
    fn partition_move_edge_table_matches_move_plans() {
        let machine = &PARTITION_MOVE_MACHINE;
        assert_eq!(machine.edges.len(), 4);
        assert!(machine.terminals.is_empty());
        let active = entry(7, 11, PartitionState::Active);
        for event in [
            PartitionMove::FenceCutover {
                target: 9,
                epoch: 12,
            },
            PartitionMove::AbortMove {
                source: 7,
                target: 9,
                original_epoch: 11,
            },
        ] {
            let refused = active.apply(event).unwrap_err();
            assert_eq!(refused.reason, TransitionRefusalReason::IllegalTransition);
            assert_eq!(refused.machine, "PartitionMoveMachine");
        }
        assert_eq!(
            PartitionState::Moving { target: 3 }.kind(),
            PartitionKind::Moving
        );
    }

    // spec: MEDULLA-PLACEMENT-R783.9
    // spec: MEDULLA-PLACEMENT-R783.8
    #[test]
    fn every_legal_transition_applies() {
        let machine = &PARTITION_MOVE_MACHINE;
        let moves = |id: &str| match id {
            "P01" => (
                entry(7, 11, PartitionState::Active),
                PartitionMove::StartMove { target: 9 },
            ),
            "P02" => (
                entry(7, 11, PartitionState::Moving { target: 9 }),
                PartitionMove::StartMove { target: 9 },
            ),
            "P03" => (
                entry(7, 11, PartitionState::Moving { target: 9 }),
                PartitionMove::FenceCutover {
                    target: 9,
                    epoch: 12,
                },
            ),
            "P04" => (
                entry(7, 11, PartitionState::Moving { target: 9 }),
                PartitionMove::AbortMove {
                    source: 7,
                    target: 9,
                    original_epoch: 11,
                },
            ),
            other => panic!("edge {other} has no case"),
        };
        for edge in machine.edges {
            let (from, event) = moves(edge.id);
            assert_eq!(from.state.kind(), edge.from, "{}", edge.id);
            let next = from
                .apply(event)
                .unwrap_or_else(|e| panic!("{}: {e:?}", edge.id));
            assert_eq!(next.state.kind(), edge.to, "{}", edge.id);
        }
    }

    // spec: MEDULLA-PLACEMENT-R783.9
    // spec: MEDULLA-PLACEMENT-R783.8
    #[test]
    fn every_illegal_pair_is_refused_with_transition_refused() {
        // A start to another target while moving is refused.
        let moving = entry(7, 11, PartitionState::Moving { target: 9 });
        let refused = moving
            .apply(PartitionMove::StartMove { target: 4 })
            .unwrap_err();
        assert_eq!(refused.machine, "PartitionMoveMachine");
        assert_eq!(refused.reason, TransitionRefusalReason::GuardFailed);
        // A cutover or abort from Active has no edge.
        let active = entry(7, 11, PartitionState::Active);
        for event in [
            PartitionMove::FenceCutover {
                target: 9,
                epoch: 12,
            },
            PartitionMove::AbortMove {
                source: 7,
                target: 9,
                original_epoch: 11,
            },
        ] {
            let name = event.event().name();
            let refused = active.apply(event).unwrap_err();
            assert_eq!(refused.machine, "PartitionMoveMachine");
            assert_eq!(refused.from, "active");
            assert_eq!(refused.event, name);
            assert_eq!(refused.code().as_str(), "TRANSITION_REFUSED");
        }
    }

    // spec: MEDULLA-PLACEMENT-R783.9
    #[test]
    fn no_writer_sets_state_outside_apply() {
        fn scan(dir: &std::path::Path, hits: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).expect("read source dir") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    scan(&path, hits);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let text = std::fs::read_to_string(&path).expect("read source");
                    let mut previous = "";
                    for line in text.lines().map(str::trim) {
                        if previous == "#[cfg(test)]" && line.starts_with("mod tests") {
                            break;
                        }
                        previous = line;
                        if !line.starts_with("//") && line.contains(".state = PartitionState::") {
                            hits.push(format!("{}: {line}", path.display()));
                        }
                    }
                }
            }
        }
        let mut hits = Vec::new();
        scan(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut hits,
        );
        // Only the transition function writes the field.
        assert!(
            hits.iter().all(|h| h.contains("/placement.rs")),
            "direct state writes outside PlacementEntry::apply: {hits:?}"
        );
        let apply = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/raft/placement.rs"
        ))
        .expect("source");
        let start = apply.find("pub fn apply").expect("apply");
        let end = apply.find("#[cfg(test)]").expect("tests module");
        let inside = apply[start..end]
            .matches(".state = PartitionState::")
            .count();
        assert_eq!(inside, hits.len(), "every write sits inside apply");
    }
}
