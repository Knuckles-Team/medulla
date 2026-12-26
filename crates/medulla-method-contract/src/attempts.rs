//! The next attempt of a run and the best one so far
//! (MEDULLA-DECISION-ENGINE-R158.8, R158.9).
//!
//! A next attempt changes exactly one thing against the last one: the reasoning
//! value or the model. The best attempt is the one with the best grade.

use serde::{Deserialize, Serialize};

use crate::reasoning::{choose_setting, ReasoningControls};

/// Most attempts one run states.
pub const MAX_ATTEMPTS: usize = 16;
/// The best grade, in millionths.
pub const FULL_GRADE_PPM: u32 = 1_000_000;

/// Refusal code: a run has no further attempt.
pub const ATTEMPTS_EXHAUSTED: &str = "ATTEMPTS_EXHAUSTED";
/// Refusal code: the stated attempts contradict themselves.
pub const ATTEMPTS_INVALID: &str = "ATTEMPTS_INVALID";

/// How an attempt ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AttemptEnd {
    /// It gave an answer.
    Answered,
    /// A check of its answer failed.
    CheckFailed,
    /// It stopped at the limit of its length.
    Length,
    /// It stopped at the limit of its time.
    Time,
    /// A person asked for another try, whatever the grade is.
    PersonAsksAgain,
}

/// One attempt of a run, as the run states it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct Attempt {
    /// The id of the attempt, unique in its run.
    pub attempt_id: String,
    /// The model it ran on, one of the declared options.
    pub model: String,
    /// The reasoning value it used; absent when none was sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// How it ended.
    pub end: AttemptEnd,
    /// Its grade in millionths; absent when nobody graded it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade_ppm: Option<u32>,
    /// What it cost, in micro-units; absent when not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_micros: Option<u64>,
}

/// One model a next attempt may use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptModel {
    /// The option.
    pub model: String,
    /// Its place among the models; a higher tier is the stronger model.
    pub tier: i64,
    /// What a run of it costs relative to the others.
    pub cost_weight: u64,
    /// Its reasoning controls; `None` when not known.
    pub controls: Option<ReasoningControls>,
}

/// The limits of the attempts of one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttemptLimits {
    /// The grade below which an answer is not good enough, in millionths.
    pub grade_floor_ppm: u32,
    /// How many attempts may follow the first one.
    pub further_attempts: u32,
    /// What all attempts may cost together, as a multiple of the expected cost
    /// of the first one.
    pub cost_factor: u64,
    /// The expected cost of the first attempt, in micro-units.
    pub expected_cost_micros: Option<u64>,
    /// The time the caller has left, and the expected time of one attempt.
    pub time_left_ms: Option<u64>,
    /// The expected time of one attempt.
    pub expected_ms: Option<u64>,
    /// How many reasoning values the policy allows, counted from the least.
    pub values_allowed: Option<usize>,
}

/// The one thing a next attempt changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AttemptKnob {
    /// A higher reasoning value of the same model.
    HigherValue,
    /// A lower reasoning value of the same model.
    LowerValue,
    /// Another model.
    OtherModel,
}

/// Why there is no next attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AttemptStop {
    /// The last attempt is good enough.
    GoodEnough,
    /// The last attempt answered and has no grade yet.
    NotGraded,
    /// The number of further attempts is used up.
    AttemptLimit,
    /// The next attempt would cost more than all together may.
    CostLimit,
    /// The caller has no time for another one.
    TimeLimit,
    /// Every change that could help was tried.
    NothingLeftToChange,
}

/// What follows the last attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AttemptStep {
    /// Try again with one change.
    Again {
        /// The one thing that changes.
        knob: AttemptKnob,
        /// How the last attempt ended, which is the reason.
        after: AttemptEnd,
        /// The model of the next attempt.
        model: String,
        /// Its reasoning value; absent when none is sent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    /// No further attempt.
    End {
        /// Why.
        reason: AttemptStop,
    },
}

/// The answer over the attempts of one run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AttemptAnswer {
    /// The attempt with the best grade; absent while none has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_attempt: Option<String>,
    /// What follows the last attempt.
    pub next: AttemptStep,
}

/// The attempt with the best grade. With equal grades the cheaper one wins, a
/// known cost before an unknown one, and then the earlier one. An attempt
/// without a grade is never the best.
pub fn best_attempt(attempts: &[Attempt]) -> Option<&Attempt> {
    attempts
        .iter()
        .enumerate()
        .filter_map(|(at, attempt)| Some((attempt.grade_ppm?, at, attempt)))
        .min_by_key(|(grade, at, attempt)| {
            (
                std::cmp::Reverse(*grade),
                attempt.cost_micros.unwrap_or(u64::MAX),
                *at,
            )
        })
        .map(|(_, _, attempt)| attempt)
}

fn check(attempts: &[Attempt], models: &[AttemptModel]) -> Result<(), String> {
    let invalid = |detail: String| Err(format!("{ATTEMPTS_INVALID}: {detail}"));
    if attempts.is_empty() || attempts.len() > MAX_ATTEMPTS {
        return invalid("a run states 1 to 16 attempts".to_string());
    }
    let mut seen = std::collections::BTreeSet::new();
    for attempt in attempts {
        let id = &attempt.attempt_id;
        if id.trim().is_empty() || !seen.insert(id.as_str()) {
            return invalid(format!("the attempt id `{id}` is empty or stated twice"));
        }
        if attempt
            .grade_ppm
            .is_some_and(|grade| grade > FULL_GRADE_PPM)
        {
            return invalid(format!("the grade of {id} is above 1000000"));
        }
        if !models.iter().any(|model| model.model == attempt.model) {
            return invalid(format!("{} of {id} is not a declared model", attempt.model));
        }
    }
    Ok(())
}

/// What follows the last of `attempts`, and the best of them.
pub fn next_attempt(
    attempts: &[Attempt],
    models: &[AttemptModel],
    limits: &AttemptLimits,
) -> Result<AttemptAnswer, String> {
    check(attempts, models)?;
    let best_attempt = best_attempt(attempts).map(|attempt| attempt.attempt_id.clone());
    let answer = |next| Ok(AttemptAnswer { best_attempt, next });
    let end = |reason| AttemptStep::End { reason };
    let last = &attempts[attempts.len() - 1];
    if last.end == AttemptEnd::Answered {
        match last.grade_ppm {
            None => return answer(end(AttemptStop::NotGraded)),
            Some(grade) if grade >= limits.grade_floor_ppm => {
                return answer(end(AttemptStop::GoodEnough))
            }
            Some(_) => {}
        }
    }
    if attempts.len() as u64 > u64::from(limits.further_attempts) {
        return answer(end(AttemptStop::AttemptLimit));
    }
    if limits
        .time_left_ms
        .is_some_and(|left| left == 0 || limits.expected_ms.is_some_and(|need| need > left))
    {
        return answer(end(AttemptStop::TimeLimit));
    }
    let Some((knob, model, value)) = change(attempts, last, models, limits) else {
        return answer(end(AttemptStop::NothingLeftToChange));
    };
    if !affordable(attempts, models, model, limits) {
        return answer(end(AttemptStop::CostLimit));
    }
    answer(AttemptStep::Again {
        knob,
        after: last.end,
        model: model.model.clone(),
        value,
    })
}

/// The one change that answers how the last attempt ended.
fn change<'a>(
    attempts: &[Attempt],
    last: &Attempt,
    models: &'a [AttemptModel],
    limits: &AttemptLimits,
) -> Option<(AttemptKnob, &'a AttemptModel, Option<String>)> {
    let current = models.iter().find(|model| model.model == last.model)?;
    let tried = |model: &str, value: Option<&str>| {
        attempts
            .iter()
            .any(|attempt| attempt.model == model && attempt.value.as_deref() == value)
    };
    let less = matches!(last.end, AttemptEnd::Length | AttemptEnd::Time);
    let allowed = |model: &AttemptModel| {
        let mut values = model
            .controls
            .as_ref()
            .map(ReasoningControls::allowed_values)
            .unwrap_or_default();
        values.truncate(limits.values_allowed.unwrap_or(usize::MAX).max(1));
        values
    };
    // An attempt that sent no value ran with the default of its model.
    let used = last.value.as_ref().or(current
        .controls
        .as_ref()
        .and_then(|controls| controls.default_value.as_ref()));
    let values = allowed(current);
    if let Some(at) = used.and_then(|used| values.iter().position(|value| value == used)) {
        let next = if less {
            values[..at]
                .iter()
                .rev()
                .find(|value| !tried(&current.model, Some(value)))
                .map(|value| (AttemptKnob::LowerValue, value))
        } else {
            values[at + 1..]
                .iter()
                .find(|value| !tried(&current.model, Some(value)))
                .map(|value| (AttemptKnob::HigherValue, value))
        };
        if let Some((knob, value)) = next {
            return Some((knob, current, Some(value.clone())));
        }
    }
    // No value of this model is left: the nearest model on the same side, a
    // stronger one after a bad answer and a smaller one after a stop.
    let mut others: Vec<&AttemptModel> = models
        .iter()
        .filter(|model| {
            if less {
                model.tier < current.tier
            } else {
                model.tier > current.tier
            }
        })
        .filter(|model| !attempts.iter().any(|a| a.model == model.model))
        .collect();
    others.sort_by(|a, b| {
        (a.tier - current.tier)
            .unsigned_abs()
            .cmp(&(b.tier - current.tier).unsigned_abs())
            .then_with(|| a.cost_weight.cmp(&b.cost_weight))
            .then_with(|| a.model.cmp(&b.model))
    });
    let other = *others.first()?;
    // The value stays where the other model has it; else its default is used.
    let value = used
        .filter(|used| allowed(other).contains(used))
        .cloned()
        .or_else(|| {
            choose_setting(other.controls.as_ref(), None, limits.values_allowed)
                .ok()
                .and_then(|setting| setting.value)
        });
    Some((AttemptKnob::OtherModel, other, value))
}

/// Whether all attempts with the next one stay within the cost limit. A cost
/// that is not known counts as the expected one of its model.
fn affordable(
    attempts: &[Attempt],
    models: &[AttemptModel],
    next: &AttemptModel,
    limits: &AttemptLimits,
) -> bool {
    let Some(expected) = limits.expected_cost_micros else {
        // Without an expected cost there is no multiple of it to hold.
        return true;
    };
    let weight = |name: &str| {
        models
            .iter()
            .find(|model| model.model == name)
            .map_or(1, |model| u128::from(model.cost_weight.max(1)))
    };
    let first = weight(&attempts[0].model);
    let expected_of = |weight: u128| (u128::from(expected) * weight).div_ceil(first);
    let spent: u128 = attempts
        .iter()
        .map(|attempt| {
            attempt
                .cost_micros
                .map_or_else(|| expected_of(weight(&attempt.model)), u128::from)
        })
        .sum();
    spent + expected_of(weight(&next.model))
        <= u128::from(expected) * u128::from(limits.cost_factor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reasoning::ReasoningForm;

    fn model(name: &str, tier: i64, values: &[&str]) -> AttemptModel {
        AttemptModel {
            model: name.into(),
            tier,
            cost_weight: tier as u64,
            controls: (!values.is_empty()).then(|| ReasoningControls {
                form: ReasoningForm::NamedLevels,
                values: values.iter().map(|value| value.to_string()).collect(),
                can_switch_off: false,
                default_value: Some(values[0].to_string()),
                strengths: Vec::new(),
            }),
        }
    }

    fn attempt(id: &str, model: &str, value: Option<&str>, end: AttemptEnd) -> Attempt {
        Attempt {
            attempt_id: id.into(),
            model: model.into(),
            value: value.map(str::to_string),
            end,
            grade_ppm: None,
            cost_micros: Some(100),
        }
    }

    fn limits() -> AttemptLimits {
        AttemptLimits {
            grade_floor_ppm: 700_000,
            further_attempts: 2,
            cost_factor: 3,
            expected_cost_micros: Some(100),
            time_left_ms: None,
            expected_ms: None,
            values_allowed: None,
        }
    }

    fn step(attempts: &[Attempt], limits: &AttemptLimits) -> AttemptStep {
        let models = [
            model("small", 1, &["low", "high"]),
            model("large", 2, &["low", "medium", "high"]),
        ];
        next_attempt(attempts, &models, limits).unwrap().next
    }

    fn again(
        knob: AttemptKnob,
        after: AttemptEnd,
        model: &str,
        value: Option<&str>,
    ) -> AttemptStep {
        AttemptStep::Again {
            knob,
            after,
            model: model.into(),
            value: value.map(str::to_string),
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R158.8
    #[test]
    fn each_bad_end_changes_one_thing() {
        use AttemptEnd::*;
        use AttemptKnob::*;
        for end in [CheckFailed, PersonAsksAgain] {
            assert_eq!(
                step(&[attempt("1", "small", Some("low"), end)], &limits()),
                again(HigherValue, end, "small", Some("high"))
            );
        }
        // An attempt that sent no value ran with the default.
        assert_eq!(
            step(&[attempt("1", "small", None, CheckFailed)], &limits()),
            again(HigherValue, CheckFailed, "small", Some("high"))
        );
        for end in [Length, Time] {
            assert_eq!(
                step(&[attempt("1", "large", Some("high"), end)], &limits()),
                again(LowerValue, end, "large", Some("medium"))
            );
        }
        // The top value of the small model: the next model, the same value.
        assert_eq!(
            step(
                &[attempt("1", "small", Some("high"), CheckFailed)],
                &AttemptLimits {
                    cost_factor: 4,
                    ..limits()
                }
            ),
            again(OtherModel, CheckFailed, "large", Some("high"))
        );
        let mut weak = attempt("1", "small", Some("low"), Answered);
        weak.grade_ppm = Some(699_999);
        assert_eq!(
            step(std::slice::from_ref(&weak), &limits()),
            again(HigherValue, Answered, "small", Some("high"))
        );
        for (grade, reason) in [
            (Some(700_000), AttemptStop::GoodEnough),
            (None, AttemptStop::NotGraded),
        ] {
            weak.grade_ppm = grade;
            assert_eq!(
                step(std::slice::from_ref(&weak), &limits()),
                AttemptStep::End { reason }
            );
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R158.8
    #[test]
    fn the_attempts_end_by_number_cost_time_or_nothing_left() {
        use AttemptEnd::CheckFailed;
        let first = attempt("1", "large", Some("low"), CheckFailed);
        let second = attempt("2", "large", Some("medium"), CheckFailed);
        let third = attempt("3", "large", Some("high"), CheckFailed);
        let end = |reason| AttemptStep::End { reason };
        let all = [first.clone(), second.clone(), third.clone()];
        assert_eq!(step(&all, &limits()), end(AttemptStop::AttemptLimit));
        let more = AttemptLimits {
            further_attempts: 5,
            ..limits()
        };
        assert_eq!(step(&all, &more), end(AttemptStop::NothingLeftToChange));
        let mut dear = first.clone();
        dear.cost_micros = Some(201);
        assert_eq!(
            step(std::slice::from_ref(&dear), &limits()),
            end(AttemptStop::CostLimit)
        );
        dear.cost_micros = Some(200);
        assert!(matches!(
            step(&[dear], &limits()),
            AttemptStep::Again { .. }
        ));
        for (left, need) in [(0, None), (99, Some(100))] {
            let late = AttemptLimits {
                time_left_ms: Some(left),
                expected_ms: need,
                ..limits()
            };
            assert_eq!(
                step(std::slice::from_ref(&first), &late),
                end(AttemptStop::TimeLimit)
            );
        }
        // The policy allows two values: the third one is not tried.
        let two = AttemptLimits {
            values_allowed: Some(2),
            ..limits()
        };
        assert_eq!(step(&[second], &two), end(AttemptStop::NothingLeftToChange));
    }

    // spec: MEDULLA-DECISION-ENGINE-R158.9
    #[test]
    fn the_best_grade_wins_and_a_later_attempt_not_for_being_later() {
        let graded = |id: &str, grade: Option<u32>, cost: Option<u64>| Attempt {
            grade_ppm: grade,
            cost_micros: cost,
            ..attempt(id, "small", None, AttemptEnd::Answered)
        };
        let best = |attempts: &[Attempt]| best_attempt(attempts).map(|a| a.attempt_id.clone());
        assert_eq!(
            best(&[
                graded("1", Some(900_000), Some(50)),
                graded("2", Some(400_000), Some(10))
            ]),
            Some("1".into())
        );
        assert_eq!(
            best(&[
                graded("1", Some(500_000), Some(50)),
                graded("2", Some(500_000), Some(10)),
                graded("3", Some(500_000), None),
                graded("4", None, Some(1))
            ]),
            Some("2".into())
        );
        assert_eq!(
            best(&[
                graded("1", Some(500_000), Some(10)),
                graded("2", Some(500_000), Some(10))
            ]),
            Some("1".into())
        );
        assert_eq!(best(&[graded("1", None, None)]), None);
    }

    // spec: MEDULLA-DECISION-ENGINE-R158.8
    #[test]
    fn attempts_that_contradict_themselves_are_refused() {
        let models = [model("small", 1, &["low"])];
        let good = attempt("1", "small", None, AttemptEnd::CheckFailed);
        let mut high = good.clone();
        high.grade_ppm = Some(1_000_001);
        let mut foreign = good.clone();
        foreign.model = "ghost".into();
        for bad in [
            Vec::new(),
            vec![good.clone(), good.clone()],
            vec![high],
            vec![foreign],
            (0..17)
                .map(|n| attempt(&n.to_string(), "small", None, AttemptEnd::Length))
                .collect(),
        ] {
            assert!(next_attempt(&bad, &models, &limits())
                .unwrap_err()
                .starts_with("ATTEMPTS_INVALID: "));
        }
    }
}
