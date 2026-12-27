//! The agent-run delegation kind (MEDULLA-IDENTITY-R742): a record for one run on behalf of a
//! principal, scoped to a set of operations, expiring and revocable on the engine clock.

use super::*;

const TENANT: &str = "tenant-a";
const DELEGATION: &str = "delegation:run-1";

fn agent_run(principal: &str) -> DelegationRecord {
    DelegationRecord {
        tenant: TENANT.to_string(),
        principal: principal.to_string(),
        expires_at: NOW + 60_000,
        kind: DelegationKind::AgentRun,
        run_id: Some("run-1".to_string()),
        agent: None,
        operations: ["kg:read".to_string()].into_iter().collect(),
        ..DelegationRecord::default()
    }
}

/// A person who holds what [`agent_run`] lends.
fn reader(store: &mut IdentityStore, name: &str) -> String {
    use super::access::{bind, role};
    let person = create(store, name, UserKind::Human).unwrap();
    let role_id = format!("reader-{name}");
    for op in [
        role(&role_id, &["kg:read"]),
        bind(&person, &role_id, BindingChange::Add),
    ] {
        apply_kept(store, &op, &admin(), NOW).unwrap();
    }
    person
}

/// The row of `id`: these tests keep every delegation lent.
fn row(store: &IdentityStore, id: &str) -> Option<DelegationRecord> {
    store.delegations.get(id).cloned()
}

fn record(id: &str, record: DelegationRecord) -> IdentityOp {
    IdentityOp::Delegation(DelegationOp::Record {
        request: DelegationRecordWrite {
            work_item_id: id.to_string(),
            record,
        },
    })
}

// spec: MEDULLA-IDENTITY-R742
#[test]
fn an_agent_run_record_needs_its_run_a_bounded_operation_set_and_a_future_expiry() {
    let mut store = store_in(AuthMode::Local);
    let alice = create(&mut store, "alice", UserKind::Human).unwrap();
    let mut refused = |mutate: &dyn Fn(&mut DelegationRecord)| {
        let mut bad = agent_run(&alice);
        mutate(&mut bad);
        store.apply(&record(DELEGATION, bad), &admin(), &ctx_at(NOW))
    };
    assert_eq!(
        refused(&|bad| bad.run_id = None),
        Err(IdentityRefusal::InvalidRequest)
    );
    assert_eq!(
        refused(&|bad| bad.operations.clear()),
        Err(IdentityRefusal::InvalidRequest)
    );
    assert_eq!(
        refused(&|bad| bad.tool = "kg:read".to_string()),
        Err(IdentityRefusal::InvalidRequest),
        "an agent run names operations, never a tool scope"
    );
    assert_eq!(
        refused(&|bad| bad.expires_at = NOW),
        Err(IdentityRefusal::InvalidRequest),
        "a delegation already expired at the engine clock is not recorded"
    );
    assert_eq!(
        refused(&|bad| bad.principal = "usr:nobody".to_string()),
        Err(IdentityRefusal::InvalidRequest)
    );
    apply_kept(
        &mut store,
        &record(DELEGATION, agent_run(&alice)),
        &admin(),
        NOW,
    )
    .unwrap();
}

// spec: MEDULLA-IDENTITY-R742
#[test]
fn an_agent_run_delegation_expires_and_is_revoked_on_the_engine_clock_and_is_tenant_keyed() {
    let mut store = store_in(AuthMode::Local);
    let alice = create(&mut store, "alice", UserKind::Human).unwrap();
    apply_kept(
        &mut store,
        &record(DELEGATION, agent_run(&alice)),
        &admin(),
        NOW,
    )
    .unwrap();
    let standing = |store: &IdentityStore, tenant: &str, now: u64| {
        store
            .delegation_state(row(store, DELEGATION), tenant, now, &TestRegistry)
            .map(|state| (state.record.kind, state.standing))
    };
    assert_eq!(
        standing(&store, TENANT, NOW),
        Some((DelegationKind::AgentRun, DelegationStanding::Active))
    );
    assert_eq!(
        standing(&store, TENANT, NOW + 60_000),
        Some((DelegationKind::AgentRun, DelegationStanding::Expired)),
        "the delegation expires at its horizon"
    );
    assert_eq!(
        standing(&store, "tenant-b", NOW),
        None,
        "a foreign tenant resolves the record as absent"
    );
    let revoke = IdentityOp::Delegation(DelegationOp::Revoke {
        request: ObjectRef {
            id: DELEGATION.to_string(),
        },
    });
    apply_kept(&mut store, &revoke, &admin(), NOW + 1).unwrap();
    assert_eq!(
        standing(&store, TENANT, NOW + 1),
        Some((DelegationKind::AgentRun, DelegationStanding::Revoked))
    );
}

// spec: MEDULLA-IDENTITY-R744
#[test]
fn a_usable_agent_run_delegation_names_the_actor_and_every_other_state_names_none() {
    use super::access::{bind, role};
    let mut store = store_in(AuthMode::Local);
    apply_kept(&mut store, &role("reader", &["kg:read"]), &admin(), NOW).unwrap();
    let alice = create(&mut store, "alice", UserKind::Human).unwrap();
    let bob = create(&mut store, "bob", UserKind::Service).unwrap();
    apply_kept(
        &mut store,
        &bind(&alice, "reader", BindingChange::Add),
        &admin(),
        NOW,
    )
    .unwrap();
    let mut held = agent_run(&alice);
    held.operations = ["kg:read".to_string()].into_iter().collect();
    apply_kept(&mut store, &record(DELEGATION, held), &admin(), NOW).unwrap();
    // Bob holds no role, so a delegation over `kg:read` for him is not usable.
    let mut unheld = agent_run(&bob);
    unheld.operations = ["kg:read".to_string()].into_iter().collect();
    apply_kept(
        &mut store,
        &record("delegation:unheld", unheld),
        &admin(),
        NOW,
    )
    .unwrap();
    // A tool-task record is another delegation family and never names an actor here.
    let tool_task = DelegationRecord {
        tenant: TENANT.to_string(),
        principal: alice.clone(),
        tool: "kg:read".to_string(),
        expires_at: NOW + 60_000,
        ..DelegationRecord::default()
    };
    apply_kept(&mut store, &record("work:task", tool_task), &admin(), NOW).unwrap();

    let actor = |id: &str, tenant: &str, now: u64| {
        store.delegated_actor(row(&store, id), tenant, now, &TestRegistry)
    };
    let found = actor(DELEGATION, TENANT, NOW).expect("an active, held delegation names its actor");
    assert_eq!(found.principal, alice);
    assert_eq!(found.operations, ["kg:read"]);
    // A human is created holding the `user` role (users.rs), beside the bound `reader`.
    assert_eq!(found.roles, ["reader", "user"]);

    // Every way a delegation is unusable answers the same absence.
    assert_eq!(actor("delegation:unheld", TENANT, NOW), None);
    assert_eq!(actor("work:task", TENANT, NOW), None);
    assert_eq!(actor("delegation:unknown", TENANT, NOW), None);
    assert_eq!(
        actor(DELEGATION, "tenant-b", NOW),
        None,
        "another tenant's record is absent"
    );
    assert_eq!(
        actor(DELEGATION, TENANT, NOW + 60_000),
        None,
        "expired on the engine clock"
    );
    let revoke = IdentityOp::Delegation(DelegationOp::Revoke {
        request: ObjectRef {
            id: DELEGATION.to_string(),
        },
    });
    apply_kept(&mut store, &revoke, &admin(), NOW + 1).unwrap();
    assert_eq!(
        store.delegated_actor(row(&store, DELEGATION), TENANT, NOW + 1, &TestRegistry),
        None
    );
}

fn caller(principal: &str, tenant: Option<&str>) -> IdentityStamp {
    let mut stamp = IdentityStamp::for_actor(actor(principal, &["identity:self"]));
    stamp.session_tenant = tenant.map(str::to_string);
    stamp
}

// spec: MEDULLA-IDENTITY-R742.1
#[test]
fn a_person_records_an_agent_run_delegation_of_their_own_rights_and_nothing_wider() {
    let mut store = store_in(AuthMode::Local);
    let alice = create(&mut store, "alice", UserKind::Human).unwrap();
    let bob = create(&mut store, "bob", UserKind::Human).unwrap();
    let own = |mutate: &dyn Fn(&mut DelegationRecord)| {
        let mut shaped = agent_run(&alice);
        shaped.operations = ["kg:read".to_string()].into_iter().collect();
        mutate(&mut shaped);
        shaped
    };
    let attempt = |store: &mut IdentityStore,
                   id: &str,
                   delegation: DelegationRecord,
                   stamp: &IdentityStamp| {
        store.apply(&record(id, delegation), stamp, &ctx_at(NOW))
    };
    let alice_in_tenant = caller(&alice, Some(TENANT));

    assert_eq!(
        attempt(
            &mut store,
            "d:other",
            own(&|d| d.principal = bob.clone()),
            &alice_in_tenant
        ),
        Err(IdentityRefusal::DelegationNotSelf),
        "a person delegates only their own rights"
    );
    let mut through_a_delegation = alice_in_tenant.clone();
    through_a_delegation.actor.delegated = true;
    assert_eq!(
        attempt(&mut store, "d:chain", own(&|_| {}), &through_a_delegation),
        Err(IdentityRefusal::DelegationNotSelf),
        "a delegated actor cannot delegate again"
    );
    assert_eq!(
        attempt(
            &mut store,
            "d:tool",
            own(&|d| {
                d.kind = DelegationKind::ToolTask;
                d.run_id = None;
                d.operations.clear();
                d.tool = "kg:read".to_string();
            }),
            &alice_in_tenant
        ),
        Err(IdentityRefusal::DelegationNotSelf),
        "only an agent run is self-recorded"
    );
    assert_eq!(
        attempt(
            &mut store,
            "d:tenant",
            own(&|_| {}),
            &caller(&alice, Some("tenant-b"))
        ),
        Err(IdentityRefusal::DelegationTenantMismatch)
    );
    assert_eq!(
        attempt(
            &mut store,
            "d:notenant",
            own(&|_| {}),
            &caller(&alice, None)
        ),
        Err(IdentityRefusal::DelegationTenantMismatch)
    );
    assert_eq!(
        attempt(
            &mut store,
            "d:long",
            own(&|d| d.expires_at = NOW + MAX_SELF_DELEGATION_LIFETIME_MS + 1),
            &alice_in_tenant
        ),
        Err(IdentityRefusal::DelegationTooLong)
    );
    assert_eq!(
        attempt(
            &mut store,
            "d:wide",
            own(&|d| {
                d.operations.insert("kg:admin".to_string());
            }),
            &alice_in_tenant
        ),
        Err(IdentityRefusal::DelegationExceedsGrants),
        "an operation the caller does not hold is refused"
    );
    assert_eq!(
        attempt(
            &mut store,
            "d:invalid",
            own(&|d| d.run_id = None),
            &alice_in_tenant
        ),
        Err(IdentityRefusal::InvalidRequest),
        "the record shape rules still apply"
    );
    let no_scope = IdentityStamp::for_actor(actor(&alice, &[]));
    assert_eq!(
        store.authorize(&record("d:x", own(&|_| {})), &no_scope, &TestRegistry, None),
        Err(IdentityRefusal::NotAuthorized),
        "a caller without identity:self or identity:admin is refused"
    );
    assert!(store
        .delegation_state(row(&store, "d:long"), TENANT, NOW, &TestRegistry)
        .is_none());

    // The bounded record at the limit is accepted, and an administrator is unchanged.
    attempt(
        &mut store,
        "d:ok",
        own(&|d| d.expires_at = NOW + MAX_SELF_DELEGATION_LIFETIME_MS),
        &alice_in_tenant,
    )
    .unwrap();
    assert_eq!(
        store
            .delegated_actor(row(&store, "d:ok"), TENANT, NOW, &TestRegistry)
            .map(|actor| actor.principal),
        Some(alice.clone())
    );
    attempt(
        &mut store,
        "d:admin",
        own(&|d| d.principal = bob.clone()),
        &admin(),
    )
    .unwrap();
}

/// The op a run sends to move the end of `id`, with what the request boundary read for it.
fn move_end(
    store: &mut IdentityStore,
    (principal, id, acting_under): (&str, &str, &str),
    (approvals_end_ms, remaining_work_ms): (Option<u64>, u64),
    now: u64,
) -> Result<(u64, bool), IdentityRefusal> {
    let work_item_id = "item-1".to_string();
    let request = DelegationExtend {
        tenant: TENANT.to_string(),
        delegation_id: id.to_string(),
        work_item_id: work_item_id.clone(),
        approval_ids: approvals_end_ms
            .map(|_| "question-1".to_string())
            .into_iter()
            .collect(),
        remaining_work_ms,
    };
    let mut stamp = IdentityStamp::for_actor(actor(principal, &[]));
    stamp.actor.delegated = true;
    stamp.extension = Some(DelegationExtensionFacts {
        acting_under: acting_under.to_string(),
        run_item: DelegationRunItem {
            graph: "work".to_string(),
            work_item_id,
        },
        approvals_end_ms,
        longest_ms: 1_000_000,
    });
    let op = IdentityOp::Delegation(DelegationOp::Extend { request });
    match store.apply(&op, &stamp, &ctx_at(now))? {
        IdentityReply::DelegationExtended {
            expires_at_ms,
            bounded,
            ..
        } => Ok((expires_at_ms, bounded)),
        other => panic!("{other:?}"),
    }
}

// spec: MEDULLA-IDENTITY-R742.5
#[test]
fn a_run_that_waits_for_a_person_moves_the_end_of_its_own_delegation_up_to_the_bound() {
    let mut store = store_in(AuthMode::Local);
    let alice = reader(&mut store, "alice");
    let ends = NOW + 60_000;
    store
        .apply(
            &record(DELEGATION, agent_run(&alice)),
            &admin(),
            &ctx_at(NOW),
        )
        .unwrap();
    let kept = row(&store, DELEGATION).unwrap();
    assert_eq!(
        (kept.recorded_at, kept.first_expires_at),
        (Some(NOW), Some(ends))
    );
    let own = (alice.as_str(), DELEGATION, DELEGATION);

    // Without an open approval the end does not move away.
    assert_eq!(
        move_end(&mut store, own, (None, 60_000), NOW + 10),
        Ok((ends, false))
    );
    let asked = Some(NOW + 500_000);
    assert_eq!(
        move_end(&mut store, own, (asked, 60_000), NOW + 10),
        Ok((NOW + 560_000, false))
    );
    // Asked again and again, the bound still counts from the first recording.
    for step in 1..5 {
        let at = NOW + step * 200_000;
        let moved = move_end(&mut store, own, (Some(at + 900_000), 60_000), at);
        assert_eq!(moved, Ok((NOW + 1_000_000, true)), "step {step}");
    }
    let moved = row(&store, DELEGATION).unwrap();
    assert_eq!(moved.first_expires_at, Some(ends));
    let unmoved = |record: DelegationRecord| {
        (
            record.principal,
            record.run_id,
            record.agent,
            record.operations,
            record.tenant,
        )
    };
    assert_eq!(unmoved(moved), unmoved(kept));

    // It shortens at any time, and what has ended does not come back.
    let at = NOW + 900_000;
    assert_eq!(
        move_end(&mut store, own, (None, 1_000), at),
        Ok((at + 1_000, false))
    );
    assert_eq!(
        move_end(&mut store, own, (asked, 1_000), at + 1_000),
        Err(IdentityRefusal::DelegationInvalid)
    );
    let trail = store
        .audit_trail()
        .entries()
        .filter(|entry| entry.event == IdentityEvent::DelegationExtended && entry.actor == alice);
    let last = trail.last().unwrap();
    assert_eq!(last.target.as_deref(), Some(DELEGATION));
    assert!(last
        .detail
        .starts_with(&format!("from={} to={}", NOW + 1_000_000, at + 1_000)));
}

// spec: MEDULLA-IDENTITY-R742.5
#[test]
fn nobody_else_moves_the_end_of_a_delegation_and_nothing_longer_is_asked() {
    let mut store = store_in(AuthMode::Local);
    let alice = reader(&mut store, "alice");
    let bob = reader(&mut store, "bob");
    for id in [DELEGATION, "delegation:run-2"] {
        store
            .apply(&record(id, agent_run(&alice)), &admin(), &ctx_at(NOW))
            .unwrap();
    }
    let asked = (Some(NOW + 500_000), 60_000);
    let before = store.clone();
    for (who, id, acting_under) in [
        (alice.as_str(), "delegation:run-2", DELEGATION),
        (bob.as_str(), DELEGATION, DELEGATION),
        (alice.as_str(), "delegation:none", "delegation:none"),
    ] {
        let refused = move_end(&mut store, (who, id, acting_under), asked, NOW);
        assert_eq!(
            refused,
            Err(IdentityRefusal::DelegationInvalid),
            "{who} {id}"
        );
    }
    let longer = (Some(NOW + 500_000), 60_001);
    assert_eq!(
        move_end(&mut store, (&alice, DELEGATION, DELEGATION), longer, NOW),
        Err(IdentityRefusal::InvalidRequest)
    );
    assert_eq!(store, before, "a refusal changes nothing");
    // The fields the engine writes are not the client's to state.
    for state in [
        |record: &mut DelegationRecord| record.recorded_at = Some(NOW + 1),
        |record: &mut DelegationRecord| record.first_expires_at = Some(NOW + 1),
    ] {
        let mut stated = agent_run(&alice);
        state(&mut stated);
        assert_eq!(
            store.apply(&record("delegation:run-3", stated), &admin(), &ctx_at(NOW)),
            Err(IdentityRefusal::InvalidRequest)
        );
    }
}

// spec: MEDULLA-IDENTITY-R742.5
#[test]
fn every_run_of_a_person_ends_when_the_person_signs_out_everywhere_or_is_disabled() {
    let status = |principal: &str, status| {
        IdentityOp::User(UserOp::SetStatus {
            request: UserStatusChange {
                principal_id: principal.to_string(),
                status,
            },
        })
    };
    let mut store = store_in(AuthMode::Local);
    let alice = reader(&mut store, "alice");
    let bob = reader(&mut store, "bob");
    for (id, who) in [("d:alice", &alice), ("d:bob", &bob)] {
        store
            .apply(&record(id, agent_run(who)), &admin(), &ctx_at(NOW))
            .unwrap();
    }
    let acts = |store: &IdentityStore, id: &str| {
        let actor = store.delegated_actor(row(store, id), TENANT, NOW + 10, &TestRegistry);
        actor.is_some()
    };
    assert!(acts(&store, "d:alice") && acts(&store, "d:bob"));
    let everywhere = IdentityOp::Session(SessionOp::RevokeAll {
        request: ObjectRef { id: alice.clone() },
    });
    store
        .apply(&everywhere, &admin(), &ctx_at(NOW + 1))
        .unwrap();
    assert!(!acts(&store, "d:alice") && acts(&store, "d:bob"));
    let asked = (Some(NOW + 500_000), 1);
    assert_eq!(
        move_end(&mut store, (&alice, "d:alice", "d:alice"), asked, NOW + 2),
        Err(IdentityRefusal::DelegationInvalid)
    );
    // A run started after it goes on.
    store
        .apply(
            &record("d:later", agent_run(&alice)),
            &admin(),
            &ctx_at(NOW + 3),
        )
        .unwrap();
    assert!(acts(&store, "d:later"));
    for (to, at) in [
        (UserStatus::Disabled, NOW + 4),
        (UserStatus::Active, NOW + 5),
    ] {
        store
            .apply(&status(&alice, to), &admin(), &ctx_at(at))
            .unwrap();
        assert!(!acts(&store, "d:later"), "{to:?}");
    }
}
