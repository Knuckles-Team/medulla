//! How the Agent Library projection goes on after a row that failed (MEDULLA-DURABLE-KERNEL-R004.7).

use medulla_h_admin_content::agent_library_projection::worker::{
    sweep_components_at, Follower, COMPONENT_CONSUMER,
};
use medulla_h_admin_content::agent_library_projection::{
    content_object_id, cursor_partition, COMPONENT_CURSOR_SOURCE,
};
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_persistence_records::agent_component::test_component_draft;
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_protocol_types::change_envelope::ChangeEnvelopeDraft;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::change_envelope::{
    ChangeCursor, ContentVersionPosition, CursorPosition,
};
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_transaction::OutboxClaimBudget;

use super::agent_library_projection::{
    apply, consumer_standing, draft_of, member_role, publish_component, register, tenant_graph,
    triples, MEMBER,
};
use super::{Served, TENANT};

const LEASE_MS: u64 = 60_000;

fn now_ms() -> u64 {
    medulla_kernel::kernel::dispatch_support::authoritative_now_ms()
}

fn component(index: usize) -> String {
    format!("stop-component-{index:02}")
}

/// Ten published components, none of them projected.
async fn ten_components(served: &Served) {
    register(served, MEMBER, vec![member_role()]).await;
    let create = Method::CreateGraph {
        graph_name: tenant_graph(),
        graph_type: GraphType::Tenant,
    };
    let created = served.call("create", create).await;
    assert!(created.error.is_none(), "{created:?}");
    for index in 1..=10 {
        publish_component(served, test_component_draft(TENANT, &component(index))).await;
    }
}

/// `(delivered, pending, dead-lettered)` of the component stream.
async fn standing(served: &Served, key: &str) -> (u64, u64, u64) {
    consumer_standing(served, key, COMPONENT_CONSUMER).await
}

/// An envelope of `object_id` that adds one triple.
fn envelope(id: &str, object_id: &str, cursor: ChangeCursor) -> ChangeEnvelopeDraft {
    let add = Method::AddTriples {
        turtle: String::new(),
        ntriples: format!("<urn:{id}> <urn:p> <urn:o> .\n"),
        nquads: String::new(),
        trig: String::new(),
        replace_named: false,
    };
    let mut draft = draft_of(1, DurabilityDomain::RdfDataset, vec![add]);
    draft.envelope_id = id.to_string();
    draft.mutation.batch_id = id.to_string();
    draft.content_version.object_id = object_id.to_string();
    draft.content_version.source_version = ContentVersionPosition::Sequence(0);
    draft.policies[0].object_id = object_id.to_string();
    draft.cursor = Some(cursor);
    draft
}

fn cursor(source: &str, partition: String) -> ChangeCursor {
    ChangeCursor {
        source: source.to_string(),
        partition,
        position: CursorPosition::Sequence(0),
        expected_previous: None,
    }
}

/// The graph holds a content version of `component` without the offset that belongs to it, so
/// each projection of the component is refused as stale.
async fn obstruct(served: &Served, component: &str) {
    let object = content_object_id(COMPONENT_CURSOR_SOURCE, component);
    let draft = envelope("obstruct", &object, cursor("other", "p".to_string()));
    let applied = apply(served, "obstruct", draft).await;
    assert!(applied.error.is_none(), "{applied:?}");
}

/// The missing offset arrives, so the next projection of `component` passes.
async fn clear(served: &Served, component: &str) {
    let offset = cursor(COMPONENT_CURSOR_SOURCE, cursor_partition(component));
    let applied = apply(served, "clear", envelope("clear", "other", offset)).await;
    assert!(applied.error.is_none(), "{applied:?}");
}

/// The components whose triples the graph holds, in their order.
async fn projected(served: &Served) -> Vec<usize> {
    let mut held = Vec::new();
    for index in 1..=10 {
        let (triples, _) = triples(served, &tenant_graph(), &component(index)).await;
        if !triples.is_empty() {
            held.push(index);
        }
    }
    held
}

// spec: MEDULLA-DURABLE-KERNEL-R004.7
/// The row that failed and the rows behind it are free at once: when the failed row is due again
/// all of them are projected in their order, and none of them before it.
#[tokio::test]
async fn the_rows_behind_a_failed_one_follow_it_as_soon_as_it_passes() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    ten_components(&served).await;
    obstruct(&served, &component(3)).await;
    let follower = Follower::default();
    let start = now_ms();

    assert!(sweep_components_at(&served.state, &follower, start)
        .await
        .unwrap());
    assert_eq!(standing(&served, "status:stopped").await, (2, 8, 0));
    assert_eq!(projected(&served).await, [1, 2]);

    // Not due: nothing is claimed, whatever arrives.
    for later in [0, 499] {
        assert!(
            !sweep_components_at(&served.state, &follower, start + later)
                .await
                .unwrap()
        );
    }
    // Due, and it fails again: still nothing behind it is projected.
    assert!(!sweep_components_at(&served.state, &follower, start + 500)
        .await
        .unwrap());
    assert_eq!(projected(&served).await, [1, 2]);

    clear(&served, &component(3)).await;
    let due = start + 500 + 1_000;
    assert!(!sweep_components_at(&served.state, &follower, due - 1)
        .await
        .unwrap());
    while sweep_components_at(&served.state, &follower, due)
        .await
        .unwrap()
    {}
    assert_eq!(standing(&served, "status:passed").await, (10, 0, 0));
    assert_eq!(projected(&served).await, (1..=10).collect::<Vec<_>>());
}

// spec: MEDULLA-DURABLE-KERNEL-R004.7
/// A row that never passes is given up after its bounded attempts, and the rows behind it follow.
#[tokio::test]
async fn a_row_that_never_passes_is_given_up_and_the_others_follow() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    ten_components(&served).await;
    obstruct(&served, &component(1)).await;
    let follower = Follower::default();
    let start = now_ms();

    let mut now = start;
    while standing(&served, &format!("status:{now}")).await.2 == 0 {
        sweep_components_at(&served.state, &follower, now)
            .await
            .unwrap();
        now += 30_000;
        assert!(now < start + 3_600_000, "the row is tried without end");
    }
    assert!(
        now > start + 600_000,
        "a disturbance of some minutes is waited for"
    );
    for _ in 0..3 {
        now += 120_000;
        while sweep_components_at(&served.state, &follower, now)
            .await
            .unwrap()
        {}
    }
    let (_, pending, dead_lettered) = standing(&served, "status:others").await;
    assert_eq!((pending, dead_lettered), (0, 1));
    assert_eq!(projected(&served).await, (2..=10).collect::<Vec<_>>());
}

// spec: MEDULLA-DURABLE-KERNEL-R004.7
/// Rows a process held when it ended come first: the rows behind them are neither projected nor
/// kept leased until those leases end.
#[tokio::test]
async fn rows_held_by_an_ended_process_are_waited_for() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    ten_components(&served).await;
    let start = now_ms();
    let store = served.state.write().await.ensure_agent_library().unwrap();
    store
        .outbox_subscribe(
            TENANT,
            COMPONENT_CONSUMER,
            medulla_persistence_records::agent_component::AGENT_COMPONENT_OUTBOX_TOPIC,
        )
        .unwrap();
    let mut budget = OutboxClaimBudget::one_tenant(3, LEASE_MS, start).unwrap();
    let held = store
        .outbox_claim(TENANT, COMPONENT_CONSUMER, &mut budget)
        .unwrap();
    assert_eq!(held.claims.len(), 3);

    let follower = Follower::default();
    let mut now = start;
    while now < start + LEASE_MS {
        assert!(!sweep_components_at(&served.state, &follower, now)
            .await
            .unwrap());
        now += 500;
    }
    assert_eq!(projected(&served).await, Vec::<usize>::new());
    for _ in 0..20 {
        now += 5_000;
        while sweep_components_at(&served.state, &follower, now)
            .await
            .unwrap()
        {}
    }
    assert_eq!(standing(&served, "status:resumed").await, (10, 0, 0));
    assert_eq!(projected(&served).await, (1..=10).collect::<Vec<_>>());
}
