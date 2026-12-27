//! The context digest a decision seals and the prior records that share it
//! (MEDULLA-DECISION-ENGINE-R020.1.1): history is read only from the same
//! tenant and the same caller principal, inside the knob window.

use super::*;
use medulla_decision_run_types::decision::statistical::log::{EntryInputs, RecordVisibility};
use medulla_decision_types::decision::statistical::outcome::StatisticalOutcome;
use medulla_decision_types::decision::statistical::CandidatePool;
use medulla_persistence_records::decision_jobs::{encode_artifact, record_key};
use {
    medulla_decision_statistical_types::decision::record::premise::PremiseClass,
    medulla_decision_statistical_types::decision::record::premise::PremiseProvenance,
};
use {
    medulla_h_decide_base::decide::stat_log::context_digest_of,
    medulla_h_decide_base::decide::stat_log::matched_trajectories,
    medulla_h_decide_base::decide::stat_log::MatchWindow,
    medulla_h_decide_base::decide::stat_log_reader::LogReader,
};

const NOW: u64 = 1_000_000_000_000;
const WINDOW: u64 = 86_400_000;

fn reader(agent: &str, tenant: &str) -> LogReader {
    LogReader::of(&VerifiedRequestContext::verified_for_test_in_tenant(
        agent, tenant,
    ))
}

/// One executed decision of `principal`, as the log stores it.
fn history_row(
    tenant: &str,
    base: &StatisticalDecisionRecord,
    id: &str,
    principal: &str,
    context: &str,
    created_at_ms: u64,
    visibility: RecordVisibility,
) -> (String, Vec<u8>) {
    let mut record = base.clone();
    record.record_id = format!("decision:{id}");
    record.tenant_id = tenant.to_string();
    record.caller_principal = principal.to_string();
    record.created_at_ms = created_at_ms;
    record.inputs.context_digest = Some(context.to_string());
    record.outcome = StatisticalOutcome::Explored {
        option_id: "tool-a".to_string(),
        propensity: rational(1, 2),
    };
    let entry = DecisionLogEntry {
        schema_version:
            medulla_decision_run_types::decision::statistical::log::DECISION_LOG_SCHEMA_VERSION,
        visibility,
        committed_by: principal.to_string(),
        committed_at_ms: record.created_at_ms,
        record: Box::new(record.clone()),
        inputs: EntryInputs::Inline,
        approval: None,
    };
    (
        record_key(&record.record_id),
        encode_artifact(&entry).unwrap(),
    )
}

/// Log `base` as another executed decision of `principal` in `tenant`.
fn write_history(
    h: &Harness,
    tenant: &str,
    base: &StatisticalDecisionRecord,
    id: &str,
    principal: &str,
    context: &str,
    age_ms: u64,
) {
    write_history_at(h, tenant, base, id, principal, context, NOW - age_ms);
}

/// Log `base` as an executed decision of `principal` created at `created_at_ms`.
fn write_history_at(
    h: &Harness,
    tenant: &str,
    base: &StatisticalDecisionRecord,
    id: &str,
    principal: &str,
    context: &str,
    created_at_ms: u64,
) {
    let row = history_row(
        tenant,
        base,
        id,
        principal,
        context,
        created_at_ms,
        RecordVisibility::Tenant,
    );
    h.store.put_decision_artifacts(tenant, &[row]).unwrap();
}

/// Records of other contexts written before the second measurement: more than one read of the
/// whole log used to accept.
const OTHER_RECORDS: usize = 100_500;

/// The median time of a decision, of eleven.
async fn decision_time(h: &Harness, asked: &DecideRequest) -> std::time::Duration {
    let mut times = Vec::new();
    for _ in 0..11 {
        let start = std::time::Instant::now();
        decide(h, asked.clone()).await.unwrap();
        times.push(start.elapsed());
    }
    times.sort();
    times[5]
}

fn resident_bytes() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    let kib: u64 = line
        .and_then(|rest| rest.trim().split(' ').next()?.parse().ok())
        .unwrap();
    kib * 1_024
}

// spec: MEDULLA-DECISION-ENGINE-R066.5
#[tokio::test]
async fn a_decision_costs_the_same_whatever_the_log_holds() {
    let h = Harness::new().await;
    h.publish_test_component(
        "tool-a",
        AgentComponentKind::Tool,
        "web search",
        None::<&()>,
        None,
    )
    .unwrap();
    let schema_pin = h
        .publish_test_component(
            "schema",
            AgentComponentKind::FeatureSchema,
            "features",
            Some(&schema()),
            None,
        )
        .unwrap();
    let policy = h.publish_policy("policy-explore", &ordinary_exploration_policy());
    let asked = request(
        &schema_pin,
        None,
        DecisionPolicyRef::Pinned { component: policy },
        QuestionSafety::Ordinary,
    );
    let digest = context_digest_of(&asked.question.question_id, asked.params.as_slice());
    let base = decide(&h, asked.clone()).await.unwrap().records.as_slice()[0].clone();
    let mine = reader("decider", TENANT);
    let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();

    // Two of mine in this context, and a newer one I may not see.
    for (id, age) in [("mine-1", 3_000), ("mine-2", 2_000)] {
        write_history_at(&h, TENANT, &base, id, &mine.principal, &digest, now - age);
    }
    let hidden = history_row(
        TENANT,
        &base,
        "hidden",
        &mine.principal,
        &digest,
        now - 1_000,
        RecordVisibility::Principal {
            principal: "somebody-else".to_string(),
        },
    );
    h.store.put_decision_artifacts(TENANT, &[hidden]).unwrap();
    let matched = |most| -> Vec<String> {
        let window = MatchWindow {
            now_ms: now,
            window_ms: WINDOW,
            max_matched: most,
        };
        matched_trajectories(&h.store, &mine, &digest, window)
            .unwrap()
            .into_iter()
            .map(|found| found.record_id)
            .collect()
    };
    // The one that is not shown takes no place.
    assert_eq!(matched(2), ["decision:mine-1", "decision:mine-2"]);
    assert_eq!(matched(1), ["decision:mine-2"]);

    let small = decision_time(&h, &asked).await;
    for batch in 0..OTHER_RECORDS / 1_500 {
        let rows: Vec<(String, Vec<u8>)> = (0..1_500)
            .map(|n| {
                history_row(
                    TENANT,
                    &base,
                    &format!("other-{batch}-{n}"),
                    &mine.principal,
                    &format!("sha256:other-{}", n % 7),
                    now - 500,
                    RecordVisibility::Tenant,
                )
            })
            .collect();
        h.store.put_decision_artifacts(TENANT, &rows).unwrap();
    }
    let large = decision_time(&h, &asked).await;
    assert!(
        large <= small * 2 + std::time::Duration::from_millis(5),
        "a decision took {small:?} over a small log and {large:?} over a large one"
    );
    assert_eq!(matched(2), ["decision:mine-1", "decision:mine-2"]);

    // The list answers its page over the same log, says that more follows and holds no log.
    // One walk before it fills the cache of the storage file, which has a size of its own.
    let walked = h.store.decision_rows(TENANT, "").map(Result::unwrap);
    assert!(walked.count() > OTHER_RECORDS);
    let before = resident_bytes();
    let page = medulla_h_decide_runlog::decide::stat_decision_reads::list(
        &h.store,
        &mine,
        &medulla_h_decide_runlog::decide::stat_decision_reads::ListFilter {
            question_kind: None,
            resolution_kind: None,
            from_ms: None,
            to_ms: None,
            limit: 10,
            cursor: None,
        },
    )
    .unwrap();
    let grown = resident_bytes().saturating_sub(before);
    assert_eq!(page.records.len(), 10);
    assert!(page.next_cursor.is_some());
    println!("decide {small:?} -> {large:?}; the list grew the process by {grown} bytes");
    assert!(
        grown < 64 << 20,
        "the list grew the process by {grown} bytes"
    );
}

// spec: MEDULLA-DECISION-ENGINE-R020.1.1
#[tokio::test]
async fn only_same_principal_history_matches() {
    let h = Harness::new().await;
    h.publish_test_component(
        "tool-a",
        AgentComponentKind::Tool,
        "web search",
        None::<&()>,
        None,
    )
    .unwrap();
    let schema_pin = h
        .publish_test_component(
            "schema",
            AgentComponentKind::FeatureSchema,
            "features",
            Some(&schema()),
            None,
        )
        .unwrap();
    let asked = request(
        &schema_pin,
        None,
        DecisionPolicyRef::Default,
        QuestionSafety::Ordinary,
    );
    let batch = decide(&h, asked.clone()).await.unwrap();
    let base = batch.records.as_slice()[0].clone();

    // The sealed digest is the question and its name-sorted params.
    let digest = context_digest_of(&asked.question.question_id, asked.params.as_slice());
    assert_eq!(base.inputs.context_digest.as_deref(), Some(digest.as_str()));
    let mut reversed = asked.params.as_slice().to_vec();
    reversed.reverse();
    assert_eq!(
        context_digest_of(&asked.question.question_id, &reversed),
        digest,
        "parameter order never changes the context"
    );
    assert_ne!(
        context_digest_of("route.other", asked.params.as_slice()),
        digest
    );
    let premise = base
        .premises
        .iter()
        .find(|p| p.fact == "context_digest")
        .expect("the context digest is a named premise");
    assert_eq!(premise.subject, digest);
    assert_eq!(premise.class, PremiseClass::Definition);
    assert_eq!(
        premise.provenance,
        PremiseProvenance::Request {
            field: "params".to_string()
        }
    );

    let mine = reader("decider", TENANT);
    let stranger = reader("stranger", TENANT);
    let other_tenant = reader("decider", "tenant-b");
    write_history(
        &h,
        TENANT,
        &base,
        "mine-new",
        &mine.principal,
        &digest,
        1_000,
    );
    write_history(
        &h,
        TENANT,
        &base,
        "mine-old",
        &mine.principal,
        &digest,
        2_000,
    );
    write_history(
        &h,
        TENANT,
        &base,
        "mine-stale",
        &mine.principal,
        &digest,
        WINDOW * 2,
    );
    write_history(
        &h,
        TENANT,
        &base,
        "mine-other-context",
        &mine.principal,
        "sha256:other",
        1_000,
    );
    write_history(
        &h,
        TENANT,
        &base,
        "strangers",
        &stranger.principal,
        &digest,
        1_000,
    );
    write_history(
        &h,
        "tenant-b",
        &base,
        "foreign",
        &other_tenant.principal,
        &digest,
        1_000,
    );

    let window = |max_matched| MatchWindow {
        now_ms: NOW,
        window_ms: WINDOW,
        max_matched,
    };
    let ids = |reader: &LogReader, max| -> Vec<String> {
        matched_trajectories(&h.store, reader, &digest, window(max))
            .unwrap()
            .into_iter()
            .map(|m| m.record_id)
            .collect()
    };
    // Same context, same principal, inside the window: both, with the option.
    assert_eq!(ids(&mine, 256), ["decision:mine-new", "decision:mine-old"]);
    let first = matched_trajectories(&h.store, &mine, &digest, window(256)).unwrap();
    assert!(first.iter().all(|m| m.option_id == "tool-a"));
    // The cap keeps the newest.
    assert_eq!(ids(&mine, 1), ["decision:mine-new"]);
    // A foreign principal never sees mine, and a foreign tenant never sees
    // either tenant-a principal's records.
    assert_eq!(ids(&stranger, 256), ["decision:strangers"]);
    assert_eq!(ids(&other_tenant, 256), ["decision:foreign"]);
}

fn pool_of(record: &StatisticalDecisionRecord) -> &CandidatePool {
    record
        .inputs
        .exploration
        .as_ref()
        .expect("an exploring policy seals its draw")
        .pool
        .as_ref()
        .expect("the draw seals the candidate pool")
}

fn matrix_ids(record: &StatisticalDecisionRecord) -> Vec<String> {
    match &record.inputs.feature_matrix {
        FeatureMatrixRef::Inline { candidate_ids, .. } => candidate_ids.as_slice().to_vec(),
        other => panic!("expected an inline matrix, got {other:?}"),
    }
}

// spec: MEDULLA-DECISION-ENGINE-R020.1.2
#[tokio::test]
async fn matched_context_exploits_and_unmatched_context_may_explore() {
    let h = Harness::new().await;
    for id in ["tool-a", "tool-b"] {
        h.publish_test_component(
            id,
            AgentComponentKind::Tool,
            "web search",
            None::<&()>,
            None,
        )
        .unwrap();
    }
    let schema_pin = h
        .publish_test_component(
            "schema",
            AgentComponentKind::FeatureSchema,
            "features",
            Some(&schema()),
            None,
        )
        .unwrap();
    let policy_pin = h.publish_policy("policy-explore", &ordinary_exploration_policy());
    let pinned = DecisionPolicyRef::Pinned {
        component: policy_pin,
    };
    let asked = request(&schema_pin, None, pinned.clone(), QuestionSafety::Ordinary);
    let digest = context_digest_of(&asked.question.question_id, asked.params.as_slice());

    // No history: the exploitation pool is empty, the budget is unchanged and
    // (fraction 1/1) the decision explores over every visible option.
    let first = decide(&h, asked.clone()).await.unwrap();
    let first = first.records.as_slice()[0].clone();
    assert!(matches!(first.outcome, StatisticalOutcome::Explored { .. }));
    let pool = pool_of(&first);
    assert_eq!(pool.context_digest, digest);
    assert!(pool.exploitation.is_empty() && pool.matched_records.is_empty());
    assert_eq!(pool.exploration, ["tool-a", "tool-b"]);
    assert_eq!(matrix_ids(&first), ["tool-a", "tool-b"]);
    assert!(first
        .premises
        .iter()
        .all(|p| !p.fact.starts_with("matched_record:")));

    // A strange principal's history in the same context never gates it.
    let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    write_history_at(
        &h,
        TENANT,
        &first,
        "strangers",
        "stranger",
        &digest,
        now - 1_000,
    );
    let still = decide(&h, asked.clone()).await.unwrap().records.as_slice()[0].clone();
    assert!(matches!(still.outcome, StatisticalOutcome::Explored { .. }));
    assert!(pool_of(&still).exploitation.is_empty());

    // The caller's own executed record in the same context makes its option
    // the exploitation pool: exploration is forced off and ranking is
    // restricted to that pool.
    let mine = reader("decider", TENANT);
    write_history_at(
        &h,
        TENANT,
        &first,
        "mine",
        &mine.principal,
        &digest,
        now - 1_000,
    );
    let matched = decide(&h, asked.clone()).await.unwrap().records.as_slice()[0].clone();
    assert!(
        !matches!(matched.outcome, StatisticalOutcome::Explored { .. }),
        "a non-empty exploitation pool never explores: {:?}",
        matched.outcome
    );
    let pool = pool_of(&matched);
    assert_eq!(pool.exploitation, ["tool-a"]);
    assert_eq!(pool.exploration, ["tool-b"]);
    assert_eq!(pool.matched_records, ["decision:mine"]);
    assert_eq!(matrix_ids(&matched), ["tool-a"]);
    let premise = matched
        .premises
        .iter()
        .find(|p| p.fact == "matched_record:decision:mine")
        .expect("each match is a premise");
    assert_eq!(premise.class, PremiseClass::Observation);
    assert_eq!(
        premise.provenance,
        PremiseProvenance::Observation {
            evaluation_id: "decision:mine".to_string()
        }
    );

    // An unmatched context (another parameter value) may explore again.
    let mut other = asked.clone();
    let mut params = other.params.as_slice().to_vec();
    params
        .iter_mut()
        .find(|p| p.name == "query")
        .expect("the request names a query")
        .value = TypedValue::Text("something else entirely".to_string());
    other.params = BoundedVec::new(params).unwrap();
    let unmatched = decide(&h, other).await.unwrap().records.as_slice()[0].clone();
    assert!(matches!(
        unmatched.outcome,
        StatisticalOutcome::Explored { .. }
    ));
    let pool = pool_of(&unmatched);
    assert!(pool.exploitation.is_empty() && pool.matched_records.is_empty());
    assert_eq!(pool.exploration, ["tool-a", "tool-b"]);
}
