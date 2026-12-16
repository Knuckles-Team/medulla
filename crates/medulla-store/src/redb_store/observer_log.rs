//! The tenant observer event log (MEDULLA-IDENTITY-R023.16).
//!
//! One redb table, `observer_events`, holds a tenant's events in a serving scope of its own named
//! `observer-log:<tenant>` ([`observer_scope`]); the scope name leads every key, so the key is
//! `(tenant scope, seq)`. The log is not hash-chained and is never part of the `Graph` or `Read`
//! audit chains: an append writes one row and trims the oldest rows beyond the retention bound,
//! in the same transaction.
//!
//! [`ObserverFeed`] is the bounded queue engine producers send through: `try_send` never blocks,
//! a full queue drops the new event and counts `medulla_observer_dropped_total{kind}`, and one
//! task drains the queue into [`append`].

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use medulla_protocol_types_result_contract::result_contract::observer::{
    ObserverDraft, ObserverKind,
};

/// The events the feed holds before it drops the newest.
pub const OBSERVER_QUEUE_CAPACITY: usize = 4096;

/// One queued event: the verified tenant it belongs to and the event to append.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedObserverEvent {
    pub tenant: String,
    pub draft: ObserverDraft,
}

/// The bounded queue of observer events held by the shared server state.
pub struct ObserverFeed {
    queue: Mutex<VecDeque<QueuedObserverEvent>>,
    ready: Condvar,
    capacity: usize,
}

impl Default for ObserverFeed {
    fn default() -> Self {
        Self::with_capacity(OBSERVER_QUEUE_CAPACITY)
    }
}

impl ObserverFeed {
    /// A feed holding at most `capacity` events.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            ready: Condvar::new(),
            capacity,
        }
    }

    /// Queue one event of `tenant`. Never blocks. Returns whether the event was queued: a draft
    /// outside the log's bounds is refused, and a full queue drops the new event and counts
    /// `medulla_observer_dropped_total{kind}`.
    pub fn try_send(&self, tenant: &str, draft: ObserverDraft) -> bool {
        if draft.validate().is_err() {
            return false;
        }
        let Ok(mut queue) = self.queue.lock() else {
            return false;
        };
        if queue.len() >= self.capacity {
            medulla_kernel::metrics::process().observer_dropped(draft.kind.as_str());
            return false;
        }
        queue.push_back(QueuedObserverEvent {
            tenant: tenant.to_string(),
            draft,
        });
        self.ready.notify_one();
        true
    }

    /// The next queued event, waiting up to `wait` for one.
    pub fn recv_timeout(&self, wait: Duration) -> Option<QueuedObserverEvent> {
        let mut queue = self.queue.lock().ok()?;
        if queue.is_empty() {
            queue = self.ready.wait_timeout(queue, wait).ok()?.0;
        }
        queue.pop_front()
    }

    /// The events waiting to be drained.
    pub fn len(&self) -> usize {
        self.queue.lock().map(|queue| queue.len()).unwrap_or(0)
    }

    /// Whether no event waits.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The retention a configured `observer_retention_events` resolves to: absent or unparsable is
/// the default, and a value below the minimum is the minimum.
pub fn retention_from_env() -> usize {
    use medulla_protocol_types_result_contract::result_contract::observer::{
        OBSERVER_RETENTION_DEFAULT_EVENTS, OBSERVER_RETENTION_MIN_EVENTS,
    };
    std::env::var("MEDULLA_OBSERVER_RETENTION_EVENTS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .map_or(OBSERVER_RETENTION_DEFAULT_EVENTS, |events| {
            events.max(OBSERVER_RETENTION_MIN_EVENTS)
        })
}

/// Whether a kind filter keeps `kind`.
pub fn kind_kept(kinds: Option<&[ObserverKind]>, kind: ObserverKind) -> bool {
    kinds.is_none_or(|kept| kept.contains(&kind))
}

#[cfg(feature = "redb")]
pub use durable::*;

#[cfg(feature = "redb")]
mod durable {
    use medulla_protocol_types_result_contract::result_contract::observer::OBSERVER_LIST_MAX_LIMIT;
    use medulla_protocol_types_result_contract::result_contract::observer::{
        ObserverDraft, ObserverEvent, ObserverKind, ObserverPage,
    };
    use redb::TableDefinition;

    use super::kind_kept;
    use crate::redb_store::shard::{Shard, ShardWrite};

    /// The observer events, keyed `(observer scope, seq)`; the value is the MessagePack of the
    /// [`ObserverEvent`].
    pub const OBSERVER_EVENTS: TableDefinition<(&str, u64), &[u8]> =
        TableDefinition::new("observer_events");

    /// The scope that holds one tenant's observer log: the durable key of the logical name
    /// `observer-log:<tenant>`. Graph creation refuses the
    /// [`medulla_types_contract::contract::OBSERVER_LOG_PREFIX`] prefix, so no graph's durable key is this
    /// one.
    pub fn observer_scope(tenant: &str) -> String {
        crate::redb_store::sanitize(&format!(
            "{}{tenant}",
            medulla_types_contract::contract::OBSERVER_LOG_PREFIX
        ))
    }

    /// A batch id unique per attempt: `admit_maintenance` resolves a repeated id to a replay and
    /// skips the write, and every append is a new event.
    fn attempt_id() -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static ATTEMPT: AtomicU64 = AtomicU64::new(0);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_nanos())
            .unwrap_or(0);
        format!(
            "observer_append:{stamp}:{}",
            ATTEMPT.fetch_add(1, Ordering::Relaxed)
        )
    }

    /// Append `draft` to the log of `tenant` as one committed maintenance group of the shard, and
    /// answer the sequence it took ([`append`] inside its own transaction).
    pub fn append_committed(
        shard: &Shard,
        tenant: &str,
        draft: &ObserverDraft,
        at_ms: u64,
        retention: usize,
    ) -> Result<u64, String> {
        draft.validate()?;
        let scope = observer_scope(tenant);
        let members = shard.graph_members(&[scope.as_str()])?;
        let op_id = attempt_id();
        let (group, batches) = shard.admit_maintenance(&members, &op_id)?;
        let applied = (|| {
            let write = ShardWrite::open(shard, &group, &members, &batches)?;
            let seq = append(&write, tenant, draft, at_ms, retention)?;
            write.finish()?;
            Ok(seq)
        })();
        match applied {
            Ok(seq) => {
                shard.commit_drain(group, &batches, 0)?;
                Ok(seq)
            }
            Err(error) => {
                shard.mutations().abort_group(group)?;
                Err(error)
            }
        }
    }

    /// The refusal of a read that resumes from a sequence the log has trimmed.
    pub const CURSOR_EXPIRED: &str = "CURSOR_EXPIRED";

    /// Append `draft` to the log of `tenant` at `at_ms` and trim the log to its newest `retention`
    /// events, in the transaction of `write`. Answers the sequence the event took; the first event
    /// of a log is sequence 1.
    pub fn append(
        write: &ShardWrite<'_>,
        tenant: &str,
        draft: &ObserverDraft,
        at_ms: u64,
        retention: usize,
    ) -> Result<u64, String> {
        draft.validate()?;
        let scope = observer_scope(tenant);
        let mut rows = write.graph(&scope)?.open_scoped_table(OBSERVER_EVENTS)?;
        let (first, last) = {
            let mut range =
                rows.range_inclusive((scope.as_str(), 0), (scope.as_str(), u64::MAX))?;
            let first = range
                .next()
                .transpose()
                .map_err(|e| e.to_string())?
                .map(|(key, _)| key.value().1);
            let last = range
                .next_back()
                .transpose()
                .map_err(|e| e.to_string())?
                .map(|(key, _)| key.value().1)
                .or(first);
            (first, last)
        };
        let seq = last.map_or(1, |last| last.saturating_add(1));
        let event = ObserverEvent {
            seq,
            kind: draft.kind,
            at_ms,
            subject: draft.subject.clone(),
            outcome: draft.outcome.clone(),
            refusal: draft.refusal.clone(),
            attrs: draft.attrs.clone(),
        };
        let encoded = rmp_serde::to_vec_named(&event).map_err(|e| e.to_string())?;
        rows.insert((scope.as_str(), seq), encoded.as_slice())?;
        // The retained rows are contiguous from `first`: only the oldest are ever removed.
        if let Some(first) = first {
            let held = seq - first + 1;
            let keep = u64::try_from(retention).unwrap_or(u64::MAX);
            if held > keep {
                for stale in first..first + (held - keep) {
                    rows.remove((scope.as_str(), stale))?;
                }
            }
        }
        Ok(seq)
    }

    /// One page of the observer log of `tenant`, ascending by sequence. `kinds` keeps only those
    /// kinds, `after_seq` resumes after a sequence, and the page holds at most `limit` events;
    /// `next_after_seq` names the sequence to resume after when more events follow. An
    /// `after_seq` below the first retained sequence minus 1 refuses `CURSOR_EXPIRED`, naming the
    /// first retained sequence.
    pub fn list(
        shard: &Shard,
        tenant: &str,
        kinds: Option<&[ObserverKind]>,
        after_seq: Option<u64>,
        limit: usize,
    ) -> Result<ObserverPage, String> {
        let limit = limit.clamp(1, OBSERVER_LIST_MAX_LIMIT as usize);
        let scope = observer_scope(tenant);
        let handle = shard.graph(&scope)?;
        let read = shard.read(&handle)?;
        let rows = read.scoped_owner_table(OBSERVER_EVENTS)?;
        let first = rows
            .range_inclusive((scope.as_str(), 0), (scope.as_str(), u64::MAX))?
            .next()
            .transpose()
            .map_err(|e| e.to_string())?
            .map(|(key, _)| key.value().1);
        if let (Some(first), Some(after)) = (first, after_seq) {
            if after.saturating_add(1) < first {
                return Err(format!(
                    "{CURSOR_EXPIRED}: the first retained sequence is {first}"
                ));
            }
        }
        let start = after_seq.map_or(0, |after| after.saturating_add(1));
        let mut events: Vec<ObserverEvent> = Vec::new();
        let mut next_after_seq = None;
        for row in rows.scope_rows_from((scope.as_str(), start))? {
            let (_, value) = row.map_err(|e| e.to_string())?;
            let event: ObserverEvent =
                rmp_serde::from_slice(value.value()).map_err(|e| e.to_string())?;
            if !kind_kept(kinds, event.kind) {
                continue;
            }
            if events.len() >= limit {
                next_after_seq = events.last().map(|last| last.seq);
                break;
            }
            events.push(event);
        }
        Ok(ObserverPage {
            events,
            next_after_seq,
        })
    }

    /// Remove the log of the tenant scope a retired scope bound.
    pub fn retire_graph_rows(
        write: &medulla_storage::PhysicalWriteCapability<'_, medulla_storage::GraphShardOwner>,
    ) -> Result<(), String> {
        write
            .scoped_owner_table_mut(OBSERVER_EVENTS)?
            .purge_scope_rows()
    }
}
