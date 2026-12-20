//! The query observer event: one event per query with the digest and no text, and a full feed
//! that drops the event and never changes the answer (MEDULLA-FEDERATED-QUERY-R745).

use std::time::Duration;

use super::observer_feed::{emit_query_event, query_digest, QueryCall};
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::result_contract::observer::ObserverKind;
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_store::redb_store::observer_log::ObserverFeed;

fn uql(text: &str) -> Method {
    Method::Uql {
        text: text.to_string(),
        params: Default::default(),
        prepare: false,
        foreign_executions: Default::default(),
        budget: None,
    }
}

fn rows_payload(count: usize) -> ResultPayload {
    let rows: Vec<serde_json::Value> = (0..count).map(|index| serde_json::json!([index])).collect();
    ResultPayload::Raw(
        rmp_serde::to_vec_named(&serde_json::json!({"columns": ["n"], "rows": rows})).unwrap(),
    )
}

// spec: MEDULLA-FEDERATED-QUERY-R745
#[test]
fn one_event_per_query_with_digest_and_no_text() {
    let feed = ObserverFeed::with_capacity(8);
    let text = "MATCH (n)   RETURN\n  n";
    let call = QueryCall::of(&uql(text)).expect("a served query method has a call");

    // An answered query emits one `ok` event with its language, row count and digest.
    emit_query_event(&feed, "tenant-a", &call, &Response::ok(1, rows_payload(3)));
    let queued = feed.recv_timeout(Duration::ZERO).expect("one event");
    assert!(feed.recv_timeout(Duration::ZERO).is_none());
    assert_eq!(queued.tenant, "tenant-a");
    assert_eq!(queued.draft.kind, ObserverKind::Query);
    assert_eq!(queued.draft.outcome.as_deref(), Some("ok"));
    assert_eq!(
        queued.draft.attrs.get("language").map(String::as_str),
        Some("uql")
    );
    assert_eq!(
        queued.draft.attrs.get("rows").map(String::as_str),
        Some("3")
    );
    assert!(queued.draft.attrs.contains_key("duration_ms"));
    // The digest is the first 16 hex digits of the SHA-256 of the whitespace-collapsed text,
    // so a reformatted query has the same digest.
    let digest = queued.draft.attrs.get("query_digest").unwrap();
    assert_eq!(digest.len(), 16);
    assert_eq!(digest, &query_digest("MATCH (n) RETURN n"));
    // No attribute, subject or state holds the query text.
    for value in queued.draft.attrs.values() {
        assert!(!value.contains("MATCH"), "{value}");
    }
    assert!(queued.draft.subject.is_none());

    // A declared refusal is `refused`; any other failure is `error`.
    emit_query_event(
        &feed,
        "tenant-a",
        &call,
        &Response::err(2, "ACCESS_DENIED: no"),
    );
    emit_query_event(
        &feed,
        "tenant-a",
        &call,
        &Response::err(3, "the executor failed"),
    );
    let states: Vec<_> = (0..2)
        .map(|_| {
            feed.recv_timeout(Duration::ZERO)
                .unwrap()
                .draft
                .outcome
                .unwrap()
        })
        .collect();
    assert_eq!(states, vec!["refused", "error"]);

    // A full queue drops the event; the answer it was about is unchanged.
    let full = ObserverFeed::with_capacity(1);
    let answer = Response::ok(4, rows_payload(1));
    emit_query_event(&full, "tenant-a", &call, &answer);
    emit_query_event(&full, "tenant-a", &call, &answer);
    assert_eq!(full.len(), 1);
    assert!(answer.error.is_none());

    // A method that is not a served query has no call.
    assert!(QueryCall::of(&Method::Health).is_none());
}
