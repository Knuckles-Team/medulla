//! Evolution-tuned knobs (MEDULLA-DECISION-ENGINE-R179.2, R179.4): a pinned
//! policy's knob values are what a family reads, an absent knob reads its spec
//! default, and a knob-set revision is refused outside the registry's rules.

use std::collections::BTreeMap;

use medulla_h_decide_stat_tests::decide::stat_tests::*;
use {
    medulla_decision_statistical_types::decision::knobs::check_revision,
    medulla_decision_statistical_types::decision::knobs::KnobName,
    medulla_decision_statistical_types::decision::knobs::KnobRefusalCode,
    medulla_decision_statistical_types::decision::knobs::KnobSafety,
    medulla_decision_statistical_types::decision::knobs::KnobSpec,
    medulla_decision_statistical_types::decision::knobs::KnobValue,
};

const FAMILY: &[KnobSpec] = &[
    KnobSpec {
        name: "probe.batch",
        unit: "turns",
        default: KnobValue::Integer(8),
        min: KnobValue::Integer(1),
        max: KnobValue::Integer(64),
        safety: KnobSafety::Tunable,
    },
    KnobSpec {
        name: "probe.window",
        unit: "ms",
        default: KnobValue::DurationMs(30_000),
        min: KnobValue::DurationMs(1_000),
        max: KnobValue::DurationMs(600_000),
        safety: KnobSafety::Tunable,
    },
    KnobSpec {
        name: "probe.floor",
        unit: "tokens",
        default: KnobValue::Integer(64),
        min: KnobValue::Integer(64),
        max: KnobValue::Integer(64),
        safety: KnobSafety::Fixed,
    },
];

/// Verifies MEDULLA-DECISION-ENGINE-R179.2: Policy carries knob values; families read them.
// spec: MEDULLA-DECISION-ENGINE-R179.2
#[tokio::test]
async fn decide_reads_the_pinned_knob_value_and_falls_back_to_the_default() {
    let h = Harness::new().await;
    let mut policy = medulla_decision_statistical_types::decision::DecisionPolicy::engine_default();
    policy
        .knobs
        .insert(KnobName::new("probe.batch"), KnobValue::Integer(16));
    let pin = h.publish_policy("policy-knobs", &policy);
    let pinned = medulla_h_decide_base::decide::stat_support::resolve_policy(
        &h.store,
        TENANT,
        &DecisionPolicyRef::Pinned { component: pin },
    )
    .unwrap();
    assert_eq!(pinned.policy.knob(&FAMILY[0]), KnobValue::Integer(16));
    assert_eq!(
        pinned.policy.knob(&FAMILY[1]),
        KnobValue::DurationMs(30_000)
    );
    let default = medulla_h_decide_base::decide::stat_support::resolve_policy(
        &h.store,
        TENANT,
        &DecisionPolicyRef::Default,
    )
    .unwrap();
    assert_eq!(default.policy.knob(&FAMILY[0]), KnobValue::Integer(8));
}

/// Verifies MEDULLA-DECISION-ENGINE-R179.4: Knob refusals.
// spec: MEDULLA-DECISION-ENGINE-R179.4
#[test]
fn knob_revision_refusals() {
    let revision = |name: &str, value: KnobValue| BTreeMap::from([(KnobName::new(name), value)]);
    assert_eq!(
        check_revision(&[FAMILY], &revision("probe.batch", KnobValue::Integer(32))),
        Ok(())
    );
    for (name, value, code) in [
        (
            "probe.batch",
            KnobValue::Integer(65),
            KnobRefusalCode::KnobOutOfBounds,
        ),
        (
            "probe.window",
            KnobValue::DurationMs(999),
            KnobRefusalCode::KnobOutOfBounds,
        ),
        (
            "probe.batch",
            KnobValue::DurationMs(8),
            KnobRefusalCode::KnobOutOfBounds,
        ),
        (
            "probe.floor",
            KnobValue::Integer(64),
            KnobRefusalCode::KnobNotTunable,
        ),
        (
            "probe.missing",
            KnobValue::Integer(1),
            KnobRefusalCode::KnobUnknown,
        ),
    ] {
        let refused = check_revision(&[FAMILY], &revision(name, value)).unwrap_err();
        assert_eq!(refused, (KnobName::new(name), code));
    }
    assert_eq!(
        KnobRefusalCode::KnobOutOfBounds.code(),
        "KNOB_OUT_OF_BOUNDS"
    );
    assert_eq!(KnobRefusalCode::KnobNotTunable.code(), "KNOB_NOT_TUNABLE");
    assert_eq!(KnobRefusalCode::KnobUnknown.code(), "KNOB_UNKNOWN");
}

/// Verifies MEDULLA-DECISION-ENGINE-R179.8: Participant memory knobs.
// spec: MEDULLA-DECISION-ENGINE-R179.8
#[test]
fn participant_knobs_are_registered_and_tunable() {
    use medulla_decision_types_decision_fixtures::decision::knob_families::REGISTRY;
    let revision = |name: &str, value: KnobValue| BTreeMap::from([(KnobName::new(name), value)]);
    for (name, inside, outside) in [
        ("memory.derive_batch_turns", 16, 65),
        ("participant.card_token_budget", 800, 63),
        ("participant.ask_max_claims", 50, 101),
        ("profile.document_set_max_members", 100, 9),
    ] {
        assert_eq!(
            check_revision(REGISTRY, &revision(name, KnobValue::Integer(inside))),
            Ok(()),
            "{name}"
        );
        assert_eq!(
            check_revision(REGISTRY, &revision(name, KnobValue::Integer(outside))),
            Err((KnobName::new(name), KnobRefusalCode::KnobOutOfBounds)),
            "{name}"
        );
    }
    // A Fixed knob in a registry beside the participant tables stays frozen.
    let mut frozen = REGISTRY.to_vec();
    frozen.push(FAMILY);
    assert_eq!(
        check_revision(&frozen, &revision("probe.floor", KnobValue::Integer(64))),
        Err((
            KnobName::new("probe.floor"),
            KnobRefusalCode::KnobNotTunable
        ))
    );
}

/// Verifies MEDULLA-DECISION-ENGINE-R179.5: Knob premises.
// spec: MEDULLA-DECISION-ENGINE-R179.5
#[tokio::test]
async fn record_lists_every_knob_read() {
    use medulla_decision_policy_types::decision::knob_families::route::KNOBS as ROUTE;
    use medulla_decision_stats::decision::drift::KNOBS as DRIFT;
    let h = Harness::new().await;
    let schema_pin = h
        .publish_test_component(
            "schema-knobs",
            AgentComponentKind::FeatureSchema,
            "knob features",
            Some(&schema()),
            None,
        )
        .unwrap();
    let mut policy = medulla_decision_statistical_types::decision::DecisionPolicy::engine_default();
    policy.knobs.insert(
        KnobName::new("drift.shift_threshold"),
        KnobValue::DecimalMicros(400_000),
    );
    let pin = h.publish_policy("policy-knob-premises", &policy);
    let batch = decide(
        &h,
        request(
            &schema_pin,
            None,
            DecisionPolicyRef::Pinned { component: pin },
            QuestionSafety::Ordinary,
        ),
    )
    .await
    .unwrap();
    let record = &batch.records.as_slice()[0];
    let facts: Vec<&str> = record
        .premises
        .iter()
        .filter(|p| p.fact.starts_with("knob:"))
        .map(|p| p.fact.as_str())
        .collect();
    // The question is a Route: the decision reads the drift knobs and the
    // route family's own knobs, and the record names every one of them.
    assert_eq!(
        facts.len(),
        DRIFT.len() + ROUTE.len(),
        "one premise per knob read"
    );
    for spec in DRIFT.iter().chain(ROUTE) {
        assert!(
            facts
                .iter()
                .any(|f| f.starts_with(&format!("knob:{}=", spec.name))),
            "{}",
            spec.name
        );
    }
    assert!(facts.contains(&"knob:drift.shift_threshold=0.400000"));
    assert!(facts.contains(&"knob:drift.vocabulary_growth_points=5"));
}

/// The `drift.shift_threshold` knob premise a decision's record lists.
fn shift_threshold_fact(batch: &DecisionBatch) -> String {
    batch.records.as_slice()[0]
        .premises
        .iter()
        .find(|p| p.fact.starts_with("knob:drift.shift_threshold="))
        .map(|p| p.fact.clone())
        .expect("the record lists the drift knob it read")
}

/// Verifies MEDULLA-DECISION-ENGINE-R179.3: a knob-set revision is a challenger
/// candidate; one compare-and-set on the champion pointer promotes it and one
/// more rolls it back, and the served decision follows the pointer.
// spec: MEDULLA-DECISION-ENGINE-R179.3
#[tokio::test]
async fn a_promoted_knob_revision_changes_the_served_decision_and_rolls_back() {
    use {
        medulla_h_decide_base::decide::stat_pointer::activate,
        medulla_h_decide_base::decide::stat_pointer::rollback,
        medulla_h_decide_base::decide::stat_pointer::PointerMove,
        medulla_h_decide_base::decide::stat_pointer::Qualified,
    };
    let h = Harness::new().await;
    let schema_pin = h
        .publish_test_component(
            "schema-champion",
            AgentComponentKind::FeatureSchema,
            "champion features",
            Some(&schema()),
            None,
        )
        .unwrap();
    let policy_id = "policy-champion";
    let base = medulla_decision_statistical_types::decision::DecisionPolicy::engine_default();
    let first = h.publish_policy(policy_id, &base);
    let mut revised = base.clone();
    revised.knobs.insert(
        KnobName::new("drift.shift_threshold"),
        KnobValue::DecimalMicros(400_000),
    );
    let second = h.publish_policy(policy_id, &revised);
    assert_eq!(first.component_id, second.component_id);
    let digest_of = |policy: &medulla_decision_statistical_types::decision::DecisionPolicy| {
        medulla_decision_statistical_types::decision::digest::policy_part::policy_digest(policy)
    };
    let serve = || async {
        decide(
            &h,
            request(
                &schema_pin,
                None,
                DecisionPolicyRef::Champion {
                    policy_id: policy_id.to_string(),
                },
                QuestionSafety::Ordinary,
            ),
        )
        .await
        .unwrap()
    };
    let at = |now_ms: u64| PointerMove {
        tenant: TENANT,
        key: format!("champion:knob_set:{policy_id}"),
        principal: "operator",
        now_ms,
    };
    let qualified =
        |policy: &medulla_decision_statistical_types::decision::DecisionPolicy| Qualified {
            target: digest_of(policy),
            receipt_digest: "sha256:receipt".to_string(),
        };

    // Nothing is promoted: the engine default serves.
    let before = shift_threshold_fact(&serve().await);
    assert_ne!(before, "knob:drift.shift_threshold=0.400000");

    // Promote the first revision, then the challenger.
    activate(&h.store, &at(1), &qualified(&base)).unwrap();
    assert_eq!(shift_threshold_fact(&serve().await), before);
    activate(&h.store, &at(2), &qualified(&revised)).unwrap();
    assert_eq!(
        shift_threshold_fact(&serve().await),
        "knob:drift.shift_threshold=0.400000"
    );

    // Rollback is one pointer move back to the prior revision.
    rollback(&h.store, &at(3)).unwrap();
    assert_eq!(shift_threshold_fact(&serve().await), before);
}
