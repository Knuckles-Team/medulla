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
