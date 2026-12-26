//! The rows of a graph's violation log (MEDULLA-UNIFIED-DATA-PLANE-R794.1).
//!
//! The engine alone writes them. They carry no owner, so no query reads them, and a caller who
//! names such a row in a write is refused (MEDULLA-IDENTITY-R760.9).

use std::collections::BTreeSet;

use medulla_graph_core::graph::GraphCore;

/// The label of a record of the violation log.
pub const LABEL: &str = "IcvViolation";
/// The id prefix of a record; the zero-padded sequence number follows.
pub const ID_PREFIX: &str = "__icv_violation__:";

/// The sequence number of the record `id`, or `None` when `id` names no record.
pub fn sequence(id: &str) -> Option<u64> {
    id.strip_prefix(ID_PREFIX)?.parse().ok()
}

/// Whether only the engine writes the row `id`.
pub fn is_record(id: &str) -> bool {
    id.starts_with(ID_PREFIX)
}

/// The records of `core`, oldest first.
pub fn records(core: &GraphCore) -> Vec<(String, Vec<u8>)> {
    let mut rows = core.get_nodes_by_label(LABEL, 0);
    rows.retain(|(id, _)| sequence(id).is_some());
    rows.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    rows
}

/// The change one accepted write makes to the log.
#[derive(Debug, Default)]
pub struct ViolationLog {
    /// The records to write: node id and properties.
    pub added: Vec<(String, Vec<u8>)>,
    /// The oldest records, dropped beyond the log's bound.
    pub dropped: Vec<String>,
}

impl ViolationLog {
    /// Append `records` to the one log the cores of `held` hold together, and drop the oldest
    /// ones beyond the bound of the log.
    pub fn append(held: &[&GraphCore], records: Vec<Vec<u8>>) -> Self {
        let mut log = Self::default();
        if records.is_empty() {
            return log;
        }
        let max = usize::try_from(crate::knob_config::knobs().icv_violation_log_max)
            .unwrap_or(usize::MAX);
        let mut held: BTreeSet<u64> = held
            .iter()
            .flat_map(|core| core.get_nodes_by_label(LABEL, 0))
            .filter_map(|(id, _)| sequence(&id))
            .collect();
        for (next, record) in (held.last().map_or(0, |last| last + 1)..).zip(records) {
            log.added.push((format!("{ID_PREFIX}{next:020}"), record));
            held.insert(next);
        }
        let excess = held.len().saturating_sub(max.max(1));
        for number in held.into_iter().take(excess) {
            let id = format!("{ID_PREFIX}{number:020}");
            // One write can introduce more records than the log holds.
            match log.added.iter().position(|(added, _)| *added == id) {
                Some(position) => drop(log.added.remove(position)),
                None => log.dropped.push(id),
            }
        }
        log
    }

    /// Write the change to `core`: committed one-shot writes, because the log is read back by
    /// label and the label index must not serve a stale answer.
    pub fn apply(self, core: &GraphCore) {
        for (id, record) in self.added {
            core.put_node(id, record);
        }
        if self.dropped.is_empty() {
            return;
        }
        for id in self.dropped {
            core.remove_node(id);
        }
        core.mark_dirty();
    }
}
