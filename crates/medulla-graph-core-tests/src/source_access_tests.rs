//! The source access gate: who reads a governed record, and until when.

use medulla_graph_row_rules::rls::*;
use serde_json::json;

fn blob(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).unwrap()
}

fn no_groups() -> std::sync::Arc<SourceGroups> {
    std::sync::Arc::new(SourceGroups::default())
}

// spec: MEDULLA-IDENTITY-R944
#[test]
fn a_kept_answer_ends_with_the_last_moment_the_gate_admits() {
    let row = |classification: &str, synced: serde_json::Value| {
        blob(json!({
            "source_access_public": true,
            "source_classification": classification,
            (SOURCE_ACL_SYNCED_KEY): synced,
        }))
    };
    let stored = row("restricted", json!(5_000));
    let ends = source_access_ends_at_ms(&stored, 10).unwrap();
    let access = source_access(&stored).unwrap();
    assert!(verdict_at(&access, ends - 1).allows());
    assert!(!verdict_at(&access, ends).allows());
    assert_eq!(
        source_access_ends_at_ms(&row("internal", json!(5_000)), 10),
        None
    );
    assert_eq!(
        source_access_ends_at_ms(&row("restricted", json!(null)), 10),
        None
    );
    assert_eq!(
        source_access_ends_at_ms(&blob(json!({"name": "x"})), 10),
        None
    );
}

fn verdict_at(access: &SourceAccess, now_ms: u64) -> SourceAccessVerdict {
    source_access_verdict(access, "anyone", &[], &mut no_groups, now_ms, 10)
}

fn verdict(
    access: &SourceAccess,
    principal: &str,
    roles: &[&str],
    groups: &SourceGroups,
    now_ms: u64,
) -> SourceAccessVerdict {
    let roles: Vec<String> = roles.iter().map(|r| r.to_string()).collect();
    let shared = std::sync::Arc::new(groups.clone());
    source_access_verdict(
        access,
        principal,
        &roles,
        &mut || shared.clone(),
        now_ms,
        3_600,
    )
}

#[test]
fn non_source_nodes_carry_no_access() {
    assert!(source_access(&blob(json!({"name": "x"}))).is_none());
}

#[test]
fn principal_role_and_group_match_and_others_do_not() {
    let access = source_access(&blob(json!({
        "source_access_public": false,
        "source_access_read_roles": ["alice", "auditor", "group:eng"],
        (BROUGHT_IN_BY_KEY): "wiki",
    })))
    .unwrap();
    let groups = SourceGroups::from_nodes(
        [blob(
            json!({"group_id": "eng", "members": ["carol"], (BROUGHT_IN_BY_KEY): "wiki"}),
        )]
        .iter()
        .map(Vec::as_slice),
        &|_| false,
    );
    assert!(verdict(&access, "alice", &[], &groups, 0).allows());
    assert!(verdict(&access, "bob", &["auditor"], &groups, 0).allows());
    assert!(verdict(&access, "carol", &[], &groups, 0).allows());
    assert_eq!(
        verdict(&access, "dave", &["reader"], &groups, 0),
        SourceAccessVerdict::NotListed
    );
    // A member removed from the group is denied on the next read.
    let emptied = SourceGroups::from_nodes(
        [blob(
            json!({"group_id": "eng", "members": [], (BROUGHT_IN_BY_KEY): "wiki"}),
        )]
        .iter()
        .map(Vec::as_slice),
        &|_| false,
    );
    assert!(!verdict(&access, "carol", &[], &emptied, 0).allows());
}

// spec: MEDULLA-IDENTITY-R944
#[test]
fn a_group_counts_for_the_records_of_who_brought_it_in() {
    let groups = SourceGroups::from_nodes(
        [
            json!({"group_id": "eng", "members": ["carol"], (BROUGHT_IN_BY_KEY): "wiki"}),
            json!({"group_id": "eng", "members": ["mallory"], (BROUGHT_IN_BY_KEY): "mallory"}),
            json!({"group_id": "eng", "members": ["root"], (BROUGHT_IN_BY_KEY): "engine"}),
            json!({"group_id": "eng", "members": ["nameless"]}),
            json!({
                "group_id": "eng", "members": ["owned"],
                (BROUGHT_IN_BY_KEY): "wiki", "_owner_id": "owned",
            }),
        ]
        .map(blob)
        .iter()
        .map(Vec::as_slice),
        &|agent| agent == "engine",
    );
    let reads = |bringer: serde_json::Value, reader: &str| {
        let access = source_access(&blob(json!({
            "source_access_public": false,
            "source_access_read_roles": ["group:eng"],
            (BROUGHT_IN_BY_KEY): bringer,
        })))
        .unwrap();
        verdict(&access, reader, &[], &groups, 0).allows()
    };
    assert!(reads(json!("wiki"), "carol") && reads(json!("mallory"), "mallory"));
    for bringer in [json!("wiki"), json!("mallory"), json!(null)] {
        assert!(reads(bringer.clone(), "root"), "{bringer}");
        assert!(!reads(bringer.clone(), "nameless") && !reads(bringer, "owned"));
    }
    assert!(!reads(json!("wiki"), "mallory") && !reads(json!("mallory"), "carol"));
    assert!(!reads(json!(null), "carol") && !reads(json!(null), "mallory"));
}

#[test]
fn public_record_allows_and_group_index_is_built_only_on_demand() {
    let access = source_access(&blob(json!({"source_access_public": true}))).unwrap();
    let mut built = false;
    let verdict = source_access_verdict(
        &access,
        "anyone",
        &[],
        &mut || {
            built = true;
            no_groups()
        },
        0,
        3_600,
    );
    assert!(verdict.allows());
    assert!(!built);
}

#[test]
fn stale_restricted_record_fails_closed_but_stale_internal_does_not() {
    let restricted = source_access(&blob(json!({
        "source_access_public": false,
        "source_access_read_roles": ["alice"],
        "source_classification": "restricted",
        "acl_synced_at_ms": 1_000,
    })))
    .unwrap();
    let groups = SourceGroups::default();
    let now = 1_000 + 3_601_000;
    assert_eq!(
        verdict(&restricted, "alice", &[], &groups, now),
        SourceAccessVerdict::AclStale
    );
    assert!(verdict(&restricted, "alice", &[], &groups, 1_000 + 3_600_000).allows());
    let internal = source_access(&blob(json!({
        "source_access_public": false,
        "source_access_read_roles": ["alice"],
        "source_classification": "internal",
        "acl_synced_at_ms": 1_000,
    })))
    .unwrap();
    assert!(verdict(&internal, "alice", &[], &groups, now).allows());
}
