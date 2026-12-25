//! A claim reads only the rows it reaches, and several acknowledgements share one transaction
//! (MEDULLA-DURABLE-KERNEL-R004.3, R004.4).

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

const CONSUMER: &str = "projection";

fn stream(
    path: &std::path::Path,
    incarnation: &'static str,
    rows: u64,
) -> (Fixture, OwnedStoreHandle<LedgerOnlyOwner>) {
    let (fixture, owner) = ledger_fixture(path, native_identity("tenant-a", incarnation));
    emit(&fixture, &owner, rows);
    fixture
        .mutations
        .outbox_subscribe(&owner, CONSUMER, TOPIC)
        .unwrap();
    (fixture, owner)
}

/// Lease what one round allows: a quarter of the budget, so two rows.
fn claim_two(
    fixture: &Fixture,
    owner: &OwnedStoreHandle<LedgerOnlyOwner>,
    now_ms: u64,
) -> Result<Vec<MutationOutboxLease>, String> {
    let mut sweep = budget(8, now_ms);
    let outcome = fixture
        .mutations
        .outbox_claim(owner, CONSUMER, &mut sweep)?;
    Ok(outcome.claims)
}

fn at(leases: &[MutationOutboxLease], now_ms: u64) -> Vec<(&MutationOutboxLease, u64)> {
    leases.iter().map(|lease| (lease, now_ms)).collect()
}

fn delivered_through(
    fixture: &Fixture,
    owner: &OwnedStoreHandle<LedgerOnlyOwner>,
) -> Option<String> {
    let read = fixture.kernel.read_scope(owner).unwrap();
    outbox_cursor(&read, CONSUMER)
        .unwrap()
        .map(|cursor: MutationProjectionCursor| cursor.batch_id)
}

/// A damaged record behind the leased rows neither costs nor stops a claim. The claim that
/// reaches it is refused and leases nothing.
#[test]
fn a_claim_checks_the_rows_it_reaches_and_none_behind_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.redb");
    let (fixture, owner) = stream(&path, "incarnation:outbox:reach", 6);
    let scope = medulla_storage::ledger_scope_key(owner.identity());
    let write =
        medulla_transaction::AdmittedMutation::open_for_test(fixture.mutations_authority(), &owner)
            .unwrap();
    write
        .scoped_table_for_test(medulla_transaction::test_access::OUTBOX)
        .unwrap()
        .insert((scope.as_str(), "batch-5", 0), [0xc1_u8].as_slice())
        .unwrap();
    write.commit_for_test().unwrap();

    for expected in [["batch-0", "batch-1"], ["batch-2", "batch-3"]] {
        let leases = claim_two(&fixture, &owner, 10).unwrap();
        assert_eq!(batch_ids(&leases), expected);
        fixture
            .mutations
            .outbox_ack_all(&owner, &at(&leases, 20))
            .unwrap();
    }
    let error = claim_two(&fixture, &owner, 30).unwrap_err();
    assert!(error.contains("CORRUPT_OUTBOX_INDEX"), "{error}");
    let again = claim_two(&fixture, &owner, 40).unwrap_err();
    assert_eq!(again, error, "the refused claim left no lease behind");
    assert_eq!(
        delivered_through(&fixture, &owner).as_deref(),
        Some("batch-3")
    );
}

#[test]
fn several_acknowledgements_share_one_transaction_and_land_together_or_not_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.redb");
    let (fixture, owner) = stream(&path, "incarnation:outbox:together", 4);
    let mut sweep = budget(8, 10);
    let leases = drain_claims(&fixture, &owner, CONSUMER, &mut sweep);
    assert_eq!(leases.len(), 4);

    let mut stale = leases.clone();
    stale[2].lease_epoch += 1;
    let error = fixture
        .mutations
        .outbox_ack_all(&owner, &at(&stale, 20))
        .unwrap_err();
    assert!(error.contains("STALE_OUTBOX_LEASE"), "{error}");
    assert_eq!(delivered_through(&fixture, &owner), None);

    let behind_a_gap = fixture
        .mutations
        .outbox_ack_all(&owner, &at(&leases[1..], 20))
        .unwrap_err();
    assert!(behind_a_gap.contains("OUTBOX_ORDER_GAP"), "{behind_a_gap}");

    let writes = write_transactions(&fixture, || {
        fixture
            .mutations
            .outbox_ack_all(&owner, &at(&leases, 20))
            .unwrap();
    });
    assert_eq!(writes, 1);
    assert_eq!(
        delivered_through(&fixture, &owner).as_deref(),
        Some("batch-3")
    );
    assert!(claim_two(&fixture, &owner, 9_000).unwrap().is_empty());
}

// spec: MEDULLA-DURABLE-KERNEL-R004.8
/// A claim that finds nothing proves until when. Only a write to the same scope, and every such
/// write, moves the count the worker watches.
#[test]
fn an_idle_claim_names_its_end_and_a_write_to_the_scope_is_counted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.redb");
    let (fixture, owner) = stream(&path, "incarnation:outbox:quiet", 3);
    let writes = || fixture.mutations.scope_commits(&owner);
    let claim = |now_ms: u64| {
        let before = writes();
        let mut sweep = budget(8, now_ms);
        let claimed = fixture.mutations.outbox_claim(&owner, CONSUMER, &mut sweep);
        (claimed.unwrap(), writes() - before)
    };

    let leases = drain_claims(&fixture, &owner, CONSUMER, &mut budget(8, 10));
    assert_eq!(leases.len(), 3);
    let first_end = leases.iter().map(|lease| lease.lease_until_ms).min();
    let (held, written) = claim(20);
    assert_eq!((held.idle_until_ms, written), (first_end, 0));

    fixture
        .mutations
        .outbox_ack_all(&owner, &at(&leases, 30))
        .unwrap();
    // The resolved rows are pruned by a claim that has them to do, so it proves nothing yet.
    let idle = (0..8)
        .map(|_| claim(40))
        .find(|(outcome, _)| outcome.idle_until_ms.is_some());
    let (idle, written) = idle.expect("a stream without rows becomes quiet");
    assert_eq!((idle.idle_until_ms, written), (Some(u64::MAX), 0));

    let other = bind_scope(
        &fixture,
        "tenant-a",
        native_identity("tenant-a", "incarnation:outbox:other"),
    );
    fixture.mutations.bootstrap_ledger(&other).unwrap();
    let quiet = writes();
    fixture
        .mutations
        .outbox_subscribe(&other, CONSUMER, TOPIC)
        .unwrap();
    assert_eq!(writes(), quiet, "a write to another scope is not counted");
    fixture
        .mutations
        .outbox_rewind(&owner, CONSUMER, OutboxRewindTarget::Start, 45)
        .map(drop)
        .unwrap();
    assert!(writes() > quiet, "a rewind is a write to the scope");
    let (rewound, _) = claim(50);
    assert_eq!(rewound.idle_until_ms, None);
}

/// A worker that asks only when the count moved or the instant the last claim named has come. It
/// has no look by the clock, so a row that nothing announced would stay.
struct Waiting {
    writes: u64,
    until_ms: u64,
}

impl Waiting {
    /// Claim as long as there is a reason to; answer the rows.
    fn wake(
        &mut self,
        fixture: &Fixture,
        owner: &OwnedStoreHandle<LedgerOnlyOwner>,
        now_ms: u64,
    ) -> Vec<MutationOutboxLease> {
        let mut leases = Vec::new();
        loop {
            let writes = fixture.mutations.scope_commits(owner);
            if writes == self.writes && now_ms < self.until_ms {
                return leases;
            }
            let mut sweep = budget(64, now_ms);
            let outcome = fixture
                .mutations
                .outbox_claim(owner, CONSUMER, &mut sweep)
                .unwrap();
            leases.extend(outcome.claims);
            if let Some(until_ms) = outcome.idle_until_ms {
                (self.writes, self.until_ms) = (writes, until_ms);
            }
        }
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R004.8
/// No row waits for the look by the clock: a batch, a maintenance batch, a released lease, the end
/// of a lease, a rewind and a store that was opened again each give the worker its reason.
#[test]
fn every_way_a_row_becomes_claimable_wakes_a_quiet_worker() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.redb");
    let (fixture, owner) = stream(&path, "incarnation:outbox:wakes", 0);
    let mut worker = Waiting {
        writes: fixture.mutations.scope_commits(&owner),
        until_ms: 0,
    };
    let ids = |leases: &[MutationOutboxLease]| batch_ids(leases).join(" ");
    assert_eq!(ids(&worker.wake(&fixture, &owner, 10)), "");
    assert_eq!(worker.until_ms, u64::MAX, "the stream is quiet for good");

    apply_batch(
        &fixture,
        &owner,
        &event_batch(owner.identity(), "batch", 0, 1),
    );
    let held = worker.wake(&fixture, &owner, 20);
    assert_eq!(ids(&held), "batch");
    fixture.mutations.outbox_release(&owner, &held[0]).unwrap();
    let held = worker.wake(&fixture, &owner, 30);
    assert_eq!(ids(&held), "batch", "a released lease");
    let end = held[0].lease_until_ms;
    assert_eq!(ids(&worker.wake(&fixture, &owner, end - 1)), "");
    let held = worker.wake(&fixture, &owner, end);
    assert_eq!(ids(&held), "batch", "the end of a lease");
    let now = end + 10;
    fixture
        .mutations
        .outbox_ack_all(&owner, &at(&held, now))
        .unwrap();
    assert_eq!(ids(&worker.wake(&fixture, &owner, now)), "");

    let mut upkeep = event_batch(owner.identity(), "upkeep", 1, 1);
    upkeep.envelope = maintenance_batch(owner.identity().clone(), "upkeep").envelope;
    apply_batch(&fixture, &owner, &upkeep);
    let held = worker.wake(&fixture, &owner, now + 1);
    assert_eq!(ids(&held), "upkeep");
    fixture
        .mutations
        .outbox_ack_all(&owner, &at(&held, now + 2))
        .unwrap();
    assert_eq!(ids(&worker.wake(&fixture, &owner, now + 3)), "");

    fixture
        .mutations
        .outbox_rewind(&owner, CONSUMER, OutboxRewindTarget::Start, now + 4)
        .map(drop)
        .unwrap();
    let held = worker.wake(&fixture, &owner, now + 5);
    assert_eq!(ids(&held), "batch upkeep");

    // The next opening of the file has another count, and the leases of the last one end.
    let end = held[1].lease_until_ms;
    let identity = owner.identity().clone();
    drop((fixture, owner));
    let (fixture, owner) = crate::fault_restart::reopen(&path, identity);
    assert_ne!(fixture.mutations.scope_commits(&owner), worker.writes);
    assert_eq!(ids(&worker.wake(&fixture, &owner, end)), "batch upkeep");
}

// spec: MEDULLA-DURABLE-KERNEL-R004.7
/// Several leases are released in one transaction, and a stale one among them keeps all. The next
/// claim returns the same rows in their order, and only its first row counts another attempt.
#[test]
fn several_leases_are_given_back_together_or_not_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.redb");
    let (fixture, owner) = stream(&path, "incarnation:outbox:released", 4);
    let leases = drain_claims(&fixture, &owner, CONSUMER, &mut budget(8, 10));
    assert_eq!(leases.len(), 4);

    let mut stale = leases.clone();
    stale[2].lease_epoch += 1;
    let refused = fixture.mutations.outbox_release_all(&owner, &stale);
    assert!(refused.is_err());
    assert!(claim_two(&fixture, &owner, 11).unwrap().is_empty());

    let writes = write_transactions(&fixture, || {
        fixture
            .mutations
            .outbox_release_all(&owner, &leases)
            .unwrap();
    });
    assert_eq!(writes, 1);
    let again = drain_claims(&fixture, &owner, CONSUMER, &mut budget(8, 11));
    assert_eq!(batch_ids(&again), batch_ids(&leases));
    let attempts: Vec<u32> = again.iter().map(|lease| lease.attempt).collect();
    assert_eq!(attempts, [2, 0, 0, 0]);
}

/// Two workers share a stream and one dies with its leases. Every row is delivered once, each
/// worker sees its rows in commit order, and the dead worker's lease acknowledges nothing.
#[test]
fn two_workers_and_a_killed_one_deliver_every_row_once_and_in_order() {
    const ROWS: usize = 24;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.redb");
    let identity = native_identity("tenant-a", "incarnation:outbox:killed");
    let killed = {
        let (fixture, owner) = stream(&path, "incarnation:outbox:killed", ROWS as u64);
        let killed = claim_two(&fixture, &owner, 10).unwrap();
        let other = claim_two(&fixture, &owner, 20).unwrap();
        assert_eq!(batch_ids(&killed), ["batch-0", "batch-1"]);
        assert_eq!(batch_ids(&other), ["batch-2", "batch-3"]);
        let early = fixture
            .mutations
            .outbox_ack_all(&owner, &at(&other, 30))
            .unwrap_err();
        assert!(early.contains("OUTBOX_ORDER_GAP"), "{early}");
        killed
    };

    let fixture = Fixture::open::<LedgerOnlyOwner>(&path, "physical:test:ledger-only", None);
    let owner = bind_scope(&fixture, "tenant-a", identity);
    // The leases of both have run out by now.
    let now_ms = 6_000;
    let done = AtomicUsize::new(0);
    let work = || {
        let mut mine = Vec::new();
        while done.load(Ordering::Acquire) < ROWS {
            let leases = claim_two(&fixture, &owner, now_ms).unwrap();
            if leases.is_empty() {
                std::thread::yield_now();
                continue;
            }
            loop {
                match fixture
                    .mutations
                    .outbox_ack_all(&owner, &at(&leases, now_ms))
                {
                    Ok(()) => break,
                    // The other worker still holds an earlier row.
                    Err(error) => assert!(error.contains("OUTBOX_ORDER_GAP"), "{error}"),
                }
                std::thread::yield_now();
            }
            done.fetch_add(leases.len(), Ordering::AcqRel);
            mine.extend(
                leases
                    .iter()
                    .map(|lease| lease.record.commit_sequence.unwrap()),
            );
        }
        mine
    };
    let (first, second) = std::thread::scope(|scope| {
        let (a, b) = (scope.spawn(work), scope.spawn(work));
        (a.join().unwrap(), b.join().unwrap())
    });
    assert!(first.is_sorted() && second.is_sorted());
    let mut all = [first, second].concat();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), ROWS);
    assert_eq!(done.load(Ordering::Acquire), ROWS);
    assert_eq!(
        delivered_through(&fixture, &owner),
        Some(format!("batch-{}", ROWS - 1))
    );

    let late = fixture
        .mutations
        .outbox_ack_all(&owner, &at(&killed, 30))
        .unwrap_err();
    assert!(late.contains("STALE_OUTBOX_LEASE"), "{late}");
}

/// A sweep over one tenant's stream takes its whole limit in one claim; a sweep that several
/// tenants share gives one claim a quarter (MEDULLA-DURABLE-KERNEL-R004.6).
#[test]
fn a_sweep_of_one_tenant_takes_its_whole_limit_in_one_claim() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.redb");
    let (fixture, owner) = stream(&path, "incarnation:outbox:one-tenant", 12);
    let mut alone = OutboxClaimBudget::one_tenant(8, 60_000, 10).unwrap();
    let mut claim = |sweep: &mut OutboxClaimBudget| {
        let outcome = fixture.mutations.outbox_claim(&owner, CONSUMER, sweep);
        outcome.unwrap().claims.len()
    };
    assert_eq!(claim(&mut alone), 8);
    assert_eq!(alone.remaining(), 0);
    assert_eq!(claim(&mut budget(8, 10)), 2);
}
