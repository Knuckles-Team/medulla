//! Commit footprints of user-table transactions (MEDULLA-ENGINE-PARITY-R002.2).
//!
//! `TableStore` keeps one [`OccLog`]: a `commit_seq` counter and a ring of the
//! write sets of the last `tables.occ_history_commits` commits. A transaction
//! pinned at `BEGIN` carries the `commit_seq` it saw. At commit, inside the
//! write transaction, its footprint validates against the ring: a key it read
//! or wrote that a later commit wrote refuses the commit and nothing is kept.

use std::collections::VecDeque;

use medulla_types::row_change::{RowChange, RowChangeKind};

use medulla_tables::schema::{Cell, TableConstraint, TableSchema};
use medulla_transaction_occ::occ::{CommittedWrites, KeyRange, TxnFootprint};
use parking_lot::{Mutex, MutexGuard};

/// Refusal when a conflicting later commit wrote a footprint key.
pub const TXN_CONFLICT: &str = "TXN_CONFLICT";
/// Refusal when an auto-commit statement lost `TXN_CONFLICT` on every attempt.
pub const TXN_RETRY_EXHAUSTED: &str = "TXN_RETRY_EXHAUSTED";

/// Run `attempt` until it stops refusing `TXN_CONFLICT` (MEDULLA-ENGINE-PARITY-R004.2).
/// Retry `n` (from 0) waits `min(2^n, 8)` ms plus under 1 ms of jitter. After
/// `max_retries` retries the last conflict becomes `TXN_RETRY_EXHAUSTED`; any
/// other result returns at once.
pub fn retry_on_conflict<T>(
    max_retries: u32,
    mut attempt: impl FnMut() -> Result<T, String>,
) -> Result<T, String> {
    let mut retries = 0u32;
    loop {
        match attempt() {
            Err(error) if error.starts_with(TXN_CONFLICT) => {
                if retries >= max_retries {
                    return Err(format!(
                        "{TXN_RETRY_EXHAUSTED}: {} attempts lost to a conflicting commit: {error}",
                        retries + 1
                    ));
                }
                let base_ms = (1u64 << retries.min(3)).min(8);
                let jitter_us = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| u64::from(d.subsec_nanos()) % 1000);
                std::thread::sleep(
                    std::time::Duration::from_millis(base_ms)
                        + std::time::Duration::from_micros(jitter_us),
                );
                retries += 1;
            }
            other => return other,
        }
    }
}

/// Refusal when the snapshot is older than the retained history.
pub const TXN_SNAPSHOT_EXPIRED: &str = "TXN_SNAPSHOT_EXPIRED";

/// Default of `tables.occ_history_commits` (commits).
pub const OCC_HISTORY_DEFAULT: usize = 4096;
/// Lower bound of `tables.occ_history_commits`.
pub const OCC_HISTORY_MIN: usize = 64;
/// Upper bound of `tables.occ_history_commits`.
pub const OCC_HISTORY_MAX: usize = 1_048_576;
/// Environment spelling of the config key `tables.occ_history_commits`.
pub const OCC_HISTORY_ENV: &str = "MEDULLA_TABLES_OCC_HISTORY_COMMITS";

/// Resolve the ring size from a raw value: absent or unparsable is the
/// default; any parsed value clamps into the bounds.
pub fn parse_history_commits(raw: Option<&str>) -> usize {
    raw.and_then(|v| v.trim().parse::<usize>().ok())
        .map_or(OCC_HISTORY_DEFAULT, |n| {
            n.clamp(OCC_HISTORY_MIN, OCC_HISTORY_MAX)
        })
}

#[derive(Debug, Default)]
struct OccState {
    /// The sequence of the latest recorded write set, committed or still in progress.
    commit_seq: u64,
    /// The highest sequence whose rows are committed: the snapshot a `BEGIN` pins.
    published: u64,
    /// The highest commit sequence that fell off the ring.
    evicted_through: u64,
    ring: VecDeque<CommittedWrites>,
}

/// The commit sequence counter and the ring of recent write sets.
#[derive(Debug)]
pub struct OccLog {
    history: usize,
    state: Mutex<OccState>,
}

impl OccLog {
    /// The log of a store opened at the durable source `epoch`. Every owner write advances the
    /// epoch, so it is at or above every sequence an earlier open of the file recorded; a
    /// snapshot from before this open is refused as expired, because its commits are not known.
    pub fn opened_at(epoch: u64) -> Self {
        let raw = std::env::var(OCC_HISTORY_ENV).ok();
        Self {
            history: parse_history_commits(raw.as_deref()),
            state: Mutex::new(OccState {
                commit_seq: epoch,
                published: epoch,
                evicted_through: epoch,
                ring: VecDeque::new(),
            }),
        }
    }

    /// A log that keeps the write sets of `history` commits, clamped into the bounds.
    pub fn with_history(history: usize) -> Self {
        Self {
            history: history.clamp(OCC_HISTORY_MIN, OCC_HISTORY_MAX),
            state: Mutex::new(OccState::default()),
        }
    }

    fn state(&self) -> MutexGuard<'_, OccState> {
        self.state.lock()
    }

    /// The sequence of the latest published commit: the snapshot a `BEGIN` pins. A commit in
    /// progress is not in it, because its rows are not readable yet; a snapshot that named it
    /// would read the old rows and then pass validation against it.
    pub fn commit_seq(&self) -> u64 {
        self.state().published
    }

    /// The commit recorded as `commit_seq` passed its commit point: later snapshots include it.
    pub fn publish(&self, commit_seq: u64) {
        let mut state = self.state();
        state.published = state.published.max(commit_seq);
    }

    /// Validate `footprint`; a refusal is the prefixed code and message.
    pub fn validate(&self, footprint: &TxnFootprint) -> Result<(), String> {
        let state = self.state();
        if footprint.snapshot_seq < state.evicted_through {
            return Err(format!(
                "{TXN_SNAPSHOT_EXPIRED}: snapshot {} is older than the {} retained commits",
                footprint.snapshot_seq, self.history
            ));
        }
        // The ring is ordered by sequence: walk back from the latest commit and stop at the snapshot.
        let later = state
            .ring
            .iter()
            .rev()
            .take_while(|commit| commit.commit_seq > footprint.snapshot_seq);
        footprint.validate(later).map_err(|conflict| {
            let keys: Vec<String> = conflict
                .keys
                .iter()
                .map(|k| format!("{}/{}", k.table, hex(&k.start)))
                .collect();
            format!(
                "{TXN_CONFLICT}: keys changed after snapshot: {}",
                keys.join(", ")
            )
        })
    }

    /// Record the write set of a commit in progress; returns its sequence.
    /// Called inside the serialized write transaction, so no other commit
    /// validates between this and the commit point.
    pub fn record(&self, writes: Vec<KeyRange>) -> Option<u64> {
        if writes.is_empty() {
            return None;
        }
        let mut state = self.state();
        state.commit_seq += 1;
        let commit_seq = state.commit_seq;
        state.ring.push_back(CommittedWrites { commit_seq, writes });
        while state.ring.len() > self.history {
            if let Some(old) = state.ring.pop_front() {
                state.evicted_through = old.commit_seq;
            }
        }
        Some(commit_seq)
    }

    /// Undo [`Self::record`] for a commit that did not reach its commit point.
    pub fn retract(&self, commit_seq: u64) {
        let mut state = self.state();
        if state.commit_seq == commit_seq {
            if let Some(last) = state.ring.back() {
                if last.commit_seq == commit_seq {
                    state.ring.pop_back();
                    state.commit_seq -= 1;
                }
            }
        }
        // Not the latest (cannot happen under the serialized write): keep it.
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The primary-key column indices of `schema` (column flags and the
/// table-level constraint), empty for a table without one.
fn key_columns(schema: &TableSchema) -> Vec<usize> {
    let mut cols: Vec<usize> = schema
        .columns()
        .iter()
        .enumerate()
        .filter(|(_, c)| c.primary_key)
        .map(|(i, _)| i)
        .collect();
    for c in schema.constraints() {
        if let TableConstraint::PrimaryKey { columns, .. } = c {
            cols.extend(columns.iter().filter_map(|n| schema.column_index(n)));
        }
    }
    cols.sort_unstable();
    cols.dedup();
    cols
}

/// The key identity of one row: its primary-key cells, or, for a table
/// without a primary key, the whole row.
fn row_key(cols: &[usize], cells: &[Cell]) -> Vec<u8> {
    let picked: Vec<&Cell> = if cols.is_empty() {
        cells.iter().collect()
    } else {
        cols.iter().filter_map(|i| cells.get(*i)).collect()
    };
    rmp_serde::to_vec_named(&picked).unwrap_or_default()
}

/// The keys a transaction read and wrote while applying its ops.
#[derive(Debug, Default)]
pub struct FootprintAccum {
    /// The keys the ops read.
    pub reads: Vec<KeyRange>,
    /// The keys the ops wrote.
    pub writes: Vec<KeyRange>,
    /// The row changes of the transaction, in the order its ops ran (R015.1).
    pub changes: Vec<RowChange>,
}

/// The primary key of `cells` rendered as text; every cell when the table has none.
fn key_text(schema: &TableSchema, cells: &[Cell]) -> String {
    let cols = key_columns(schema);
    let picked: Vec<usize> = if cols.is_empty() {
        (0..cells.len()).collect()
    } else {
        cols
    };
    picked
        .iter()
        .filter_map(|i| {
            let col = schema.columns().get(*i)?;
            let cell = cells.get(*i)?;
            Some(match cell.to_typed_json(col.ty) {
                serde_json::Value::String(s) => s,
                other => other.to_string(),
            })
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// The row as a MessagePack map of column name to typed value.
fn row_image(schema: &TableSchema, cells: &[Cell]) -> Vec<u8> {
    let mut map = serde_json::Map::with_capacity(schema.columns().len());
    for (i, col) in schema.columns().iter().enumerate() {
        let cell = cells.get(i).cloned().unwrap_or(Cell::Null);
        map.insert(col.name.clone(), cell.to_typed_json(col.ty));
    }
    rmp_serde::to_vec_named(&map).unwrap_or_default()
}

impl FootprintAccum {
    /// An insert writes the new row's key. A table without a primary key has no
    /// key identity for a new row, so concurrent inserts never conflict.
    pub fn inserted(&mut self, table: &str, schema: &TableSchema, rows: &[Vec<Cell>]) {
        for cells in rows {
            self.changes.push(RowChange {
                table: table.to_string(),
                kind: RowChangeKind::Insert,
                key: key_text(schema, cells),
                before: None,
                after: Some(row_image(schema, cells)),
            });
        }
        let cols = key_columns(schema);
        if cols.is_empty() {
            return;
        }
        for cells in rows {
            self.writes
                .push(KeyRange::point(table, &row_key(&cols, cells)));
        }
    }

    /// An update reads the key of each matched row and writes its old and new key.
    pub fn updated(
        &mut self,
        table: &str,
        schema: &TableSchema,
        changes: &[(Vec<Cell>, Vec<Cell>)],
    ) {
        let cols = key_columns(schema);
        for (old, new) in changes {
            self.changes.push(RowChange {
                table: table.to_string(),
                kind: RowChangeKind::Update,
                key: key_text(schema, new),
                before: Some(row_image(schema, old)),
                after: Some(row_image(schema, new)),
            });
            let old_key = KeyRange::point(table, &row_key(&cols, old));
            self.reads.push(old_key.clone());
            self.writes.push(old_key);
            self.writes
                .push(KeyRange::point(table, &row_key(&cols, new)));
        }
    }

    /// A delete reads and writes the key of each removed row.
    pub fn deleted(&mut self, table: &str, schema: &TableSchema, removed: &[Vec<Cell>]) {
        let cols = key_columns(schema);
        for cells in removed {
            self.changes.push(RowChange {
                table: table.to_string(),
                kind: RowChangeKind::Delete,
                key: key_text(schema, cells),
                before: Some(row_image(schema, cells)),
                after: None,
            });
            let key = KeyRange::point(table, &row_key(&cols, cells));
            self.reads.push(key.clone());
            self.writes.push(key);
        }
    }

    /// DDL rewrites a table: the full-table range.
    pub fn ddl(&mut self, table: &str) {
        self.writes.push(KeyRange::whole_table(table));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(k: &str) -> KeyRange {
        KeyRange::point("t", k.as_bytes())
    }

    // spec: MEDULLA-ENGINE-PARITY-R002.2
    #[test]
    fn history_config_defaults_and_clamps() {
        assert_eq!(parse_history_commits(None), 4096);
        assert_eq!(parse_history_commits(Some("junk")), 4096);
        assert_eq!(parse_history_commits(Some("1")), 64);
        assert_eq!(parse_history_commits(Some("999999999")), 1_048_576);
        assert_eq!(parse_history_commits(Some(" 500 ")), 500);
    }

    // spec: MEDULLA-ENGINE-PARITY-R002.2
    #[test]
    fn conflict_names_keys_and_expiry_refuses_old_snapshots() {
        let log = OccLog::with_history(64);
        let pinned = log.commit_seq();
        assert_eq!(log.record(vec![point("a")]), Some(1));
        log.publish(1);
        let fp = TxnFootprint {
            snapshot_seq: pinned,
            reads: vec![point("a")],
            writes: vec![point("a")],
        };
        let err = log.validate(&fp).unwrap_err();
        assert!(err.starts_with("TXN_CONFLICT"), "{err}");
        assert!(err.contains("t/61"), "{err}");
        let disjoint = TxnFootprint {
            snapshot_seq: pinned,
            reads: vec![point("b")],
            writes: vec![point("b")],
        };
        assert_eq!(log.validate(&disjoint), Ok(()));
        // Push the pinned snapshot out of the ring.
        for i in 0..70 {
            log.record(vec![point(&format!("k{i}"))]);
        }
        let err = log.validate(&disjoint).unwrap_err();
        assert!(err.starts_with("TXN_SNAPSHOT_EXPIRED"), "{err}");
    }

    // spec: MEDULLA-ENGINE-PARITY-R002.2
    #[test]
    fn retract_undoes_only_the_commit_in_progress() {
        let log = OccLog::with_history(64);
        let seq = log.record(vec![point("a")]).unwrap();
        log.retract(seq);
        assert_eq!(log.commit_seq(), 0);
        assert_eq!(log.record(vec![point("b")]), Some(seq));
        assert_eq!(log.record(vec![]), None);
    }

    // spec: MEDULLA-ENGINE-PARITY-R002.2
    #[test]
    fn a_snapshot_taken_during_a_commit_conflicts_with_it() {
        let log = OccLog::with_history(64);
        let seq = log.record(vec![point("a")]).unwrap();
        // The commit is not readable yet, so a transaction that begins now read the old row.
        let footprint = |snapshot_seq| TxnFootprint {
            snapshot_seq,
            reads: vec![],
            writes: vec![point("a")],
        };
        let during = footprint(log.commit_seq());
        log.publish(seq);
        let err = log.validate(&during).unwrap_err();
        assert!(err.starts_with("TXN_CONFLICT"), "{err}");
        assert_eq!(log.validate(&footprint(log.commit_seq())), Ok(()));
    }

    /// Eight writers commit through one full ring while other threads validate against it. The
    /// writers take turns, as the store's single write transaction makes them; each answer is
    /// checked against the complete history.
    // spec: MEDULLA-ENGINE-PARITY-R002.2
    #[test]
    fn concurrent_writers_over_a_full_ring_validate_like_the_complete_history() {
        const HISTORY: usize = 64;
        const ROUNDS: u64 = 500;
        let log = OccLog::with_history(HISTORY);
        let history: Mutex<Vec<u64>> = Mutex::new(Vec::new());
        let outcomes: Mutex<[u64; 3]> = Mutex::new([0; 3]);
        let check = |snapshot: u64, key: u64, history: &[u64]| {
            let footprint = TxnFootprint {
                snapshot_seq: snapshot,
                reads: vec![],
                writes: vec![point(&key.to_string())],
            };
            let evicted = history.len().saturating_sub(HISTORY) as u64;
            let (slot, expected) = if snapshot < evicted {
                (2, Some(TXN_SNAPSHOT_EXPIRED))
            } else if history[snapshot as usize..].contains(&key) {
                (1, Some(TXN_CONFLICT))
            } else {
                (0, None)
            };
            let answer = log.validate(&footprint);
            match (&answer, expected) {
                (Ok(()), None) => {}
                (Err(error), Some(code)) if error.starts_with(code) => {}
                _ => panic!("snapshot {snapshot}, key {key}: {answer:?}, expected {expected:?}"),
            }
            outcomes.lock()[slot] += 1;
            expected.is_none()
        };
        std::thread::scope(|scope| {
            for writer in 0..8u64 {
                let (log, history, check) = (&log, &history, &check);
                scope.spawn(move || {
                    for round in 0..ROUNDS {
                        // Snapshots of every age: fresh, inside the ring, and older than it.
                        let snapshot = log.commit_seq().saturating_sub((writer * round) % 80);
                        let key = (writer + round) % 40;
                        let mut history = history.lock();
                        if check(snapshot, key, &history) {
                            history.push(key);
                            let seq = log.record(vec![point(&key.to_string())]).unwrap();
                            assert_eq!(seq, history.len() as u64);
                            log.publish(seq);
                        }
                    }
                });
            }
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..ROUNDS {
                        // No turn taken: the ring moves while this validates. No writer touches
                        // this key, so the only refusal is an expired snapshot.
                        let answer = log.validate(&TxnFootprint {
                            snapshot_seq: log.commit_seq(),
                            reads: vec![point("untouched")],
                            writes: vec![],
                        });
                        assert!(
                            answer.as_ref().map_or_else(
                                |error| error.starts_with(TXN_SNAPSHOT_EXPIRED),
                                |()| true
                            ),
                            "{answer:?}"
                        );
                    }
                });
            }
        });
        let [accepted, conflicts, expired] = *outcomes.lock();
        assert!(accepted > HISTORY as u64, "the ring was full: {accepted}");
        assert!(conflicts > 0 && expired > 0, "{conflicts} {expired}");
    }
}
