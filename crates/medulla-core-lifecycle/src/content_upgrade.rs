//! Whether the content of a store follows the upgrade of its layout
//! (MEDULLA-DURABLE-KERNEL-R070.7).
//!
//! An earlier release wrote ontology addresses that a later one renamed. Only the upgrade of a
//! graph shard can bring them in. It leaves the store `Pending`, and the pass over the graphs
//! makes it `Current` again. The state is one small file in the data directory; without the file
//! the store is `Current`, and a start has nothing to look for and opens no graph.

use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

use medulla_types_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};

/// Whether the content of a store is brought up to date after an upgrade of its layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContentUpgradeState {
    /// Nothing to do: no graph shard was upgraded since the last complete pass.
    Current,
    /// A graph shard was upgraded, and a graph may hold addresses of the earlier release.
    Pending,
}

impl MachineState for ContentUpgradeState {
    fn stored(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Pending => "pending",
        }
    }
}

/// An event of `ContentUpgradeMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContentUpgradeEvent {
    /// The layout of a graph shard is upgraded.
    UpgradeShard,
    /// The pass over the graphs ended.
    EndPass,
}

impl MachineEvent for ContentUpgradeEvent {
    fn name(self) -> &'static str {
        match self {
            Self::UpgradeShard => "UpgradeShard",
            Self::EndPass => "EndPass",
        }
    }
}

/// Guard of `ContentUpgradeMachine`: the pass visited every graph and none refused.
pub const EVERY_GRAPH_CURRENT: &str = "every_graph_current";

/// `ContentUpgradeMachine`: the closed edge table. Every other pair is refused.
pub static CONTENT_UPGRADE_MACHINE: MachineDef<
    ContentUpgradeState,
    ContentUpgradeEvent,
    &'static str,
> = MachineDef {
    name: "ContentUpgradeMachine",
    states: &[ContentUpgradeState::Current, ContentUpgradeState::Pending],
    initial: ContentUpgradeState::Current,
    terminals: &[],
    events: &[
        ContentUpgradeEvent::UpgradeShard,
        ContentUpgradeEvent::EndPass,
    ],
    guards: &[EVERY_GRAPH_CURRENT],
    edges: &[
        Edge {
            id: "U01",
            from: ContentUpgradeState::Current,
            event: ContentUpgradeEvent::UpgradeShard,
            guard: None,
            to: ContentUpgradeState::Pending,
        },
        Edge {
            id: "U02",
            from: ContentUpgradeState::Pending,
            event: ContentUpgradeEvent::UpgradeShard,
            guard: None,
            to: ContentUpgradeState::Pending,
        },
        Edge {
            id: "U03",
            from: ContentUpgradeState::Pending,
            event: ContentUpgradeEvent::EndPass,
            guard: Some(EVERY_GRAPH_CURRENT),
            to: ContentUpgradeState::Current,
        },
        Edge {
            id: "U04",
            from: ContentUpgradeState::Pending,
            event: ContentUpgradeEvent::EndPass,
            guard: None,
            to: ContentUpgradeState::Pending,
        },
    ],
};

impl ContentUpgradeState {
    /// The one transition function of `ContentUpgradeMachine`.
    pub fn apply(
        self,
        event: ContentUpgradeEvent,
        every_graph_current: bool,
    ) -> Result<Self, TransitionRefused> {
        transition(&CONTENT_UPGRADE_MACHINE, self, event, |guard| {
            guard == EVERY_GRAPH_CURRENT && every_graph_current
        })
        .map(|edge| edge.to)
    }
}

const FILE: &str = "content-upgrade.state";

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

/// The state of the store in `data_dir`. A file that names no state was cut off while it was
/// written, and only `Pending` is ever written.
pub fn state(data_dir: &Path) -> std::io::Result<ContentUpgradeState> {
    match std::fs::read_to_string(file(data_dir)) {
        Ok(text) => Ok(CONTENT_UPGRADE_MACHINE
            .state_from_stored(&text)
            .unwrap_or(ContentUpgradeState::Pending)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(ContentUpgradeState::Current),
        Err(error) => Err(error),
    }
}

/// Fire `event` and store the state it leads to, durable when this returns. The upgrade of a
/// shard fires before the shard commits. `every_graph_current` is what the pass found.
pub fn fire(
    data_dir: &Path,
    event: ContentUpgradeEvent,
    every_graph_current: bool,
) -> std::io::Result<ContentUpgradeState> {
    let from = state(data_dir)?;
    let to = from
        .apply(event, every_graph_current)
        .map_err(|refused| Error::new(ErrorKind::InvalidInput, refused))?;
    if to == from {
        return Ok(to);
    }
    match to {
        ContentUpgradeState::Pending => {
            let mut stored = std::fs::File::create(file(data_dir))?;
            std::io::Write::write_all(&mut stored, to.stored().as_bytes())?;
            stored.sync_all()?;
        }
        ContentUpgradeState::Current => std::fs::remove_file(file(data_dir))?,
    }
    sync(data_dir)?;
    Ok(to)
}

#[cfg(unix)]
fn sync(data_dir: &Path) -> std::io::Result<()> {
    std::fs::File::open(data_dir)?.sync_all()
}

/// Other platforms do not open a directory as a file; the mark itself is synced.
#[cfg(not(unix))]
fn sync(_data_dir: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::ContentUpgradeEvent::{EndPass, UpgradeShard};
    use super::ContentUpgradeState::{Current, Pending};
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R070.7
    #[test]
    fn every_edge_and_the_refusal_of_the_content_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path();
        let refused = fire(store, EndPass, true).unwrap_err().to_string();
        assert_eq!(
            refused,
            "TRANSITION_REFUSED: ContentUpgradeMachine refused 'EndPass' from 'current' \
             (illegal_transition)"
        );
        for (event, every_graph_current, to) in [
            (UpgradeShard, false, Pending),
            (UpgradeShard, false, Pending),
            (EndPass, false, Pending),
            (EndPass, true, Current),
        ] {
            assert_eq!(fire(store, event, every_graph_current).unwrap(), to);
            assert_eq!(state(store).unwrap(), to);
        }
        assert_eq!(CONTENT_UPGRADE_MACHINE.edges.len(), 4);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R070.7
    #[test]
    fn a_state_that_was_cut_off_is_pending() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(file(dir.path()), "pen").unwrap();
        assert_eq!(state(dir.path()).unwrap(), Pending);
        assert_eq!(fire(dir.path(), EndPass, true).unwrap(), Current);
    }
}
