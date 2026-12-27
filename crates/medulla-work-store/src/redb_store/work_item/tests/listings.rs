//! The listings of a graph read their index and never the graph (MEDULLA-DURABLE-KERNEL-R028.10).

use crate::redb_store::work_item::test_shard::{
    open, with_node_rows, without_entries, write_entries, GRAPH,
};
use crate::redb_store::work_item::*;
use medulla_store::redb_store::open_items;
use medulla_types::keyset_page::{KeysetListing, KeysetPage};
use medulla_work_types_orchestration::control_lease::{
    ControlLeaseStatus, ControlLeaseView, ListControlLeasesRequest,
};
use medulla_work_types_orchestration::work_item_read::{
    WorkItemListRequest, WorkItemReader, WORK_ITEM_SUBMITTER,
};

type Props = serde_json::Map<String, serde_json::Value>;

fn plain() -> DurableCrypto<'static> {
    DurableCrypto::none()
}

fn row(node_type: &str, tenant: &str, kind: &str, status: &str, owner: Option<&str>) -> Props {
    let mut row = serde_json::json!({
        "node_type": node_type, "tenant": tenant, "kind": kind, "status": status, "grant": {},
        "metadata": {"step": 1},
    });
    if let Some(owner) = owner {
        row[WORK_ITEM_SUBMITTER] = serde_json::json!({"principal": owner, "tenant": tenant});
    }
    row.as_object().cloned().unwrap()
}

fn write(shard: &Shard, tag: &str, rows: Vec<(String, Props)>) {
    with_node_rows(shard, tag, |nodes, ledger| {
        for (id, mut props) in rows {
            write_work_item_props(nodes, ledger, GRAPH, &id, &mut props, plain())?;
        }
        Ok(())
    });
}

fn leases(kind: Option<&str>, status: Option<ControlLeaseStatus>) -> ListControlLeasesRequest {
    ListControlLeasesRequest {
        tenant: "tenant-a".into(),
        kind: kind.map(str::to_string),
        status,
        grant_match: None,
        cursor: None,
        limit: 100,
    }
}

fn items(limit: u32) -> WorkItemListRequest {
    WorkItemListRequest {
        tenant: "tenant-a".into(),
        cursor: None,
        limit,
        kind: None,
        metadata_match: None,
        submitter: None,
        states: Vec::new(),
        lease_ended_before_ms: None,
        conversation_id: None,
        extras: Default::default(),
        reader: WorkItemReader {
            submitter: medulla_result_types::epistemic_operations::WorkItemSubmitter {
                principal: "ann".into(),
                tenant: "tenant-a".into(),
            },
            all_items: true,
        },
    }
}

fn page<L: KeysetListing>(shard: &Shard, listing: &L, after: Option<&str>) -> KeysetPage<L::Item> {
    super::read::scan_keyset_page(shard, GRAPH, listing, after, plain()).unwrap()
}

fn ids(page: &KeysetPage<ControlLeaseView>) -> Vec<&str> {
    page.items
        .iter()
        .map(|lease| lease.lease_id.as_str())
        .collect()
}

// spec: MEDULLA-DURABLE-KERNEL-R028.10
/// One hundred leases among a million other records, whose ids lie before and after them.
#[test]
fn a_page_of_leases_reads_the_leases_and_nothing_else() {
    let temp = open("listing-million");
    let foreign = rmp_serde::to_vec_named(&serde_json::json!({"type": "Page"})).unwrap();
    for part in 0..10 {
        with_node_rows(&temp.shard, &format!("bulk-{part}"), |nodes, ledger| {
            for number in 0..100_000 {
                let side = if number % 2 == 0 { "a" } else { "z" };
                let id = format!("{side}-page-{part}-{number}");
                nodes.insert_kept(&id, &foreign)?;
                open_items::note_encoded(ledger, GRAPH, &id, &foreign)?;
            }
            Ok(())
        });
    }
    let rows = (0..100).map(|number| {
        let status = if number % 4 == 0 {
            "active"
        } else {
            "consumed"
        };
        let lease = row("ControlLease", "tenant-a", "action.approval", status, None);
        (format!("lease-{number:03}"), lease)
    });
    write(&temp.shard, "leases", rows.collect());
    write(
        &temp.shard,
        "others",
        (0..50)
            .map(|number| {
                let lease = row(
                    "ControlLease",
                    "tenant-b",
                    "action.approval",
                    "active",
                    None,
                );
                (format!("lease-b-{number}"), lease)
            })
            .collect(),
    );

    let started = std::time::Instant::now();
    let all = page(&temp.shard, &leases(None, None), None);
    let took = started.elapsed();
    println!(
        "100 leases among 1,000,000 records: {took:?}, {} rows read",
        all.rows_read
    );
    assert_eq!((all.items.len(), all.next_cursor), (100, None));
    assert_eq!(all.rows_read, 100);

    let waiting = leases(Some("action.approval"), Some(ControlLeaseStatus::Active));
    let waiting = page(&temp.shard, &waiting, None);
    assert_eq!((waiting.items.len(), waiting.next_cursor), (25, None));
    assert_eq!(waiting.rows_read, 25);
}

// spec: MEDULLA-DURABLE-KERNEL-R028.10
/// The index and a reading of every row give the same pages, for every filter, page by page.
#[test]
fn the_index_and_a_reading_of_every_row_say_the_same() {
    let temp = open("listing-same");
    let mut rows = Vec::new();
    for number in 0..120_usize {
        let tenant = ["tenant-a", "tenant-a", "tenant-b"][number % 3];
        let node_type = ["WorkItem", "ControlLease", "Document"][number % 4 % 3];
        let kind = ["one", "two", "three\0odd"][number % 5 % 3];
        let status = match node_type {
            "WorkItem" => ["ready", "succeeded", "failed"][number % 7 % 3],
            _ => ["active", "consumed", "expired"][number % 7 % 3],
        };
        let owner = [None, Some("ann"), Some("bob")][number % 11 % 3];
        rows.push((
            format!("row-{number:03}"),
            row(node_type, tenant, kind, status, owner),
        ));
    }
    write(&temp.shard, "rows", rows);
    let lists = |shard: &Shard| {
        let mut seen: Vec<Vec<String>> = Vec::new();
        for kind in [None, Some("one"), Some("three\0odd"), Some("none")] {
            for status in [None, Some(ControlLeaseStatus::Active)] {
                let page = page(shard, &leases(kind, status), None);
                seen.push(ids(&page).into_iter().map(str::to_string).collect());
            }
            for (submitter, all_items) in [(None, true), (Some("bob"), true), (Some("ann"), false)]
            {
                let mut request = items(3);
                request.kind = kind.map(str::to_string);
                request.submitter = submitter.map(str::to_string);
                request.reader.all_items = all_items;
                let mut walked = Vec::new();
                loop {
                    let page = list_work_items(shard, GRAPH, &request, plain()).unwrap();
                    assert!(page.next_cursor.is_none() || page.items.len() == 3);
                    walked.extend(page.items.into_iter().map(|item| item.work_item_id));
                    request.cursor = page.next_cursor;
                    if request.cursor.is_none() {
                        break;
                    }
                }
                seen.push(walked);
            }
        }
        seen
    };
    let from_index = lists(&temp.shard);
    without_entries(&temp.shard, "forget");
    assert!(write_entries(&temp.shard, "again", 50) > 3);
    assert_eq!(from_index, lists(&temp.shard));
    assert!(from_index.iter().filter(|list| !list.is_empty()).count() > 10);
}

// spec: MEDULLA-DURABLE-KERNEL-R028.10
/// Rows are written, changed and removed between two pages: a row that stays is shown once.
#[test]
fn the_order_stays_while_rows_are_written() {
    let temp = open("listing-order");
    let ready = || row("WorkItem", "tenant-a", "one", "ready", Some("ann"));
    write(
        &temp.shard,
        "seed",
        (0..6)
            .map(|number| (format!("wi-{number}"), ready()))
            .collect(),
    );
    let first = list_work_items(&temp.shard, GRAPH, &items(3), plain()).unwrap();
    let done = row("WorkItem", "tenant-a", "one", "succeeded", Some("ann"));
    write(
        &temp.shard,
        "between",
        vec![
            ("wi-0-new".into(), ready()),
            ("wi-1".into(), done.clone()),
            ("wi-4".into(), done),
            ("wi-9".into(), ready()),
        ],
    );
    with_node_rows(&temp.shard, "remove", |nodes, ledger| {
        nodes.remove("wi-3")?;
        medulla_store::redb_store::remove_work_item_transitions(GRAPH, "wi-3", ledger)
    });
    let mut rest = items(3);
    rest.cursor = first.next_cursor;
    let rest = list_work_items(&temp.shard, GRAPH, &rest, plain()).unwrap();
    let shown: Vec<_> = first.items.iter().chain(&rest.items).collect();
    let shown: Vec<&str> = shown
        .iter()
        .map(|item| item.work_item_id.as_str())
        .collect();
    assert_eq!(shown, ["wi-0", "wi-1", "wi-2", "wi-4", "wi-5", "wi-9"]);
    assert_eq!(rest.next_cursor, None);
}

// spec: MEDULLA-DURABLE-KERNEL-R028.10
/// A page of several states, and one of the leases that ended, read only the rows they name.
#[test]
fn a_page_of_states_or_ended_leases_reads_only_those_rows() {
    let temp = open("listing-lease-end");
    let item = |status: &str, end: Option<f64>| {
        let mut item = row("WorkItem", "tenant-a", "one", status, Some("ann"));
        item.insert("lease_expires_at".into(), serde_json::json!(end));
        item
    };
    let mut rows: Vec<_> = (0..200)
        .map(|number| (format!("done-{number}"), item("succeeded", Some(1.0))))
        .collect();
    rows.extend([
        ("early".to_string(), item("running", Some(5.0))),
        ("late".to_string(), item("leased", Some(50.0))),
        ("waiting".to_string(), item("ready", None)),
    ]);
    write(&temp.shard, "seed", rows);
    let read = |states: &[&str], before: Option<u64>| {
        let mut request = items(100);
        request.states = states.iter().map(|state| state.to_string()).collect();
        request.lease_ended_before_ms = before;
        request.validate().unwrap();
        let page = page(&temp.shard, &request, None);
        let ids: Vec<String> = page
            .items
            .iter()
            .map(|item| item.work_item_id.clone())
            .collect();
        (ids, page.rows_read)
    };
    let ids = |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };
    let held = ids(&["early", "late", "waiting"]);
    assert_eq!(read(&["running", "leased", "ready"], None), (held, 3));
    assert_eq!(read(&[], Some(5_000)), (vec![], 0));
    assert_eq!(read(&[], Some(5_001)), (ids(&["early"]), 1));
    assert_eq!(read(&["leased"], Some(60_000)).0, ids(&["late"]));

    // A renewed lease moves, and an ended item leaves.
    write(
        &temp.shard,
        "renew",
        vec![
            ("early".into(), item("running", Some(90.0))),
            ("late".into(), item("failed", Some(50.0))),
        ],
    );
    assert_eq!(read(&[], Some(60_000)), (vec![], 0));
    assert_eq!(read(&[], Some(90_001)), (ids(&["early"]), 1));

    let mut unknown = items(1);
    unknown.states = ids(&["finished"]);
    assert!(unknown
        .validate()
        .unwrap_err()
        .contains("ListWorkItems states"));
}

// spec: MEDULLA-DURABLE-KERNEL-R028.12
/// The ended items of a conversation come newest first, over pages, and without a sign of an
/// item of another person or of another conversation.
#[test]
fn the_last_ended_items_of_a_conversation_come_first() {
    let temp = open("listing-conversation");
    let turn = |conversation: &str, status: &str, end: Option<f64>, owner: &str| {
        let mut turn = row("WorkItem", "tenant-a", "agent.turn", status, Some(owner));
        turn.insert("conversation_id".into(), conversation.into());
        turn.insert("completed_at".into(), serde_json::json!(end));
        turn
    };
    let mut rows: Vec<_> = (0..200)
        .map(|n| {
            let other = turn("other", "succeeded", Some(f64::from(n)), "ann");
            (format!("other-{n}"), other)
        })
        .collect();
    // The ids stand in another order than the ends.
    for (id, end) in [("a", 30.0), ("b", 10.0), ("c", 20.0), ("d", 40.0)] {
        rows.push((id.into(), turn("talk", "succeeded", Some(end), "ann")));
    }
    rows.push(("e".into(), turn("talk", "running", None, "ann")));
    rows.push(("f".into(), turn("talk", "failed", Some(25.0), "ben")));
    rows.push((
        "g".into(),
        row("WorkItem", "tenant-a", "agent.turn", "ready", None),
    ));
    write(&temp.shard, "seed", rows);
    let ask = |limit: u32, cursor: Option<String>, all_items: bool| {
        let mut request = items(limit);
        request.conversation_id = Some("talk".into());
        request.reader.all_items = all_items;
        request.cursor = cursor;
        request.validate().unwrap();
        let after = request.resume_after().unwrap();
        let page = page(&temp.shard, &request, after.as_deref());
        let ids: Vec<String> = page
            .items
            .iter()
            .map(|item| item.work_item_id.clone())
            .collect();
        (ids.concat(), page.next_cursor, page.rows_read)
    };
    assert_eq!(ask(100, None, true), ("dafcb".into(), None, 5));
    assert_eq!(ask(100, None, false), ("dacb".into(), None, 5));
    let (first, cursor, _) = ask(2, None, true);
    assert_eq!(first, "da");
    // An item that ends between two pages is newer than the place, so it is not in the rest.
    let ended = turn("talk", "succeeded", Some(50.0), "ann");
    write(&temp.shard, "ends", vec![("e".into(), ended)]);
    assert_eq!(ask(100, cursor, true), ("fcb".into(), None, 3));
    assert_eq!(ask(1, None, true).0, "e");

    let mut open_state = items(1);
    open_state.conversation_id = Some("talk".into());
    open_state.states = vec!["ready".into()];
    assert!(open_state.validate().is_err());
    open_state.states.clear();
    open_state.conversation_id = Some(" ".into());
    assert!(open_state.validate().is_err());
}
