//! Claiming, releasing, expiring and dead-lettering outbox leases.
//!
//! A claim is an admitted, scope-bound write that touches only the delivery
//! side of the ledger. It never bumps the scope's authoritative version and
//! never writes a receipt: a projection poll is not a mutation of the scope,
//! and making it one would move every reader's OCC expectation on every poll.
//! What it does share with a mutation is everything that makes a mutation
//! safe -- one storage-issued capability, one physical write transaction,
//! `Immediate` durability, and row keys taken from the capability's own scope
//! rather than from an argument.
//!
//! # Everything a claim does is bounded
//!
//! The in-flight count is a durable counter maintained in the same transaction
//! as the delivery rows it counts, not a scan of every row ever delivered; the
//! index scan is capped at a fast-class page; and each claim reclaims a bounded
//! number of resolved delivery rows behind the resolved prefix, so the delivery
//! table does not grow for the life of the scope.

use std::borrow::Cow;

use crate::admitted::AdmittedMutation;
use crate::outbox::proven::ProvenRows;
use crate::outbox::rows::{
    decode_row, encode_row, validate_consumer, validate_delivery_key, validate_delivery_state,
    validate_stamp, OutboxClaimCursor, OutboxConsumerState, OutboxDelivery, OutboxPosition,
    MAX_CLAIM_SCAN_ROWS, MAX_DELIVERY_ATTEMPTS, OUTBOX_QUEUE_CAPACITY,
};
use crate::outbox::stream::subscribed_topic;
use crate::outbox::{
    ensure_not_graft_fenced, index, OutboxClaimBudget, OutboxClaimOutcome, OutboxDeferral,
};
use crate::tables::OUTBOX_DELIVERIES;
use medulla_mutation_types::{
    mutation_scope::MutationOutboxLease, mutation_scope::MutationOutboxRecord,
    mutation_scope::MutationScopeIdentity, mutation_scope::MUTATION_BATCH_VERSION,
};
use medulla_storage::{
    ledger_scope_key, MutationOwnerAuthority, OwnedStoreHandle, OwnerDomain, ScopedTableMut,
};

mod idle;
mod maintenance;
mod state;
mod support;
use maintenance::prune_resolved;
pub(crate) use maintenance::{expire, release, release_all};
use state::accrue;
pub(crate) use state::{
    adjust_inflight, read_claim_cursor, read_claim_cursor_in_read,
    read_claim_cursor_optional_in_read, read_consumer_state, record_delivered,
    validate_claim_cursor, validate_claim_cursor_in_read, validate_proven_claim_cursor,
    write_claim_cursor, write_consumer_state,
};
use support::mark_resolved_if_prefix_intact;

/// Claim up to `budget`'s allowance of one topic's pending rows for `consumer`.
///
/// Selection and lease installation share one transaction, so queue pressure
/// can delay a claim but can never lose one, and two workers of one consumer
/// can never both hold the same row: the second sees the first's lease.
///
/// A poll that finds nothing writes nothing: a snapshot first proves whether
/// there is work, so an idle engine opens no write transaction for its
/// projections.
pub(crate) fn claim<D: OwnerDomain>(
    authority: &MutationOwnerAuthority,
    owner: &OwnedStoreHandle<D>,
    consumer: &str,
    budget: &mut OutboxClaimBudget,
) -> Result<OutboxClaimOutcome, String> {
    validate_consumer(consumer)?;
    let tenant = owner.identity().tenant().as_str().to_string();
    let mut proven = ProvenRows::default();
    if budget.remaining() > 0 {
        // A snapshot that cannot be read proves nothing; the admitted claim
        // below reads the same rows and gives the one refusal.
        if let Ok(read) = authority.read_scope(owner) {
            // An exhausted allowance still lets one retry through.
            let room = budget.allowance(&tenant).max(1);
            match idle::poll(&read, consumer, room, budget.now_ms()) {
                idle::Poll::Idle => {
                    budget.record(&tenant, 0);
                    return Ok(OutboxClaimOutcome::claimed(Vec::new(), false, Vec::new()));
                }
                idle::Poll::Work(prepared) => proven = prepared,
            }
        }
    }
    let write = AdmittedMutation::open(authority, owner)?;
    match claim_in(&write, owner.identity(), consumer, budget, &proven) {
        Ok(outcome) => {
            write.commit()?;
            budget.record(&tenant, outcome.claims.len() as u32);
            Ok(outcome)
        }
        Err(error) => {
            write.abort()?;
            Err(error)
        }
    }
}

fn claim_in<D: OwnerDomain>(
    write: &AdmittedMutation<'_, D>,
    identity: &MutationScopeIdentity,
    consumer: &str,
    budget: &mut OutboxClaimBudget,
    proven: &ProvenRows,
) -> Result<OutboxClaimOutcome, String> {
    ensure_not_graft_fenced(write, identity)?;
    let scope = ledger_scope_key(identity);
    let topic = subscribed_topic(write, &scope, consumer)?;
    crate::outbox::cursor::read_proven_cursor(write, &scope, consumer, identity, proven)?;
    if index::backfill_pending_in_write(write, identity)? {
        return Ok(OutboxClaimOutcome::deferred(
            OutboxDeferral::IndexBackfillPending,
        ));
    }
    if crate::outbox::rewind::read_rewind_cursor(write, &scope, consumer, identity)?.is_some() {
        return Ok(OutboxClaimOutcome::deferred(OutboxDeferral::RewindPending));
    }
    let mut state = read_consumer_state(write, &scope, consumer, identity)?;
    let allowance = budget.allowance(identity.tenant().as_str());
    if budget.remaining() == 0 {
        return Ok(OutboxClaimOutcome::deferred(OutboxDeferral::BudgetSpent));
    }
    let cursor = read_claim_cursor(write, &scope, consumer, identity)?;
    validate_proven_claim_cursor(write, &scope, &topic, identity, &cursor, proven)?;
    // The page is not checked as a whole: every row is checked right before this claim leases
    // it, writes to it or passes it, and the rows behind those cost nothing.
    let page = index::scan_in_write(
        write,
        &scope,
        &topic,
        cursor.resolved_through.as_ref(),
        MAX_CLAIM_SCAN_ROWS,
    )?;
    let at_page = ClaimPage {
        scope: &scope,
        topic: &topic,
        proven,
        consumer,
        identity,
        cursor: &cursor,
        page: &page,
    };
    let room = match reclaim_room(write, &at_page, &mut state, budget.now_ms())? {
        ClaimGate::Room(room) => room,
        ClaimGate::Deferred(outcome) => return Ok(outcome),
    };
    let claim_room = match decide_claim_room(write, &at_page, budget, allowance, room)? {
        ClaimGate::Room(room) => room,
        ClaimGate::Deferred(outcome) => return Ok(outcome),
    };
    let at = Claiming {
        scope: &scope,
        topic: &topic,
        proven,
        consumer,
        identity,
        budget,
        room: claim_room,
    };
    let outcome = install_leases(
        write,
        &at,
        &page.entries,
        cursor.acked_through.as_ref(),
        &mut state,
    )?;
    let resolved_through = outcome.resolved_through.or(cursor.resolved_through.clone());
    prune_resolved(
        write,
        &scope,
        consumer,
        identity,
        cursor.acked_through.as_ref(),
        resolved_through.as_ref(),
        proven,
    )?;
    write_claim_cursor(
        write,
        &scope,
        consumer,
        &OutboxClaimCursor {
            resolved_through,
            ..cursor
        },
    )?;
    accrue(&mut state, budget, outcome.claimed.len() as u32);
    write_consumer_state(write, &scope, consumer, &state)?;
    Ok(OutboxClaimOutcome::claimed(
        outcome.claimed,
        page.truncated,
        outcome.dead_lettered,
    ))
}

/// Scan one bounded page of a topic's index from `from`, proving every entry
/// still names a live, correctly stamped primary row before the caller
/// decides what to do with it.
///
/// Shared by expiry and rewind's delete walk, which use every row of their page.
/// A claim, an acknowledgement and pruning stop inside the page and check each
/// row as they reach it.
pub(crate) fn scan_validated_page<D: OwnerDomain>(
    write: &AdmittedMutation<'_, D>,
    scope: &str,
    topic: &str,
    identity: &MutationScopeIdentity,
    from: Option<&OutboxPosition>,
    limit: usize,
) -> Result<index::IndexPage, String> {
    let page = index::scan_in_write(write, scope, topic, from, limit)?;
    for entry in &page.entries {
        index::validate_position_in_write(write, scope, topic, identity, &entry.position)
            .map_err(|error| format!("CORRUPT_OUTBOX_INDEX: {error}"))?;
    }
    Ok(page)
}

/// What one gate inside a claim decided: either room for `u32` rows, or the
/// deferred outcome the caller must return immediately.
enum ClaimGate {
    Room(u32),
    Deferred(OutboxClaimOutcome),
}

/// The scope, consumer, identity and bounded page every gate inside one
/// claim reads -- the same bundling `Claiming` already does for the leasing
/// step, so a gate call site passes one reference instead of four.
struct ClaimPage<'c> {
    scope: &'c str,
    topic: &'c str,
    proven: &'c ProvenRows,
    consumer: &'c str,
    identity: &'c MutationScopeIdentity,
    cursor: &'c OutboxClaimCursor,
    page: &'c index::IndexPage,
}

impl ClaimPage<'_> {
    /// Prove that `position` names a live, correctly stamped primary row.
    fn prove<D: OwnerDomain>(
        &self,
        write: &AdmittedMutation<'_, D>,
        position: &OutboxPosition,
    ) -> Result<(), String> {
        prove_row(
            write,
            self.scope,
            self.topic,
            self.identity,
            position,
            self.proven,
        )
        .map(drop)
    }
}

/// The checked primary record behind one index position.
fn prove_row<'r, D: OwnerDomain>(
    write: &AdmittedMutation<'_, D>,
    scope: &str,
    topic: &str,
    identity: &MutationScopeIdentity,
    position: &OutboxPosition,
    proven: &'r ProvenRows,
) -> Result<Cow<'r, MutationOutboxRecord>, String> {
    index::proven_record_in_write(write, scope, topic, identity, position, proven).map_err(
        |error| {
            format!(
                "CORRUPT_OUTBOX_INDEX: batch '{}' ordinal {}: {error}",
                position.batch_id, position.ordinal
            )
        },
    )
}

/// Reclaim expired leases in the bounded page, then decide how much of the
/// bounded queue is free. A full queue defers rather than drops.
fn reclaim_room<D: OwnerDomain>(
    write: &AdmittedMutation<'_, D>,
    at: &ClaimPage<'_>,
    state: &mut OutboxConsumerState,
    now_ms: u64,
) -> Result<ClaimGate, String> {
    // A stale durable in-flight counter must not make an expired row
    // permanently unreachable. Reclaim the bounded index page before applying
    // queue pressure; install_leases will then immediately claim the released
    // rows with a greater epoch.
    let reclaimed = reclaim_expired_page(write, at, now_ms)?;
    state.inflight = state.inflight.checked_sub(reclaimed).ok_or_else(|| {
        "CORRUPT_OUTBOX_FAIRNESS: reclaimed leases exceed in-flight counter".to_string()
    })?;
    let room = OUTBOX_QUEUE_CAPACITY.saturating_sub(state.inflight);
    if room > 0 {
        return Ok(ClaimGate::Room(room));
    }
    // Queue-full. The durable intention stays pending and the scan position
    // is untouched; nothing is dropped and the caller is told why this claim
    // did no work. Persist an adjusted counter if the bounded expiry sweep
    // reclaimed anything before discovering that the rest of the queue is
    // still full.
    if reclaimed > 0 {
        write_consumer_state(write, at.scope, at.consumer, state)?;
    }
    Ok(ClaimGate::Deferred(OutboxClaimOutcome::deferred(
        OutboxDeferral::QueueFull {
            inflight: state.inflight,
            capacity: OUTBOX_QUEUE_CAPACITY,
        },
    )))
}

/// A durable run cap applies to fresh work. It must not turn an idle worker
/// into backpressure while another worker still holds the rows, and it must
/// not strand a released or expired row behind a restart. Inspect the
/// bounded page first so only a fresh first candidate is deferred; a retry
/// candidate gets one bounded reclaim opportunity.
fn decide_claim_room<D: OwnerDomain>(
    write: &AdmittedMutation<'_, D>,
    at: &ClaimPage<'_>,
    budget: &OutboxClaimBudget,
    allowance: u32,
    room: u32,
) -> Result<ClaimGate, String> {
    if allowance != 0 {
        return Ok(ClaimGate::Room(allowance.min(room)));
    }
    Ok(match fairness_candidate(write, at, budget.now_ms())? {
        FairnessCandidate::Fresh => ClaimGate::Deferred(OutboxClaimOutcome::deferred(
            OutboxDeferral::FairnessCapped {
                consecutive: budget.consecutive(),
                cap: budget.consecutive_cap(),
            },
        )),
        FairnessCandidate::Retry => ClaimGate::Room(1),
        FairnessCandidate::None => ClaimGate::Room(0),
    })
}

/// Zero expired delivery leases from the bounded, commit-ordered claim page.
///
/// The delivery table is keyed by batch id, while eligibility is ordered by
/// the outbox index. Claiming through the index keeps this repair aligned with
/// the same bounded page a claim can actually reach, rather than allowing an
/// expired row to remain hidden behind an unrelated delivery-table prefix.
fn reclaim_expired_page<D: OwnerDomain>(
    write: &AdmittedMutation<'_, D>,
    at: &ClaimPage<'_>,
    now_ms: u64,
) -> Result<u32, String> {
    let (scope, consumer, identity) = (at.scope, at.consumer, at.identity);
    let acked_through = at.cursor.acked_through.as_ref();
    let mut expired = Vec::new();
    let mut deliveries = write.scoped_table(OUTBOX_DELIVERIES)?;
    for entry in &at.page.entries {
        let position = &entry.position;
        let key = (
            scope,
            consumer,
            position.batch_id.as_str(),
            position.ordinal,
        );
        let delivery = deliveries
            .get(key)?
            .map(|value| decode_row::<OutboxDelivery>(value.value()))
            .transpose()?;
        let Some(delivery) = delivery else {
            continue;
        };
        validate_stamp(&delivery.identity, identity)?;
        validate_delivery_key(&delivery, consumer, position)?;
        validate_delivery_state(&delivery, acked_through)?;
        if !delivery.resolved() && delivery.lease_until_ms != 0 && delivery.lease_until_ms <= now_ms
        {
            at.prove(write, position)?;
            expired.push((key, delivery));
        }
    }
    let count = expired.len() as u32;
    for ((_, _, batch_id, ordinal), mut delivery) in expired {
        delivery.lease_until_ms = 0;
        deliveries.insert(
            (scope, consumer, batch_id, ordinal),
            encode_row(&delivery, "outbox delivery row")?.as_slice(),
        )?;
    }
    Ok(count)
}

/// What the first unresolved row in a bounded selection page requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FairnessCandidate {
    None,
    Fresh,
    Retry,
}

/// Inspect only the rows a claim could visit before deciding whether a
/// durable fairness cap should defer it. Live leases and resolved rows are not
/// pending work for this worker; an expired or released row is retry work and
/// must remain reclaimable after a restart. If the page ends at its bound,
/// unseen rows are conservatively treated as fresh work.
fn fairness_candidate<D: OwnerDomain>(
    write: &AdmittedMutation<'_, D>,
    at: &ClaimPage<'_>,
    now_ms: u64,
) -> Result<FairnessCandidate, String> {
    let (scope, consumer, identity) = (at.scope, at.consumer, at.identity);
    let acked_through = at.cursor.acked_through.as_ref();
    let deliveries = write.scoped_table(OUTBOX_DELIVERIES)?;
    for entry in &at.page.entries {
        let position = &entry.position;
        at.prove(write, position)?;
        let current = delivery_at_position!(deliveries, scope, consumer, position)?;
        let Some(existing) = current else {
            return Ok(FairnessCandidate::Fresh);
        };
        validate_stamp(&existing.identity, identity)?;
        validate_delivery_key(&existing, consumer, position)?;
        validate_delivery_state(&existing, acked_through)?;
        if existing.resolved() || existing.leased_at(now_ms) {
            continue;
        }
        return Ok(FairnessCandidate::Retry);
    }
    Ok(if at.page.truncated {
        FairnessCandidate::Fresh
    } else {
        FairnessCandidate::None
    })
}

/// The scope-and-consumer context every step of one claim shares.
///
/// A struct rather than eight parameters: the scope key, the consumer and the
/// identity are read off the capability once and must be the same three
/// everywhere, and threading them separately is how one call site would come to
/// pass a caller-supplied scope instead.
struct Claiming<'c> {
    scope: &'c str,
    topic: &'c str,
    proven: &'c ProvenRows,
    consumer: &'c str,
    identity: &'c MutationScopeIdentity,
    budget: &'c OutboxClaimBudget,
    room: u32,
}

/// Prove a decoded delivery row is self-consistent with the key that
/// selected it and with the caller's watermark, before any decision is made
/// from its contents. `pub(crate)`: `outbox::dead_letters` reuses it rather
/// than repeating the same three checks a third time.
pub(crate) fn validate_existing_delivery(
    existing: &OutboxDelivery,
    identity: &MutationScopeIdentity,
    consumer: &str,
    position: &OutboxPosition,
    acked_through: Option<&OutboxPosition>,
) -> Result<(), String> {
    validate_stamp(&existing.identity, identity)?;
    validate_delivery_key(existing, consumer, position)?;
    validate_delivery_state(existing, acked_through)
}

/// One page's claimable outcome: the leases installed, the rows this pass
/// dead-lettered (X10-R4/R5), and how far the contiguous resolved prefix now
/// runs.
struct Installed {
    claimed: Vec<MutationOutboxLease>,
    dead_lettered: Vec<OutboxPosition>,
    resolved_through: Option<OutboxPosition>,
}

/// Install one lease per claimable row, dead-letter the stream head once it
/// has exhausted its retries, and report how far the contiguous resolved
/// prefix now runs.
///
/// Only the stream head -- the first row this pass finds still unresolved --
/// may accumulate an attempt or be dead-lettered (X10-R1, design 2.4 item 1).
/// Every row after it in this page is a successor: once the head is decided,
/// `is_head` is `false` for the rest of the page, so a failing head can never
/// spend a healthy successor's retry budget or reach its dead-letter check,
/// no matter how many times the head itself is re-leased or released. A
/// dead-lettered head still extends the resolved prefix in the SAME pass, so
/// its successor can become the new head and be claimed immediately.
fn install_leases<D: OwnerDomain>(
    write: &AdmittedMutation<'_, D>,
    at: &Claiming<'_>,
    entries: &[index::IndexEntry],
    acked_through: Option<&OutboxPosition>,
    state: &mut OutboxConsumerState,
) -> Result<Installed, String> {
    let (scope, consumer, identity, budget, room) =
        (at.scope, at.consumer, at.identity, at.budget, at.room);
    let mut claimed = Vec::new();
    let mut dead_lettered = Vec::new();
    let mut resolved_through = None;
    let mut prefix_intact = true;
    let mut deliveries = write.scoped_table(OUTBOX_DELIVERIES)?;
    for entry in entries {
        if !prefix_intact && claimed.len() as u32 >= room {
            // The allowance is spent. Every row from here on stays pending,
            // which is the deferral this bound exists to produce.
            break;
        }
        let position = &entry.position;
        let record = prove_row(write, scope, at.topic, identity, position, at.proven)?;
        let key = (
            scope,
            consumer,
            position.batch_id.as_str(),
            position.ordinal,
        );
        let current = delivery_at_position!(deliveries, scope, consumer, position)?;
        if let Some(existing) = &current {
            validate_existing_delivery(existing, identity, consumer, position, acked_through)?;
        }
        if current.as_ref().is_some_and(OutboxDelivery::resolved) {
            mark_resolved_if_prefix_intact(prefix_intact, &mut resolved_through, position);
            continue;
        }
        // Expiry is normally swept explicitly, but a claim may be the first
        // operation after a worker disappears; the two `expired` branches below keep
        // the durable in-flight counter aligned with the row resolved here too.
        let is_head = prefix_intact;
        let expired = current.as_ref().is_some_and(|existing| {
            existing.lease_until_ms != 0 && !existing.leased_at(budget.now_ms())
        });
        let at_row = LeaseAt {
            identity,
            consumer,
            position,
            budget,
            is_head,
        };
        if try_dead_letter_head(
            &mut deliveries,
            key,
            current.as_ref(),
            &at_row,
            expired,
            state,
            &mut dead_lettered,
        )? {
            resolved_through = Some(position.clone());
            continue;
        }
        prefix_intact = false;
        if claimed.len() as u32 >= room {
            break;
        }
        if current
            .as_ref()
            .is_some_and(|existing| existing.leased_at(budget.now_ms()))
        {
            continue;
        }
        let (bytes, lease) = lease_row(&at_row, record, current, expired, state)?;
        deliveries.insert(key, bytes.as_slice())?;
        claimed.push(lease);
    }
    Ok(Installed {
        claimed,
        dead_lettered,
        resolved_through,
    })
}

/// The consumer, identity, position, budget and head status one row's
/// lease decision needs -- bundled so `build_lease` and `lease_row` each take
/// one reference instead of five positional parameters.
struct LeaseAt<'c> {
    identity: &'c MutationScopeIdentity,
    consumer: &'c str,
    position: &'c OutboxPosition,
    budget: &'c OutboxClaimBudget,
    is_head: bool,
}

/// Dead-letter `current` when, and only when, it is the stream head and has
/// exhausted its retries (X10-R1): a non-head row is never even checked.
/// Writes the terminal row and updates the durable fairness counters and the
/// in-memory dead-letter report; returns whether the row was dead-lettered,
/// so the caller can advance the resolved prefix and move on to the next
/// entry in the same pass.
fn try_dead_letter_head(
    deliveries: &mut ScopedTableMut<'_, (&str, &str, &str, u32), &[u8]>,
    key: (&str, &str, &str, u32),
    current: Option<&OutboxDelivery>,
    at: &LeaseAt<'_>,
    expired: bool,
    state: &mut OutboxConsumerState,
    dead_lettered: &mut Vec<OutboxPosition>,
) -> Result<bool, String> {
    if !at.is_head {
        return Ok(false);
    }
    let Some(dead) = dead_letter(current, at.identity, at.consumer, at.position, at.budget) else {
        return Ok(false);
    };
    let bytes = apply_dead_letter(dead, expired, state, dead_lettered)?;
    deliveries.insert(key, bytes.as_slice())?;
    Ok(true)
}

/// Install one fresh or retried lease: adjust the in-flight counter for a
/// row that was expired-but-unswept (`outbox_expire` normally performs this
/// half; claim must remain correct when it is the first sweep after a worker
/// disappears), build the next lease, and account for the new hold. Returns
/// the encoded row to write and the lease to hand the caller.
fn lease_row(
    at: &LeaseAt<'_>,
    record: Cow<'_, MutationOutboxRecord>,
    current: Option<OutboxDelivery>,
    expired: bool,
    state: &mut OutboxConsumerState,
) -> Result<(Vec<u8>, MutationOutboxLease), String> {
    if expired {
        state.inflight = state.inflight.checked_sub(1).ok_or_else(|| {
            "CORRUPT_OUTBOX_FAIRNESS: retried lease is absent from in-flight counter".to_string()
        })?;
    }
    let (delivery, lease) = build_lease(at, record, current);
    let bytes = encode_row(&delivery, "outbox delivery row")?;
    state.inflight = state
        .inflight
        .checked_add(1)
        .ok_or_else(|| "CORRUPT_OUTBOX_FAIRNESS: in-flight counter overflow".to_string())?;
    Ok((bytes, lease))
}

/// Apply a dead-lettered head row's transition to the durable fairness
/// counters and the in-memory transition report, returning its encoded
/// terminal row for the caller to insert.
fn apply_dead_letter(
    dead: OutboxDelivery,
    expired: bool,
    state: &mut OutboxConsumerState,
    dead_lettered: &mut Vec<OutboxPosition>,
) -> Result<Vec<u8>, String> {
    record_dead_letter(state, expired)?;
    dead_lettered.push(dead.position.clone());
    encode_row(&dead, "outbox delivery row")
}

/// Build the next lease over one checked primary record, packaged as both the
/// durable delivery row to write and the lease to hand the caller.
fn build_lease(
    at: &LeaseAt<'_>,
    record: Cow<'_, MutationOutboxRecord>,
    current: Option<OutboxDelivery>,
) -> (OutboxDelivery, MutationOutboxLease) {
    let delivery = next_lease(
        current,
        at.identity,
        at.consumer,
        at.position,
        at.budget,
        at.is_head,
    );
    let lease = MutationOutboxLease {
        record: record.into_owned(),
        consumer: delivery.consumer.clone(),
        lease_epoch: delivery.lease_epoch,
        lease_until_ms: delivery.lease_until_ms,
        attempt: delivery.attempt,
    };
    (delivery, lease)
}

/// Record one head row's terminal dead-letter outcome in the durable fairness
/// counters. `held` is whether a live lease was believed outstanding for it
/// (a fresh row never leased before is not), since the in-flight counter only
/// counts leases still believed held.
pub(crate) fn record_dead_letter(
    state: &mut OutboxConsumerState,
    held: bool,
) -> Result<(), String> {
    if held {
        state.inflight = state.inflight.checked_sub(1).ok_or_else(|| {
            "CORRUPT_OUTBOX_FAIRNESS: dead-lettered lease is absent from counter".to_string()
        })?;
    }
    state.dead_lettered = state
        .dead_lettered
        .checked_add(1)
        .ok_or_else(|| "CORRUPT_OUTBOX_FAIRNESS: dead-letter counter overflow".to_string())?;
    Ok(())
}

/// The dead-letter row for an event that has exhausted its retry class, or
/// `None` while it still has attempts left.
///
/// A dead-lettered row is resolved, so the contiguous prefix and the ordering
/// gate both pass it and the consumer's stream continues. It is recorded and
/// counted, never silently skipped. Called only for the stream head; see
/// [`install_leases`].
fn dead_letter(
    current: Option<&OutboxDelivery>,
    identity: &MutationScopeIdentity,
    consumer: &str,
    position: &OutboxPosition,
    budget: &OutboxClaimBudget,
) -> Option<OutboxDelivery> {
    let existing = current?;
    if existing.attempt < MAX_DELIVERY_ATTEMPTS || existing.leased_at(budget.now_ms()) {
        return None;
    }
    let mut dead = existing.clone();
    dead.identity = identity.clone();
    dead.consumer = consumer.to_string();
    dead.position = position.clone();
    dead.lease_until_ms = 0;
    dead.dead_lettered_at_ms = Some(budget.now_ms());
    Some(dead)
}

/// The next lease over one row: a strictly greater epoch always, and one more
/// attempt only when `is_head` -- a successor's attempt is left exactly as it
/// was (X10-R1).
fn next_lease(
    current: Option<OutboxDelivery>,
    identity: &MutationScopeIdentity,
    consumer: &str,
    position: &OutboxPosition,
    budget: &OutboxClaimBudget,
    is_head: bool,
) -> OutboxDelivery {
    let (epoch, attempt) = current
        .map(|existing| (existing.lease_epoch, existing.attempt))
        .unwrap_or((0, 0));
    let attempt = head_only_attempt(attempt, is_head);
    OutboxDelivery {
        schema_version: MUTATION_BATCH_VERSION,
        identity: identity.clone(),
        consumer: consumer.to_string(),
        position: position.clone(),
        lease_epoch: epoch.saturating_add(1),
        lease_until_ms: budget.now_ms().saturating_add(budget.lease_ms()),
        attempt,
        delivered_at_ms: None,
        dead_lettered_at_ms: None,
    }
}

/// A successor's attempt is left exactly as it was; only the head's
/// increments (X10-R1).
fn head_only_attempt(attempt: u32, is_head: bool) -> u32 {
    if is_head {
        attempt.saturating_add(1)
    } else {
        attempt
    }
}
