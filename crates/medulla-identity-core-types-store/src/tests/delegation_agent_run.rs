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
        operations: ["graph:read".to_string()].into_iter().collect(),
        ..DelegationRecord::default()
    }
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
        refused(&|bad| bad.tool = "graph:read".to_string()),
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
