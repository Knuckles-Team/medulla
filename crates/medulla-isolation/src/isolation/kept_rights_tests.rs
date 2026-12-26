//! MEDULLA-IDENTITY-R760.29: a write commits on the rights its caller still holds.

use std::time::Duration;

use medulla_identity_core_types::acl::{
    AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector, Role,
};

use super::elevation_tests::{agent, elevate, layer, GRAPH};
use super::{access_clock_ms, IsolationLayer};
use crate::rbac_persist::kept_rights::refusal;

const ALICE: &str = "agent:alice";

fn grant(role: &str, effect: GrantEffect) -> Grant {
    Grant {
        role: role.to_string(),
        resource: ResourceSelector::Graph(GRAPH.to_string()),
        action: RbacAction::Write,
        effect,
    }
}

/// A layer whose alice belongs to a team and writes [`GRAPH`] through a parent of her role.
fn held() -> IsolationLayer {
    let mut layer = layer();
    let mut worker = Role::new("worker");
    worker.parents = vec!["writers".to_string()];
    layer.add_role(worker);
    layer.add_role(Role::new("writers"));
    layer
        .try_add_grant(grant("writers", GrantEffect::Allow))
        .unwrap();
    let mut alice = agent(ALICE);
    alice.teams = vec!["red".to_string()];
    layer.register_agent(alice);
    layer
}

/// The answer to a write alice was admitted for before `change`, and to the same write sent again.
fn after(change: impl FnOnce(&mut IsolationLayer)) -> (Result<(), String>, Result<(), String>) {
    let mut layer = held();
    let rights = layer
        .admitted_rights(ALICE, None, access_clock_ms())
        .expect("the layer has a policy store");
    assert_eq!(rights.still_stand(), Ok(()));
    change(&mut layer);
    let again = layer
        .admitted_rights(ALICE, None, access_clock_ms())
        .expect("the layer has a policy store");
    (rights.still_stand(), again.still_stand())
}

/// What happens to the rights while a write waits.
type Change = fn(&mut IsolationLayer);

// spec: MEDULLA-IDENTITY-R760.29
#[test]
fn a_right_lost_while_the_write_waits_refuses_it_and_the_write_sent_again_is_judged_anew() {
    let lost: [(&str, &str, Change); 6] = [
        ("removed", "its identity", |layer| {
            layer.unregister_agent(ALICE)
        }),
        ("role", "the role 'worker'", |layer| {
            let mut alice = agent(ALICE);
            alice.teams = vec!["red".to_string()];
            alice.roles.clear();
            layer.register_agent(alice);
        }),
        ("team", "the team 'red'", |layer| {
            layer.register_agent(agent(ALICE))
        }),
        ("grant", "a grant of its roles", |layer| {
            layer
                .try_remove_grant(&grant("writers", GrantEffect::Allow))
                .unwrap();
        }),
        ("parent", "a grant of its roles", |layer| {
            layer.add_role(Role::new("worker"))
        }),
        ("deny", "a grant of its roles", |layer| {
            layer
                .try_add_grant(grant("worker", GrantEffect::Deny))
                .unwrap();
        }),
    ];
    for (what, right, change) in lost {
        let (waited, again) = after(change);
        assert_eq!(waited, Err(refusal(right)), "{what}");
        assert_eq!(again, Ok(()), "{what}: the repeat holds what is stored now");
    }
}

// spec: MEDULLA-IDENTITY-R760.29
#[test]
fn a_change_that_takes_nothing_from_the_caller_lets_its_write_commit() {
    let kept: [(&str, Change); 6] = [
        ("another person", |layer| {
            layer.unregister_agent("agent:bob")
        }),
        ("a role more", |layer| {
            let mut alice = agent(ALICE);
            alice.teams = vec!["red".to_string(), "blue".to_string()];
            alice.roles.push("editor".to_string());
            layer.register_agent(alice);
        }),
        ("the system role", |layer| {
            let mut alice = agent(ALICE);
            alice.teams = vec!["red".to_string()];
            alice.role = AgentRole::System;
            layer.register_agent(alice);
        }),
        ("a grant more", |layer| {
            layer
                .try_add_grant(grant("worker", GrantEffect::Allow))
                .unwrap();
        }),
        ("a deny of others", |layer| {
            layer
                .try_add_grant(grant("guests", GrantEffect::Deny))
                .unwrap();
        }),
        ("an elevation", |layer| {
            elevate(layer, access_clock_ms());
        }),
    ];
    for (what, change) in kept {
        assert_eq!(after(change).0, Ok(()), "{what}");
    }
}

// spec: MEDULLA-IDENTITY-R760.29
#[test]
fn an_elevation_that_ends_while_the_write_waits_refuses_it_without_a_change_of_the_policy() {
    let mut layer = held();
    let end = elevate(&mut layer, access_clock_ms());
    let rights = layer.admitted_rights(ALICE, None, end - 1_000).unwrap();
    assert_eq!(rights.still_stand(), Ok(()));
    let rights = layer.admitted_rights(ALICE, None, end - 1).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    assert_eq!(rights.still_stand(), Err(refusal("an elevation")));
}

// spec: MEDULLA-IDENTITY-R760.29
#[test]
fn a_caller_nobody_knows_at_the_commit_has_lost_everything_when_the_policy_moved() {
    const CAROL: &str = "agent:carol";
    let mut layer = held();
    let unknown = |layer: &IsolationLayer| {
        layer
            .admitted_rights(CAROL, None, access_clock_ms())
            .expect("the layer has a policy store")
    };
    let rights = unknown(&layer);
    assert_eq!(rights.still_stand(), Ok(()), "nothing changed");
    layer.register_agent(agent(CAROL));
    assert_eq!(rights.still_stand(), Ok(()), "a new identity lost nothing");
    // It was known for a while, and may have been judged then.
    layer.unregister_agent(CAROL);
    layer.add_role(Role::new("another"));
    assert_eq!(rights.still_stand(), Err(refusal("its identity")));
    assert_eq!(unknown(&layer).still_stand(), Ok(()));
}
