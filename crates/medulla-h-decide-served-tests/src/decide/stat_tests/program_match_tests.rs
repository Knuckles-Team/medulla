//! MEDULLA-DECISION-ENGINE-R135.17.1: the replay row of a stored program is committed through
//! `DecisionLog`, stored once under its key, stamped with the engine time and the committer.

use super::*;
use medulla_decision_statistical_types::decision::run_governance::RunOutcome;
use medulla_decision_types::decision::record::ResolutionKind;
use medulla_decision_types::decision::statistical::StatisticalOutcome;
use medulla_persistence_records::decision_jobs::decode_artifact;
use medulla_types::evidence_class::EvidenceClass;
use {
    medulla_decision_program_types::decision::program_store::program_node_id,
    medulla_decision_program_types::decision::program_store::RunRecord,
    medulla_decision_program_types::decision::program_store::RunRecordStored,
    medulla_decision_program_types::decision::program_store::StoredRun,
};
use {
    medulla_decision_program_types::decision::program_store::semantic::match_key,
    medulla_decision_program_types::decision::program_store::semantic::phrasing_node_id,
    medulla_decision_program_types::decision::program_store::semantic::MatchKind,
    medulla_decision_program_types::decision::program_store::semantic::ProgramCandidates,
    medulla_decision_program_types::decision::program_store::semantic::ProgramMatch,
    medulla_decision_program_types::decision::program_store::semantic::ProgramMatchIndex,
    medulla_decision_program_types::decision::program_store::semantic::ProgramPhrasing,
};
use {
    medulla_decision_statistical_types::decision::program_store::replay::replay_key,
    medulla_decision_statistical_types::decision::program_store::replay::ProgramReplay,
    medulla_decision_statistical_types::decision::program_store::replay::ReplayOutcome,
    medulla_decision_statistical_types::decision::program_store::replay::REPLAY_SCHEMA_VERSION,
};

use medulla_decision_program_types::decision::program_store::TraceSource;
use {
    medulla_h_decide_stat_tests::decide::stat_tests::program_store_tests::commit_op,
    medulla_h_decide_stat_tests::decide::stat_tests::program_store_tests::lookup_request,
    medulla_h_decide_stat_tests::decide::stat_tests::program_store_tests::own_of,
    medulla_h_decide_stat_tests::decide::stat_tests::program_store_tests::trace,
    medulla_h_decide_stat_tests::decide::stat_tests::program_store_tests::Fixture,
    medulla_h_decide_stat_tests::decide::stat_tests::program_store_tests::GRAPH,
};

fn replay(outcome: ReplayOutcome) -> ProgramReplay {
    ProgramReplay {
        schema_version: REPLAY_SCHEMA_VERSION,
        run_id: "run-7".into(),
        task_signature: "summarize-report".into(),
        decision_record_digest: "ab".repeat(32),
        outcome,
        program_digest: Some("cd".repeat(32)),
        failed_step: None,
        refusal_code: None,
    }
}

async fn commit(h: &Harness, who: &str, replay: ProgramReplay) -> Result<RunRecordStored, String> {
    let verified = VerifiedRequestContext::verified_for_test_in_tenant(who, TENANT);
    decode::<RunRecordStored>(
        medulla_h_decide::decide::log::handle_decision_log(
            &h.state,
            9,
            &verified,
            DecisionLogOp::RunRecord {
                tenant_id: TENANT.to_string(),
                record: RunRecord::ProgramReplay { replay },
            },
        )
        .await,
    )
}

// spec: MEDULLA-DECISION-ENGINE-R135.17.1
#[tokio::test]
async fn replay_row_is_stored_once() {
    let h = Harness::new().await;
    let first = commit(&h, "decider", replay(ReplayOutcome::Hit))
        .await
        .unwrap();
    assert_eq!(
        first.key,
        replay_key(&own_of(TENANT, "summarize-report"), "run-7")
    );
    assert!(!first.replayed);
    let StoredRun::ProgramReplay { replay: stored } = &first.stored else {
        panic!("a replay row, got {:?}", first.stored);
    };
    assert_eq!(stored.replay, replay(ReplayOutcome::Hit));
    assert!(
        stored.recorded_at_ms > 0,
        "the engine time, not the caller's"
    );
    assert_eq!(
        stored.principal,
        VerifiedRequestContext::verified_for_test_in_tenant("decider", TENANT)
            .principal_persistence_id()
    );
    let bytes = h.store.decision_artifact(TENANT, &first.key).unwrap();
    assert!(bytes.is_some(), "one decision artifact");

    // A retry with equal content answers the stored row.
    let again = commit(&h, "decider", replay(ReplayOutcome::Hit))
        .await
        .unwrap();
    assert!(again.replayed);
    assert_eq!(again.stored, first.stored);

    // Other content under the key refuses IDEMPOTENCY_CONFLICT.
    let mut changed = replay(ReplayOutcome::Fallback);
    changed.failed_step = Some(2);
    let refused = commit(&h, "decider", changed).await.unwrap_err();
    assert!(refused.starts_with("IDEMPOTENCY_CONFLICT"), "{refused}");

    // A broken rule refuses and stores nothing.
    let mut broken = replay(ReplayOutcome::Hit);
    broken.run_id = "run-8".into();
    broken.program_digest = None;
    let refused = commit(&h, "decider", broken).await.unwrap_err();
    assert!(refused.starts_with("PARAMETER_INVALID"), "{refused}");
    assert!(refused.contains("REPLAY_RECORD_INVALID"), "{refused}");
    let key = replay_key(&own_of(TENANT, "summarize-report"), "run-8");
    assert!(h.store.decision_artifact(TENANT, &key).unwrap().is_none());
}

fn run_rows(h: &Harness) -> usize {
    h.store
        .decision_rows(TENANT, "run_record/")
        .collect::<Result<Vec<_>, String>>()
        .unwrap()
        .len()
}

fn with_text(mut request: DecideRequest, signature: &str, text: &str) -> DecideRequest {
    let param = |name: &str, value: &str| TypedParam {
        name: name.to_string(),
        value: TypedValue::Text(value.to_string()),
    };
    request.params = BoundedVec::new(vec![
        param("task_signature", signature),
        param("request_text", text),
        param("program_graph", GRAPH),
    ])
    .unwrap();
    request
}

// spec: MEDULLA-DECISION-ENGINE-R135.16.3
#[tokio::test]
async fn commit_writes_vectors_and_lookup_reads_them() {
    let f = Fixture::new().await;
    let run = trace("run-1", RunOutcome::Succeeded, 3, "weekly");
    f.add_trace_node(&run, "recorder").await;
    let source = TraceSource {
        graph: GRAPH.to_string(),
        node_id: format!("trace:{}", run.run_id),
    };
    let committed = commit_op(
        &f,
        DecisionLogOp::RunRecord {
            tenant_id: TENANT.to_string(),
            record: RunRecord::CompiledProgram {
                trace: run,
                policy: DecisionPolicyRef::Default,
                source,
                reusable: false,
                plan_binding: None,
                preplan_receipt: None,
                phrasings: BoundedVec::new(vec![ProgramPhrasing {
                    text: "summarize the {p0} report".into(),
                }])
                .unwrap(),
                match_threshold_micros: Some(500_000),
            },
        },
    )
    .await
    .unwrap();

    // The stored index, the phrasing node, its `phrasing_of` edge and one vector per node.
    let bytes =
        f.h.store
            .decision_artifact(TENANT, &match_key(&own_of(TENANT, "summarize-report")))
            .unwrap()
            .expect("every commit stores an index");
    let index: ProgramMatchIndex = decode_artifact(&bytes, "program match index").unwrap();
    assert_eq!(index.slots.as_slice(), ["p0"]);
    assert!(index.space_digest.is_some());
    let program_node = program_node_id(&own_of(TENANT, "summarize-report"));
    let phrasing_node = phrasing_node_id(&program_node, 0);
    assert!(f.core.get_node_properties(&phrasing_node).is_some());
    assert!(f
        .core
        .get_successors(&phrasing_node)
        .unwrap()
        .contains(&program_node));
    {
        let store = f.core.semantic_store.read();
        assert!(store.get_embedding(&program_node).is_some());
        assert!(store.get_embedding(&phrasing_node).is_some());
    }
    assert_eq!(run_rows(&f.h), 2, "the program and its index");
    assert!(!committed.replayed);

    // The semantic answer through `Decide`: a nearest phrasing, parameters bound, nothing written.
    let verified = VerifiedRequestContext::verified_for_test_in_tenant("decider", TENANT);
    let request = with_text(
        lookup_request(&f.h, None),
        "another-task",
        "summarize the weekly report",
    );
    let batch = decide(&f.h, request).await.unwrap();
    let StatisticalOutcome::Advisory { scores, .. } = &batch.records.as_slice()[0].outcome else {
        panic!(
            "a semantic match, got {:?}",
            batch.records.as_slice()[0].outcome
        );
    };
    let body = scores.as_slice()[0]
        .option_id
        .strip_prefix("program_match:")
        .expect("a program_match answer");
    let matched: ProgramMatch = serde_json::from_str(body).unwrap();
    assert_eq!(matched.task_signature, "summarize-report");
    assert_eq!(matched.match_kind, MatchKind::Semantic);
    assert_eq!(
        matched.matched_node.as_deref(),
        Some(phrasing_node.as_str())
    );
    assert_eq!(run_rows(&f.h), 2, "Decide wrote nothing");

    // An exact hit records no hits and makes zero embedding calls.
    let exact = with_text(
        lookup_request(&f.h, None),
        "summarize-report",
        "summarize the weekly report",
    );
    let recorded =
        medulla_h_decide_learning::decide::family::program_store::with_program_candidates(
            &f.h.state,
            f.h.store.as_ref(),
            &verified,
            exact,
        )
        .await
        .unwrap();
    let candidates: ProgramCandidates = match &recorded
        .params
        .as_slice()
        .iter()
        .find(|param| param.name == "program_candidates")
        .unwrap()
        .value
    {
        TypedValue::Text(json) => serde_json::from_str(json).unwrap(),
        other => panic!("candidates are text, got {other:?}"),
    };
    assert_eq!(candidates.embedding_calls, 0);
    assert!(candidates.hits.is_empty());
}

async fn commit_phrased(
    f: &Fixture,
    run: &str,
    phrasings: &[&str],
    threshold: Option<i64>,
) -> Result<RunRecordStored, String> {
    let record = trace(run, RunOutcome::Succeeded, 3, "weekly");
    let source = TraceSource {
        graph: GRAPH.to_string(),
        node_id: format!("trace:{run}"),
    };
    commit_op(
        f,
        DecisionLogOp::RunRecord {
            tenant_id: TENANT.to_string(),
            record: RunRecord::CompiledProgram {
                trace: record,
                policy: DecisionPolicyRef::Default,
                source,
                reusable: false,
                plan_binding: None,
                preplan_receipt: None,
                phrasings: BoundedVec::new(
                    phrasings
                        .iter()
                        .map(|text| ProgramPhrasing {
                            text: (*text).to_string(),
                        })
                        .collect(),
                )
                .unwrap(),
                match_threshold_micros: threshold,
            },
        },
    )
    .await
}

fn abstain_codes(batch: &DecisionBatch) -> Vec<String> {
    match &batch.records.as_slice()[0].outcome {
        StatisticalOutcome::Abstained { reasons } => reasons
            .iter()
            .map(|reason| match reason {
                medulla_decision_types::decision::record::AbstainReason::Family {
                    code, ..
                } => code.as_str().to_string(),
                other => panic!("unexpected abstain reason {other:?}"),
            })
            .collect(),
        other => panic!("an abstention, got {other:?}"),
    }
}

// spec: MEDULLA-DECISION-ENGINE-R135.16.4
#[tokio::test]
async fn each_match_refusal_names_its_code() {
    let f = Fixture::new().await;
    f.add_trace_node(
        &trace("run-r", RunOutcome::Succeeded, 3, "weekly"),
        "recorder",
    )
    .await;

    // Commit refusals lead with their code, store no row and write no graph node.
    for (phrasings, threshold, code) in [
        (vec!["   "], None, "PHRASING_INVALID"),
        (vec!["order {p9}"], None, "PHRASING_SLOT_UNKNOWN"),
        (vec!["{p0} {p1}"], None, "PHRASING_SLOTS_ADJACENT"),
        (vec!["a {p0}", "b {p1}"], None, "PHRASING_SLOTS_DIFFER"),
        (
            vec!["a {p0}"],
            Some(499_999),
            "MATCH_THRESHOLD_OUT_OF_RANGE",
        ),
    ] {
        let refused = commit_phrased(&f, "run-r", &phrasings, threshold)
            .await
            .unwrap_err();
        assert!(refused.starts_with("PARAMETER_INVALID: "), "{refused}");
        assert!(
            refused["PARAMETER_INVALID: ".len()..].starts_with(code),
            "{refused}"
        );
        assert_eq!(run_rows(&f.h), 0, "{code} stores nothing");
        assert!(f
            .core
            .get_node_properties(&program_node_id(&own_of(TENANT, "summarize-report")))
            .is_none());
    }
    f.core
        .semantic_store
        .write()
        .declare_space(
            medulla_index_types::embedding::EmbeddingSpaceRef::pinned(
                "other", "1", "aa", "bb", 8, true,
            )
            .unwrap(),
        )
        .unwrap();
    let refused = commit_phrased(&f, "run-r", &["a {p0}"], None)
        .await
        .unwrap_err();
    assert!(
        refused.contains("PROGRAM_EMBEDDING_SPACE_MISMATCH"),
        "{refused}"
    );
    assert_eq!(run_rows(&f.h), 0);
    assert!(f
        .core
        .get_node_properties(&program_node_id(&own_of(TENANT, "summarize-report")))
        .is_none());

    // Lookup refusals.
    let verified = VerifiedRequestContext::verified_for_test_in_tenant("decider", TENANT);
    let lookup = |request: DecideRequest| {
        medulla_h_decide_learning::decide::family::program_store::with_program_candidates(
            &f.h.state,
            f.h.store.as_ref(),
            &verified,
            request,
        )
    };
    let long = with_text(lookup_request(&f.h, None), "x", &"a".repeat(4097));
    assert!(lookup(long)
        .await
        .unwrap_err()
        .contains("REQUEST_TEXT_TOO_LONG"));
    let mut no_graph = with_text(lookup_request(&f.h, None), "x", "text");
    no_graph.params = BoundedVec::new(
        no_graph
            .params
            .as_slice()
            .iter()
            .filter(|param| param.name != "program_graph")
            .cloned()
            .collect(),
    )
    .unwrap();
    assert!(lookup(no_graph)
        .await
        .unwrap_err()
        .contains("PROGRAM_GRAPH_REQUIRED"));
    let mut reserved = with_text(lookup_request(&f.h, None), "x", "text");
    let mut params = reserved.params.as_slice().to_vec();
    params.push(TypedParam {
        name: "program_candidates".to_string(),
        value: TypedValue::Text("{}".to_string()),
    });
    reserved.params = BoundedVec::new(params).unwrap();
    assert!(lookup(reserved)
        .await
        .unwrap_err()
        .contains("PROGRAM_CANDIDATES_RESERVED"));

    // The graph declares another space, so the lookup abstains with the cause; an unknown
    // signature with no hit abstains NO_PROGRAM on a fresh graph.
    let unavailable = decide(
        &f.h,
        with_text(lookup_request(&f.h, None), "x", "summarize"),
    )
    .await
    .unwrap();
    assert_eq!(
        abstain_codes(&unavailable),
        ["PROGRAM_EMBEDDING_UNAVAILABLE"]
    );

    let g = Fixture::new().await;
    g.add_trace_node(
        &trace("run-r", RunOutcome::Succeeded, 3, "weekly"),
        "recorder",
    )
    .await;
    let none = decide(
        &g.h,
        with_text(lookup_request(&g.h, None), "x", "summarize"),
    )
    .await
    .unwrap();
    assert_eq!(abstain_codes(&none), ["NO_PROGRAM"]);
    commit_phrased(&g, "run-r", &["summarize the {p0} report"], Some(1_000_000))
        .await
        .unwrap();
    let below = decide(
        &g.h,
        with_text(
            lookup_request(&g.h, None),
            "x",
            "completely unrelated words here",
        ),
    )
    .await
    .unwrap();
    assert_eq!(abstain_codes(&below), ["PROGRAM_BELOW_THRESHOLD"]);
    let unbound = decide(
        &g.h,
        with_text(lookup_request(&g.h, None), "summarize-report", "unrelated"),
    )
    .await
    .unwrap();
    assert_eq!(abstain_codes(&unbound), ["PROGRAM_SLOTS_UNBOUND"]);
}

// spec: MEDULLA-DECISION-ENGINE-R135.16.5
#[tokio::test]
async fn match_record_lists_score_threshold_and_bindings() {
    let f = Fixture::new().await;
    f.add_trace_node(
        &trace("run-e", RunOutcome::Succeeded, 3, "weekly"),
        "recorder",
    )
    .await;
    commit_phrased(&f, "run-e", &["summarize the {p0} report"], Some(500_000))
        .await
        .unwrap();
    let fact = |record: &StatisticalDecisionRecord, fact: &str| {
        record.premises.iter().any(|p| p.fact == fact)
    };

    let semantic = decide(
        &f.h,
        with_text(
            lookup_request(&f.h, None),
            "another-task",
            "summarize the weekly report",
        ),
    )
    .await
    .unwrap();
    let record = &semantic.records.as_slice()[0];
    for expected in [
        "program.match_kind=semantic",
        "program.match_threshold_micros=500000",
        "program.match_threshold_source=program",
        "program.embedding_calls=1",
        "program.binding.p0=slot:\"weekly\"",
    ] {
        assert!(fact(record, expected), "premise {expected} is missing");
    }
    assert!(record
        .premises
        .iter()
        .any(|p| p.fact.starts_with("program.match_score_micros=") && !p.fact.ends_with("none")));
    assert!(record
        .premises
        .iter()
        .any(|p| p.fact.starts_with("program.matched_node=program:")));
    assert_eq!(record.evidence_class, EvidenceClass::Claim);
    assert_eq!(record.resolution_kind, ResolutionKind::Constraint);
    assert_eq!(
        record.record_digest,
        medulla_decision_types::decision::digest::statistical_record_digest(record)
    );

    let exact = decide(
        &f.h,
        with_text(
            lookup_request(&f.h, None),
            "summarize-report",
            "summarize the weekly report",
        ),
    )
    .await
    .unwrap();
    let record = &exact.records.as_slice()[0];
    assert!(fact(record, "program.match_kind=exact"));
    assert!(fact(record, "program.match_score_micros=none"));
    assert!(fact(record, "program.embedding_calls=0"));
    assert_eq!(record.evidence_class, EvidenceClass::Observation);
}

/// Commit the program of `run` under `signature`, answering its digest.
async fn commit_program(f: &Fixture, run: &str, signature: &str) -> String {
    let mut record = trace(run, RunOutcome::Succeeded, 3, "weekly");
    record.task_signature = signature.to_string();
    f.add_trace_node(&record, "recorder").await;
    let source = TraceSource {
        graph: GRAPH.to_string(),
        node_id: format!("trace:{run}"),
    };
    let stored = commit_op(
        f,
        DecisionLogOp::RunRecord {
            tenant_id: TENANT.to_string(),
            record: RunRecord::CompiledProgram {
                trace: record,
                policy: DecisionPolicyRef::Default,
                source,
                reusable: false,
                plan_binding: None,
                preplan_receipt: None,
                phrasings: BoundedVec::default(),
                match_threshold_micros: None,
            },
        },
    )
    .await
    .unwrap();
    match stored.stored {
        StoredRun::CompiledProgram { program, .. } => program.program_digest,
        other => panic!("a compiled program, got {other:?}"),
    }
}

/// Report `outcome` of `count` runs of the program `digest` of `signature`.
async fn report_replays(
    h: &Harness,
    signature: &str,
    digest: &str,
    outcome: ReplayOutcome,
    count: usize,
) {
    for index in 0..count {
        let mut row = replay(outcome);
        row.task_signature = signature.to_string();
        row.run_id = format!("{signature}-{outcome:?}-{index}");
        row.program_digest = Some(digest.to_string());
        row.failed_step = (outcome == ReplayOutcome::Fallback).then_some(1);
        commit(h, "decider", row).await.unwrap();
    }
}

fn plain_lookup(h: &Harness, signature: &str) -> DecideRequest {
    lookup_request(h, Some(signature))
}

// spec: MEDULLA-DECISION-ENGINE-R135.17.2, MEDULLA-DECISION-ENGINE-R135.17.3
#[tokio::test]
async fn replay_fallbacks_demote_the_program() {
    let f = Fixture::new().await;
    let flaky = commit_program(&f, "run-flaky", "flaky-task").await;
    let steady = commit_program(&f, "run-steady", "steady-task").await;

    // Below the minimum count nothing is demoted, even with every replay a fallback.
    report_replays(&f.h, "flaky-task", &flaky, ReplayOutcome::Fallback, 4).await;
    let before = decide(&f.h, plain_lookup(&f.h, "flaky-task"))
        .await
        .unwrap();
    assert!(matches!(
        before.records.as_slice()[0].outcome,
        StatisticalOutcome::Advisory { .. }
    ));

    // The fifth fallback reaches the minimum count at a rate of one: the program is demoted.
    report_replays(&f.h, "flaky-task", &flaky, ReplayOutcome::Fallback, 5).await;
    let demoted = decide(&f.h, plain_lookup(&f.h, "flaky-task"))
        .await
        .unwrap();
    assert_eq!(abstain_codes(&demoted), ["PROGRAM_DEMOTED"]);
    let record = &demoted.records.as_slice()[0];
    assert!(record
        .premises
        .iter()
        .any(|p| p.fact == "program.replays=5"));
    assert!(record
        .premises
        .iter()
        .any(|p| p.fact == "program.replay_fallbacks=5"));
    assert!(
        record
            .premises
            .iter()
            .any(|p| p.fact.starts_with("knob:program.demote_min_replays=")),
        "the knob premises are listed"
    );

    // A second program with five hits still answers, and states its counts.
    report_replays(&f.h, "steady-task", &steady, ReplayOutcome::Hit, 5).await;
    let steady_answer = decide(&f.h, plain_lookup(&f.h, "steady-task"))
        .await
        .unwrap();
    let record = &steady_answer.records.as_slice()[0];
    assert!(matches!(
        record.outcome,
        StatisticalOutcome::Advisory { .. }
    ));
    assert!(record
        .premises
        .iter()
        .any(|p| p.fact == "program.replays=5"));
    assert!(record
        .premises
        .iter()
        .any(|p| p.fact == "program.replay_fallbacks=0"));

    // The rule applies to a lookup with request text too.
    let text = decide(
        &f.h,
        with_text(
            plain_lookup(&f.h, "flaky-task"),
            "flaky-task",
            "anything at all",
        ),
    )
    .await
    .unwrap();
    assert_eq!(abstain_codes(&text), ["PROGRAM_DEMOTED"]);
}

/// The signature is known to everybody and the program is not: another person of the tenant finds
/// nothing, blocks nothing and demotes nothing.
// spec: MEDULLA-DECISION-ENGINE-R135.18
#[tokio::test]
async fn a_program_belongs_to_the_person_who_stored_it() {
    let f = Fixture::new().await;
    let program = commit_program(&f, "run-own", "own-task").await;
    let other = VerifiedRequestContext::verified_for_test_in_tenant("recorder", TENANT);
    let lookup = async |request: DecideRequest| {
        decode::<DecisionBatch>(
            medulla_h_decide::decide::statistical::handle_decide(&f.h.state, 7, &other, request)
                .await,
        )
        .unwrap()
    };
    let text = with_text(
        plain_lookup(&f.h, "own-task"),
        "own-task",
        "anything at all",
    );
    let near = with_text(plain_lookup(&f.h, "own-task"), "near-task", "own task");
    for request in [plain_lookup(&f.h, "own-task"), text, near] {
        assert_eq!(abstain_codes(&lookup(request).await), ["NO_PROGRAM"]);
    }

    // Replays of somebody else count for their own programs alone.
    for index in 0..6 {
        let mut row = replay(ReplayOutcome::Fallback);
        row.task_signature = "own-task".into();
        row.run_id = format!("other-{index}");
        row.program_digest = Some(program.clone());
        row.failed_step = Some(1);
        commit(&f.h, "recorder", row).await.unwrap();
    }
    let answer = decide(&f.h, plain_lookup(&f.h, "own-task")).await.unwrap();
    let record = &answer.records.as_slice()[0];
    assert!(matches!(
        record.outcome,
        StatisticalOutcome::Advisory { .. }
    ));
    assert!(record
        .premises
        .iter()
        .any(|p| p.fact == "program.replays=0"));
}

// spec: MEDULLA-DECISION-ENGINE-R135.16.6
#[tokio::test]
async fn request_text_finds_the_nearest_program_and_binds_it() {
    let f = Fixture::new().await;
    f.add_trace_node(
        &trace("run-p", RunOutcome::Succeeded, 3, "weekly"),
        "recorder",
    )
    .await;
    commit_phrased(&f, "run-p", &["summarize the {p0} report"], Some(500_000))
        .await
        .unwrap();
    let answer = |batch: &DecisionBatch| -> ProgramMatch {
        let StatisticalOutcome::Advisory { scores, .. } = &batch.records.as_slice()[0].outcome
        else {
            panic!("a match, got {:?}", batch.records.as_slice()[0].outcome);
        };
        let body = scores.as_slice()[0]
            .option_id
            .strip_prefix("program_match:")
            .expect("a program_match answer");
        serde_json::from_str(body).unwrap()
    };

    // A paraphrase under another signature finds the nearest program by meaning and binds p0.
    let semantic = decide(
        &f.h,
        with_text(
            lookup_request(&f.h, None),
            "another-task",
            "summarize the weekly report",
        ),
    )
    .await
    .unwrap();
    let matched = answer(&semantic);
    assert_eq!(matched.match_kind, MatchKind::Semantic);
    assert_eq!(matched.task_signature, "summarize-report");
    assert_eq!(matched.steps.len(), 3, "every tool step is bound");
    assert!(matched.score_micros.is_some_and(|score| score >= 500_000));

    // The committed signature answers exactly and binds p0 from the new text.
    let exact = decide(
        &f.h,
        with_text(
            lookup_request(&f.h, None),
            "summarize-report",
            "summarize the monthly report",
        ),
    )
    .await
    .unwrap();
    let matched = answer(&exact);
    assert_eq!(matched.match_kind, MatchKind::Exact);
    assert!(matched.bindings.iter().any(|binding| {
        binding.parameter == "p0"
            && binding.value
                == medulla_decision_statistical_types::decision::run_governance::TraceScalar::Text(
                    "monthly".into(),
                )
    }));

    // Text no phrasing fits leaves the slots unbound.
    let unbound = decide(
        &f.h,
        with_text(
            lookup_request(&f.h, None),
            "summarize-report",
            "what is my report",
        ),
    )
    .await
    .unwrap();
    assert_eq!(abstain_codes(&unbound), ["PROGRAM_SLOTS_UNBOUND"]);

    // Unrelated text under another signature, against a program with a strict threshold, abstains.
    let g = Fixture::new().await;
    g.add_trace_node(
        &trace("run-q", RunOutcome::Succeeded, 3, "weekly"),
        "recorder",
    )
    .await;
    commit_phrased(&g, "run-q", &["summarize the {p0} report"], Some(1_000_000))
        .await
        .unwrap();
    let below = decide(
        &g.h,
        with_text(
            lookup_request(&g.h, None),
            "other",
            "cancel my subscription",
        ),
    )
    .await
    .unwrap();
    assert_eq!(abstain_codes(&below), ["PROGRAM_BELOW_THRESHOLD"]);
}
