//! `Method::RevisionProposalList` served by its handler
//! (MEDULLA-DECISION-ENGINE-R817): the list is the verified tenant's own rows in
//! creation order, paged by cursor, never above the registry page ceiling, and
//! a malformed cursor refuses by name.

use medulla_decision_outcome_types::decision::promotion::RevisionStage;
use medulla_decision_outcome_types::decision::revision_list::{
    ProgressState, RevisionKeys, RevisionProposalListRequest, RevisionProposalPage, RevisionRow,
};
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

use medulla_h_decide_stat_tests::decide::stat_tests::*;
use {
    medulla_h_decide_base::decide::stat_proposals::handle_revision_proposal_list,
    medulla_h_decide_base::decide::stat_proposals::{record_revision, record_revision_keys},
};

const OTHER: &str = "tenant-other";

fn row(id: &str, created_ms: u64, stage: RevisionStage) -> RevisionRow {
    RevisionRow {
        id: id.to_string(),
        subject_kind: "program".to_string(),
        subject_ref: "p1".to_string(),
        stage,
        digest: format!("sha256:{id}"),
        evaluation_receipt_id: Some(format!("receipt:{id}")),
        created_ms,
        author: "principal:a".to_string(),
    }
}

async fn list(
    h: &Harness,
    tenant: &str,
    cursor: Option<String>,
    limit: Option<u32>,
) -> Result<RevisionProposalPage, String> {
    let verified = VerifiedRequestContext::verified_for_test_in_tenant("reader", tenant);
    decode(
        handle_revision_proposal_list(
            &h.state,
            7,
            "default",
            &verified,
            RevisionProposalListRequest { cursor, limit },
        )
        .await,
    )
}

/// Verifies MEDULLA-DECISION-ENGINE-R817: the list is tenant scoped and paged.
// spec: MEDULLA-DECISION-ENGINE-R817
#[tokio::test]
async fn list_is_tenant_scoped_and_paged() {
    let h = Harness::new().await;
    for (id, at) in [("c", 30), ("a", 10), ("b", 20)] {
        record_revision(&h.store, TENANT, &row(id, at, RevisionStage::Evaluated)).unwrap();
    }
    record_revision(&h.store, OTHER, &row("x", 15, RevisionStage::Draft)).unwrap();

    // Creation order, whatever the write order was.
    let all = list(&h, TENANT, None, None).await.unwrap();
    let ids: Vec<&str> = all.rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c"]);
    assert_eq!(all.next_cursor, None);
    assert_eq!(
        all.rows[0].evaluation_receipt_id.as_deref(),
        Some("receipt:a")
    );

    // A page of two resumes after its cursor and ends without one.
    let first = list(&h, TENANT, None, Some(2)).await.unwrap();
    assert_eq!(first.rows.len(), 2);
    let cursor = first.next_cursor.clone().expect("more rows follow");
    let second = list(&h, TENANT, Some(cursor.clone()), Some(2))
        .await
        .unwrap();
    assert_eq!(second.rows.len(), 1);
    assert_eq!(second.rows[0].id, "c");
    assert_eq!(second.next_cursor, None);

    // The other tenant sees only its own row, and the first tenant's cursor
    // resumes inside its own rows, never the first tenant's.
    let other = list(&h, OTHER, None, None).await.unwrap();
    assert_eq!(other.rows.len(), 1);
    assert_eq!(other.rows[0].id, "x");
    let other_resumed = list(&h, OTHER, Some(cursor), None).await.unwrap();
    assert!(other_resumed.rows.is_empty());

    // A tenant with no rows reads an empty page.
    assert!(list(&h, "tenant-none", None, None)
        .await
        .unwrap()
        .rows
        .is_empty());
}

/// Verifies MEDULLA-DECISION-ENGINE-R817: a malformed cursor refuses by name.
// spec: MEDULLA-DECISION-ENGINE-R817
#[tokio::test]
async fn malformed_cursor_refuses_by_name() {
    let h = Harness::new().await;
    for bad in ["", "x", "12:a", "00000000000000000005:"] {
        let refused = list(&h, TENANT, Some(bad.to_string()), None).await;
        assert!(
            refused.unwrap_err().starts_with("PROPOSAL_CURSOR_INVALID"),
            "{bad}"
        );
    }
}

/// Verifies MEDULLA-DECISION-ENGINE-R817: a new champion retires the subject's
/// previous champion row, and the list shows both with their stages.
// spec: MEDULLA-DECISION-ENGINE-R817
#[tokio::test]
async fn new_champion_retires_the_previous_one() {
    let h = Harness::new().await;
    record_revision(&h.store, TENANT, &row("old", 10, RevisionStage::Champion)).unwrap();
    record_revision(&h.store, TENANT, &row("new", 20, RevisionStage::Champion)).unwrap();
    let all = list(&h, TENANT, None, None).await.unwrap();
    let stages: Vec<(&str, RevisionStage)> =
        all.rows.iter().map(|r| (r.id.as_str(), r.stage)).collect();
    assert_eq!(
        stages,
        [
            ("old", RevisionStage::Retired),
            ("new", RevisionStage::Champion)
        ]
    );
}

/// Verifies MEDULLA-DECISION-ENGINE-R817: a request limit above the registry
/// ceiling is held to it, and a zero limit still returns one row.
// spec: MEDULLA-DECISION-ENGINE-R817
#[tokio::test]
async fn limit_is_held_to_the_registry_ceiling() {
    let h = Harness::new().await;
    let ceiling =
        medulla_server_api_knob_config::knob_config::knobs().revision_proposals_page_limit;
    for at in 1..=(ceiling + 1) {
        record_revision(
            &h.store,
            TENANT,
            &row(&format!("r{at:05}"), at, RevisionStage::Draft),
        )
        .unwrap();
    }
    let page = list(&h, TENANT, None, Some(u32::MAX)).await.unwrap();
    assert_eq!(page.rows.len() as u64, ceiling);
    assert!(page.next_cursor.is_some());
    let one = list(&h, TENANT, None, Some(0)).await.unwrap();
    assert_eq!(one.rows.len(), 1);
}

const EVIDENCE_GRAPH: &str = "evidence";

fn run_trace(technique: &str, arm: &str, config: &str, start: u64, end: u64) -> serde_json::Value {
    serde_json::json!({
        "node_type": "RunTrace",
        "techniqueId": technique,
        "armId": arm,
        "configDigest": config,
        "startedAtMs": start,
        "completedAtMs": end,
    })
}

/// Verifies MEDULLA-DECISION-ENGINE-R817.1: a row names the readable runs measured under its
/// keys, their trace digests in the same order, its progress, coverage and metric window.
// spec: MEDULLA-DECISION-ENGINE-R817.1
#[tokio::test]
async fn rows_carry_runs_traces_progress_and_metric_keys() {
    let h = Harness::with_isolation(medulla_server_api::state::ServerState::test_isolation(
        "reader",
    ))
    .await;
    let core = {
        let mut guard = h.state.write().await;
        guard
            .registry
            .create_graph(
                EVIDENCE_GRAPH,
                medulla_protocol_types_result_contract::support_04::GraphType::Team,
                None,
            )
            .unwrap();
        guard.registry.get(EVIDENCE_GRAPH).unwrap().core.clone()
    };
    for (id, props) in [
        ("run:b", run_trace("rerank", "a", "sha256:1", 200, 300)),
        ("run:a", run_trace("rerank", "a", "sha256:2", 100, 150)),
        ("run:other", run_trace("rerank", "b", "sha256:1", 1, 2)),
        ("span:x", serde_json::json!({"node_type": "Span"})),
    ] {
        core.add_node(id.to_string(), rmp_serde::to_vec_named(&props).unwrap());
    }
    core.mark_dirty();

    // `measured` names technique and arm (two runs match), `waiting` names a key no run holds,
    // and `plain` names no measurement at all.
    for (id, at, receipt) in [
        ("measured", 10, Some("receipt:measured".to_string())),
        ("waiting", 20, None),
        ("plain", 30, None),
    ] {
        let mut revision = row(id, at, RevisionStage::Evaluated);
        revision.evaluation_receipt_id = receipt;
        record_revision(&h.store, TENANT, &revision).unwrap();
    }
    record_revision_keys(
        &h.store,
        TENANT,
        "measured",
        &RevisionKeys {
            revision: 4,
            technique: Some("rerank".into()),
            arm: Some("a".into()),
            config_digest: None,
            expected_runs: 3,
        },
    )
    .unwrap();
    record_revision_keys(
        &h.store,
        TENANT,
        "waiting",
        &RevisionKeys {
            revision: 1,
            technique: Some("absent".into()),
            arm: None,
            config_digest: None,
            expected_runs: 2,
        },
    )
    .unwrap();

    let verified = VerifiedRequestContext::verified_for_test_in_tenant("reader", TENANT);
    let page: RevisionProposalPage = decode(
        handle_revision_proposal_list(
            &h.state,
            7,
            EVIDENCE_GRAPH,
            &verified,
            RevisionProposalListRequest::default(),
        )
        .await,
    )
    .unwrap();
    let by_id = |id: &str| page.rows.iter().find(|r| r.id == id).unwrap();

    let measured = by_id("measured");
    assert_eq!(measured.revision, 4);
    assert_eq!(measured.technique.as_deref(), Some("rerank"));
    assert_eq!(measured.arm.as_deref(), Some("a"));
    assert_eq!(measured.config_digest, None);
    assert_eq!(measured.source_run_ids, ["run:a", "run:b"]);
    assert_eq!(measured.trace_digests.len(), 2);
    assert!(measured
        .trace_digests
        .iter()
        .all(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())));
    assert_ne!(measured.trace_digests[0], measured.trace_digests[1]);
    assert_eq!(measured.coverage.expected_runs, 3);
    assert_eq!(measured.coverage.recorded_runs, 2);
    assert_eq!(measured.coverage.missing_runs, 1);
    let window = measured.metric_window.unwrap();
    assert_eq!((window.start_ms, window.end_ms), (100, 300));
    // The row carries an evaluation receipt id, so it reads as evaluated.
    assert_eq!(measured.progress_state, ProgressState::Evaluated);
    assert!(measured.schema_revision >= 1);

    let waiting = by_id("waiting");
    assert!(waiting.source_run_ids.is_empty() && waiting.trace_digests.is_empty());
    assert_eq!(waiting.progress_state, ProgressState::AwaitingRuns);
    assert_eq!(
        (
            waiting.coverage.recorded_runs,
            waiting.coverage.missing_runs
        ),
        (0, 2)
    );
    assert_eq!(waiting.metric_window, None);

    let plain = by_id("plain");
    assert!(plain.source_run_ids.is_empty());
    assert_eq!(plain.coverage.expected_runs, 0);
    assert_eq!(plain.revision, 0);
}
