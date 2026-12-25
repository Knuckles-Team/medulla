//! Whether a claim has anything to do, answered from a read snapshot.
//!
//! Every projection polls. A claim that finds nothing still opened the one
//! physical write transaction, validated the store's whole write authority and
//! synced an unchanged ledger, per consumer and per scope, for as long as the
//! engine ran. An idle poll now costs one read.
//!
//! A poll that finds work prepares it in the same snapshot, so the write that follows decodes
//! none of the records it leases while every other writer waits.

use super::maintenance::{prune_is_complete_in_read, prune_window_in_read};
use super::state::{read_claim_cursor_in_read, validate_claim_cursor_in_read};
use crate::outbox::proven::ProvenRows;
use crate::outbox::rewind::rewind_is_pending_in_read;
use crate::outbox::rows::{OutboxPosition, MAX_CLAIM_SCAN_ROWS, OUTBOX_QUEUE_CAPACITY};
use crate::outbox::status::validated_delivery_in_read;
use crate::outbox::stream::subscribed_topic_in_read;
use crate::outbox::{graft_fenced_in_read, index};
use crate::tables::OUTBOX_DELIVERIES;
use medulla_storage::{ledger_scope_key, OwnerDomain, ScopedRead};

/// The instant before which a claim by `consumer` at `now_ms` or later finds no row to lease and no
/// delivery state to move, as long as no write to the scope is committed.
///
/// `Some` only when the snapshot proves it: the subscription exists, no fence,
/// backfill, rewind or prune is outstanding, and every row past the resolved
/// prefix is held by a live lease, the first of which ends at that instant. Anything else is
/// `None`, and the admitted claim decides; it alone refuses, so its refusals keep their one wording. A
/// row committed after the snapshot is found by the next poll, exactly as a row
/// committed after an admitted claim is.
pub(super) fn nothing_to_claim<D: OwnerDomain>(
    read: &ScopedRead<'_, D>,
    consumer: &str,
    now_ms: u64,
) -> Result<Option<u64>, String> {
    let identity = read.scope();
    let scope = ledger_scope_key(identity);
    if graft_fenced_in_read(read, identity)?
        || !index::backfill_complete_in_read(read, identity)?
        || rewind_is_pending_in_read(read, &scope, consumer)?
    {
        return Ok(None);
    }
    let Some(topic) = subscribed_topic_in_read(read, &scope, consumer)? else {
        return Ok(None);
    };
    crate::outbox::cursor::read_cursor(read, consumer)?;
    crate::outbox::status::consumer_state(read, &scope, consumer)?;
    let cursor = read_claim_cursor_in_read(read, &scope, consumer, identity)?;
    validate_claim_cursor_in_read(read, &scope, &topic, identity, &cursor)?;
    if !prune_is_complete_in_read(read, &scope, consumer, cursor.resolved_through.as_ref())? {
        return Ok(None);
    }
    let page = index::scan_in_read(
        read,
        &scope,
        &topic,
        cursor.resolved_through.as_ref(),
        MAX_CLAIM_SCAN_ROWS,
    )?;
    if page.truncated || page.entries.len() >= OUTBOX_QUEUE_CAPACITY as usize {
        return Ok(None);
    }
    let mut until_ms = u64::MAX;
    for entry in &page.entries {
        let delivery = validated_delivery_in_read(
            read,
            &scope,
            &topic,
            consumer,
            &entry.position,
            cursor.acked_through.as_ref(),
        )?;
        match delivery {
            Some(held) if held.leased_at(now_ms) => until_ms = until_ms.min(held.lease_until_ms),
            _ => return Ok(None),
        }
    }
    Ok(Some(until_ms))
}

/// What a poll found in its snapshot.
pub(super) enum Poll {
    /// Proven: there is nothing to lease and nothing to move before this instant.
    Idle(u64),
    /// The admitted claim decides, with these records prepared for it.
    Work(ProvenRows),
}

/// Look for work of `consumer` and prepare the records of the first `room` rows to lease. What
/// cannot be read here is left to the admitted claim, which refuses with its own wording.
pub(super) fn poll<D: OwnerDomain>(
    read: &ScopedRead<'_, D>,
    consumer: &str,
    room: u32,
    now_ms: u64,
) -> Poll {
    if let Ok(Some(until_ms)) = nothing_to_claim(read, consumer, now_ms) {
        return Poll::Idle(until_ms);
    }
    Poll::Work(prepare(read, consumer, room, now_ms).unwrap_or_default())
}

/// The records an admitted claim will read: both ends of the consumer's prefix, the rows it
/// prunes, and the stream from there on until `room` rows are free to lease.
fn prepare<D: OwnerDomain>(
    read: &ScopedRead<'_, D>,
    consumer: &str,
    room: u32,
    now_ms: u64,
) -> Result<ProvenRows, String> {
    let identity = read.scope();
    let scope = ledger_scope_key(identity);
    let Some(topic) = subscribed_topic_in_read(read, &scope, consumer)? else {
        return Ok(ProvenRows::default());
    };
    let cursor = read_claim_cursor_in_read(read, &scope, consumer, identity)?;
    let resolved = cursor.resolved_through.as_ref();
    let mut wanted: Vec<OutboxPosition> = Vec::new();
    if let Some(boundary) = resolved {
        wanted.extend(prune_window_in_read(
            read, &scope, &topic, consumer, boundary,
        )?);
        wanted.push(boundary.clone());
    }
    wanted.extend(cursor.acked_through.clone());
    let page = index::scan_in_read(read, &scope, &topic, resolved, MAX_CLAIM_SCAN_ROWS)?;
    let deliveries = read.scoped_table(OUTBOX_DELIVERIES)?;
    let mut free = 0;
    for entry in page.entries {
        if free >= room {
            break;
        }
        let delivery = delivery_at_position!(deliveries, scope.as_str(), consumer, entry.position)?;
        if !delivery.is_some_and(|row| row.resolved() || row.leased_at(now_ms)) {
            free += 1;
        }
        wanted.push(entry.position);
    }
    ProvenRows::read(read, &scope, &wanted)
}
