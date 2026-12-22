//! Whether a claim has anything to do, answered from a read snapshot.
//!
//! Every projection polls. A claim that finds nothing still opened the one
//! physical write transaction, validated the store's whole write authority and
//! synced an unchanged ledger, per consumer and per scope, for as long as the
//! engine ran. An idle poll now costs one read.

use super::maintenance::prune_is_complete_in_read;
use super::state::{read_claim_cursor_in_read, validate_claim_cursor_in_read};
use crate::outbox::rewind::rewind_is_pending_in_read;
use crate::outbox::rows::{MAX_CLAIM_SCAN_ROWS, OUTBOX_QUEUE_CAPACITY};
use crate::outbox::status::validated_delivery_in_read;
use crate::outbox::stream::subscribed_topic_in_read;
use crate::outbox::{graft_fenced_in_read, index};
use medulla_storage::{ledger_scope_key, OwnerDomain, ScopedRead};

/// Whether a claim by `consumer` at `now_ms` would find no row to lease and no
/// delivery state to move.
///
/// `true` only when the snapshot proves it: the subscription exists, no fence,
/// backfill, rewind or prune is outstanding, and every row past the resolved
/// prefix is held by a live lease. Anything else is `false`, and the admitted
/// claim decides; it alone refuses, so its refusals keep their one wording. A
/// row committed after the snapshot is found by the next poll, exactly as a row
/// committed after an admitted claim is.
pub(super) fn nothing_to_claim<D: OwnerDomain>(
    read: &ScopedRead<'_, D>,
    consumer: &str,
    now_ms: u64,
) -> Result<bool, String> {
    let identity = read.scope();
    let scope = ledger_scope_key(identity);
    if graft_fenced_in_read(read, identity)?
        || !index::backfill_complete_in_read(read, identity)?
        || rewind_is_pending_in_read(read, &scope, consumer)?
    {
        return Ok(false);
    }
    let Some(topic) = subscribed_topic_in_read(read, &scope, consumer)? else {
        return Ok(false);
    };
    crate::outbox::cursor::read_cursor(read, consumer)?;
    crate::outbox::status::consumer_state(read, &scope, consumer)?;
    let cursor = read_claim_cursor_in_read(read, &scope, consumer, identity)?;
    validate_claim_cursor_in_read(read, &scope, &topic, identity, &cursor)?;
    if !prune_is_complete_in_read(read, &scope, consumer, cursor.resolved_through.as_ref())? {
        return Ok(false);
    }
    let page = index::scan_in_read(
        read,
        &scope,
        &topic,
        cursor.resolved_through.as_ref(),
        MAX_CLAIM_SCAN_ROWS,
    )?;
    if page.truncated || page.entries.len() >= OUTBOX_QUEUE_CAPACITY as usize {
        return Ok(false);
    }
    for entry in &page.entries {
        let held = validated_delivery_in_read(
            read,
            &scope,
            &topic,
            consumer,
            &entry.position,
            cursor.acked_through.as_ref(),
        )?
        .is_some_and(|delivery| delivery.leased_at(now_ms));
        if !held {
            return Ok(false);
        }
    }
    Ok(true)
}
