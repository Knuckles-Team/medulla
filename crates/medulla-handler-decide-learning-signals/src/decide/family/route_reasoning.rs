//! The reasoning setting of a `route` question (MEDULLA-DECISION-ENGINE-R039.4).
//!
//! The wish of the caller is the text param `route.reasoning_wish` (`off`,
//! `least`, `most`, `free` or `exact`, the last with the value in
//! `route.reasoning_value`). Before the ranking each option gets the one value
//! the wish means for its model; an option that cannot meet the wish is no
//! option of this question. After the ranking the answer names the chosen
//! model with that value. A question without a wish ranks as before and its
//! answer says which value the chosen model runs with.
//!
//! An option names its model by the text fact `model_profile_ref`, or is itself
//! the id of the profile. Only profiles of the tenant are read.

use std::collections::{BTreeMap, BTreeSet};

use medulla_agent_types::agent_component::{AgentComponentEntry, AgentComponentFacts};
use medulla_decision_policy_types::decision::knob_families::route::reasoning_values_allowed;
use medulla_decision_statistical_types::decision::record::premise::PremiseClass;
use medulla_decision_statistical_types::decision::statistical::errors::StatisticalErrorCode;
use medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind;
use medulla_decision_statistical_types::decision::{DecisionPolicy, QuantScaleTag, QuantisedValue};
use medulla_decision_stats_records::decision::candidate::CandidateView;
use medulla_decision_types::decision::statistical::model_choice::{ExpectedCostBasis, ModelChoice};
use medulla_decision_types::decision::statistical::outcome::FamilyAnswer;
use medulla_decision_types::decision::statistical::{
    CandidateSource, DecideRequest, StatisticalOutcome,
};
use medulla_handler_decide_ladder::decide::family::support::text_param;
use medulla_handler_decide_ladder::decide::model_profile::{controls_of, model_profile};
use medulla_handler_decide_ladder::decide::stat_executor::{
    Executed, ExecutionContext, FamilyExecuted, FamilyPremise, FamilyPremiseSource,
};
use medulla_handler_decide_ladder::decide::stat_log::OBSERVED_COST_KEY;
use medulla_handler_decide_ladder::decide::stat_support::refusal;
use medulla_method_contract::contract::BoundedVec;
use medulla_method_contract::reasoning::{
    choose_setting, ReasoningControls, ReasoningSetting, ReasoningWish, SettingReason,
    REASONING_VALUE_FORBIDDEN, REASONING_VALUE_UNKNOWN,
};

/// The param that names the wish.
pub const WISH_PARAM: &str = "route.reasoning_wish";
/// The param that names the value of an exact wish.
pub const VALUE_PARAM: &str = "route.reasoning_value";
/// The text fact of an option that names its model profile.
pub const MODEL_PROFILE_FACT: &str = "model_profile_ref";

/// Most refused options one refusal names.
const NAMED_REFUSALS: usize = 8;

fn invalid(detail: impl Into<String>) -> String {
    refusal(StatisticalErrorCode::ParameterInvalid, detail.into())
}

/// The wish the question states.
fn wish_of(request: &DecideRequest) -> Result<Option<ReasoningWish>, String> {
    let value = text_param(request, VALUE_PARAM)?;
    let Some(name) = text_param(request, WISH_PARAM)? else {
        return match value {
            Some(_) => Err(invalid(format!("{VALUE_PARAM} needs {WISH_PARAM}"))),
            None => Ok(None),
        };
    };
    let wish = match (name, value) {
        ("off", None) => ReasoningWish::Off,
        ("least", None) => ReasoningWish::Least,
        ("most", None) => ReasoningWish::Most,
        ("free", None) => ReasoningWish::Free,
        ("exact", Some(value)) => ReasoningWish::Exact {
            value: value.to_string(),
        },
        _ => {
            return Err(invalid(format!(
                "{WISH_PARAM} is off, least, most, free or exact, and only exact has a \
                 {VALUE_PARAM}"
            )))
        }
    };
    wish.validate().map_err(invalid)?;
    Ok(Some(wish))
}

/// The profile and the setting of one option.
struct Setting {
    profile: Option<AgentComponentEntry>,
    reasoning: ReasoningSetting,
}

/// What the question asks of the reasoning, and the setting of each option that
/// can meet it.
pub struct RouteReasoning {
    wish: Option<ReasoningWish>,
    values_allowed: usize,
    settings: BTreeMap<String, Setting>,
}

/// The model each option names: its own fact, else its id.
fn model_of(request: &DecideRequest, option_id: &str) -> String {
    let CandidateSource::Declared { options } = &request.candidates else {
        return option_id.to_string();
    };
    options
        .iter()
        .find(|option| option.option_id == option_id)
        .and_then(|option| {
            option
                .texts
                .iter()
                .find(|fact| fact.key == MODEL_PROFILE_FACT)
        })
        .map_or_else(|| option_id.to_string(), |fact| fact.text.clone())
}

fn setting_of(
    ctx: &ExecutionContext,
    request: &DecideRequest,
    option_id: &str,
    wish: Option<&ReasoningWish>,
    values_allowed: usize,
) -> Result<Result<Setting, String>, String> {
    let profile = model_profile(ctx, &model_of(request, option_id))?;
    let controls = profile.as_ref().and_then(controls_of);
    Ok(choose_setting(controls, wish, Some(values_allowed))
        .map(|reasoning| Setting { profile, reasoning }))
}

/// Read what a `route` question asks of the reasoning; `None` for every other
/// question. A wish that no option can meet is refused with the values that are
/// allowed.
pub fn read(
    ctx: &ExecutionContext,
    request: &DecideRequest,
    policy: &DecisionPolicy,
    views: &[CandidateView],
) -> Result<Option<RouteReasoning>, String> {
    if request.question.kind != QuestionKind::Route {
        return Ok(None);
    }
    let wish = wish_of(request)?;
    let values_allowed = reasoning_values_allowed(policy);
    let mut settings = BTreeMap::new();
    let mut refused = Vec::new();
    if wish.is_some() {
        for view in views {
            match setting_of(ctx, request, &view.id, wish.as_ref(), values_allowed)? {
                Ok(setting) => {
                    settings.insert(view.id.clone(), setting);
                }
                Err(detail) => refused.push((view.id.as_str(), detail)),
            }
        }
    }
    // Reasoning is off only where the model says that it can be: a model with
    // unknown controls stays an option only while no other can promise it.
    if wish == Some(ReasoningWish::Off)
        && settings
            .values()
            .any(|setting| setting.reasoning.reason == SettingReason::AsWished)
    {
        settings.retain(|_, setting| setting.reasoning.reason == SettingReason::AsWished);
    }
    if settings.is_empty() && !refused.is_empty() {
        let code = if refused
            .iter()
            .any(|(_, detail)| detail.starts_with(REASONING_VALUE_FORBIDDEN))
        {
            REASONING_VALUE_FORBIDDEN
        } else {
            REASONING_VALUE_UNKNOWN
        };
        let named: Vec<String> = refused
            .iter()
            .take(NAMED_REFUSALS)
            .map(|(id, detail)| {
                let detail = detail.split_once(": ").map_or(detail.as_str(), |(_, d)| d);
                format!("{id}: {detail}")
            })
            .collect();
        return Err(invalid(format!("{code}: {}", named.join("; "))));
    }
    Ok(Some(RouteReasoning {
        wish,
        values_allowed,
        settings,
    }))
}

impl RouteReasoning {
    /// The options that stay when the wish leaves some out; `None` when all stay.
    pub fn remaining(&self, views: &[CandidateView]) -> Option<BTreeSet<String>> {
        (self.wish.is_some() && self.settings.len() < views.len())
            .then(|| self.settings.keys().cloned().collect())
    }

    /// Name the chosen model with its setting in the answer. An abstention has
    /// none, and without a wish an option that is no model has none.
    pub fn answer(
        self,
        ctx: &ExecutionContext,
        request: &DecideRequest,
        views: &[CandidateView],
        mut executed: Executed,
    ) -> Result<Executed, String> {
        let (option_id, score) = match &executed.ladder.outcome {
            StatisticalOutcome::Acted { option_id, .. }
            | StatisticalOutcome::Explored { option_id, .. } => (option_id.clone(), None),
            StatisticalOutcome::Advisory { scores, .. } => match scores.as_slice().first() {
                Some(first) => (first.option_id.clone(), Some(first.score)),
                None => return Ok(executed),
            },
            StatisticalOutcome::Abstained { .. } => return Ok(executed),
        };
        let mut settings = self.settings;
        let chosen = match settings.remove(&option_id) {
            Some(setting) => setting,
            None => setting_of(
                ctx,
                request,
                &option_id,
                self.wish.as_ref(),
                self.values_allowed,
            )?
            .map_err(invalid)?,
        };
        if self.wish.is_none() && chosen.profile.is_none() {
            return Ok(executed);
        }
        let view = views.iter().find(|view| view.id == option_id);
        let choice = model_choice(
            option_id,
            chosen,
            view,
            score.or_else(|| probability(&executed)),
            self.values_allowed,
        );
        executed.family_premises.push(premise(&choice));
        executed.family = Some(FamilyExecuted {
            answer: Some(FamilyAnswer::ModelChoice(Box::new(choice))),
            premises: Vec::new(),
            resolution: None,
            evidence: None,
        });
        Ok(executed)
    }
}

/// The probability the head gives the option that was executed.
fn probability(executed: &Executed) -> Option<QuantisedValue> {
    let (StatisticalOutcome::Acted { option_id, .. }
    | StatisticalOutcome::Explored { option_id, .. }) = &executed.ladder.outcome
    else {
        return None;
    };
    let at = executed
        .matrix
        .as_ref()?
        .candidate_ids
        .iter()
        .position(|id| id == option_id)?;
    let probability = *executed.reading.as_ref()?.probabilities.as_ref()?.get(at)?;
    Some(QuantisedValue {
        scale: QuantScaleTag::Q32,
        value: (probability * (1u64 << 32) as f64).round() as i64,
    })
}

fn model_choice(
    option_id: String,
    chosen: Setting,
    view: Option<&CandidateView>,
    expected_quality: Option<QuantisedValue>,
    values_allowed: usize,
) -> ModelChoice {
    let observed = view
        .and_then(|view| view.numbers.get(OBSERVED_COST_KEY))
        .and_then(|q32| u64::try_from(q32 >> 32).ok());
    let (declared, expected_ms) = match chosen.profile.as_ref().map(|entry| &entry.facts) {
        Some(AgentComponentFacts::ModelProfile {
            cost,
            latency_declared,
            ..
        }) => (
            cost.as_ref().and_then(|cost| cost.declared.per_call_micros),
            latency_declared.map(|latency| latency.p95_ms),
        ),
        _ => (None, None),
    };
    let mut allowed_values = chosen
        .profile
        .as_ref()
        .and_then(controls_of)
        .map(ReasoningControls::allowed_values)
        .unwrap_or_default();
    allowed_values.truncate(values_allowed);
    ModelChoice {
        option_id,
        model_profile: chosen
            .profile
            .as_ref()
            .map(|entry| entry.component_id.clone()),
        profile_digest: chosen
            .profile
            .as_ref()
            .map(|entry| entry.definition_digest.clone()),
        reasoning: chosen.reasoning,
        allowed_values,
        expected_quality,
        expected_cost_micros: observed.or(declared),
        cost_basis: match (observed, declared) {
            (Some(_), _) => Some(ExpectedCostBasis::Observed),
            (None, Some(_)) => Some(ExpectedCostBasis::Declared),
            (None, None) => None,
        },
        expected_ms,
    }
}

/// One claim of the publisher of the profile, or of the caller where the tenant
/// has no profile for the option.
fn premise(choice: &ModelChoice) -> FamilyPremise {
    let setting = &choice.reasoning;
    FamilyPremise {
        subject: "route_reasoning".into(),
        fact: format!(
            "reasoning_setting:{}={};wish={};reason={}",
            choice.option_id,
            setting.value.as_deref().unwrap_or(""),
            setting.wish.as_ref().map_or("", ReasoningWish::name),
            setting.reason.as_str()
        ),
        class: PremiseClass::Claim,
        source: match (&choice.model_profile, &choice.profile_digest) {
            (Some(component_id), Some(definition_digest)) => FamilyPremiseSource::Publisher {
                component_id: component_id.clone(),
                definition_digest: definition_digest.clone(),
            },
            _ => FamilyPremiseSource::Request(WISH_PARAM),
        },
    }
}

/// The request with only the options `keep` names, for the stages that read the
/// declared options themselves.
pub fn narrowed(request: &DecideRequest, keep: &BTreeSet<String>) -> Result<DecideRequest, String> {
    let mut narrowed = request.clone();
    if let CandidateSource::Declared { options } = &request.candidates {
        narrowed.candidates = CandidateSource::Declared {
            options: BoundedVec::new(
                options
                    .iter()
                    .filter(|option| keep.contains(&option.option_id))
                    .cloned()
                    .collect(),
            )
            .map_err(invalid)?,
        };
    }
    Ok(narrowed)
}
