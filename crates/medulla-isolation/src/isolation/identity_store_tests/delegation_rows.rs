//! Delegations stand one row each, apart from the image (MEDULLA-IDENTITY-R742.4).

use medulla_identity_core_types_store::store::delegation::{
    DelegationChange, DELEGATION_KEPT_WHOLE_MS, ENDED_PER_WRITE,
};

use super::delegation_bound::{delegate, operations, with_a_person, Wide, ALICE, TENANT};
use super::*;
use crate::rbac_persist::test_support::{image_bytes, keep_delegations, open_test_store};
use crate::rbac_persist::{MemoryRbacStore, RbacPolicyStore};

fn run_of_alice(expires_at: u64) -> DelegationRecord {
    DelegationRecord {
        tenant: TENANT.to_string(),
        principal: ALICE.to_string(),
        expires_at,
        kind: DelegationKind::AgentRun,
        run_id: Some("run-1".to_string()),
        operations: operations(8),
        ..DelegationRecord::default()
    }
}

fn reopen(dir: &std::path::Path) -> IsolationLayer {
    IsolationLayer::with_policy_store(Arc::new(open_test_store(dir).unwrap())).unwrap()
}

fn as_administrator(
    layer: &mut IsolationLayer,
    op: DelegationOp,
    now: u64,
) -> Result<IdentityReply, IdentityStoreError> {
    let administrator = stamp(IDENTITY_ADMIN_SCOPE);
    layer.try_apply_identity(&IdentityOp::Delegation(op), &administrator, now, &Wide)
}

fn record(id: &str, expires_at: u64) -> DelegationOp {
    DelegationOp::Record {
        request: DelegationRecordWrite {
            work_item_id: id.to_string(),
            record: run_of_alice(expires_at),
        },
    }
}

fn revoke(id: &str) -> DelegationOp {
    DelegationOp::Revoke {
        request: ObjectRef { id: id.to_string() },
    }
}

fn state(layer: &IsolationLayer, id: &str, now: u64) -> DelegationState {
    let found = layer.delegation_state(id, TENANT, now, &Wide).unwrap();
    found.unwrap_or_else(|| panic!("{id} is kept"))
}

fn live(layer: &IsolationLayer) -> usize {
    layer.policy_store().unwrap().live_delegations().unwrap()
}

// spec: MEDULLA-IDENTITY-R742.4
#[test]
fn an_identity_write_costs_the_same_with_ten_and_with_a_hundred_thousand_delegations() {
    let written: Vec<usize> = [10_usize, 99_990]
        .into_iter()
        .map(|count| {
            let dir = durable_fixture_dir(&format!("delegation-rows-{count}"));
            drop(with_a_person(&dir));
            // As many that ended long ago stand beside those that count.
            let ended = NOW - 2 * DELEGATION_KEPT_WHOLE_MS;
            let kept: Vec<DelegationChange> = (0..count)
                .flat_map(|n| [("d", n, NOW + 60_000), ("ended", n, ended)])
                .map(|(kind, n, end)| DelegationChange {
                    id: format!("{kind}:{n:05}"),
                    record: run_of_alice(end),
                    now_ms: NOW,
                })
                .collect();
            keep_delegations(&open_test_store(&dir).unwrap(), &kept);

            let mut layer = reopen(&dir);
            assert_eq!(live(&layer), count);
            let started = std::time::Instant::now();
            delegate(&mut layer, "d:one-more", operations(8)).unwrap();
            println!(
                "one write beside {count} live and {count} ended: {:?}",
                started.elapsed()
            );
            assert_eq!(
                delegate(&mut layer, "d:00003", operations(8)),
                Err(IdentityStoreError::Refused(IdentityRefusal::Collision))
            );
            as_administrator(&mut layer, revoke("d:00004"), NOW + 1).unwrap();
            drop(layer);

            let layer = reopen(&dir);
            assert_eq!(live(&layer), count + 1);
            let last = format!("d:{:05}", count - 1);
            for id in ["d:00000", last.as_str(), "d:one-more"] {
                let found = state(&layer, id, NOW + 1);
                assert_eq!(found.standing, DelegationStanding::Active, "{id}");
                assert_eq!(found.record.operations, operations(8), "{id}");
                let actor = layer.delegated_actor(id, TENANT, NOW + 1, &Wide).unwrap();
                assert_eq!(actor.principal, ALICE);
            }
            let revoked = state(&layer, "d:00004", NOW + 1);
            assert_eq!(revoked.standing, DelegationStanding::Revoked);
            assert_eq!(
                layer.delegated_actor("d:00004", TENANT, NOW + 1, &Wide),
                None
            );
            drop(layer);
            let bytes = image_bytes(&open_test_store(&dir).unwrap());
            let _ = std::fs::remove_dir_all(&dir);
            bytes
        })
        .collect();
    assert_eq!(written[0], written[1], "the image holds no delegation");
}

/// Two runs that ended and one that still waits for a person, over the time they are kept whole.
fn ended_ones_leave(
    mut layer: IsolationLayer,
    reopened: impl Fn(IsolationLayer) -> IsolationLayer,
) {
    let far = NOW + 90 * DELEGATION_KEPT_WHOLE_MS;
    as_administrator(&mut layer, record("d:short", NOW + 60_000), NOW).unwrap();
    as_administrator(&mut layer, record("d:revoked", far), NOW).unwrap();
    as_administrator(&mut layer, record("d:waits", far), NOW).unwrap();
    as_administrator(&mut layer, revoke("d:revoked"), NOW + 60_000).unwrap();
    let mut layer = reopened(layer);

    // Ended for exactly the time they are kept: both are still whole.
    let at = NOW + 60_000 + DELEGATION_KEPT_WHOLE_MS;
    as_administrator(&mut layer, record("d:at", far), at).unwrap();
    assert_eq!(live(&layer), 4);
    assert_eq!(
        state(&layer, "d:short", at).record.operations,
        operations(8)
    );

    as_administrator(&mut layer, record("d:after", far), at + 1).unwrap();
    let mut layer = reopened(layer);
    assert_eq!(live(&layer), 3, "the two that ended do not count any more");
    for (id, standing) in [
        ("d:short", DelegationStanding::Expired),
        ("d:revoked", DelegationStanding::Revoked),
    ] {
        let ended = state(&layer, id, at + 1);
        assert_eq!(ended.standing, standing);
        assert_eq!(ended.record.principal, ALICE, "it still says for whom");
        assert_eq!(ended.record.run_id.as_deref(), Some("run-1"));
        assert!(ended.record.operations.is_empty());
        assert_eq!(layer.delegated_actor(id, TENANT, at + 1, &Wide), None);
        // Its id stays taken: nothing that still names it comes to life again.
        assert_eq!(
            as_administrator(&mut layer, record(id, far), at + 1),
            Err(IdentityStoreError::Refused(IdentityRefusal::Collision))
        );
    }
    let waits = state(&layer, "d:waits", at + 1);
    assert_eq!(waits.standing, DelegationStanding::Active);
    assert_eq!(waits.record.operations, operations(8));
    assert!(layer
        .delegated_actor("d:waits", TENANT, at + 1, &Wide)
        .is_some());

    // A withdrawal of one that left already neither counts it nor brings it back.
    as_administrator(&mut layer, revoke("d:short"), at + 2).unwrap();
    assert_eq!(live(&layer), 3);
}

// spec: MEDULLA-IDENTITY-R742.4
#[test]
fn an_ended_delegation_leaves_the_live_ones_and_one_that_waits_stays_whole() {
    let dir = durable_fixture_dir("delegation-ended");
    ended_ones_leave(with_a_person(&dir), |layer| {
        drop(layer);
        reopen(&dir)
    });
    let _ = std::fs::remove_dir_all(&dir);

    let dir = durable_fixture_dir("delegation-ended-memory");
    let source = with_a_person(&dir).policy_store().unwrap();
    let source = source.authority_snapshot().unwrap();
    let memory = MemoryRbacStore::new();
    memory
        .compare_and_save(
            memory.authority_snapshot().unwrap().revision(),
            source.policy(),
            source.identities(),
            source.bootstrap(),
        )
        .unwrap();
    let memory = IsolationLayer::with_policy_store(Arc::new(memory)).unwrap();
    ended_ones_leave(memory, |layer| {
        IsolationLayer::with_policy_store(layer.policy_store().unwrap()).unwrap()
    });
    let _ = std::fs::remove_dir_all(&dir);
}

// spec: MEDULLA-IDENTITY-R742.4
#[test]
fn one_write_takes_out_a_bounded_number_of_ended_delegations() {
    let dir = durable_fixture_dir("delegation-bounded");
    drop(with_a_person(&dir));
    let kept: Vec<DelegationChange> = (0..ENDED_PER_WRITE + 8)
        .map(|n| DelegationChange {
            id: format!("d:{n:05}"),
            record: run_of_alice(NOW + 60_000),
            now_ms: NOW,
        })
        .collect();
    keep_delegations(&open_test_store(&dir).unwrap(), &kept);
    let mut layer = reopen(&dir);
    let later = NOW + 61_000 + DELEGATION_KEPT_WHOLE_MS;
    for (id, left) in [("d:a", 8 + 1), ("d:b", 2), ("d:c", 3)] {
        as_administrator(&mut layer, record(id, later + 60_000), later).unwrap();
        assert_eq!(live(&layer), left, "{id}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every place that reads the rights of a delegation, asked at the millisecond before its recorded
/// end and at the end: how long the row is kept whole has no part in it.
// spec: MEDULLA-IDENTITY-R742.4
#[test]
fn the_rights_of_a_delegation_end_at_its_recorded_end_wherever_they_are_read() {
    use crate::rbac_persist::kept_rights::{ActingDelegation, DELEGATION_UNUSABLE};

    let dir = durable_fixture_dir("delegation-end");
    let mut layer = with_a_person(&dir);
    let end = NOW + 60_000;
    for id in ["d:expires", "d:revoked"] {
        as_administrator(&mut layer, record(id, end), NOW).unwrap();
    }
    let rights = |layer: &IsolationLayer, id: &str, now: u64| {
        let found = state(layer, id, now).standing == DelegationStanding::Active;
        let actor = layer.delegated_actor(id, TENANT, now, &Wide).is_some();
        let acting = ActingDelegation {
            id: id.to_string(),
            tenant: TENANT.to_string(),
            scopes: &Wide,
        };
        // The clock of a write goes on while it waits, so the last instant is not asked there.
        let commit = layer.admitted_rights(ALICE, Some(acting), now).unwrap();
        (found, actor, commit.still_stand())
    };
    let ended = (false, false, Err(DELEGATION_UNUSABLE.to_string()));
    assert_eq!(rights(&layer, "d:expires", NOW), (true, true, Ok(())));
    let last = rights(&layer, "d:expires", end - 1);
    assert_eq!((last.0, last.1), (true, true));
    assert_eq!(rights(&layer, "d:expires", end), ended);
    assert_eq!(rights(&layer, "d:revoked", NOW + 1), (true, true, Ok(())));
    as_administrator(&mut layer, revoke("d:revoked"), NOW + 1).unwrap();
    assert_eq!(rights(&layer, "d:revoked", NOW + 1), ended);
    // Both are still whole and still count.
    assert_eq!(live(&layer), 2);
    assert_eq!(state(&layer, "d:revoked", end).record.operations.len(), 8);
    let _ = std::fs::remove_dir_all(&dir);
}
