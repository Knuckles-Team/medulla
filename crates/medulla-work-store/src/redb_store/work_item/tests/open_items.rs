//! The open WorkItems of a graph (MEDULLA-DURABLE-KERNEL-R028.2.3): what an admission counts and
//! a claim selects from.

use crate::redb_store::work_item::test_shard::{
    apply, open, run_request, submit_run_rows, with_node_rows, with_write, GRAPH,
};
use crate::redb_store::work_item::*;
use medulla_protocol_types::protocol::Method;
use medulla_result_types::epistemic_operations::{
    ClaimWorkItemRequest, ClaimWorkItemRequestSchemaVersion,
};
use medulla_store::redb_store::open_items;

type Props = serde_json::Map<String, serde_json::Value>;

fn plain() -> DurableCrypto<'static> {
    DurableCrypto::none()
}

fn submit(shard: &Shard, key: &str, limit: u64) -> Result<String, String> {
    let mut request = run_request();
    request.idempotency_key = key.to_string();
    request.run_id = None;
    request.max_tenant_in_flight = limit;
    with_write(shard, &format!("submit/{key}"), 1_000, |admitted| {
        submit_run_rows(admitted, &request, "owner")
    })
    .map(|submitted| submitted.work_item_id)
}

fn cancel(shard: &Shard, id: &str) {
    let method = Method::CancelWorkItem {
        tenant: "tenant".into(),
        work_item_id: id.to_string(),
        idempotency_key: format!("cancel/{id}"),
        reason_ref: None,
        now_ms: 4_000,
        canceller: None,
    };
    apply(shard, &format!("cancel/{id}"), method, 4_000).expect("the item cancels");
}

fn claim(shard: &Shard, tag: &str, id: Option<&str>, now_ms: u64) {
    let method = Method::ClaimWorkItem {
        request: ClaimWorkItemRequest {
            schema_version: ClaimWorkItemRequestSchemaVersion::V1,
            tenant_ref: "tenant".into(),
            work_item_id: id.map(str::to_string),
            queue_ref: None,
            resource_class: None,
            fairness_group: None,
            worker_ref: "worker-1".into(),
            now_ms,
            lease_ms: 1_000,
            expected_submitter: None,
            max_tenant_in_flight: 4_096,
        },
    };
    apply(shard, tag, method, now_ms).expect("the claim answers");
}

/// The ids the entries name.
fn listed(shard: &Shard, tag: &str) -> Vec<String> {
    with_node_rows(shard, tag, |nodes, ledger| {
        let items = open_items::open_items(ledger, GRAPH, nodes, plain())?;
        Ok(items.into_iter().map(|(id, _)| id).collect())
    })
}

/// The ids a fresh reading of every node finds.
fn scanned(shard: &Shard, tag: &str) -> Vec<String> {
    with_node_rows(shard, tag, |nodes, _| {
        let mut found = Vec::new();
        for row in nodes.scope_rows()? {
            let (key, value) = row?;
            let props: Props = decode_durable(value.value())?;
            if property_string(&props, "node_type") == "WorkItem"
                && !super::machine::is_terminal_row(&props)
            {
                found.push(key.value().1.to_string());
            }
        }
        Ok(found)
    })
}

// spec: MEDULLA-DURABLE-KERNEL-R028.2.3
#[test]
fn foreign_nodes_and_finished_items_do_not_count() {
    let temp = open("open-items-foreign");
    let first = submit(&temp.shard, "first", 2).unwrap();
    with_node_rows(&temp.shard, "bulk", |nodes, _| {
        let foreign = rmp_serde::to_vec_named(&serde_json::json!({"type": "Page"})).unwrap();
        for number in 0..60_000 {
            nodes.insert(
                (GRAPH, format!("page-{number}").as_str()),
                foreign.as_slice(),
            )?;
        }
        Ok(())
    });
    for number in 0..5 {
        let done = submit(&temp.shard, &format!("done-{number}"), 2).unwrap();
        cancel(&temp.shard, &done);
    }
    let second = submit(&temp.shard, "second", 2).unwrap();
    let refused = submit(&temp.shard, "third", 2).unwrap_err();
    assert!(refused.starts_with("WORK_QUEUE_FULL"), "{refused}");
    let mut open_now = vec![first, second];
    open_now.sort();
    assert_eq!(listed(&temp.shard, "listed"), open_now);
}

// spec: MEDULLA-DURABLE-KERNEL-R028.2.3
/// Every change of state leaves the entries equal to a reading of all rows, and an aborted
/// transaction leaves them as they were.
#[test]
fn the_entries_equal_a_reading_of_every_row() {
    let temp = open("open-items-random");
    let mut ids = Vec::new();
    let mut seed = 7_u64;
    for step in 0..200_u64 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let pick = (seed >> 33) as usize;
        match pick % 4 {
            0 | 1 => ids.push(submit(&temp.shard, &format!("item-{step}"), 4_096).unwrap()),
            2 if !ids.is_empty() => cancel(&temp.shard, &ids.swap_remove(pick / 4 % ids.len())),
            _ => {
                // A claim retires leases that ended in the meantime.
                let id = (!ids.is_empty()).then(|| ids[pick / 4 % ids.len()].clone());
                claim(
                    &temp.shard,
                    &format!("claim/{step}"),
                    id.as_deref(),
                    step * 700,
                );
            }
        }
        if step % 20 == 0 {
            let before = listed(&temp.shard, &format!("before/{step}"));
            let aborted = with_write(&temp.shard, &format!("abort/{step}"), 1, |admitted| {
                let mut request = run_request();
                request.idempotency_key = format!("aborted-{step}");
                request.run_id = None;
                submit_run_rows(admitted, &request, "owner")?;
                Err::<(), String>("ended before the commit".into())
            });
            assert!(aborted.is_err());
            assert_eq!(listed(&temp.shard, &format!("after/{step}")), before);
            assert_eq!(before, scanned(&temp.shard, &format!("scan/{step}")));
        }
    }
    assert_eq!(listed(&temp.shard, "end"), scanned(&temp.shard, "end-scan"));
}

// spec: MEDULLA-DURABLE-KERNEL-R028.2.3
/// A graph of an earlier release has no entries: the first admission reads its rows once.
#[test]
fn a_graph_without_entries_is_read_once() {
    let temp = open("open-items-earlier");
    let first = submit(&temp.shard, "first", 4_096).unwrap();
    let second = submit(&temp.shard, "second", 4_096).unwrap();
    cancel(&temp.shard, &second);
    with_node_rows(&temp.shard, "earlier", |_, ledger| {
        open_items::forget(ledger, GRAPH, &first)?;
        open_items::invalidate(ledger, GRAPH)
    });
    let refused = submit(&temp.shard, "third", 1).unwrap_err();
    assert!(refused.starts_with("WORK_QUEUE_FULL"), "{refused}");
    assert_eq!(listed(&temp.shard, "listed"), [first]);
}

// spec: MEDULLA-DURABLE-KERNEL-R028.2.3
/// Writers that race for the last place: one of them gets it.
#[test]
fn two_submits_at_once_cannot_pass_the_bound() {
    let temp = open("open-items-race");
    let answers: Vec<Result<String, String>> = std::thread::scope(|scope| {
        let racers: Vec<_> = (0..4)
            .map(|number| {
                let shard = &temp.shard;
                scope.spawn(move || submit(shard, &format!("racer-{number}"), 1))
            })
            .collect();
        racers
            .into_iter()
            .map(|racer| racer.join().unwrap())
            .collect()
    });
    assert_eq!(answers.iter().filter(|answer| answer.is_ok()).count(), 1);
    assert_eq!(listed(&temp.shard, "listed").len(), 1);
}
