//! The rows recent commits of a user-table store changed, by source epoch
//! (MEDULLA-ENGINE-PARITY-R008.2).
//!
//! A served read runs over a copy of the rows its caller may see. [`RowLog`] lets that copy
//! follow the tenant's commits: it names, per SQL source epoch, the rows the commit wrote.
//!
//! The log never guesses. It holds an entry only for a commit that ran nothing but row
//! statements and stayed inside the bounds below; every other owner write (DDL, a catalog
//! change, a direct maintenance write) advances the epoch without an entry. A reader needs an
//! entry for every epoch it crosses, so one missing entry means "copy the tables again".
//! The log is in memory: a restart starts it empty, with the same meaning.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use parking_lot::Mutex;

use crate::txn::{TableTxn, TxnOp};

/// The most rows the log names over all its commits; the oldest commits leave first.
const MAX_LOGGED_ROWS: usize = 65_536;
/// The most commits the log holds.
const MAX_LOGGED_COMMITS: usize = 4_096;

/// Row ids per table.
pub type RowRefs = BTreeMap<String, BTreeSet<u64>>;

thread_local! {
    /// The rows written by the commit now applying its statements on this thread, or `None`
    /// outside one. A commit applies its owner rows inside one synchronous closure, and every
    /// row write reports to [`note_row`] there, trigger effects, foreign-key actions and
    /// maintained view rows included.
    static WRITTEN: RefCell<Option<RowRefs>> = const { RefCell::new(None) };
}

/// Clears [`WRITTEN`] when the recording ends, by return or by unwind.
struct Recording;

impl Drop for Recording {
    fn drop(&mut self) {
        WRITTEN.with_borrow_mut(|written| *written = None);
    }
}

/// Run `apply` and answer the rows it wrote beside its result.
pub fn recording_rows<T>(apply: impl FnOnce() -> T) -> (T, RowRefs) {
    WRITTEN.with_borrow_mut(|written| *written = Some(RowRefs::new()));
    let recording = Recording;
    let outcome = apply();
    let rows = WRITTEN.with_borrow_mut(Option::take).unwrap_or_default();
    drop(recording);
    (outcome, rows)
}

/// Report one row write. Called from the one row-write chokepoint.
pub fn note_row(table: &str, rowid: u64) {
    WRITTEN.with_borrow_mut(|written| {
        let Some(written) = written else {
            return;
        };
        if let Some(rows) = written.get_mut(table) {
            rows.insert(rowid);
        } else {
            written.insert(table.to_string(), BTreeSet::from([rowid]));
        }
    });
}

/// Whether `txn` runs nothing but row statements, so its row writes are all it changed that a
/// row copy holds.
pub fn only_row_statements(txn: &TableTxn) -> bool {
    txn.ops.iter().all(|op| {
        matches!(
            op,
            TxnOp::Insert { .. } | TxnOp::Update { .. } | TxnOp::Delete { .. }
        )
    })
}

fn row_count(rows: &RowRefs) -> usize {
    rows.values().map(BTreeSet::len).sum()
}

#[derive(Debug, Default)]
struct LogState {
    /// `(source epoch, rows)`, oldest first.
    commits: VecDeque<(u64, RowRefs)>,
    rows: usize,
}

/// The rows the last commits of one store wrote, by source epoch.
#[derive(Debug, Default)]
pub struct RowLog {
    state: Mutex<LogState>,
}

impl RowLog {
    /// Name the rows of the durable commit that advanced the source to `epoch`.
    pub fn record(&self, epoch: u64, rows: RowRefs) {
        let added = row_count(&rows);
        if added > MAX_LOGGED_ROWS {
            return;
        }
        let mut state = self.state.lock();
        // Two commits may report out of order; the entries stay sorted by epoch.
        let at = state.commits.partition_point(|(held, _)| *held < epoch);
        state.commits.insert(at, (epoch, rows));
        state.rows += added;
        while state.rows > MAX_LOGGED_ROWS || state.commits.len() > MAX_LOGGED_COMMITS {
            let Some((_, dropped)) = state.commits.pop_front() else {
                break;
            };
            state.rows -= row_count(&dropped);
        }
    }

    /// The rows written after `since` up to and including `until`, or `None` when the log does
    /// not name every epoch between them.
    pub fn between(&self, since: u64, until: u64) -> Option<RowRefs> {
        let mut merged = RowRefs::new();
        let mut next = since.checked_add(1)?;
        let state = self.state.lock();
        let first = state.commits.partition_point(|(held, _)| *held <= since);
        for (epoch, rows) in state.commits.iter().skip(first) {
            if *epoch > until {
                break;
            }
            if *epoch != next {
                return None;
            }
            next += 1;
            for (table, rowids) in rows {
                merged
                    .entry(table.clone())
                    .or_default()
                    .extend(rowids.iter().copied());
            }
        }
        (next == until.checked_add(1)?).then_some(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(rowids: &[u64]) -> RowRefs {
        RowRefs::from([("t".to_string(), rowids.iter().copied().collect())])
    }

    // spec: MEDULLA-ENGINE-PARITY-R008.2
    #[test]
    fn a_missing_epoch_answers_nothing() {
        let log = RowLog::default();
        log.record(4, rows(&[1]));
        log.record(6, rows(&[3]));
        log.record(5, rows(&[1, 2]));
        assert_eq!(log.between(3, 6), Some(rows(&[1, 2, 3])));
        assert_eq!(log.between(4, 5), Some(rows(&[1, 2])));
        assert_eq!(log.between(6, 6), Some(RowRefs::new()));
        assert_eq!(log.between(2, 6), None, "epoch 3 has no entry");
        assert_eq!(log.between(3, 7), None, "epoch 7 has no entry");
        log.record(8, rows(&[9]));
        assert_eq!(log.between(3, 8), None, "epoch 7 has no entry");
    }

    // spec: MEDULLA-ENGINE-PARITY-R008.2
    #[test]
    fn the_log_drops_its_oldest_commits_past_the_row_bound() {
        let log = RowLog::default();
        let half: Vec<u64> = (0..MAX_LOGGED_ROWS as u64 / 2).collect();
        for epoch in 1..=3 {
            log.record(epoch, rows(&half));
        }
        assert_eq!(log.between(0, 3), None);
        assert!(log.between(1, 3).is_some());
        let over: Vec<u64> = (0..=MAX_LOGGED_ROWS as u64).collect();
        log.record(4, rows(&over));
        assert_eq!(log.between(3, 4), None, "one commit above the bound");
        assert!(log.between(1, 3).is_some(), "and it evicts nothing");
    }

    // spec: MEDULLA-ENGINE-PARITY-R008.2
    #[test]
    fn row_writes_are_recorded_only_inside_a_recording() {
        note_row("t", 1);
        let (answer, written) = recording_rows(|| {
            note_row("t", 2);
            note_row("t", 2);
            7
        });
        assert_eq!((answer, written), (7, rows(&[2])));
        note_row("t", 3);
        assert_eq!(recording_rows(|| ()).1, RowRefs::new());
    }
}
