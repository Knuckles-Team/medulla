//! The tenant observer event log against a real shard file: append and list by kind, the
//! retention trim, an expired cursor, tenant isolation, the bounds of one event and the feed
//! (MEDULLA-IDENTITY-R023.16).

use medulla_protocol_types_result_contract::result_contract::observer::{
    ObserverDraft, ObserverKind,
};
use medulla_store::redb_store::observer_log::{
    append_committed, list, ObserverFeed, CURSOR_EXPIRED,
};
use medulla_store::redb_store::shard::Shard;

fn open(dir: &std::path::Path) -> Shard {
    Shard::open(&dir.join("graph-0.redb")).unwrap()
}

fn draft(kind: ObserverKind, state: &str) -> ObserverDraft {
    ObserverDraft {
        kind,
        subject: Some(format!("urn:event:{state}")),
        outcome: Some(state.to_string()),
        refusal: None,
        attrs: Default::default(),
    }
}

#[test]
fn append_lists_by_kind_trims_to_retention_and_expires_cursors() {
    let dir = tempfile::tempdir().unwrap();
    let shard = open(dir.path());
    // Five events of two kinds: sequences run from 1 in append order.
    for (index, kind) in [
        ObserverKind::Query,
        ObserverKind::Decision,
        ObserverKind::Query,
        ObserverKind::Alert,
        ObserverKind::Query,
    ]
    .into_iter()
    .enumerate()
    {
        let seq = append_committed(
            &shard,
            "tenant-a",
            &draft(kind, "ok"),
            1_000 + index as u64,
            1000,
        )
        .unwrap();
        assert_eq!(seq, index as u64 + 1);
    }
    let all = list(&shard, "tenant-a", None, None, 200).unwrap();
    assert_eq!(
        all.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5]
    );
    assert_eq!(all.next_after_seq, None);
    assert_eq!(all.events[0].at_ms, 1_000);
    // A kind filter keeps only those kinds, in order, and pages resume after a sequence.
    let queries = list(&shard, "tenant-a", Some(&[ObserverKind::Query]), None, 2).unwrap();
    assert_eq!(
        queries.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![1, 3]
    );
    assert_eq!(queries.next_after_seq, Some(3));
    let rest = list(&shard, "tenant-a", Some(&[ObserverKind::Query]), Some(3), 2).unwrap();
    assert_eq!(
        rest.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![5]
    );
    // One tenant's events never list for another.
    assert!(list(&shard, "tenant-b", None, None, 200)
        .unwrap()
        .events
        .is_empty());
    assert_eq!(
        append_committed(
            &shard,
            "tenant-b",
            &draft(ObserverKind::Alert, "ok"),
            1,
            1000
        )
        .unwrap(),
        1
    );
    assert_eq!(
        list(&shard, "tenant-a", None, None, 200)
            .unwrap()
            .events
            .len(),
        5
    );
    // Retention keeps the newest events; the trim is done by the append.
    for index in 0..5 {
        append_committed(
            &shard,
            "tenant-c",
            &draft(ObserverKind::Admission, "ok"),
            index,
            3,
        )
        .unwrap();
    }
    let kept = list(&shard, "tenant-c", None, None, 200).unwrap();
    assert_eq!(
        kept.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![3, 4, 5]
    );
    // A cursor at the edge of the retained log lists; one older refuses and names the first
    // retained sequence.
    assert_eq!(
        list(&shard, "tenant-c", None, Some(2), 200)
            .unwrap()
            .events
            .len(),
        3
    );
    let expired = list(&shard, "tenant-c", None, Some(1), 200).unwrap_err();
    assert!(expired.starts_with(CURSOR_EXPIRED), "{expired}");
    assert!(expired.contains('3'), "{expired}");
}

#[test]
fn an_event_outside_the_bounds_is_refused_before_it_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let shard = open(dir.path());
    let mut secret = draft(ObserverKind::Alert, "ok");
    secret.attrs.insert("api_token".into(), "x".into());
    let long = ObserverDraft {
        subject: Some("u".repeat(513)),
        ..draft(ObserverKind::Alert, "ok")
    };
    let bad_state = draft(ObserverKind::Alert, "Not A Token");
    let mut wide = draft(ObserverKind::Alert, "ok");
    for index in 0..17 {
        wide.attrs.insert(format!("k{index}"), "v".into());
    }
    let mut big_value = draft(ObserverKind::Alert, "ok");
    big_value.attrs.insert("note".into(), "v".repeat(257));
    for refused in [secret, long, bad_state, wide, big_value] {
        let error = append_committed(&shard, "tenant-a", &refused, 1, 1000).unwrap_err();
        assert!(error.starts_with("INVALID_ARGUMENT"), "{error}");
    }
    assert!(list(&shard, "tenant-a", None, None, 200)
        .unwrap()
        .events
        .is_empty());
}

#[test]
fn a_full_feed_drops_the_new_event_and_never_blocks() {
    let feed = ObserverFeed::with_capacity(2);
    assert!(feed.try_send("tenant-a", draft(ObserverKind::Query, "ok")));
    assert!(feed.try_send("tenant-a", draft(ObserverKind::Query, "ok")));
    assert!(!feed.try_send("tenant-a", draft(ObserverKind::Decision, "ok")));
    assert_eq!(feed.len(), 2);
    let first = feed.recv_timeout(std::time::Duration::ZERO).unwrap();
    assert_eq!(first.draft.kind, ObserverKind::Query);
    assert!(feed.try_send("tenant-a", draft(ObserverKind::Alert, "ok")));
    let out = medulla_kernel::metrics::process().render();
    assert!(
        !cfg!(feature = "metrics")
            || out.contains("medulla_observer_dropped_total{kind=\"decision\"} 1"),
        "{out}"
    );
}
