//! The submitter an item records, the claim that names one, and who may cancel or wait for an
//! item (MEDULLA-IDENTITY-R763.2, MEDULLA-IDENTITY-R763.3, MEDULLA-IDENTITY-R763.5).

use crate::redb_store::work_item::test_shard::{
    apply, check_guard, open, run_request, submit_run_rows, with_nodes, with_write, TempShard,
    GRAPH,
};
use crate::redb_store::{decode_durable, DurableCrypto};
use medulla_protocol_contracts::support_04::ResultPayload;
use medulla_protocol_types::protocol::Method;
use medulla_result_types::epistemic_operations::{
    ClaimWorkItemRequest, ClaimWorkItemRequestSchemaVersion, ClaimWorkItemResult, WorkItemActor,
    WorkItemSubmitter,
};
use medulla_work_item_records::redb_store::work_item::read::read_work_item;

const TENANT: &str = "tenant";
const OWNER: &str = "principal:owner";

fn submitter(principal: &str, tenant: &str) -> WorkItemSubmitter {
    WorkItemSubmitter {
        principal: principal.into(),
        tenant: tenant.into(),
    }
}

fn actor(principal: &str, any_item: bool) -> WorkItemActor {
    WorkItemActor {
        principal: principal.into(),
        tenant: TENANT.into(),
        any_item,
    }
}

fn submit(temp: &TempShard, id: &str, stamp: Option<WorkItemSubmitter>) -> Result<(), String> {
    let stamp = stamp.map(|stamp| WorkItemActor {
        principal: stamp.principal,
        tenant: stamp.tenant,
        any_item: false,
    });
    submit_after(temp, id, stamp, &[])
}

fn submit_after(
    temp: &TempShard,
    id: &str,
    stamp: Option<WorkItemActor>,
    depends_on: &[&str],
) -> Result<(), String> {
    let mut request = run_request();
    request.run_id = None;
    request.work_item_id = Some(id.into());
    request.idempotency_key = format!("key-{id}");
    let principal = stamp
        .as_ref()
        .map_or("none", |stamp| stamp.principal.as_str())
        .to_string();
    request.submitter = stamp.map(Box::new);
    request.depends_on = depends_on.iter().map(|id| id.to_string()).collect();
    with_write(
        &temp.shard,
        &format!("submit/{id}/{principal}"),
        1_000,
        |admitted| submit_run_rows(admitted, &request, "owner").map(|_| ()),
    )
}

fn claim(
    temp: &TempShard,
    tag: &str,
    id: Option<&str>,
    expected: Option<&str>,
) -> Result<ClaimWorkItemResult, String> {
    let method = Method::ClaimWorkItem {
        request: ClaimWorkItemRequest {
            schema_version: ClaimWorkItemRequestSchemaVersion::V1,
            tenant_ref: TENANT.into(),
            work_item_id: id.map(str::to_string),
            queue_ref: None,
            resource_class: None,
            fairness_group: None,
            worker_ref: format!("worker-{tag}"),
            now_ms: 2_000,
            lease_ms: 60_000,
            expected_submitter: expected.map(str::to_string),
            max_tenant_in_flight: 64,
        },
    };
    match apply(&temp.shard, &format!("claim-{tag}"), method, 2_000)? {
        ResultPayload::Raw(bytes) => decode_durable(&bytes),
        other => panic!("ClaimWorkItem answers a bin-encoded result, got {other:?}"),
    }
}

fn row(temp: &TempShard, tag: &str, id: &'static str) -> Vec<u8> {
    with_nodes(&temp.shard, tag, |nodes| {
        Ok(nodes
            .get((GRAPH, id))?
            .expect("the item has a row")
            .value()
            .to_vec())
    })
}

// spec: MEDULLA-IDENTITY-R763.3
#[test]
fn a_claim_that_names_another_submitter_is_refused_and_writes_nothing() {
    let temp = open("submitter-claim");
    submit(&temp, "owned", Some(submitter(OWNER, TENANT))).unwrap();
    submit(&temp, "unstamped", None).unwrap();
    let before = [
        row(&temp, "owned-0", "owned"),
        row(&temp, "plain-0", "unstamped"),
    ];

    let refusals: Vec<String> = [
        ("wrong", "owned", "principal:other"),
        ("unstamped", "unstamped", OWNER),
        ("unknown", "no-such-item", OWNER),
    ]
    .into_iter()
    .map(|(tag, id, expected)| claim(&temp, tag, Some(id), Some(expected)).unwrap_err())
    .collect();
    assert!(refusals[0].starts_with("WORK_ITEM_SUBMITTER_MISMATCH"));
    assert!(
        refusals.iter().all(|refusal| *refusal == refusals[0]),
        "the refusals tell the cases apart: {refusals:?}"
    );
    assert!(claim(&temp, "no-id", None, Some(OWNER))
        .unwrap_err()
        .starts_with("INVALID_ARGUMENT"));
    assert_eq!(
        before,
        [
            row(&temp, "owned-1", "owned"),
            row(&temp, "plain-1", "unstamped")
        ]
    );

    let held = claim(&temp, "right", Some("owned"), Some(OWNER)).unwrap();
    assert!(held.claimed);
    assert_eq!(held.submitter, Some(submitter(OWNER, TENANT)));

    // An item somebody else holds is no mismatch.
    let second = claim(&temp, "second", Some("owned"), Some(OWNER)).unwrap();
    assert!(!second.claimed);
    assert_eq!(second.submitter, None);
}

// spec: MEDULLA-IDENTITY-R763.3
#[test]
fn a_claim_that_names_no_submitter_behaves_as_before() {
    let temp = open("submitter-claim-old");
    submit(&temp, "owned", Some(submitter(OWNER, TENANT))).unwrap();
    submit(&temp, "unstamped", None).unwrap();
    for id in ["owned", "unstamped"] {
        let held = claim(&temp, id, Some(id), None).unwrap();
        assert!(held.claimed, "{id}");
        let wire = serde_json::to_value(&held).unwrap();
        assert!(wire.get("submitter").is_none(), "{wire}");
    }
}

// spec: MEDULLA-IDENTITY-R763.2
#[test]
fn the_row_keeps_the_stamp_and_no_generic_write_plants_one() {
    let temp = open("submitter-row");
    assert!(
        submit(&temp, "foreign", Some(submitter(OWNER, "elsewhere")))
            .unwrap_err()
            .starts_with("ACCESS_DENIED")
    );
    submit(&temp, "owned", Some(submitter(OWNER, TENANT))).unwrap();
    assert!(submit(&temp, "owned", Some(submitter("principal:other", TENANT))).is_err());
    let view = read_work_item(&temp.shard, GRAPH, TENANT, "owned", DurableCrypto::none())
        .unwrap()
        .unwrap();
    assert_eq!(view.submitter, Some(submitter(OWNER, TENANT)));

    let forged = rmp_serde::to_vec_named(&serde_json::json!({
        "work_item_submitter": {"principal": "principal:other", "tenant": TENANT}
    }))
    .unwrap();
    let nothing = rmp_serde::to_vec_named(&serde_json::json!({})).unwrap();
    for (index, method) in [
        Method::AddNode {
            node_id: "plain".into(),
            properties_msgpack: forged.clone(),
        },
        Method::CreateNodeIfAbsent {
            node_id: "plain".into(),
            properties_msgpack: forged.clone(),
        },
        Method::CompareAndSetNodeFields {
            node_id: "owned".into(),
            conditions_msgpack: nothing.clone(),
            updates_msgpack: forged.clone(),
        },
        Method::CompareAndSetNodeFields {
            node_id: "plain".into(),
            conditions_msgpack: nothing,
            updates_msgpack: forged,
        },
    ]
    .into_iter()
    .enumerate()
    {
        assert!(check_guard(&temp.shard, &format!("forge-{index}"), method).is_err());
    }
}

fn cancel(temp: &TempShard, tag: &str, id: &str, canceller: Option<WorkItemActor>) -> String {
    let method = Method::CancelWorkItem {
        tenant: TENANT.into(),
        work_item_id: id.into(),
        reason_ref: None,
        idempotency_key: format!("cancel-{tag}"),
        canceller: canceller.map(Box::new),
        now_ms: 3_000,
    };
    match apply(&temp.shard, &format!("cancel-{tag}"), method, 3_000).unwrap() {
        ResultPayload::Json(value) => value["outcome"].as_str().unwrap().to_string(),
        other => panic!("CancelWorkItem answers a JSON result, got {other:?}"),
    }
}

// spec: MEDULLA-IDENTITY-R763.5
#[test]
fn only_the_submitter_or_an_administrator_cancels_an_item() {
    let temp = open("submitter-cancel");
    for id in ["first", "second"] {
        submit(&temp, id, Some(submitter(OWNER, TENANT))).unwrap();
    }
    for id in ["unstamped", "older"] {
        submit(&temp, id, None).unwrap();
    }
    let before = [
        row(&temp, "first-0", "first"),
        row(&temp, "unstamped-0", "unstamped"),
    ];
    let other = || Some(actor("principal:other", false));
    let mut elsewhere = actor(OWNER, false);
    elsewhere.tenant = "elsewhere".into();
    for (tag, id, canceller) in [
        ("other", "first", other()),
        ("elsewhere", "first", Some(elsewhere)),
        ("unstamped", "unstamped", other()),
        ("unknown", "no-such-item", other()),
    ] {
        assert_eq!(cancel(&temp, tag, id, canceller), "missing", "{tag}");
    }
    assert_eq!(
        before,
        [
            row(&temp, "first-1", "first"),
            row(&temp, "unstamped-1", "unstamped")
        ]
    );
    let administrator = || Some(actor("principal:admin", true));
    for (tag, id, canceller) in [
        ("own", "first", Some(actor(OWNER, false))),
        ("admin", "second", administrator()),
        ("admin-unstamped", "unstamped", administrator()),
        // An entry of a log written before the engine recorded the canceller.
        ("logged", "older", None),
    ] {
        assert_eq!(cancel(&temp, tag, id, canceller), "cancelled", "{tag}");
    }
}

// spec: MEDULLA-IDENTITY-R763.5
#[test]
fn an_item_waits_only_for_items_its_submitter_may_see() {
    let temp = open("submitter-dependency");
    submit(&temp, "owned", Some(submitter(OWNER, TENANT))).unwrap();
    submit(&temp, "unstamped", None).unwrap();
    let after = |id: &str, actor: WorkItemActor, on: &str| {
        submit_after(&temp, id, Some(actor), &[on]).map_err(|text| text.replace(on, "ITEM"))
    };
    let refusals = ["owned", "unstamped", "no-such-item"]
        .map(|on| after(&format!("after-{on}"), actor("principal:other", false), on).unwrap_err());
    assert!(refusals[0].contains("was not found"), "{refusals:?}");
    assert!(
        refusals.iter().all(|refusal| *refusal == refusals[0]),
        "{refusals:?}"
    );
    after("own-next", actor(OWNER, false), "owned").unwrap();
    after("admin-next", actor("principal:admin", true), "unstamped").unwrap();
}
