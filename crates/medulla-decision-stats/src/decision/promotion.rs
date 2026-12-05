//! The promotion protocol for a full-label evaluation (EH-295).
//!
//! On top of accuracy, Brier, ECE and empirical coverage (see
//! [`super::evaluate`]), a candidate head is measured on: soft accuracy and
//! score error (the Laya four, comparable to published numbers); abstention
//! AND accuracy on what it answered -- a good abstainer must be more accurate
//! on what it answers, else its abstention is noise; cost per decision in
//! multiply-accumulates; decision stability -- two independent reads of the
//! same state must be byte-identical, because the decision is recorded and
//! must replay; calibration drift between the earlier and the later half of
//! the items by recorded time; and coverage per calibration class (domain).
//! Each measurement that fails its gate names the gate in the receipt, and a
//! receipt with any failed gate does not pass, so the head is not promoted.

use std::collections::BTreeMap;

use medulla_decision_statistical_types::decision::statistical::errors::StatisticalErrorCode;
use medulla_decision_types_decision_fixtures::{
    decision::jobs::ClassCoverage, decision::jobs::ClassLabelMetrics,
    decision::jobs::PromotionMetrics,
};
use medulla_types_contract::contract::BoundedVec;
use {
    medulla_decision_statistical_types::decision::StatisticalPolicy,
    medulla_decision_statistical_types::decision::UnitRationalWire,
};

use medulla_decision_outcome_types::decision::promotion::{
    ChampionPointer, PromotionVerdict, RollbackDecision, BOOTSTRAP_LEVEL, BOOTSTRAP_RESAMPLES,
    KNOBS as PROMOTION_KNOBS, MEASURED_FACT_MIN_CASES, MIN_CASES, MIN_MARGIN, REGRESSION_MARGIN,
    REGRESSION_WINDOW,
};
use medulla_decision_policy_types::decision::knob_families::retrieval::adopt_margin_micros;
use medulla_decision_policy_types::decision::skill_evolution::RolloutSet;
use medulla_decision_statistical_types::decision::knobs::KnobValue;
use medulla_decision_statistical_types::decision::DecisionPolicy;
use medulla_types_contract::refusal_code::RefusalCode;
use {
    medulla_decision_policy_types::decision::held_out::HeldOutEvidence,
    medulla_decision_policy_types::decision::held_out::ReceiptKind,
    medulla_decision_policy_types::decision::held_out::RevisionSubject,
};
use {
    medulla_decision_statistical_types::decision::codes::ADOPTION_NOT_PROVEN,
    medulla_decision_statistical_types::decision::codes::EVAL_SET_NOT_INDEPENDENT,
    medulla_decision_statistical_types::decision::codes::MEASUREMENT_NOT_NEWER,
    medulla_decision_statistical_types::decision::codes::PROMOTION_EVAL_TOO_SMALL,
    medulla_decision_statistical_types::decision::codes::PROMOTION_JUDGE_ONLY,
    medulla_decision_statistical_types::decision::codes::PROMOTION_NO_BASELINE,
    medulla_decision_statistical_types::decision::codes::REVIEW_APPROVAL_REQUIRED,
    medulla_decision_statistical_types::decision::codes::REVIEW_NOT_INDEPENDENT,
};

use super::head_eval::top_index;
use super::quant::{exact_wire, level, q32, unit_wire};
use medulla_numeric::{risk::clopper_pearson, risk::BinomialCounts, risk::IntervalSide};
use {
    medulla_decision_stats_records::decision::refusal::Refusal,
    medulla_decision_stats_records::decision::refusal::RefusalResult,
};

/// Largest mean cost a promoted head may spend per decision, in
/// multiply-accumulates. The largest resident scorer (64 options, 32
/// features, width 16) spends 217,088.
pub const MAX_MACS_PER_DECISION: u64 = 1 << 18;

/// One evaluated item as the protocol sees it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Observation<'a> {
    pub(crate) class_key: &'a str,
    pub(crate) recorded_at_ms: u64,
    /// `None` when the item was out of distribution (the head abstained).
    pub(crate) probabilities: Option<&'a [f64]>,
    pub(crate) acceptable: &'a [usize],
    /// The prediction set met the acceptability set (calibrated heads only).
    pub(crate) covered: bool,
    /// The act rule acted.
    pub(crate) answered: bool,
    pub(crate) macs: u64,
    pub(crate) stable: bool,
}

/// Running totals over the evaluated items.
#[derive(Debug, Clone, Default)]
pub(crate) struct Protocol {
    n: u64,
    n_read: u64,
    soft_mass: f64,
    absolute_error: f64,
    answered: u64,
    answered_hits: u64,
    macs: u64,
    stable: u64,
    per_class: BTreeMap<String, ClassTally>,
    timed: Vec<(u64, bool)>,
}

#[derive(Debug, Clone, Copy, Default)]
struct ClassTally {
    n_items: u64,
    covered: u64,
    top1_hits: u64,
    acted: u64,
    acted_wrong: u64,
}

fn class_metrics(
    class: ClassTally,
    statistical: &StatisticalPolicy,
    calibrated: bool,
) -> RefusalResult<Option<ClassLabelMetrics>> {
    if !calibrated || class.n_items < statistical.n_min {
        return Ok(None);
    }
    let delta = level(statistical.delta)?;
    let coverage = clopper_pearson(
        BinomialCounts::new(class.covered, class.n_items)?,
        delta,
        IntervalSide::TwoSided,
    )?;
    let act_risk_upper = (class.acted > 0)
        .then(|| {
            let interval = clopper_pearson(
                BinomialCounts::new(class.acted_wrong, class.acted)?,
                delta,
                IntervalSide::Upper,
            )?;
            unit_wire(interval.upper)
        })
        .transpose()?;
    Ok(Some(ClassLabelMetrics {
        top1_hits: class.top1_hits,
        delta: statistical.delta,
        coverage_lower: unit_wire(coverage.lower)?,
        coverage_upper: unit_wire(coverage.upper)?,
        acted: class.acted,
        acted_wrong: class.acted_wrong,
        act_risk_upper,
    }))
}

/// `hits / n` against `1 - alpha`, exactly.
fn meets_coverage(hits: u64, n: u64, alpha: UnitRationalWire) -> bool {
    let (num, den) = (
        u128::from(alpha.numerator()),
        u128::from(alpha.denominator()),
    );
    u128::from(hits) * den >= u128::from(n) * (den - num)
}

/// Answered accuracy must reach overall accuracy, and exceed it whenever the
/// head abstained on something and was not already perfect.
fn answered_ok(answered: u64, answered_hits: u64, top1: u64, n: u64) -> bool {
    let abstained = n - answered;
    if answered == 0 || abstained == 0 {
        return true;
    }
    let (lhs, rhs) = (
        u128::from(answered_hits) * u128::from(n),
        u128::from(top1) * u128::from(answered),
    );
    if top1 < n {
        lhs > rhs
    } else {
        lhs >= rhs
    }
}

/// Early-minus-late coverage shortfall at most alpha.
fn drift_ok(early: (u64, u64), late: (u64, u64), alpha: UnitRationalWire) -> bool {
    let ((ec, en), (lc, ln)) = (early, late);
    let shortfall = i128::from(ec) * i128::from(ln) - i128::from(lc) * i128::from(en);
    shortfall * i128::from(alpha.denominator())
        <= i128::from(alpha.numerator()) * i128::from(en) * i128::from(ln)
}

fn covered_count(slice: &[(u64, bool)]) -> (u64, u64) {
    (
        slice.iter().filter(|(_, c)| *c).count() as u64,
        slice.len() as u64,
    )
}

fn rate(pair: (u64, u64)) -> RefusalResult<UnitRationalWire> {
    exact_wire(pair.0, pair.1.max(1))
}

impl Protocol {
    /// Record one item.
    pub(crate) fn record(&mut self, item: &Observation) {
        self.n += 1;
        self.macs += item.macs;
        self.stable += u64::from(item.stable);
        let class = self
            .per_class
            .entry(item.class_key.to_string())
            .or_default();
        class.n_items += 1;
        class.covered += u64::from(item.covered);
        self.timed.push((item.recorded_at_ms, item.covered));
        let Some(p) = item.probabilities else {
            return;
        };
        let top = top_index(p).unwrap_or(0);
        let hit = item.acceptable.contains(&top);
        class.top1_hits += u64::from(hit);
        class.acted += u64::from(item.answered);
        class.acted_wrong += u64::from(item.answered && !hit);
        self.n_read += 1;
        self.soft_mass += item.acceptable.iter().map(|&i| p[i]).sum::<f64>();
        self.absolute_error += (p[top] - f64::from(u8::from(hit))).abs();
        self.answered += u64::from(item.answered);
        self.answered_hits += u64::from(item.answered && hit);
    }

    /// Early and late halves by recorded time; `None` when every item
    /// carries one time.
    fn halves(&self) -> Option<((u64, u64), (u64, u64))> {
        let mut timed = self.timed.clone();
        timed.sort_by_key(|(at, _)| *at);
        let (first, last) = (timed.first()?.0, timed.last()?.0);
        if first == last {
            return None;
        }
        let (early, late) = timed.split_at(timed.len() / 2);
        Some((covered_count(early), covered_count(late)))
    }

    fn gates(
        &self,
        top1: u64,
        calibrated: bool,
        statistical: &StatisticalPolicy,
    ) -> Vec<&'static str> {
        let alpha = statistical.alpha;
        let classes_ok = self.per_class.values().all(|class| {
            class.n_items < statistical.n_min || meets_coverage(class.covered, class.n_items, alpha)
        });
        let drift = self.halves().is_none_or(|(e, l)| drift_ok(e, l, alpha));
        [
            (
                "accuracy_on_answered",
                answered_ok(self.answered, self.answered_hits, top1, self.n),
            ),
            ("decision_stability", self.stable == self.n),
            (
                "cost_per_decision",
                self.macs <= MAX_MACS_PER_DECISION.saturating_mul(self.n),
            ),
            ("calibration_drift", !calibrated || drift),
            ("class_coverage", !calibrated || classes_ok),
        ]
        .into_iter()
        .filter(|(_, ok)| !ok)
        .map(|(gate, _)| gate)
        .collect()
    }

    /// The metrics and every failed gate's name.
    pub(crate) fn finish(
        &self,
        top1: u64,
        calibrated: bool,
        statistical: &StatisticalPolicy,
    ) -> RefusalResult<(PromotionMetrics, Vec<String>)> {
        let read = self.n_read.max(1) as f64;
        let halves = self.halves().filter(|_| calibrated);
        let per_class: Vec<_> = self
            .per_class
            .iter()
            .map(|(class_key, &class)| {
                Ok(ClassCoverage {
                    class_key: class_key.clone(),
                    n_items: class.n_items,
                    covered: class.covered,
                    n_min: Some(statistical.n_min),
                    metrics: class_metrics(class, statistical, calibrated)?,
                })
            })
            .collect::<RefusalResult<_>>()?;
        let metrics = PromotionMetrics {
            soft_accuracy: q32(self.soft_mass / read)?,
            score_mae: q32(self.absolute_error / read)?,
            answered: self.answered,
            answered_hits: self.answered_hits,
            abstained: self.n - self.answered,
            macs_total: self.macs,
            stable_items: self.stable,
            early_coverage: halves.map(|(e, _)| rate(e)).transpose()?,
            late_coverage: halves.map(|(_, l)| rate(l)).transpose()?,
            per_class: BoundedVec::new(per_class)
                .map_err(|detail| Refusal::new(StatisticalErrorCode::DatasetInvalid, detail))?,
        };
        let failed = self.gates(top1, calibrated, statistical);
        Ok((metrics, failed.into_iter().map(str::to_string).collect()))
    }
}

/// What the promotion gate concluded about one challenger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromotionGate {
    /// The challenger wins; the champion pointer may move.
    Promote,
    /// The evidence is sound but the challenger does not win.
    Hold {
        /// The stable hold reason.
        reason: &'static str,
    },
    /// The evidence cannot decide; the refusal code names why.
    Abstain(RefusalCode),
}

fn integer_knob(policy: &DecisionPolicy, index: usize) -> u64 {
    match policy.knob(&PROMOTION_KNOBS[index]) {
        KnobValue::Integer(value) => u64::try_from(value).unwrap_or(0),
        _ => u64::MAX,
    }
}

fn margin_micros(policy: &DecisionPolicy) -> i64 {
    match policy.knob(&PROMOTION_KNOBS[MIN_MARGIN]) {
        KnobValue::DecimalMicros(value) => value,
        _ => i64::MAX,
    }
}

/// MEDULLA-DECISION-ENGINE-R812.2: does the challenger beat the champion by
/// the margin? Writes nothing. An evaluation set that is not independent,
/// a model judge's score alone, too few cases and a missing champion score
/// each abstain with their own code; a sound evidence record below the margin
/// holds with `margin_not_met`.
pub fn challenger_wins(evidence: &HeldOutEvidence, policy: &DecisionPolicy) -> PromotionGate {
    wins_by(evidence, policy, margin_micros(policy))
}

/// [`challenger_wins`] over an explicit margin, in micros.
fn wins_by(evidence: &HeldOutEvidence, policy: &DecisionPolicy, margin: i64) -> PromotionGate {
    if !evidence.independent {
        return PromotionGate::Abstain(EVAL_SET_NOT_INDEPENDENT);
    }
    if !evidence.grader_kind.decides_promotion() {
        return PromotionGate::Abstain(PROMOTION_JUDGE_ONLY);
    }
    if evidence.case_count < integer_knob(policy, MIN_CASES) {
        return PromotionGate::Abstain(PROMOTION_EVAL_TOO_SMALL);
    }
    if evidence.champion_score_ppm.is_none() {
        return PromotionGate::Abstain(PROMOTION_NO_BASELINE);
    }
    if evidence.delta_ppm >= margin {
        PromotionGate::Promote
    } else {
        PromotionGate::Hold {
            reason: "margin_not_met",
        }
    }
}

/// The SplitMix64 generator of the paired bootstrap.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// The bare hex digest of a rollout set: the receipt digest its evidence names
/// and the key suffix of its decision artifact (`rollouts:<digest>`).
pub fn rollout_set_digest(set: &RolloutSet) -> String {
    let text = medulla_query_types::solve_scalar::digest_text("eg/rollout-set/v1", set);
    text.strip_prefix(medulla_query_types::solve_scalar::DIGEST_TEXT_PREFIX)
        .unwrap_or(&text)
        .to_owned()
}

/// MEDULLA-DECISION-ENGINE-R654.2: the held-out evidence of a rollout set.
/// Rollouts pair by `(seed, task_id)`; an unpaired rollout (a side without a
/// score) is not a pair and does not count. `delta_ppm` is the lower bound of
/// the paired-bootstrap mean difference at `promotion.bootstrap_level`, over
/// `promotion.bootstrap_resamples` resamples drawn with SplitMix64 seeded by
/// the first 8 bytes of the set digest, so the same set always yields the same
/// bound whatever the thread count. Writes nothing.
pub fn paired_rollout_evidence(set: &RolloutSet, policy: &DecisionPolicy) -> HeldOutEvidence {
    let mut pairs: BTreeMap<(u64, &str), (i64, i64)> = BTreeMap::new();
    for rollout in set.rollouts.iter() {
        if let (Some(challenger), Some(champion)) =
            (rollout.challenger_score_ppm, rollout.champion_score_ppm)
        {
            pairs.insert(
                (rollout.seed, rollout.task_id.as_str()),
                (i64::from(challenger), i64::from(champion)),
            );
        }
    }
    let cases = pairs.len();
    let digest = rollout_set_digest(set);
    let mean = |total: i64| {
        if cases == 0 {
            0
        } else {
            total.div_euclid(cases as i64)
        }
    };
    let challenger_total: i64 = pairs.values().map(|(c, _)| *c).sum();
    let champion_total: i64 = pairs.values().map(|(_, h)| *h).sum();
    let diffs: Vec<i64> = pairs.values().map(|(c, h)| c - h).collect();
    let resamples = integer_knob(policy, BOOTSTRAP_RESAMPLES).max(1);
    let level = match policy.knob(&PROMOTION_KNOBS[BOOTSTRAP_LEVEL]) {
        KnobValue::DecimalMicros(value) => value.clamp(0, 1_000_000),
        _ => 1_000_000,
    };
    let seed = digest
        .get(..16)
        .and_then(|head| u64::from_str_radix(head, 16).ok())
        .unwrap_or(0);
    let delta_ppm = if diffs.is_empty() {
        0
    } else {
        let mut rng = SplitMix64(seed);
        let mut means: Vec<i64> = (0..resamples)
            .map(|_| {
                let total: i64 = (0..diffs.len())
                    .map(|_| diffs[(rng.next() % diffs.len() as u64) as usize])
                    .sum();
                total.div_euclid(diffs.len() as i64)
            })
            .collect();
        means.sort_unstable();
        let tail = (1_000_000 - level) as u128 * resamples as u128 / 1_000_000;
        means[(tail as usize).min(means.len() - 1)]
    };
    let set_digest = {
        let keys: Vec<(&u64, &&str)> = pairs.keys().map(|(seed, task)| (seed, task)).collect();
        let text = medulla_query_types::solve_scalar::digest_text("eg/rollout-pairs/v1", &keys);
        text.strip_prefix(medulla_query_types::solve_scalar::DIGEST_TEXT_PREFIX)
            .unwrap_or(&text)
            .to_owned()
    };
    HeldOutEvidence {
        schema_version:
            medulla_decision_policy_types::decision::held_out::HELD_OUT_EVIDENCE_SCHEMA_VERSION,
        subject: RevisionSubject::Program {
            program_ref: set.program_ref.clone(),
        },
        challenger_ref: set.challenger_ref.clone(),
        champion_ref: set.champion_ref.clone(),
        receipt_kind: ReceiptKind::RolloutSet,
        receipt_digest: digest,
        evaluation_set_digest: set_digest,
        challenger_score_ppm: mean(challenger_total),
        champion_score_ppm: set.champion_ref.as_ref().map(|_| mean(champion_total)),
        delta_ppm,
        case_count: cases as u64,
        independent: true,
        grader_kind: medulla_decision_policy_types::decision::held_out::GraderKind::TraceMetric,
        measurement: None,
        review: None,
    }
}

/// The score the champion lost between its promotion evidence and a later receipt over the same
/// evaluation set, when it lost more than the regression margin on a full window; otherwise the
/// reason no regression is shown. It does not ask whether a previous target exists: a canary
/// reads a regression without a champion to fall back to.
pub fn regression_drop(
    promoted: &HeldOutEvidence,
    latest: &HeldOutEvidence,
    policy: &DecisionPolicy,
) -> Result<i64, &'static str> {
    if promoted.evaluation_set_digest != latest.evaluation_set_digest {
        return Err("evaluation_set_mismatch");
    }
    if latest.case_count < integer_knob(policy, REGRESSION_WINDOW) {
        return Err("window_not_reached");
    }
    let margin = match policy.knob(&PROMOTION_KNOBS[REGRESSION_MARGIN]) {
        KnobValue::DecimalMicros(value) => value,
        _ => i64::MAX,
    };
    let drop = promoted
        .challenger_score_ppm
        .saturating_sub(latest.challenger_score_ppm);
    if drop <= margin {
        return Err("within_margin");
    }
    Ok(drop)
}

/// MEDULLA-DECISION-ENGINE-R805.2: does a later measurement of the champion
/// call for a rollback? `promoted` is the evidence the promotion won on and
/// `latest` a later one on the same `evaluation_set_digest`. The champion
/// rolls back to the pointer's previous target when `latest.case_count`
/// reaches `promotion.regression_window` and the score fell by more than
/// `promotion.regression_margin`. Scores are ppm; all arithmetic is integer.
/// Writes nothing.
pub fn regression_rollback(
    pointer: &ChampionPointer,
    promoted: &HeldOutEvidence,
    latest: &HeldOutEvidence,
    policy: &DecisionPolicy,
) -> PromotionVerdict {
    let hold = |reason: &str| PromotionVerdict::Hold {
        reason: reason.to_owned(),
    };
    let drop = match regression_drop(promoted, latest, policy) {
        Ok(drop) => drop,
        Err(reason) => return hold(reason),
    };
    let Some(previous) = pointer.parent_ref.clone() else {
        return hold("no_previous_target");
    };
    PromotionVerdict::Rollback(Box::new(RollbackDecision {
        pointer: pointer.clone(),
        from_ref: pointer.revision_ref.clone(),
        to_ref: previous,
        reason: format!("regression:drop_ppm={drop}"),
        evidence_refs: Vec::new(),
    }))
}

/// MEDULLA-DECISION-ENGINE-R805.11: the gate rule of the evidence's subject.
/// A `Definition` follows [`challenger_wins`] over its rollout receipt, as do
/// the subjects of R805.7. A `MeasuredFact` wins when its run is independent,
/// newer than the champion's and reaches `measured_fact.min_cases`. A
/// `GovernedSet` never wins on a score: it needs a review approval whose
/// reviewer is not its author.
pub fn subject_gate(
    subject: &RevisionSubject,
    evidence: &HeldOutEvidence,
    policy: &DecisionPolicy,
) -> PromotionGate {
    match subject {
        RevisionSubject::MeasuredFact { .. } => {
            if !evidence.independent {
                return PromotionGate::Abstain(EVAL_SET_NOT_INDEPENDENT);
            }
            let newer = evidence.measurement.is_some_and(|window| {
                window
                    .champion_observed_at_ms
                    .is_none_or(|champion| window.observed_at_ms > champion)
            });
            if !newer {
                return PromotionGate::Abstain(MEASUREMENT_NOT_NEWER);
            }
            if evidence.case_count < integer_knob(policy, MEASURED_FACT_MIN_CASES) {
                return PromotionGate::Abstain(PROMOTION_EVAL_TOO_SMALL);
            }
            PromotionGate::Promote
        }
        RevisionSubject::GovernedSet { .. } => match (&evidence.receipt_kind, &evidence.review) {
            (ReceiptKind::ReviewApproval, Some(review)) if review.reviewer != review.author => {
                PromotionGate::Promote
            }
            (ReceiptKind::ReviewApproval, Some(_)) => {
                PromotionGate::Abstain(REVIEW_NOT_INDEPENDENT)
            }
            _ => PromotionGate::Abstain(REVIEW_APPROVAL_REQUIRED),
        },
        // R821: the paired run must beat the champion by
        // `retrieval.adopt_margin`; a margin not met is a refusal, not a hold.
        RevisionSubject::RetrievalStrategy { .. } => {
            match wins_by(evidence, policy, adopt_margin_micros(policy)) {
                PromotionGate::Hold { .. } => PromotionGate::Abstain(ADOPTION_NOT_PROVEN),
                other => other,
            }
        }
        _ => challenger_wins(evidence, policy),
    }
}

#[cfg(test)]
mod gate_tests {
    use medulla_decision_outcome_types::decision::promotion::{KNOBS, MEASURED_FACT_MIN_CASES};
    use medulla_decision_statistical_types::decision::knobs::KnobValue;
    use medulla_decision_statistical_types::decision::DecisionPolicy;
    use {
        medulla_decision_policy_types::decision::held_out::DefinitionKind,
        medulla_decision_policy_types::decision::held_out::GraderKind,
        medulla_decision_policy_types::decision::held_out::HeldOutEvidence,
        medulla_decision_policy_types::decision::held_out::MeasurementWindow,
        medulla_decision_policy_types::decision::held_out::ReceiptKind,
        medulla_decision_policy_types::decision::held_out::ReviewApproval,
        medulla_decision_policy_types::decision::held_out::RevisionSubject,
        medulla_decision_policy_types::decision::held_out::HELD_OUT_EVIDENCE_SCHEMA_VERSION,
    };
    use {
        medulla_decision_statistical_types::decision::codes::EVAL_SET_NOT_INDEPENDENT,
        medulla_decision_statistical_types::decision::codes::MEASUREMENT_NOT_NEWER,
        medulla_decision_statistical_types::decision::codes::PROMOTION_EVAL_TOO_SMALL,
        medulla_decision_statistical_types::decision::codes::PROMOTION_JUDGE_ONLY,
        medulla_decision_statistical_types::decision::codes::PROMOTION_NO_BASELINE,
        medulla_decision_statistical_types::decision::codes::REVIEW_APPROVAL_REQUIRED,
        medulla_decision_statistical_types::decision::codes::REVIEW_NOT_INDEPENDENT,
    };

    use super::{challenger_wins, subject_gate, PromotionGate};

    fn evidence(subject: RevisionSubject, delta_ppm: i64, case_count: u64) -> HeldOutEvidence {
        HeldOutEvidence {
            schema_version: HELD_OUT_EVIDENCE_SCHEMA_VERSION,
            subject,
            challenger_ref: "challenger".to_owned(),
            champion_ref: Some("champion".to_owned()),
            receipt_kind: ReceiptKind::DecisionEval,
            receipt_digest: "sha256:aa".to_owned(),
            evaluation_set_digest: "sha256:bb".to_owned(),
            challenger_score_ppm: 800_000 + delta_ppm,
            champion_score_ppm: Some(800_000),
            delta_ppm,
            case_count,
            independent: true,
            grader_kind: GraderKind::Annotation,
            measurement: None,
            review: None,
        }
    }

    fn head() -> RevisionSubject {
        RevisionSubject::DecisionHead {
            component_id: "head-a".to_owned(),
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R812.2
    #[test]
    fn challenger_win_loss_tie_and_judge_refusal() {
        let policy = DecisionPolicy::engine_default();
        // Win: the margin (0.02) is reached exactly, and exceeded.
        assert_eq!(
            challenger_wins(&evidence(head(), 20_000, 50), &policy),
            PromotionGate::Promote
        );
        assert_eq!(
            challenger_wins(&evidence(head(), 90_000, 500), &policy),
            PromotionGate::Promote
        );
        // Loss and tie: held with the margin reason.
        let hold = PromotionGate::Hold {
            reason: "margin_not_met",
        };
        assert_eq!(
            challenger_wins(&evidence(head(), 19_999, 50), &policy),
            hold
        );
        assert_eq!(challenger_wins(&evidence(head(), 0, 50), &policy), hold);
        assert_eq!(
            challenger_wins(&evidence(head(), -40_000, 50), &policy),
            hold
        );
        // Refusals.
        let mut dependent = evidence(head(), 90_000, 500);
        dependent.independent = false;
        assert_eq!(
            challenger_wins(&dependent, &policy),
            PromotionGate::Abstain(EVAL_SET_NOT_INDEPENDENT)
        );
        assert_eq!(
            challenger_wins(&evidence(head(), 90_000, 49), &policy),
            PromotionGate::Abstain(PROMOTION_EVAL_TOO_SMALL)
        );
        let mut no_baseline = evidence(head(), 90_000, 500);
        no_baseline.champion_score_ppm = None;
        no_baseline.champion_ref = None;
        assert_eq!(
            challenger_wins(&no_baseline, &policy),
            PromotionGate::Abstain(PROMOTION_NO_BASELINE)
        );
        let mut judged = evidence(head(), 90_000, 500);
        judged.grader_kind = GraderKind::ModelJudge;
        assert_eq!(
            challenger_wins(&judged, &policy),
            PromotionGate::Abstain(PROMOTION_JUDGE_ONLY)
        );
        // Knobs: pinned values move the bar.
        let mut strict = DecisionPolicy::engine_default();
        strict.knobs.insert(
            KNOBS[super::MIN_MARGIN].knob_name(),
            KnobValue::DecimalMicros(100_000),
        );
        assert_eq!(
            challenger_wins(&evidence(head(), 90_000, 500), &strict),
            hold
        );
    }

    // spec: MEDULLA-DECISION-ENGINE-R805.11
    #[test]
    fn gate_rules_per_added_kind() {
        let policy = DecisionPolicy::engine_default();
        // Definition: follows challenger_wins.
        for kind in [
            DefinitionKind::Agent,
            DefinitionKind::Workflow,
            DefinitionKind::Team,
            DefinitionKind::HarnessComponent,
            DefinitionKind::HarnessBundle,
        ] {
            let subject = RevisionSubject::Definition {
                definition_kind: kind,
                definition_ref: "d".to_owned(),
            };
            let mut won = evidence(subject.clone(), 30_000, 60);
            won.receipt_kind = ReceiptKind::RolloutSet;
            assert_eq!(
                subject_gate(&subject, &won, &policy),
                PromotionGate::Promote
            );
            let mut lost = evidence(subject.clone(), 100, 60);
            lost.receipt_kind = ReceiptKind::RolloutSet;
            assert_eq!(
                subject_gate(&subject, &lost, &policy),
                PromotionGate::Hold {
                    reason: "margin_not_met"
                }
            );
        }
        // MeasuredFact: independent, newer, enough cases (default 30).
        let fact = RevisionSubject::MeasuredFact {
            model_ref: "m".to_owned(),
            property: "context_window".to_owned(),
        };
        let measured = |independent: bool, at: u64, champion: Option<u64>, cases: u64| {
            let mut e = evidence(fact.clone(), 0, cases);
            e.receipt_kind = ReceiptKind::MeasurementRun;
            e.independent = independent;
            e.measurement = Some(MeasurementWindow {
                observed_at_ms: at,
                champion_observed_at_ms: champion,
            });
            e
        };
        assert_eq!(
            subject_gate(&fact, &measured(true, 2_000, Some(1_000), 30), &policy),
            PromotionGate::Promote
        );
        assert_eq!(
            subject_gate(&fact, &measured(true, 2_000, None, 30), &policy),
            PromotionGate::Promote
        );
        assert_eq!(
            subject_gate(&fact, &measured(false, 2_000, Some(1_000), 30), &policy),
            PromotionGate::Abstain(EVAL_SET_NOT_INDEPENDENT)
        );
        assert_eq!(
            subject_gate(&fact, &measured(true, 1_000, Some(1_000), 30), &policy),
            PromotionGate::Abstain(MEASUREMENT_NOT_NEWER)
        );
        assert_eq!(
            subject_gate(&fact, &measured(true, 2_000, Some(1_000), 29), &policy),
            PromotionGate::Abstain(PROMOTION_EVAL_TOO_SMALL)
        );
        let mut no_window = measured(true, 2_000, Some(1_000), 30);
        no_window.measurement = None;
        assert_eq!(
            subject_gate(&fact, &no_window, &policy),
            PromotionGate::Abstain(MEASUREMENT_NOT_NEWER)
        );
        let mut relaxed = DecisionPolicy::engine_default();
        relaxed.knobs.insert(
            KNOBS[MEASURED_FACT_MIN_CASES].knob_name(),
            KnobValue::Integer(5),
        );
        assert_eq!(
            subject_gate(&fact, &measured(true, 2_000, Some(1_000), 5), &relaxed),
            PromotionGate::Promote
        );
        // GovernedSet: never on a score; a different reviewer approves.
        let set = RevisionSubject::GovernedSet {
            scope_ref: "policy-rules".to_owned(),
        };
        let reviewed = |author: &str, reviewer: &str| {
            let mut e = evidence(set.clone(), 900_000, 10_000);
            e.receipt_kind = ReceiptKind::ReviewApproval;
            e.review = Some(ReviewApproval {
                author: author.to_owned(),
                reviewer: reviewer.to_owned(),
            });
            e
        };
        assert_eq!(
            subject_gate(&set, &reviewed("alice", "bob"), &policy),
            PromotionGate::Promote
        );
        assert_eq!(
            subject_gate(&set, &reviewed("alice", "alice"), &policy),
            PromotionGate::Abstain(REVIEW_NOT_INDEPENDENT)
        );
        assert_eq!(
            subject_gate(&set, &evidence(set.clone(), 900_000, 10_000), &policy),
            PromotionGate::Abstain(REVIEW_APPROVAL_REQUIRED)
        );
        // Every GovernedSet knob is Fixed: the governed-set family declares none
        // a revision may move.
        assert!(KNOBS
            .iter()
            .filter(|spec| spec.name.starts_with("governed_set."))
            .all(|spec| spec.safety
                == medulla_decision_statistical_types::decision::knobs::KnobSafety::Fixed));
    }
}

#[cfg(test)]
mod class_metric_tests {
    use medulla_types_contract::contract::BoundedVec;
    use {
        medulla_decision_statistical_types::decision::QuantScaleTag,
        medulla_decision_statistical_types::decision::QuantisedValue,
        medulla_decision_statistical_types::decision::StatisticalPolicy,
        medulla_decision_statistical_types::decision::TraceFidelityLevel,
        medulla_decision_statistical_types::decision::UnitRationalWire,
    };

    use super::{Observation, Protocol};

    fn ratio(numerator: u64, denominator: u64) -> UnitRationalWire {
        UnitRationalWire::new(numerator, denominator).unwrap()
    }

    fn policy(n_min: u64) -> StatisticalPolicy {
        StatisticalPolicy {
            alpha: ratio(1, 10),
            epsilon: ratio(1, 20),
            delta: ratio(1, 20),
            n_min,
            min_support: 1,
            min_ess: QuantisedValue {
                scale: QuantScaleTag::Q32,
                value: 0,
            },
            min_outcome_fidelity: TraceFidelityLevel::FullStep,
            tenant_public_features: false,
            audit_sample: ratio(0, 1),
            approved_commit_principals: BoundedVec::default(),
            compact_after_ms: None,
            drop_blob_after_ms: None,
        }
    }

    fn observe(protocol: &mut Protocol, class_key: &str, acceptable: &[usize], acted: bool) {
        protocol.record(&Observation {
            class_key,
            recorded_at_ms: 1,
            probabilities: Some(&[0.9, 0.1]),
            acceptable,
            covered: acceptable.contains(&0),
            answered: acted,
            macs: 1,
            stable: true,
        });
    }

    #[test]
    fn class_bounds_require_own_support_and_calibration() {
        let mut protocol = Protocol::default();
        observe(&mut protocol, "low", &[0], true);
        observe(&mut protocol, "ready", &[0], true);
        observe(&mut protocol, "ready", &[1], true);
        observe(&mut protocol, "idle", &[0], false);
        observe(&mut protocol, "idle", &[0], false);
        let (report, _) = protocol.finish(4, true, &policy(2)).unwrap();
        let classes = report.per_class.as_slice();
        assert_eq!(classes.len(), 3);
        assert_eq!(classes[0].class_key, "idle");
        assert!(classes[0]
            .metrics
            .as_ref()
            .unwrap()
            .act_risk_upper
            .is_none());
        assert_eq!(classes[1].class_key, "low");
        assert_eq!(classes[1].n_min, Some(2));
        assert!(classes[1].metrics.is_none());
        assert_eq!(classes[2].class_key, "ready");
        assert_eq!((classes[2].n_items, classes[2].covered), (2, 1));
        let metrics = classes[2].metrics.as_ref().unwrap();
        assert_eq!(
            (metrics.top1_hits, metrics.acted, metrics.acted_wrong),
            (1, 2, 1)
        );
        assert!(
            u128::from(metrics.coverage_lower.numerator())
                * u128::from(metrics.coverage_upper.denominator())
                <= u128::from(metrics.coverage_upper.numerator())
                    * u128::from(metrics.coverage_lower.denominator())
        );
        assert_eq!(metrics.delta, ratio(1, 20));
        assert!(metrics.act_risk_upper.is_some());

        let (uncalibrated, _) = protocol.finish(4, false, &policy(2)).unwrap();
        assert!(uncalibrated
            .per_class
            .iter()
            .all(|class| class.metrics.is_none()));
    }

    #[test]
    fn class_list_refuses_overflow_instead_of_hiding_classes() {
        let mut protocol = Protocol::default();
        for index in 0..65 {
            observe(&mut protocol, &format!("class-{index:02}"), &[0], false);
        }
        assert!(protocol.finish(65, true, &policy(1)).is_err());
    }
}

#[cfg(test)]
mod tests {
    use medulla_decision_outcome_types::decision::promotion::{
        ChampionPointer, PromotionVerdict, KNOBS, REGRESSION_MARGIN, REGRESSION_WINDOW,
    };
    use medulla_decision_statistical_types::decision::knobs::KnobValue;
    use medulla_decision_statistical_types::decision::DecisionPolicy;
    use medulla_types_contract::contract::OpaqueId;
    use {
        medulla_decision_policy_types::decision::held_out::GraderKind,
        medulla_decision_policy_types::decision::held_out::HeldOutEvidence,
        medulla_decision_policy_types::decision::held_out::ReceiptKind,
        medulla_decision_policy_types::decision::held_out::RevisionSubject,
        medulla_decision_policy_types::decision::held_out::HELD_OUT_EVIDENCE_SCHEMA_VERSION,
    };

    use super::regression_rollback;

    fn subject() -> RevisionSubject {
        RevisionSubject::DecisionHead {
            component_id: "head-a".to_owned(),
        }
    }

    fn id(value: &str) -> OpaqueId {
        OpaqueId::new(format!("revision:{value}")).expect("valid opaque id")
    }

    fn pointer(parent: Option<&str>) -> ChampionPointer {
        ChampionPointer {
            subject: subject(),
            revision_ref: id("two"),
            parent_ref: parent.map(id),
            promoted_by_decision: OpaqueId::new("decision:d4".to_owned()).expect("id"),
            canary: None,
        }
    }

    fn evidence(score_ppm: i64, cases: u64, set: &str) -> HeldOutEvidence {
        HeldOutEvidence {
            schema_version: HELD_OUT_EVIDENCE_SCHEMA_VERSION,
            subject: subject(),
            challenger_ref: "two".to_owned(),
            champion_ref: Some("one".to_owned()),
            receipt_kind: ReceiptKind::DecisionEval,
            receipt_digest: "sha256:aa".to_owned(),
            evaluation_set_digest: set.to_owned(),
            challenger_score_ppm: score_ppm,
            champion_score_ppm: Some(700_000),
            delta_ppm: score_ppm - 700_000,
            case_count: cases,
            independent: true,
            grader_kind: GraderKind::Annotation,
            measurement: None,
            review: None,
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R805.2
    #[test]
    fn regression_triggers_rollback() {
        let policy = DecisionPolicy::engine_default();
        let promoted = evidence(800_000, 100, "sha256:set");
        // 50 cases, 3 points worse: rolls back to the previous target.
        let verdict = regression_rollback(
            &pointer(Some("one")),
            &promoted,
            &evidence(770_000, 50, "sha256:set"),
            &policy,
        );
        let PromotionVerdict::Rollback(rollback) = verdict else {
            panic!("expected a rollback, got {verdict:?}");
        };
        assert_eq!(rollback.from_ref, id("two"));
        assert_eq!(rollback.to_ref, id("one"));
        assert_eq!(rollback.reason, "regression:drop_ppm=30000");
        let hold = |reason: &str| PromotionVerdict::Hold {
            reason: reason.to_owned(),
        };
        // 49 cases: the window is not reached.
        assert_eq!(
            regression_rollback(
                &pointer(Some("one")),
                &promoted,
                &evidence(770_000, 49, "sha256:set"),
                &policy
            ),
            hold("window_not_reached")
        );
        // A drop of exactly the margin (0.02) is not more than the margin.
        assert_eq!(
            regression_rollback(
                &pointer(Some("one")),
                &promoted,
                &evidence(780_000, 50, "sha256:set"),
                &policy
            ),
            hold("within_margin")
        );
        // Another evaluation set is not comparable.
        assert_eq!(
            regression_rollback(
                &pointer(Some("one")),
                &promoted,
                &evidence(700_000, 50, "sha256:other"),
                &policy
            ),
            hold("evaluation_set_mismatch")
        );
        // No previous target: nothing to roll back to.
        assert_eq!(
            regression_rollback(
                &pointer(None),
                &promoted,
                &evidence(770_000, 50, "sha256:set"),
                &policy
            ),
            hold("no_previous_target")
        );
        // The knobs are Fixed and carry the spec's defaults and bounds.
        assert_eq!(KNOBS[REGRESSION_WINDOW].name, "promotion.regression_window");
        assert_eq!(KNOBS[REGRESSION_MARGIN].name, "promotion.regression_margin");
        assert_eq!(KNOBS[REGRESSION_WINDOW].default, KnobValue::Integer(50));
        assert_eq!(
            KNOBS[REGRESSION_MARGIN].default,
            KnobValue::DecimalMicros(20_000)
        );
    }

    // spec: MEDULLA-DECISION-ENGINE-R654.2
    #[test]
    fn paired_bootstrap_is_deterministic_across_thread_counts() {
        use {
            medulla_decision_policy_types::decision::skill_evolution::Rollout,
            medulla_decision_policy_types::decision::skill_evolution::RolloutSet,
            medulla_decision_policy_types::decision::skill_evolution::ROLLOUT_SET_SCHEMA_VERSION,
        };
        let rollouts: Vec<Rollout> = (0..60u64)
            .map(|index| Rollout {
                seed: index % 3,
                task_id: format!("task-{index}"),
                challenger_score_ppm: Some(700_000 + (index as u32 % 5) * 10_000),
                champion_score_ppm: Some(600_000 + (index as u32 % 4) * 10_000),
                trace_ref: format!("trace-{index}"),
            })
            .chain(std::iter::once(Rollout {
                seed: 9,
                task_id: "unpaired".to_owned(),
                challenger_score_ppm: Some(1),
                champion_score_ppm: None,
                trace_ref: "trace-x".to_owned(),
            }))
            .collect();
        let set = RolloutSet {
            schema_version: ROLLOUT_SET_SCHEMA_VERSION,
            program_ref: "program-a".to_owned(),
            challenger_ref: "revision-2".to_owned(),
            champion_ref: Some("revision-1".to_owned()),
            rollouts: medulla_types_contract::contract::BoundedVec::new(rollouts).expect("bounded"),
        };
        let policy = DecisionPolicy::engine_default();
        let first = super::paired_rollout_evidence(&set, &policy);
        let (sender, receiver) = std::sync::mpsc::sync_channel(4);
        for _ in 0..4 {
            let (set, policy) = (set.clone(), policy.clone());
            let sender = sender.clone();
            std::thread::spawn(move || {
                sender
                    .send(super::paired_rollout_evidence(&set, &policy))
                    .ok();
            });
        }
        drop(sender);
        for _ in 0..4 {
            let evidence = receiver
                .recv_timeout(std::time::Duration::from_secs(60))
                .expect("an evidence thread answers");
            assert_eq!(evidence, first);
        }
        assert_eq!(first.case_count, 60);
        assert_eq!(first.receipt_kind, ReceiptKind::RolloutSet);
        assert!(first.delta_ppm > 0 && first.delta_ppm < 200_000);
        assert_eq!(first.receipt_digest, super::rollout_set_digest(&set));
    }
}
