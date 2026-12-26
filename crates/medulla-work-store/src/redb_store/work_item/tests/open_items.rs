//! The open WorkItems of a graph (MEDULLA-DURABLE-KERNEL-R028.2.3): what an admission counts and
//! a claim selects from.

use crate::redb_store::work_item::test_shard::{
    apply, check_guard, open, run_request, submit_run_rows, with_node_rows, with_write,
    without_entries, write_entries, GRAPH,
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

fn claim_method(id: Option<&str>, now_ms: u64) -> Method {
    Method::ClaimWorkItem {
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
    }
}

fn claim(shard: &Shard, tag: &str, id: Option<&str>, now_ms: u64) {
    apply(shard, tag, claim_method(id, now_ms), now_ms).expect("the claim answers");
}

/// The ids the entries name.
fn listed(shard: &Shard, tag: &str) -> Vec<String> {
    with_node_rows(shard, tag, |nodes, ledger| {
        open_items::open_items(ledger, GRAPH, nodes, None, plain())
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
                && !medulla_work_item_records::redb_store::work_item::machine::is_terminal_row(
                    &props,
                )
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
#[test]
fn every_edge_of_the_item_machine_leaves_the_entry_at_the_new_state() {
    use medulla_method_contract::transition_refused::MachineState;
    use medulla_work_types_orchestration::work_item_machine::WORK_ITEM_MACHINE;
    let temp = open("open-items-edges");
    let id = submit(&temp.shard, "item", 4_096).unwrap();
    for edge in WORK_ITEM_MACHINE.edges {
        for (end, state) in [("from", edge.from), ("to", edge.to)] {
            with_node_rows(
                &temp.shard,
                &format!("{}-{end}", edge.id),
                |nodes, ledger| {
                    let stored = nodes.get((GRAPH, id.as_str()))?.unwrap().value().to_vec();
                    let mut props: Props = decode_durable(&stored)?;
                    props.insert("status".into(), state.stored().into());
                    write_work_item_props(nodes, ledger, GRAPH, &id, &mut props, plain())
                },
            );
        }
        let entries = listed(&temp.shard, &format!("{}-listed", edge.id));
        let rows = scanned(&temp.shard, &format!("{}-scanned", edge.id));
        assert_eq!(entries, rows, "{}", edge.id);
        assert_eq!(entries.is_empty(), edge.to.is_terminal(), "{}", edge.id);
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R028.2.3
/// A generic writer replaces an item by a value that is no property map, in a graph whose entries
/// are complete. The item is refused by its name until it is removed; a foreign node is not.
#[test]
fn a_value_written_over_an_item_is_named_too() {
    let temp = open("open-items-overwritten");
    let id = submit(&temp.shard, "item", 4_096).unwrap();
    let store = |tag: &str, node_id: &str| {
        with_node_rows(&temp.shard, tag, |nodes, ledger| {
            nodes.insert((GRAPH, node_id), &[0][..])?;
            open_items::note_encoded(ledger, GRAPH, node_id, &[0])
        });
    };
    store("foreign", "foreign");
    assert_eq!(
        listed(&temp.shard, "after-foreign"),
        std::slice::from_ref(&id)
    );
    for (number, damaged) in [id.as_str(), "work-item:chosen"].into_iter().enumerate() {
        store(&format!("damage-{number}"), damaged);
        let refused = submit(&temp.shard, &format!("refused-{number}"), 4_096).unwrap_err();
        assert!(refused.starts_with("STORED_ROW_UNREADABLE: "), "{refused}");
        assert!(
            refused.contains("the log of the server names it"),
            "{refused}"
        );
        assert!(!refused.contains(damaged), "{refused}");
        with_node_rows(&temp.shard, &format!("remove-{number}"), |nodes, ledger| {
            nodes.remove((GRAPH, damaged))?;
            medulla_store::redb_store::remove_work_item_transitions(GRAPH, damaged, ledger)
        });
        submit(&temp.shard, &format!("free-{number}"), 4_096).unwrap();
    }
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
/// A graph that has rows and not their entries answers nothing from them. It gets them in pieces,
/// and a change between two pieces is in the entries like every other one.
#[test]
fn a_graph_without_entries_gets_them_in_pieces() {
    let temp = open("open-items-pieces");
    let ids: Vec<String> = (0..7)
        .map(|number| submit(&temp.shard, &format!("item-{number}"), 4_096).unwrap())
        .collect();
    cancel(&temp.shard, &ids[3]);
    without_entries(&temp.shard, "without");
    let refused = submit(&temp.shard, "early", 4_096).unwrap_err();
    assert!(refused.starts_with("PARTIAL_MATERIALIZATION"), "{refused}");

    // The first piece begins the entries and two more read two rows each; then one item goes.
    let step = |number: usize| {
        let handle = temp.shard.graph(GRAPH).unwrap();
        let read = temp.shard.read(&handle).unwrap();
        let ledger = read.scoped_owner_table(WORK_ITEM_TRANSITIONS).unwrap();
        let nodes = read.scoped_owner_table(NODES).unwrap();
        let piece = open_items::survey(&ledger, &nodes, GRAPH, 2, plain()).unwrap();
        let piece = piece.expect("the graph lacks entries");
        with_node_rows(&temp.shard, &format!("step/{number}"), |nodes, ledger| {
            // The same piece twice changes nothing the second time.
            open_items::apply_piece(ledger, GRAPH, nodes, &piece, plain())?;
            open_items::apply_piece(ledger, GRAPH, nodes, &piece, plain())
        });
    };
    (0..3).for_each(step);
    let refused = submit(&temp.shard, "between", 4_096).unwrap_err();
    assert!(refused.starts_with("PARTIAL_MATERIALIZATION"), "{refused}");
    let gone = ids.iter().min().unwrap();
    with_node_rows(&temp.shard, "gone", |nodes, ledger| {
        nodes.remove((GRAPH, gone.as_str()))?;
        medulla_store::redb_store::remove_work_item_transitions(GRAPH, gone, ledger)
    });
    assert!(write_entries(&temp.shard, "rest", 2) >= 2);

    assert_eq!(listed(&temp.shard, "listed"), scanned(&temp.shard, "rows"));
    let refused = submit(&temp.shard, "over", 1).unwrap_err();
    assert!(refused.starts_with("WORK_QUEUE_FULL"), "{refused}");
    assert_eq!(write_entries(&temp.shard, "again", 2), 0);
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

/// Store `bytes` as the row of `id` in a graph that lacks its entries, and let it open.
fn store_raw(shard: &Shard, id: &str, bytes: &[u8]) {
    with_node_rows(shard, &format!("raw/{id}"), |nodes, ledger| {
        nodes.insert((GRAPH, id), bytes)?;
        ledger.remove((GRAPH, "\0kept", 0))
    });
    write_entries(shard, &format!("entries/{id}"), 4_096);
}

// spec: MEDULLA-DURABLE-KERNEL-R028.2.3
/// A node whose stored value is no property map, or is cut off, says nothing about WorkItems.
#[test]
fn an_unreadable_foreign_row_stops_no_submit_and_no_claim() {
    let temp = open("open-items-foreign-damage");
    let first = submit(&temp.shard, "first", 4_096).unwrap();
    let text = rmp_serde::to_vec(&["node_type", "WorkItem"]).unwrap();
    let rows: [&[u8]; 4] = [&[0x91, 0x00], &[0x82, 0xa1, b'a'], &[], &text];
    for (number, row) in rows.into_iter().enumerate() {
        store_raw(&temp.shard, &format!("foreign-{number}"), row);
        claim(&temp.shard, &format!("claim/{number}"), None, 1_000);
        submit(&temp.shard, &format!("next-{number}"), 4_096).unwrap();
    }
    let refused = submit(&temp.shard, "over", 5).unwrap_err();
    assert!(refused.starts_with("WORK_QUEUE_FULL"), "{refused}");
    let listed = listed(&temp.shard, "listed");
    assert_eq!(listed.len(), 5);
    assert!(listed.contains(&first));
}

// spec: MEDULLA-DURABLE-KERNEL-R028.2.3
/// A damaged row is a WorkItem by its history, by its label or by an id the engine chose. It is
/// refused by its name, and the generic removal the text names is admitted and ends it.
#[test]
fn an_unreadable_work_item_is_named_and_never_counted_as_finished() {
    let temp = open("open-items-damage");
    let mut own = run_request();
    own.work_item_id = Some("own-id".into());
    own.run_id = None;
    with_write(&temp.shard, "own", 1_000, |admitted| {
        submit_run_rows(admitted, &own, "owner")
    })
    .unwrap();
    let cases: [(&str, &[u8]); 3] = [
        ("own-id", &[0x91, 0x00]),
        ("generic", b"\x83\xa9node_type\xa8WorkItem\xa6status"),
        ("work-item:chosen", &[0x00]),
    ];
    for (id, row) in cases {
        store_raw(&temp.shard, id, row);
        let refused = submit(&temp.shard, &format!("beside/{id}"), 4_096).unwrap_err();
        assert!(refused.starts_with("STORED_ROW_UNREADABLE: "), "{refused}");
        // The asker may be of another tenant, so the answer does not say which row it is.
        assert!(!refused.contains(id), "{refused}");
        assert!(refused.contains("RemoveNode with its id"), "{refused}");

        let removal = Method::RemoveNode { node_id: id.into() };
        check_guard(&temp.shard, &format!("guard/{id}"), removal).unwrap();
        with_node_rows(&temp.shard, &format!("removed/{id}"), |nodes, ledger| {
            medulla_store::redb_store::remove_work_item_transitions(GRAPH, id, ledger)?;
            nodes.remove((GRAPH, id))
        });
        submit(&temp.shard, &format!("after/{id}"), 4_096).unwrap();
    }
    assert_eq!(listed(&temp.shard, "listed").len(), cases.len());
}

// spec: MEDULLA-DURABLE-KERNEL-R028.2.3
/// An item that is damaged after its entry was written stops the claim that would count it.
#[test]
fn a_claim_names_an_open_item_it_can_not_read() {
    let temp = open("open-items-claim-damage");
    let damaged = submit(&temp.shard, "damaged", 4_096).unwrap();
    with_node_rows(&temp.shard, "damage", |nodes, _| {
        nodes.insert((GRAPH, damaged.as_str()), &[0x91, 0x00][..])
    });
    let method = claim_method(None, 1_000);
    let refused = apply(&temp.shard, "claim", method, 1_000).unwrap_err();
    assert!(refused.starts_with("STORED_ROW_UNREADABLE: "), "{refused}");
    assert!(!refused.contains(&damaged), "{refused}");
}
