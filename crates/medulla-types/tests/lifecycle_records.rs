//! Lifecycle record models (MEDULLA-SDLC-R002.1, R002.2, R003.1, R005.1,
//! R006.1, R006.7).

use medulla_agent_types::agent_component::DecisionPolicyRef;
use medulla_decision_program_types::decision::lifecycle::KNOBS;
use medulla_method_contract::transition_refused::MachineState;
use medulla_source_types::{
    lifecycle::record_deployment, lifecycle::release_range, lifecycle::Defect,
    lifecycle::DefectIntake, lifecycle::DefectStatus, lifecycle::Deployment,
    lifecycle::DeploymentInput, lifecycle::DeploymentOutcome, lifecycle::LifecycleKind,
    lifecycle::LifecycleTraceRequest, lifecycle::Release, lifecycle::Severity,
    lifecycle::SpecRowState, lifecycle::SpecState, lifecycle::SpecStatusAnswer, lifecycle::Symptom,
    lifecycle::TraceLimits,
};
use {
    medulla_decision_statistical_types::decision::knobs::KnobSafety,
    medulla_decision_statistical_types::decision::knobs::KnobValue,
};

fn release(version: &str, digests: &[&str]) -> Release {
    Release {
        repo: "medulla".into(),
        version: version.into(),
        git_ref: format!("refs/tags/v{version}"),
        changeset_head: "c3".into(),
        artifact_digests: digests.iter().map(|d| d.to_string()).collect(),
        published_at: 100,
    }
}

fn input(digest: &str, outcome: DeploymentOutcome) -> DeploymentInput {
    DeploymentInput {
        environment: "prod".into(),
        workload: "engine".into(),
        image_digest: digest.into(),
        started_at: 1,
        finished_at: 2,
        outcome,
    }
}

// spec: MEDULLA-SDLC-R002.1
#[test]
fn records_round_trip() {
    let rel = release("1.0.0", &["sha256:aa"]);
    let json = serde_json::to_string(&rel).unwrap();
    assert_eq!(serde_json::from_str::<Release>(&json).unwrap(), rel);

    let dep = record_deployment(&[rel], input("sha256:aa", DeploymentOutcome::RolledBack));
    let json = serde_json::to_string(&dep).unwrap();
    assert!(json.contains("\"rolled_back\""));
    assert_eq!(serde_json::from_str::<Deployment>(&json).unwrap(), dep);

    let bad = json.replace("rolled_back", "exploded");
    assert!(serde_json::from_str::<Deployment>(&bad).is_err());
}

// spec: MEDULLA-SDLC-R002.2
#[test]
fn unknown_digest_stays_unattributed() {
    let releases = [
        release("1.0.0", &["sha256:aa"]),
        release("1.1.0", &["sha256:bb"]),
    ];
    let known = record_deployment(&releases, input("sha256:bb", DeploymentOutcome::Succeeded));
    assert_eq!(known.release_ref.as_deref(), Some("medulla@1.1.0"));
    assert_eq!(known.outcome, DeploymentOutcome::Succeeded);

    let unknown = record_deployment(&releases, input("sha256:zz", DeploymentOutcome::Succeeded));
    assert_eq!(unknown.release_ref, None);
    assert_eq!(unknown.outcome, DeploymentOutcome::Unattributed);

    let chain: Vec<String> = ["c1", "c2", "c3", "c4", "c5"].map(String::from).to_vec();
    assert_eq!(release_range(&chain, None, "c2").unwrap(), ["c1", "c2"]);
    assert_eq!(
        release_range(&chain, Some("c2"), "c5").unwrap(),
        ["c3", "c4", "c5"]
    );
    assert!(release_range(&chain, Some("c5"), "c5").unwrap().is_empty());
    assert_eq!(
        release_range(&chain, None, "nope").unwrap_err().code(),
        "RELEASE_HEAD_UNKNOWN"
    );
}

// spec: MEDULLA-SDLC-R003.1
#[test]
fn defect_round_trips() {
    let defect = Defect {
        id: "def-1".into(),
        repo: "medulla".into(),
        title: "gate failed".into(),
        intake: DefectIntake::GateFailure,
        signature_digest: "ab".repeat(32),
        severity: Severity::High,
        status: DefectStatus::New,
        symptoms: vec![Symptom {
            intake: DefectIntake::GateFailure,
            source_record_id: "gv-1".into(),
            observed_at: 7,
            text: "boom".into(),
        }],
        created_at: 5,
    };
    let json = serde_json::to_string(&defect).unwrap();
    assert!(json.contains("\"gate_failure\"") && json.contains("\"new\""));
    assert_eq!(serde_json::from_str::<Defect>(&json).unwrap(), defect);
    assert!(serde_json::from_str::<Defect>(&json.replace("\"new\"", "\"limbo\"")).is_err());
    assert!(serde_json::from_str::<Defect>(&json.replace("gate_failure", "telepathy")).is_err());
}

// spec: MEDULLA-SDLC-R005.1
#[test]
fn status_answer_round_trips() {
    let answer = SpecStatusAnswer {
        repo: "medulla".into(),
        rev: "c9".into(),
        rows: vec![SpecRowState {
            id: "MEDULLA-X-R001".into(),
            state: SpecState::Verified,
            landed_by: vec!["c1".into()],
            verified_by: vec!["t1".into()],
            withdrawn: false,
        }],
    };
    let json = serde_json::to_string(&answer).unwrap();
    assert!(json.contains("\"VERIFIED\""));
    assert_eq!(
        serde_json::from_str::<SpecStatusAnswer>(&json).unwrap(),
        answer
    );
    assert!(serde_json::from_str::<SpecStatusAnswer>(&json.replace("VERIFIED", "DONE")).is_err());
    assert!(SpecState::Specified < SpecState::Landed && SpecState::Landed < SpecState::Verified);
}

// spec: MEDULLA-SDLC-R006.1
#[test]
fn trace_request_bounds() {
    assert!(LifecycleTraceRequest::new("r".into(), 1, vec![]).is_ok());
    // The ceiling is the lifecycle.trace_max_depth knob, verified by the
    // served handler; decode verifies only the lower bound (MEDULLA-SDLC-R006.7).
    assert!(LifecycleTraceRequest::new("r".into(), 16, vec![LifecycleKind::Defect]).is_ok());
    assert_eq!(
        LifecycleTraceRequest::new("r".into(), 0, vec![])
            .unwrap_err()
            .code(),
        "LIFECYCLE_DEPTH_INVALID"
    );
    assert!(serde_json::from_str::<LifecycleTraceRequest>(r#"{"anchor":"r","depth":0}"#).is_err());
    let ok: LifecycleTraceRequest =
        serde_json::from_str(r#"{"anchor":"r","depth":3,"kinds":["test_case"]}"#).unwrap();
    assert_eq!(ok.kinds, [LifecycleKind::TestCase]);
    assert_eq!(
        LifecycleKind::parse("widget").unwrap_err().code(),
        "LIFECYCLE_KIND_UNKNOWN"
    );
}

// spec: MEDULLA-SDLC-R006.7
#[test]
fn trace_limits_come_from_knobs() {
    let depth = KNOBS
        .iter()
        .find(|spec| spec.name == "lifecycle.trace_max_depth")
        .expect("lifecycle.trace_max_depth knob declared");
    assert_eq!(depth.unit, "levels");
    assert_eq!(depth.default, KnobValue::Integer(8));
    assert_eq!(depth.min, KnobValue::Integer(1));
    assert_eq!(depth.max, KnobValue::Integer(16));
    assert_eq!(depth.safety, KnobSafety::Tunable);

    let budget = KNOBS
        .iter()
        .find(|spec| spec.name == "lifecycle.trace_node_budget")
        .expect("lifecycle.trace_node_budget knob declared");
    assert_eq!(budget.unit, "records");
    assert_eq!(budget.default, KnobValue::Integer(10_000));
    assert_eq!(budget.min, KnobValue::Integer(100));
    assert_eq!(budget.max, KnobValue::Integer(100_000));
    assert_eq!(budget.safety, KnobSafety::Tunable);

    // Decode defaults the policy ref and keeps only the depth lower bound; the
    // knob range is the ceiling the served handler verifies.
    let request: LifecycleTraceRequest =
        serde_json::from_str(r#"{"anchor":"r","depth":3}"#).unwrap();
    assert_eq!(request.policy, DecisionPolicyRef::Default);
    assert!(KNOBS[0].admits(&KnobValue::Integer(3)));
    assert!(!KNOBS[0].admits(&KnobValue::Integer(17)));

    // The walk takes the resolved limits as a value, not a constant.
    let limits = TraceLimits {
        max_depth: 8,
        node_budget: 10_000,
    };
    let json = serde_json::to_string(&limits).unwrap();
    assert_eq!(serde_json::from_str::<TraceLimits>(&json).unwrap(), limits);
}

fn chain(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

// spec: MEDULLA-SDLC-R002.3
#[test]
fn a_release_contains_the_changesets_after_the_previous_release() {
    use medulla_source_types::lifecycle::handle_record_release;

    let first = release("1.0.0", &["sha256:aa"]);
    let mut second = release("1.1.0", &["sha256:bb"]);
    second.changeset_head = "c5".into();
    second.published_at = 200;
    let ids = chain(&["c1", "c2", "c3", "c4", "c5"]);
    let write = handle_record_release(std::slice::from_ref(&first), &ids, second).unwrap();
    assert_eq!(write.contains, chain(&["c4", "c5"]));
    assert!(!write.replayed);
    assert_eq!(write.seal.len(), 64);
}

// spec: MEDULLA-SDLC-R002.4
#[test]
fn unknown_head_and_taken_version_refuse() {
    use medulla_source_types::lifecycle::{handle_record_release, REFUSALS};

    let stored = release("1.0.0", &["sha256:aa"]);
    let ids = chain(&["c1", "c2", "c3"]);

    let mut absent = release("2.0.0", &[]);
    absent.changeset_head = "zz".into();
    let refusal = handle_record_release(std::slice::from_ref(&stored), &ids, absent).unwrap_err();
    assert_eq!(refusal.code(), "RELEASE_HEAD_UNKNOWN");

    let mut taken = stored.clone();
    taken.git_ref = "refs/tags/other".into();
    let refusal = handle_record_release(std::slice::from_ref(&stored), &ids, taken).unwrap_err();
    assert_eq!(refusal.code(), "RELEASE_VERSION_TAKEN");

    // A release that names no head contains no changeset and is not refused.
    let mut headless = release("3.0.0", &["content-sha256:aa"]);
    headless.changeset_head = String::new();
    let write = handle_record_release(std::slice::from_ref(&stored), &[], headless).unwrap();
    assert!(write.contains.is_empty());

    for code in [
        "RELEASE_HEAD_UNKNOWN",
        "RELEASE_VERSION_TAKEN",
        "RELEASE_SEALED",
    ] {
        assert!(REFUSALS.iter().any(|c| c.as_str() == code));
    }
}

// spec: MEDULLA-SDLC-R002.5
#[test]
fn an_identical_release_replays_with_the_same_seal() {
    use medulla_source_types::lifecycle::{handle_record_release, release_seal};

    let stored = release("1.0.0", &["sha256:aa"]);
    let ids = chain(&["c1", "c2", "c3"]);
    let write = handle_record_release(std::slice::from_ref(&stored), &ids, stored.clone()).unwrap();
    assert!(write.replayed);
    assert_eq!(write.seal, release_seal(&stored));
    let mut changed = stored.clone();
    changed.artifact_digests.push("sha256:cc".into());
    assert_ne!(release_seal(&changed), write.seal);
}

// spec: MEDULLA-SDLC-R017.1
#[test]
fn a_goal_with_no_target_refuses_and_a_target_writes() {
    use medulla_source_types::lifecycle::{handle_goal_put, Goal, GoalTarget, REFUSALS};

    let goal = |targets: Vec<GoalTarget>| Goal {
        project: "medulla".into(),
        statement: "Ship the spec graph".into(),
        targets,
    };
    let refusal = handle_goal_put(goal(vec![])).unwrap_err();
    assert_eq!(refusal.code(), "GOAL_TARGET_REQUIRED");
    assert!(REFUSALS
        .iter()
        .any(|c| c.as_str() == "GOAL_TARGET_REQUIRED"));

    let row = GoalTarget::Row {
        repo: "medulla".into(),
        id: "MEDULLA-SDLC-R012.2".into(),
    };
    let question = GoalTarget::CompetencyQuestion { id: "cq-1".into() };
    let write = handle_goal_put(goal(vec![row.clone(), question.clone(), row.clone()])).unwrap();
    assert_eq!(write.targets, vec![row.clone(), question.clone()]);
    assert!(write.node_id.starts_with("goal:"));
    assert_eq!(row.node_id(), "requirement:medulla:MEDULLA-SDLC-R012.2");
    assert_eq!(question.node_id(), "competency_question:cq-1");
}

// spec: MEDULLA-SDLC-R017.2
/// The proposal kind set is closed: each wire name parses to its kind and an unknown name
/// refuses PROPOSAL_KIND_UNKNOWN.
#[test]
fn proposal_kind_set_is_closed() {
    use medulla_source_types::lifecycle::{Proposal, ProposalKind, REFUSALS};

    let names = [
        "row_add",
        "row_update",
        "row_split",
        "row_prune",
        "row_retire",
        "edit_plan_section",
        "task_add",
        "task_reorder",
        "task_split",
        "add_contract",
        "resolve_clarification",
        "tune_knob",
    ];
    assert_eq!(names.len(), ProposalKind::ALL.len());
    for (name, kind) in names.iter().zip(ProposalKind::ALL) {
        assert_eq!(ProposalKind::parse(name).unwrap(), kind);
        assert_eq!(
            serde_json::to_value(kind).unwrap(),
            serde_json::Value::String((*name).to_string())
        );
    }
    let refusal = ProposalKind::parse("rewrite_everything").unwrap_err();
    assert_eq!(refusal.code(), "PROPOSAL_KIND_UNKNOWN");
    assert!(REFUSALS
        .iter()
        .any(|c| c.as_str() == "PROPOSAL_KIND_UNKNOWN"));

    // An unknown kind never decodes into a proposal.
    let bad = serde_json::json!({
        "project": "medulla",
        "kind": "rewrite_everything",
        "target": "MEDULLA-SDLC-R017.2",
        "statement": "x",
    });
    assert!(serde_json::from_value::<Proposal>(bad).is_err());
    let ok = serde_json::json!({
        "project": "medulla",
        "kind": "resolve_clarification",
        "target": "specs/development-lifecycle/spec.md",
        "statement": "Decide the closed set",
        "marker": "NEEDS CLARIFICATION: kinds",
    });
    let proposal: Proposal = serde_json::from_value(ok).unwrap();
    assert_eq!(proposal.kind, ProposalKind::ResolveClarification);
    assert_eq!(
        proposal.marker.as_deref(),
        Some("NEEDS CLARIFICATION: kinds")
    );
}

// spec: MEDULLA-SDLC-R012.8
#[test]
fn project_mode_needs_approval_only_for_evolving() {
    use medulla_source_types::lifecycle::{
        handle_project_mode_set, project_mode_node_id, ProjectMode, ProjectModeApproval,
        ProjectModeSet, REFUSALS,
    };

    let request = |mode: ProjectMode, approval: Option<ProjectModeApproval>| ProjectModeSet {
        project: "medulla".into(),
        mode,
        approval,
    };
    let approval = |approver: &str, at: u64, reason: &str| {
        Some(ProjectModeApproval {
            approver: approver.into(),
            approved_at_ms: at,
            reason: reason.into(),
        })
    };
    assert_eq!(ProjectMode::default(), ProjectMode::Reference);
    assert!(REFUSALS
        .iter()
        .any(|c| c.as_str() == "MODE_APPROVAL_REQUIRED"));

    let write = handle_project_mode_set(
        request(ProjectMode::Development, None),
        ProjectMode::Reference,
        true,
    )
    .unwrap();
    assert_eq!(write.node_id, project_mode_node_id("medulla"));
    assert!(write.node_id.starts_with("projectmode:"));
    assert_eq!(write.node_id.len(), "projectmode:".len() + 32);
    handle_project_mode_set(
        request(ProjectMode::Reference, None),
        ProjectMode::Evolving,
        true,
    )
    .unwrap();
    handle_project_mode_set(
        request(ProjectMode::Evolving, None),
        ProjectMode::Evolving,
        true,
    )
    .unwrap();

    for bad in [
        None,
        approval("", 1, "ok"),
        approval("ops", 1, " "),
        approval("ops", 0, "ok"),
    ] {
        let refusal = handle_project_mode_set(
            request(ProjectMode::Evolving, bad),
            ProjectMode::Development,
            true,
        )
        .unwrap_err();
        assert_eq!(refusal.code(), "MODE_APPROVAL_REQUIRED");
        assert_eq!(refusal.to_string(), "MODE_APPROVAL_REQUIRED: medulla");
    }
    let write = handle_project_mode_set(
        request(ProjectMode::Evolving, approval("ops", 5, "goal review")),
        ProjectMode::Development,
        true,
    )
    .unwrap();
    assert_eq!(write.previous, ProjectMode::Development);
    handle_project_mode_set(
        request(ProjectMode::Evolving, None),
        ProjectMode::Development,
        false,
    )
    .unwrap();

    let mut blank = request(ProjectMode::Development, None);
    blank.project = " ".into();
    let refusal = handle_project_mode_set(blank, ProjectMode::Reference, true).unwrap_err();
    assert_eq!(refusal.code(), "INVALID_ARGUMENT");
}

// spec: MEDULLA-SDLC-R012.9
#[test]
fn project_mode_get_reads_the_record_and_defaults_to_reference() {
    use medulla_source_types::lifecycle::{
        handle_project_mode_get, project_mode_node_id, project_mode_record, ProjectMode,
        ProjectModeGetRequest,
    };

    let blank = handle_project_mode_get(ProjectModeGetRequest {
        project: " ".into(),
    })
    .unwrap_err();
    assert_eq!(blank.code(), "INVALID_ARGUMENT");
    let named = handle_project_mode_get(ProjectModeGetRequest {
        project: "medulla".into(),
    })
    .unwrap();
    assert_eq!(named.project, "medulla");

    let absent = project_mode_record("medulla", None);
    assert_eq!(absent.mode, ProjectMode::Reference);
    assert!(!absent.recorded);
    assert_eq!(absent.node_id, project_mode_node_id("medulla"));
    assert_eq!(absent.approver, None);
    assert_eq!(absent.approved_at_ms, None);

    let stored = serde_json::json!({
        "type": "ProjectMode",
        "project": "medulla",
        "mode": "evolving",
        "approver": "ops",
        "reason": "goals reviewed",
        "approved_at_ms": 1_700_000_000_000u64,
    });
    let record = project_mode_record("medulla", Some(&stored));
    assert_eq!(record.mode, ProjectMode::Evolving);
    assert!(record.recorded);
    assert_eq!(record.approver.as_deref(), Some("ops"));
    assert_eq!(record.reason.as_deref(), Some("goals reviewed"));
    assert_eq!(record.approved_at_ms, Some(1_700_000_000_000));

    let plain = serde_json::json!({"type": "ProjectMode", "mode": "development"});
    let record = project_mode_record("medulla", Some(&plain));
    assert_eq!(record.mode, ProjectMode::Development);
    assert_eq!(record.approver, None);
}

// spec: MEDULLA-SDLC-R017.8
#[test]
fn approval_pull_request_arguments_and_outcome_are_typed() {
    use medulla_source_types::lifecycle::{
        check_pull_request_target, pull_request_arguments, pull_request_outcome,
        resolve_source_connection, ProposalDecideReceipt, ProposalState, PullRequestError,
        PullRequestTarget, SourceConnection, PULL_REQUEST_REPLY_INVALID, SOURCE_CONNECTION_UNKNOWN,
    };

    // The caller names the branches only; the connection is read from the repository node.
    let target = PullRequestTarget {
        head: "proposal/1".into(),
        base: "main".into(),
    };
    check_pull_request_target(&target).unwrap();
    let node = serde_json::json!({
        "type": "Repository",
        "name": "demo",
        "source_connection_server": "scm",
        "source_connection_repo": "org/demo",
    });
    let connection = resolve_source_connection("demo", Some(&node)).unwrap();
    assert_eq!(
        connection,
        SourceConnection {
            server: "scm".into(),
            repo: "org/demo".into()
        }
    );
    // A missing node, a missing field or a blank one is never silent.
    let blank_server = serde_json::json!({
        "source_connection_server": " ",
        "source_connection_repo": "org/demo",
    });
    let no_repo = serde_json::json!({"source_connection_server": "scm"});
    for unknown in [None, Some(&blank_server), Some(&no_repo)] {
        let error = resolve_source_connection("demo", unknown).unwrap_err();
        assert_eq!(error.code, SOURCE_CONNECTION_UNKNOWN);
        assert!(error.message.contains("demo"));
    }
    for blank in 0..2 {
        let mut broken = target.clone();
        match blank {
            0 => broken.head = " ".into(),
            _ => broken.base = String::new(),
        }
        let refusal = check_pull_request_target(&broken).unwrap_err();
        assert_eq!(refusal.code(), "INVALID_ARGUMENT");
    }

    let arguments = pull_request_arguments(
        &connection,
        &target,
        "proposal:1",
        "add_row",
        "R1",
        "Add a row.",
    );
    assert_eq!(arguments["repo"], "org/demo");
    assert_eq!(arguments["head"], "proposal/1");
    assert_eq!(arguments["base"], "main");
    assert_eq!(arguments["title"], "add_row: R1");
    assert_eq!(arguments["body"], "Add a row.\n\nProposal: proposal:1");
    assert_eq!(arguments.len(), 5);

    let url = pull_request_outcome(Ok(serde_json::json!({"url": " https://scm/pr/7 "})));
    assert_eq!(url.unwrap(), "https://scm/pr/7");
    for reply in [
        serde_json::json!({}),
        serde_json::json!({"url": "  "}),
        serde_json::json!({"url": 7}),
    ] {
        let error = pull_request_outcome(Ok(reply)).unwrap_err();
        assert_eq!(error.code, PULL_REQUEST_REPLY_INVALID);
    }
    let failed = pull_request_outcome(Err(("SCM_HEAD_MISSING".into(), "m".repeat(999))));
    let failed = failed.unwrap_err();
    assert_eq!(failed.code, "SCM_HEAD_MISSING");
    assert_eq!(failed.message.chars().count(), 256);

    // The receipt carries the pull request or the typed error, never an empty field.
    let landed = ProposalDecideReceipt {
        id: "proposal:1".into(),
        state: ProposalState::Approved,
        pull_request: Some("https://scm/pr/7".into()),
        pull_request_error: None,
    };
    let wire = serde_json::to_value(&landed).unwrap();
    assert_eq!(wire["pull_request"], "https://scm/pr/7");
    assert!(wire.get("pull_request_error").is_none());
    let failed = ProposalDecideReceipt {
        pull_request: None,
        pull_request_error: Some(PullRequestError {
            code: "SCM_HEAD_MISSING".into(),
            message: "no head".into(),
        }),
        ..landed
    };
    let wire = serde_json::to_value(&failed).unwrap();
    assert!(wire.get("pull_request").is_none());
    assert_eq!(wire["pull_request_error"]["code"], "SCM_HEAD_MISSING");
}

// spec: MEDULLA-SDLC-R017.3
#[test]
fn proposal_evidence_is_required_resolved_and_matched() {
    use medulla_source_types::lifecycle::{
        handle_proposal_put, EvidenceKind, Proposal, ProposalEvidence, ProposalKind,
        ProposalOrigin, REFUSALS,
    };

    let cited = |record: &str, digest: &str| ProposalEvidence {
        kind: EvidenceKind::GateResult,
        record_id: record.into(),
        digest: digest.into(),
    };
    let proposal = |evidence: Vec<ProposalEvidence>| Proposal {
        project: "medulla".into(),
        kind: ProposalKind::RowAdd,
        target: "MEDULLA-SDLC-R017.3".into(),
        statement: "Add the row.".into(),
        marker: None,
        evidence,
        origin: ProposalOrigin::default(),
    };
    assert_eq!(ProposalOrigin::default(), ProposalOrigin::Requested);
    for code in [
        "PROPOSAL_EVIDENCE_REQUIRED",
        "PROPOSAL_EVIDENCE_UNRESOLVED",
        "PROPOSAL_EVIDENCE_DIGEST_MISMATCH",
    ] {
        assert!(REFUSALS.iter().any(|c| c.as_str() == code), "{code}");
    }
    let refusal = handle_proposal_put(proposal(vec![]), &[]).unwrap_err();
    assert_eq!(refusal.code(), "PROPOSAL_EVIDENCE_REQUIRED");
    let refusal = handle_proposal_put(proposal(vec![cited("a", "d1")]), &[]).unwrap_err();
    assert_eq!(refusal.code(), "PROPOSAL_EVIDENCE_UNRESOLVED");
    let held = [("a".to_string(), "other".to_string())];
    let refusal = handle_proposal_put(proposal(vec![cited("a", "d1")]), &held).unwrap_err();
    assert_eq!(refusal.code(), "PROPOSAL_EVIDENCE_DIGEST_MISMATCH");
    let held = [("a".to_string(), "d1".to_string())];
    let write = handle_proposal_put(proposal(vec![cited("a", "d1")]), &held).unwrap();
    assert!(write.node_id.starts_with("proposal:"));
    assert_eq!(write.node_id.len(), "proposal:".len() + 32);
    let same = handle_proposal_put(proposal(vec![cited("a", "d1")]), &held).unwrap();
    assert_eq!(same.node_id, write.node_id);
    let too_many: Vec<_> = (0..65).map(|n| cited(&format!("r{n}"), "d")).collect();
    let refusal = handle_proposal_put(proposal(too_many), &[]).unwrap_err();
    assert_eq!(refusal.code(), "INVALID_ARGUMENT");
}

// spec: MEDULLA-SDLC-R017.6
#[test]
fn a_decision_moves_only_an_open_proposal() {
    use medulla_source_types::lifecycle::{
        handle_proposal_decide, ProposalDecideRequest, ProposalDecision, ProposalState, REFUSALS,
    };

    let request =
        |decision: ProposalDecision, reviewer: &str, reason: &str| ProposalDecideRequest {
            id: "proposal:1".into(),
            decision,
            reviewer: reviewer.into(),
            reason: reason.into(),
            pull_request: None,
        };
    for code in ["PROPOSAL_NOT_FOUND", "PROPOSAL_NOT_OPEN"] {
        assert!(REFUSALS.iter().any(|c| c.as_str() == code), "{code}");
    }
    let approve = request(ProposalDecision::Approve, "reviewer", "evidence holds");
    assert_eq!(
        handle_proposal_decide(ProposalState::Open, &approve).unwrap(),
        ProposalState::Approved
    );
    let reject = request(ProposalDecision::Reject, "reviewer", "evidence is thin");
    assert_eq!(
        handle_proposal_decide(ProposalState::Open, &reject).unwrap(),
        ProposalState::Rejected
    );
    for decided in [
        ProposalState::Approved,
        ProposalState::Rejected,
        ProposalState::Landed,
    ] {
        let refusal = handle_proposal_decide(decided, &approve).unwrap_err();
        assert_eq!(refusal.code(), "PROPOSAL_NOT_OPEN");
    }
    let refusal = handle_proposal_decide(
        ProposalState::Open,
        &request(ProposalDecision::Approve, " ", "reason"),
    )
    .unwrap_err();
    assert_eq!(refusal.code(), "INVALID_ARGUMENT");
    // An open proposal is stored `proposed`; every stored value reads back.
    assert_eq!(ProposalState::Open.stored(), "proposed");
    for state in [
        ProposalState::Open,
        ProposalState::Approved,
        ProposalState::Rejected,
        ProposalState::Landed,
    ] {
        assert_eq!(ProposalState::from_stored(state.stored()), Some(state));
    }
    assert_eq!(ProposalState::from_stored("open"), None);
}
