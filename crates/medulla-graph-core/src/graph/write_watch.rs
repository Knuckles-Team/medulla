//! What was written to a graph since a version (MEDULLA-TYPED-PACKS-R106.30).
//!
//! A write that is prepared before the lane of its graph is taken asks under the lane which rows
//! the writers in between touched. The log is kept only while somebody watches, and it knows less
//! rather than wrong: a version nobody named the rows of, a version from before the watch and a
//! log that grew past its bound all answer that anything may have changed.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;

use super::GraphCore;
use crate::index::ChangeSet;

/// The most row names the log holds. Past it the oldest versions are forgotten together.
const MAX_NAMES: usize = 400_000;

/// The names of the rows one version wrote.
#[derive(Debug, Default)]
pub struct WrittenRows {
    /// Nodes that were added, changed or removed.
    pub nodes: Vec<String>,
    /// Pairs of nodes between which an edge was added or removed.
    pub edges: Vec<(String, String)>,
    /// A node was removed, and its edges with it, which are not named.
    pub cascades: bool,
}

impl WrittenRows {
    fn of(change: &ChangeSet) -> Self {
        let touched = change.added_nodes.iter().chain(&change.updated_nodes);
        let nodes = touched.map(|node| &node.id).chain(&change.removed_nodes);
        let edges = change.added_edges.iter().chain(&change.removed_edges);
        Self {
            nodes: nodes.cloned().collect(),
            edges: edges
                .map(|edge| (edge.source.clone(), edge.target.clone()))
                .collect(),
            cascades: !change.removed_nodes.is_empty(),
        }
    }

    fn names(&self) -> usize {
        self.nodes.len() + self.edges.len()
    }
}

/// The versions of one graph with the rows each wrote.
#[derive(Debug, Default)]
pub(super) struct WriteLog {
    watchers: AtomicUsize,
    held: Mutex<Held>,
}

#[derive(Debug, Default)]
struct Held {
    /// Rows a writer named whose version is not published yet.
    pending: Vec<Arc<WrittenRows>>,
    versions: Vec<(u64, Arc<WrittenRows>)>,
    names: usize,
    /// The highest version whose rows are not known.
    unknown: u64,
    /// How often the content was replaced without a version that says so.
    replaced: u64,
}

impl Held {
    fn forget(&mut self, up_to: u64) {
        self.unknown = self.unknown.max(up_to);
        self.versions.clear();
        self.names = self.pending.iter().map(|rows| rows.names()).sum();
    }
}

impl WriteLog {
    /// A writer names the rows of the version it is about to publish.
    pub(super) fn note(&self, change: &ChangeSet) {
        if self.watchers.load(Ordering::SeqCst) == 0 {
            return;
        }
        let rows = WrittenRows::of(change);
        let mut held = self.held.lock();
        held.names += rows.names();
        held.pending.push(Arc::new(rows));
    }

    /// The content is another one, maybe under the same version.
    pub(super) fn lost(&self) {
        if self.watchers.load(Ordering::SeqCst) != 0 {
            self.held.lock().replaced += 1;
        }
    }

    /// The graph has the version `version` now. Rows that were named since the last one are its
    /// rows; without any it was written by somebody who names none.
    pub(super) fn published(&self, version: u64) {
        if self.watchers.load(Ordering::SeqCst) == 0 {
            return;
        }
        let mut held = self.held.lock();
        if held.pending.is_empty() || held.names > MAX_NAMES {
            held.pending.clear();
            held.forget(version);
            return;
        }
        let rows = std::mem::take(&mut held.pending);
        held.versions
            .extend(rows.into_iter().map(|rows| (version, rows)));
    }
}

/// Somebody who wants to know what is written to a graph from now on.
#[derive(Debug)]
pub struct WriteWatch {
    core: Arc<GraphCore>,
    from: u64,
    replaced: u64,
}

impl WriteWatch {
    /// The version of the graph when the watch began.
    pub fn from(&self) -> u64 {
        self.from
    }

    /// The rows of every version since the watch began, or `None` when a version is among them
    /// whose rows nobody named. The caller holds off the other writers of the graph.
    pub fn written(&self) -> Option<Vec<Arc<WrittenRows>>> {
        let held = self.core.write_log.held.lock();
        if held.unknown > self.from || held.replaced != self.replaced {
            return None;
        }
        let later = held.versions.iter().filter(|(at, _)| *at > self.from);
        let named = later.map(|(_, rows)| rows).chain(&held.pending);
        Some(named.cloned().collect())
    }
}

impl Drop for WriteWatch {
    fn drop(&mut self) {
        let log = &self.core.write_log;
        let mut held = log.held.lock();
        if log.watchers.fetch_sub(1, Ordering::SeqCst) == 1 {
            // What is written from here on is not named, and no later watch asks for it: each
            // counts from the version it finds.
            let now = self.core.version();
            held.pending.clear();
            held.forget(now);
        }
    }
}

impl GraphCore {
    /// Watch the writes to this graph from its present version on. Whoever wants to compare with
    /// rows it reads afterwards calls this while no writer of the graph is at work.
    pub fn watch_writes(self: &Arc<Self>) -> WriteWatch {
        self.write_log.watchers.fetch_add(1, Ordering::SeqCst);
        let replaced = self.write_log.held.lock().replaced;
        WriteWatch {
            replaced,
            from: self.version(),
            core: Arc::clone(self),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(core: &GraphCore, id: &str) {
        let mut change = ChangeSet::new();
        core.add_node_no_ledger(id.to_string(), Vec::new());
        change.record_add_node(id.to_string());
        core.maintain_indexes(&change);
        core.mark_dirty();
    }

    fn names(watch: &WriteWatch) -> Option<Vec<String>> {
        let rows = watch.written()?;
        Some(rows.iter().flat_map(|rows| rows.nodes.clone()).collect())
    }

    // spec: MEDULLA-TYPED-PACKS-R106.30
    #[test]
    fn a_watch_names_the_rows_written_since_it_began() {
        let core = Arc::new(GraphCore::new());
        write(&core, "before");
        let watch = core.watch_writes();
        assert_eq!(names(&watch), Some(vec![]));
        write(&core, "a");
        let later = core.watch_writes();
        write(&core, "b");
        assert_eq!(names(&watch), Some(vec!["a".into(), "b".into()]));
        assert_eq!(names(&later), Some(vec!["b".into()]));
    }

    /// Whoever writes without naming its rows leaves everything open, before a named write and
    /// after it.
    // spec: MEDULLA-TYPED-PACKS-R106.30
    #[test]
    fn a_write_that_names_no_rows_leaves_everything_open() {
        let core = Arc::new(GraphCore::new());
        let watch = core.watch_writes();
        write(&core, "a");
        core.add_node("unnamed".into(), Vec::new());
        core.mark_dirty();
        assert_eq!(names(&watch), None);
        write(&core, "b");
        assert_eq!(names(&watch), None);
        assert_eq!(names(&core.watch_writes()), Some(vec![]));
        // A version that was made durable elsewhere is accounted without its rows.
        let watch = core.watch_writes();
        assert!(core.account_durable_version(core.version() + 1));
        assert_eq!(names(&watch), None);
    }

    /// A change that was named and not published counts already. One from before the watch, whose
    /// version comes after it, leaves everything open.
    // spec: MEDULLA-TYPED-PACKS-R106.30
    #[test]
    fn a_write_at_the_edge_of_a_watch_is_not_missed() {
        let core = Arc::new(GraphCore::new());
        let mut change = ChangeSet::new();
        change.record_add_node("a".into());
        core.maintain_indexes(&change);
        let watch = core.watch_writes();
        core.mark_dirty();
        assert_eq!(names(&watch), None);
        let watch = core.watch_writes();
        core.maintain_indexes(&change);
        assert_eq!(names(&watch), Some(vec!["a".into()]));
    }

    /// The rows of a commit that was counted before they were here come without a version.
    // spec: MEDULLA-TYPED-PACKS-R106.30
    #[test]
    fn a_replaced_content_leaves_everything_open_under_the_same_version() {
        let core = Arc::new(GraphCore::new());
        write(&core, "a");
        let watch = core.watch_writes();
        core.note_unversioned_change();
        assert_eq!(core.version(), watch.from());
        assert_eq!(names(&watch), None);
        let watch = core.watch_writes();
        let version = core.version();
        core.install_committed_snapshot(core.snapshot(), version)
            .unwrap();
        assert_eq!(names(&watch), None);
        assert_eq!(names(&core.watch_writes()), Some(vec![]));
    }

    /// Without a watch nothing is held, so a graph at rest pays nothing.
    // spec: MEDULLA-TYPED-PACKS-R106.30
    #[test]
    fn nothing_is_held_without_a_watch_or_past_the_bound() {
        let core = Arc::new(GraphCore::new());
        write(&core, "a");
        drop(core.watch_writes());
        write(&core, "b");
        assert_eq!(core.write_log.held.lock().names, 0);
        let watch = core.watch_writes();
        let mut change = ChangeSet::new();
        for n in 0..=MAX_NAMES {
            change.record_add_edge(n.to_string(), String::new());
        }
        core.maintain_indexes(&change);
        core.mark_dirty();
        assert_eq!(names(&watch), None);
        assert_eq!(core.write_log.held.lock().names, 0);
    }
}
