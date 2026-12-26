use super::super::test_shard::run_fixture::{seed_claim, with_rows};
use super::super::test_shard::{open, with_node_rows, GRAPH};
use medulla_decision_outcome_types::current_plan::{
    CurrentPlanPublished, CurrentPlanSnapshot, PublishCurrentPlanRequest,
};
use medulla_store::redb_store::{
    decode_durable, store_read::write_work_item_props, DurableCrypto, Shard,
};
use medulla_work_item_records::redb_store::work_item::{
    current_plan::{publish, read_current, Row, CURRENT_PLANS},
    run_owner,
};
use sha2::{Digest, Sha256};

mod attachment;

fn request(revision: u64) -> PublishCurrentPlanRequest {
    PublishCurrentPlanRequest {
        tenant: "tenant".into(),
        worker_id: "worker".into(),
        lease_epoch: 1,
        fencing_token: 2,
        idempotency_key: format!("publish-{revision}"),
        task_plan_proposal: None,
        snapshot: CurrentPlanSnapshot {
            run_id: "run".into(),
            revision,
            observed_at_ms: 1000,
            expires_at_ms: 9000,
            items: vec![],
            task_plan: None,
        },
    }
}
fn seed(shard: &Shard) {
    seed_claim(shard, |_| {});
}

pub fn apply(
    shard: &Shard,
    tag: &str,
    req: &PublishCurrentPlanRequest,
    actor: &str,
    now: u64,
) -> Result<CurrentPlanPublished, String> {
    with_rows(shard, tag, now, |rows| {
        publish(GRAPH, req, Some(actor), rows, DurableCrypto::none(), now)
    })
}
pub fn read(shard: &Shard, actor: &str, now: u64) -> Option<CurrentPlanSnapshot> {
    read_current(
        shard,
        GRAPH,
        "tenant",
        "run",
        actor,
        DurableCrypto::none(),
        now,
    )
    .unwrap()
}
// spec: MEDULLA-DURABLE-KERNEL-R028.5
#[test]
fn current_plan_publication_readback() {
    let tmp = open("current-plan-roundtrip");
    let shard = &tmp.shard;
    seed(shard);
    assert!(read(shard, "owner", 2000).is_none());
    apply(shard, "zero", &request(0), "owner", 2000).unwrap();
    let mut next = request(2);
    next.snapshot.items = vec![
        medulla_decision_outcome_types::current_plan::PlanItem {
            text: "first".into(),
            progress: medulla_decision_outcome_types::current_plan::PlanStatus::Done,
        },
        medulla_decision_outcome_types::current_plan::PlanItem {
            text: "second".into(),
            progress: medulla_decision_outcome_types::current_plan::PlanStatus::Pending,
        },
    ];
    apply(shard, "two", &next, "owner", 2000).unwrap();
    assert_eq!(read(shard, "owner", 2000), Some(next.snapshot));
    assert!(read(shard, "other", 2000).is_none());
    assert!(read(shard, "owner", 9000).is_none());
    with_node_rows(shard, "supersede", |nodes, transitions| {
        let id = run_owner::work_item_id(GRAPH, "tenant", "run")?;
        let bytes = nodes.get((GRAPH, id.as_str()))?.unwrap();
        let mut row: Row = decode_durable(bytes.value())?;
        drop(bytes);
        row.insert("fencing_token".into(), 3.into());
        write_work_item_props(
            nodes,
            transitions,
            GRAPH,
            &id,
            &mut row,
            DurableCrypto::none(),
        )
    });
    assert!(read(shard, "owner", 2000).is_none());
}
// spec: MEDULLA-DURABLE-KERNEL-R028.5
#[test]
fn current_plan_refusals_preserve_row() {
    let tmp = open("current-plan-refusals");
    let shard = &tmp.shard;
    seed(shard);
    assert!(apply(shard, "late-initial", &request(1), "owner", 2000).is_err());
    apply(shard, "zero", &request(0), "owner", 2000).unwrap();
    let id = run_owner::work_item_id(GRAPH, "tenant", "run").unwrap();
    let before = medulla_work_item_records::redb_store::work_item::read::snapshot_row(
        shard,
        GRAPH,
        &id,
        DurableCrypto::none(),
    )
    .unwrap()
    .1;
    let private_before = stored_plan(shard);
    let mut wrong_worker = request(1);
    wrong_worker.worker_id = "other".into();
    let mut wrong_epoch = request(1);
    wrong_epoch.lease_epoch = 2;
    let mut wrong_token = request(1);
    wrong_token.fencing_token = 3;
    let mut future = request(1);
    future.snapshot.observed_at_ms = 3000;
    for (i, req) in [request(0), wrong_worker, wrong_epoch, wrong_token, future]
        .into_iter()
        .enumerate()
    {
        assert!(apply(shard, &format!("bad-{i}"), &req, "owner", 2000).is_err());
    }
    assert!(apply(shard, "foreign", &request(1), "other", 2000).is_err());
    assert!(apply(shard, "deadline", &request(1), "owner", 10000).is_err());
    let after = medulla_work_item_records::redb_store::work_item::read::snapshot_row(
        shard,
        GRAPH,
        &id,
        DurableCrypto::none(),
    )
    .unwrap()
    .1;
    assert_eq!(before, after);
    assert_eq!(private_before, stored_plan(shard));
}

// spec: MEDULLA-DURABLE-KERNEL-R028.5
#[test]
fn renewal_does_not_extend_snapshot_and_generic_nodes_carry_no_plan() {
    let tmp = open("current-plan-private");
    let shard = &tmp.shard;
    seed(shard);
    let mut too_long = request(0);
    too_long.snapshot.expires_at_ms = 11000;
    assert!(apply(shard, "too-long", &too_long, "owner", 2000).is_err());
    apply(shard, "zero", &request(0), "owner", 2000).unwrap();
    let id = run_owner::work_item_id(GRAPH, "tenant", "run").unwrap();
    with_node_rows(shard, "renew", |nodes, transitions| {
        let bytes = nodes.get((GRAPH, id.as_str()))?.unwrap();
        let mut row: Row = decode_durable(bytes.value())?;
        drop(bytes);
        assert!(!row.contains_key("current_plan"));
        row.insert("lease_expires_at".into(), 20.0.into());
        write_work_item_props(
            nodes,
            transitions,
            GRAPH,
            &id,
            &mut row,
            DurableCrypto::none(),
        )
    });
    assert!(read(shard, "owner", 9000).is_none());
}

fn stored_plan(shard: &Shard) -> Vec<u8> {
    let handle = shard.graph(GRAPH).unwrap();
    let read = shard.read(&handle).unwrap();
    let plans = read.scoped_owner_table(CURRENT_PLANS).unwrap();
    let id = run_owner::work_item_id(GRAPH, "tenant", "run").unwrap();
    let value = plans.get((GRAPH, id.as_str())).unwrap().unwrap();
    value.value().to_vec()
}
