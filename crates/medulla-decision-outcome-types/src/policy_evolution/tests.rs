use super::*;
use medulla_decision_policy_types::decision::held_out::RevisionSubject;

fn digest(byte: u8) -> Digest256 {
    Digest256::from_bytes([byte; 32])
}

fn id(raw: &str) -> OpaqueId {
    OpaqueId::new(raw).unwrap()
}

fn resource(raw: &str) -> medulla_method_contract::contract::ResourceId {
    medulla_method_contract::contract::ResourceId::new(raw).unwrap()
}

fn capability(chosen_token: bool, capture_enabled: bool) -> OpenWeightPolicyCapability {
    OpenWeightPolicyCapability {
        provider: resource("vllm"),
        endpoint_ref: id("endpoint:gb10-a"),
        base_checkpoint_digest: digest(1),
        adapter_digest: None,
        tokenizer_digest: digest(2),
        decode_params_digest: digest(3),
        artifact_destination_ref: id("artifacts:policy"),
        logprobs: LogprobSupport {
            chosen_token,
            top_k: 0,
            auxiliary_draws: false,
        },
        controls: PolicyControls {
            capture: ControlSetting {
                enabled: capture_enabled,
                scope: capture_enabled.then(|| resource("policy:capture-write")),
            },
            ..PolicyControls::default()
        },
        probe_digest: digest(4),
        probed_at_ms: 7,
    }
}

fn array(encoding: ArrayEncoding, elements: u32, width: u64) -> HeldBlobRef {
    HeldBlobRef {
        digest: digest(elements as u8),
        length: u64::from(elements) * width,
        encoding,
        elements,
    }
}

fn capture(completion: CaptureCompletion, evidence: Option<RewardEvidenceSource>) -> PolicyCapture {
    PolicyCapture {
        capability_id: id("polcap:x"),
        sampler_version_id: id("polver:x"),
        trajectory_id: id("trajectory:0001"),
        trajectory_steps: 3,
        completion,
        token_count: 10,
        policy_token_count: 4,
        token_ids: array(ArrayEncoding::U32Le, 10, 4),
        log_q: array(ArrayEncoding::F32Le, 4, 4),
        action_mask: array(ArrayEncoding::U8Mask, 10, 1),
        sampler_top_k: None,
        auxiliary_draws: None,
        reward: evidence.map(|evidence| RewardRecord {
            value_micros: 1_000_000,
            verifier_id: resource("unit-tests"),
            verifier_digest: digest(9),
            evidence,
        }),
        purpose: resource("evaluation"),
        trace_fidelity: CaptureTraceFidelity::Full,
        captured_at_ms: 11,
    }
}

fn msgpack_round_trip<T>(value: &T) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let bytes = rmp_serde::to_vec_named(value).expect("encode policy-evolution contract");
    rmp_serde::from_slice(&bytes).expect("decode policy-evolution contract")
}

#[test]
fn record_identity_is_content_addressed_and_immutable() {
    let record = PolicyEvolutionRecord::Capability {
        record: capability(true, true),
    };
    let first = record.record_id("tenant-a").unwrap();
    assert_eq!(first, record.clone().record_id("tenant-a").unwrap());
    assert!(first.starts_with("polcap:"));
    assert_eq!(
        PolicyRecordKind::of_record_id(&first),
        Some(PolicyRecordKind::Capability)
    );
    // Any change to the body is a different record, never an overwrite.
    let mut changed = capability(true, true);
    changed.probed_at_ms += 1;
    let changed = PolicyEvolutionRecord::Capability { record: changed };
    assert_ne!(first, changed.record_id("tenant-a").unwrap());
    // The tenant is bound into the id.
    assert_ne!(first, record.record_id("tenant-b").unwrap());
}

#[test]
fn record_ids_parse_only_with_a_known_prefix_and_a_digest() {
    for (kind, prefix) in KIND_PREFIXES {
        assert_eq!(kind.prefix(), prefix);
        let id = format!("{prefix}:{}", digest(5).to_hex());
        assert_eq!(PolicyRecordKind::of_record_id(&id), Some(kind));
    }
    assert_eq!(PolicyRecordKind::of_record_id("polcap:nothex"), None);
    let foreign = format!("fleetobs:{}", digest(5).to_hex());
    assert_eq!(PolicyRecordKind::of_record_id(&foreign), None);
}

#[test]
fn capture_without_chosen_token_logprobs_fails_closed() {
    assert_eq!(
        capability(false, true).validate(),
        Err(PolicyRefusal::LogprobsUnsupported)
    );
    assert!(capability(false, false).validate().is_ok());
    let mut unscoped = capability(true, true);
    unscoped.controls.capture.scope = None;
    assert_eq!(
        unscoped.validate().unwrap_err().code(),
        "POLICY_INVALID_RECORD"
    );
}

#[test]
fn controls_default_off() {
    let controls = PolicyControls::default();
    assert!(!controls.capture.enabled && !controls.train.enabled && !controls.promote.enabled);
    let decoded: PolicyControls = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(decoded, controls);
}

#[test]
fn capture_dimensions_must_agree() {
    assert!(capture(CaptureCompletion::Terminal, None)
        .validate()
        .is_ok());
    let mut short_log_q = capture(CaptureCompletion::Terminal, None);
    short_log_q.log_q = array(ArrayEncoding::F32Le, 3, 4);
    assert!(short_log_q.validate().is_err());
    let mut wrong_length = capture(CaptureCompletion::Terminal, None);
    wrong_length.token_ids.length += 1;
    assert!(wrong_length.validate().is_err());
    let mut swapped = capture(CaptureCompletion::Terminal, None);
    swapped.action_mask = array(ArrayEncoding::U32Le, 10, 4);
    assert!(swapped.validate().is_err());
    let mut too_many_policy_tokens = capture(CaptureCompletion::Terminal, None);
    too_many_policy_tokens.policy_token_count = 11;
    assert!(too_many_policy_tokens.validate().is_err());
    assert_eq!(
        capture(CaptureCompletion::Terminal, None)
            .held_blobs()
            .len(),
        3
    );
}

#[test]
fn only_terminal_verified_captures_are_trainer_eligible() {
    let cases = [
        (
            CaptureCompletion::Terminal,
            Some(RewardEvidenceSource::IndependentVerifier),
            CaptureEligibility::Eligible,
        ),
        (
            CaptureCompletion::Terminal,
            Some(RewardEvidenceSource::Rubric),
            CaptureEligibility::Eligible,
        ),
        (
            CaptureCompletion::Terminal,
            Some(RewardEvidenceSource::SelfReported),
            CaptureEligibility::UnverifiedReward,
        ),
        (
            CaptureCompletion::Terminal,
            None,
            CaptureEligibility::NoReward,
        ),
        (
            CaptureCompletion::Truncated,
            Some(RewardEvidenceSource::Rubric),
            CaptureEligibility::NotTerminal,
        ),
        (
            CaptureCompletion::Aborted,
            None,
            CaptureEligibility::NotTerminal,
        ),
    ];
    for (completion, evidence, expected) in cases {
        assert_eq!(capture(completion, evidence).eligibility(), expected);
    }
}

#[test]
fn ops_carry_their_authz_action_and_wire_tag() {
    let get = PolicyEvolutionOp::Get {
        request: PolicyRecordGetRequest {
            record_id: id("polver:x"),
        },
    };
    assert!(!get.is_mutation());
    assert_eq!(get.authz_action(), "policy:read");
    let put = PolicyEvolutionOp::PutCapability {
        request: capability(true, true),
    };
    assert!(put.is_mutation());
    assert_eq!(put.authz_action(), "admin:policy-capability");
    let encoded = rmp_serde::to_vec_named(&put).unwrap();
    let tag = rmp_serde::from_slice::<serde_json::Value>(&encoded).unwrap()["op"].clone();
    assert_eq!(tag, serde_json::json!(put.name()));
    let decoded: PolicyEvolutionOp = rmp_serde::from_slice(&encoded).unwrap();
    assert_eq!(decoded, put);
    assert_eq!(
        put.into_record().unwrap().kind(),
        PolicyRecordKind::Capability
    );
    assert!(get.into_record().is_err());
}

// spec: MEDULLA-DECISION-ENGINE-R811.1
#[test]
fn every_policy_operation_and_receipt_round_trips() {
    let version = ModelPolicyVersion {
        checkpoint_digest: digest(10),
        adapter_digest: Some(digest(11)),
        tokenizer_digest: digest(12),
        artifact_ref: id("artifacts:policy-v2"),
        parent_version_id: Some(id("polver:base")),
        origin: VersionOrigin::Trained {
            training_run_id: id("poltrain:1"),
        },
    };
    let training_run = TrainingRun {
        capability_id: id("polcap:1"),
        work_item_id: id("work:1"),
        base_version_id: id("polver:base"),
        input_capture_ids: medulla_method_contract::contract::BoundedVec::new(vec![id(
            "polcapture:1",
        )])
        .unwrap(),
        method: TrainingMethod::Klpo {
            estimator: KlEstimator::SampledToken,
        },
        adapter: AdapterSpec::Lora { rank: 8 },
        trainer_image_digest: digest(13),
        hyperparameters_digest: digest(14),
        resources: ResourceObservation {
            wall_ms: 100,
            gpu_seconds: 2,
            peak_memory_bytes: 4096,
        },
        outcome: TrainingRunOutcome::Succeeded {
            output: TrainingOutput {
                artifact_digest: digest(15),
                artifact_ref: id("artifacts:policy-v2"),
            },
        },
        log: None,
    };
    let evaluation = PolicyEvaluation {
        subject: RevisionSubject::ModelPolicy {
            family_ref: "family:policy".into(),
        },
        revision_ref: id("polver:policy-v2"),
        champion_revision_ref: Some(id("polver:base")),
        evaluation_set_digest: digest(16),
        evaluator_digest: digest(17),
        evaluator_kind: medulla_decision_policy_types::decision::held_out::GraderKind::Annotation,
        held_out_trajectory_ids: medulla_method_contract::contract::BoundedVec::new(vec![id(
            "poltraj:held-1",
        )])
        .expect("held-out ids within bound"),
        metrics: EvaluationMetrics {
            task_success_ppm: 900_000,
            baseline_task_success_ppm: 850_000,
            cost_micros: 12,
            latency_p50_ms: 4,
            latency_p95_ms: 9,
            gpu_seconds: 2,
            trace_completeness_ppm: 1_000_000,
            unsupported_replay_mass_ppm: 0,
        },
        safety: SafetyOutcome::Passed,
        verdict: EvaluationVerdict::Accepted,
        report: None,
    };
    let operations = [
        PolicyEvolutionOp::PutCapability {
            request: capability(true, true),
        },
        PolicyEvolutionOp::CommitCapture {
            request: capture(
                CaptureCompletion::Terminal,
                Some(RewardEvidenceSource::IndependentVerifier),
            ),
        },
        PolicyEvolutionOp::RegisterModelPolicyVersion { request: version },
        PolicyEvolutionOp::CommitTrainingRun {
            request: training_run,
        },
        PolicyEvolutionOp::CommitPolicyEvaluation {
            request: evaluation,
        },
        PolicyEvolutionOp::Get {
            request: PolicyRecordGetRequest {
                record_id: id("polver:policy-v2"),
            },
        },
    ];
    for operation in operations {
        assert_eq!(msgpack_round_trip(&operation), operation);
    }

    let record = PolicyEvolutionRecord::Capability {
        record: capability(true, true),
    };
    let record_id = record.record_id("tenant-a").unwrap();
    let receipt = PolicyRecordReceipt {
        record_id: record_id.clone(),
        kind: PolicyRecordKind::Capability,
        disposition: PolicyWriteDisposition::Written,
        eligibility: Some(CaptureEligibility::Eligible),
        observed_at_ms: 42,
    };
    assert_eq!(msgpack_round_trip(&receipt), receipt);

    let view = PolicyRecordView {
        record_id: record_id.clone(),
        recorded_by: "actor:policy".into(),
        recorded_at_ms: 42,
        record: record.clone(),
    };
    assert_eq!(msgpack_round_trip(&view), view);

    let stored = StoredPolicyRecord {
        record_id,
        tenant_id: "tenant-a".into(),
        recorded_by: "actor:policy".into(),
        recorded_at_ms: 42,
        record,
    };
    assert_eq!(msgpack_round_trip(&stored), stored);

    let stored_result = PolicyRecordStored {
        created: true,
        changed_work_item_ids: vec!["work:1".into()],
    };
    assert_eq!(msgpack_round_trip(&stored_result), stored_result);
}

#[test]
fn a_trained_version_names_its_adapter_and_parent() {
    let mut version = ModelPolicyVersion {
        checkpoint_digest: digest(1),
        adapter_digest: None,
        tokenizer_digest: digest(2),
        artifact_ref: id("artifacts:v2"),
        parent_version_id: None,
        origin: VersionOrigin::Trained {
            training_run_id: id("poltrain:x"),
        },
    };
    assert!(version.validate().is_err());
    version.adapter_digest = Some(digest(8));
    version.parent_version_id = Some(id("polver:base"));
    assert!(version.validate().is_ok());
}

#[test]
fn refusals_render_their_stable_code_first() {
    let refusal = PolicyRefusal::RecordMissing("polver:x".into());
    assert_eq!(refusal.to_string(), "POLICY_RECORD_MISSING: polver:x");
    assert_eq!(
        PolicyRefusal::CaptureDisabled.to_string(),
        "POLICY_CAPTURE_DISABLED: "
    );
}

/// Verifies MEDULLA-DECISION-ENGINE-R010.100.2: Fold existing per-feature refusal enums
// spec: MEDULLA-DECISION-ENGINE-R010.100.2
#[test]
fn outcome_refusal_enums_map_to_folded_codes() {
    use crate::decision::answer_ranking::AnswerRankingRefusal as Ranking;
    use crate::decision::context_budget::{ContextBudgetLimit, ContextBudgetRefusal as Budget};
    use crate::decision::rapid_r056::CertificateRefusal as Certificate;
    use medulla_decision_statistical_types::decision::codes;
    use medulla_decision_statistical_types::decision::defect_triage::TriageAbstainReason as Triage;
    use medulla_decision_statistical_types::decision::record::outcome::refusal::DecisionRefusal;

    fn all_folded(refusals: &[&dyn DecisionRefusal]) {
        let mut seen = std::collections::BTreeSet::new();
        for refusal in refusals {
            let code = refusal.code();
            assert!(
                codes::FOLDED.contains(&code),
                "{} is not folded",
                code.as_str()
            );
            assert!(seen.insert(code.as_str()), "{} is shared", code.as_str());
        }
    }
    all_folded(&[
        &Certificate::ModelDigestMismatch {
            certified: "a".into(),
            expected: "b".into(),
        },
        &Certificate::BranchBudgetExceeded {
            branch_count: 2,
            budget: 1,
        },
        &Ranking::VerifierNamed {
            verifier: "v".into(),
        },
        &Ranking::TooFewCandidates { count: 1 },
        &Ranking::RevisionBoundExceeded {
            needed: 2,
            bound: 1,
        },
        &Ranking::InvalidRetain { retain_top_k: 0 },
        &Ranking::DuplicateCandidate {
            candidate_id: "c".into(),
        },
        &Ranking::UnknownCandidate {
            candidate_id: "c".into(),
        },
        &Ranking::DuplicateComparison {
            first: "a".into(),
            second: "b".into(),
        },
        &Ranking::IncompleteComparisons { missing: 1 },
        &Budget::BudgetExhausted {
            limit: ContextBudgetLimit::MaxCost,
            observed: 1,
        },
        &Budget::TooManyItems {
            max_items: 1,
            observed: 2,
        },
        &Triage::NoSymbolMatch,
        &Triage::NoOwner,
        &Triage::InsufficientEvidence,
    ]);
    // Every policy refusal keeps its stable code string and registers it.
    let policy = [
        PolicyRefusal::InvalidRecord("x".into()),
        PolicyRefusal::CapabilityMissing,
        PolicyRefusal::CaptureDisabled,
        PolicyRefusal::TrainDisabled,
        PolicyRefusal::LogprobsUnsupported,
        PolicyRefusal::SamplerMismatch,
        PolicyRefusal::TrajectoryMissing,
        PolicyRefusal::TrajectoryLengthMismatch,
        PolicyRefusal::BlobMissing("x".into()),
        PolicyRefusal::RecordMissing("x".into()),
        PolicyRefusal::RunNotSucceeded,
        PolicyRefusal::CaptureIneligible("x".into()),
        PolicyRefusal::RecordTampered("x".into()),
        PolicyRefusal::EvaluationOverlapsTraining("x".into()),
        PolicyRefusal::SplitOverlap("x".into()),
        PolicyRefusal::SubjectUnsupported("x".into()),
        PolicyRefusal::NativeAuthorityRequired,
    ];
    let refs: Vec<&dyn DecisionRefusal> =
        policy.iter().map(|p| p as &dyn DecisionRefusal).collect();
    all_folded(&refs);
    for refusal in &policy {
        assert_eq!(DecisionRefusal::code(refusal).as_str(), refusal.code());
    }
}

// spec: MEDULLA-DECISION-ENGINE-R830.11
#[test]
fn no_writer_sets_status_outside_apply() {
    // The census named `TrainingRun.status`. The record is a receipt written once, with its
    // outcome; it never moves, so it has no machine. The Rust field is `outcome`; the stored
    // and served key stays `status`, and no code assigns the field after construction.
    let run: TrainingRun = serde_json::from_value(serde_json::json!({
        "capability_id": "polcap:1", "work_item_id": "work:1", "base_version_id": "polver:base",
        "input_capture_ids": ["polcapture:1"],
        "method": {"method": "klpo", "estimator": {"estimator": "sampled_token"}},
        "adapter": {"adapter": "lora", "rank": 8},
        "trainer_image_digest": "0d".repeat(32), "hyperparameters_digest": "0e".repeat(32),
        "status": {"status": "failed"},
    }))
    .expect("wire key status");
    assert_eq!(run.outcome, TrainingRunOutcome::Failed);
    assert_eq!(
        serde_json::to_value(&run).unwrap()["status"],
        serde_json::json!({"status": "failed"})
    );
    let source = include_str!("records.rs");
    let production = source.split("#[cfg(test)]").next().unwrap();
    assert!(!production.contains("TrainingRunStatus"));
    assert!(!production.contains(".outcome ="));
}
