//! Shared helpers of the served question families: typed parameter reads, the
//! one-declared-option gate and the advisory answer every plan-shaped family
//! returns.

use medulla_decision_statistical_types::decision::statistical::declared::DeclaredOption;
use medulla_decision_statistical_types::decision::tool_set::{
    AskedTools, StatedSet, ToolSet, TOOL_SET_PARAM, TOOL_SET_REQUIRED,
};
use medulla_decision_stats::decision::ladder::LadderResult;
use medulla_decision_types::decision::request::LibraryCandidateScope;
use medulla_persistence_catalog_ledgers::decision_record::is_connector_kind;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_types_contract::contract::BoundedVec;
use {
    medulla_decision_statistical_types::decision::statistical::errors::StatisticalErrorCode,
    medulla_decision_types::decision::statistical::DecideRequest,
    medulla_decision_types::decision::statistical::ScoredOption,
    medulla_decision_types::decision::statistical::StatisticalOutcome,
    medulla_decision_types::decision::statistical::TypedParam,
    medulla_decision_types::decision::statistical::TypedValue,
};
use {
    medulla_decision_statistical_types::decision::QuantScaleTag,
    medulla_decision_statistical_types::decision::QuantisedValue,
};

use crate::decide::stat_executor::Executed;
use crate::decide::stat_log_reader::LogReader;
use crate::decide::stat_support::refusal;
use crate::decide::SharedState;

/// The Q32 fixed-point value for "chosen".
const CHOSEN_SCORE: i64 = 1i64 << 32;

/// A `PARAMETER_INVALID` refusal.
pub fn invalid(detail: impl std::fmt::Display) -> String {
    refusal(StatisticalErrorCode::ParameterInvalid, detail)
}

/// The value of the parameter `name`, if the request carries it once.
pub fn param<'a>(request: &'a DecideRequest, name: &str) -> Result<Option<&'a TypedValue>, String> {
    let mut found = request.params.iter().filter(|p| p.name == name);
    let first = found.next();
    if found.next().is_some() {
        return Err(invalid(format!("parameter {name} is given more than once")));
    }
    Ok(first.map(|p| &p.value))
}

/// The set of tools the parameter `tool_set` of a question names, if it has one
/// (MEDULLA-DECISION-ENGINE-R134.110.8), as it is stated. The guard of `Decide` and every reader
/// of the library take the set from here; a reader takes it through [`seen_tools`].
pub fn named_tools(params: &[TypedParam]) -> Result<Option<StatedSet>, String> {
    let mut found = params.iter().filter(|param| {
        param.name == TOOL_SET_PARAM || matches!(param.value, TypedValue::ToolSet(_))
    });
    let Some(param) = found.next() else {
        return Ok(None);
    };
    match (&param.value, found.next()) {
        (TypedValue::ToolSet(asked), None) if param.name == TOOL_SET_PARAM => {
            Ok(Some(asked.tool_set()))
        }
        _ => Err(invalid(format!(
            "a question has at most one tool_set, in the parameter {TOOL_SET_PARAM}"
        ))),
    }
}

/// The tools the asker may see of those the parameter `tool_set` names; all when it is absent.
/// `reader` is the asker, or `None` for the work of the engine itself.
pub fn seen_tools(params: &[TypedParam], reader: Option<&LogReader>) -> Result<ToolSet, String> {
    let stated = named_tools(params)?.unwrap_or_default();
    Ok(seen_of(&stated, reader))
}

/// What of `stated` the asker may see.
pub fn seen_of(stated: &StatedSet, reader: Option<&LogReader>) -> ToolSet {
    stated.seen_by(|connector| reader.is_none_or(|reader| reader.shows_connector(connector)))
}

/// Refuse a request that reads the tools or connectors of the tenant and names no set of them,
/// which `whole` says, unless the System identity asks (MEDULLA-DECISION-ENGINE-R134.110.8). Only
/// the host knows which servers and tools a person or a run may use, so an answer over the whole
/// tenant would name tools the asker has no right to.
pub async fn require_tool_set(
    state: &SharedState,
    verified: &VerifiedRequestContext,
    whole: bool,
) -> Result<(), String> {
    if !whole {
        return Ok(());
    }
    // The owner of an instance without sign-in is registered as System; a program that such an
    // instance admits under a name of its own is not.
    let state = state.read().await;
    if state.isolation.is_system(verified.agent_id()) {
        return Ok(());
    }
    Err(format!(
        "{}: a question about tools names the servers or the tools that the asker may use",
        TOOL_SET_REQUIRED.as_str()
    ))
}

/// The set a request states beside the library scope it reads, admitted for this asker.
pub async fn scoped_tool_set(
    state: &SharedState,
    verified: &VerifiedRequestContext,
    scope: &LibraryCandidateScope,
    asked: Option<&AskedTools>,
) -> Result<ToolSet, String> {
    let set = asked.map(AskedTools::tool_set).unwrap_or_default();
    let of_connectors = scope.kinds.iter().any(|kind| is_connector_kind(*kind));
    require_tool_set(state, verified, of_connectors && set.is_whole()).await?;
    Ok(seen_of(
        &set,
        Some(&LogReader::served(state, verified).await),
    ))
}

/// The integer parameter `name`, if present; any other type refuses.
pub fn int_param(request: &DecideRequest, name: &str) -> Result<Option<i64>, String> {
    match param(request, name)? {
        None => Ok(None),
        Some(TypedValue::Int(v)) => Ok(Some(*v)),
        Some(_) => Err(invalid(format!("parameter {name} is not an integer"))),
    }
}

/// The non-negative integer parameter `name`, if present.
pub fn unsigned_param(request: &DecideRequest, name: &str) -> Result<Option<u64>, String> {
    match int_param(request, name)? {
        None => Ok(None),
        Some(v) => u64::try_from(v)
            .map(Some)
            .map_err(|_| invalid(format!("parameter {name} must not be negative"))),
    }
}

/// The required JSON text parameter `name`, decoded into `T`.
pub fn json_param<T: serde::de::DeserializeOwned>(
    request: &DecideRequest,
    name: &str,
) -> Result<T, String> {
    let Some(value) = param(request, name)? else {
        return Err(invalid(format!("parameter {name} is required")));
    };
    let TypedValue::Text(text) = value else {
        return Err(invalid(format!("parameter {name} is not JSON text")));
    };
    serde_json::from_str(text).map_err(|e| invalid(format!("parameter {name}: {e}")))
}

/// The family declares exactly one option, named `id`.
pub fn single_option(options: &[DeclaredOption], id: &str) -> Result<(), String> {
    match options {
        [only] if only.option_id == id => Ok(()),
        _ => Err(invalid(format!(
            "this question declares exactly one option, `{id}`"
        ))),
    }
}

/// An advisory answer naming each of `ids` as chosen. Nothing is written.
pub fn advisory(ids: Vec<String>) -> Result<Executed, String> {
    advisory_scored(ids.into_iter().map(|id| (id, CHOSEN_SCORE)).collect())
}

/// An advisory answer scoring each option in Q32, in the order given.
/// Nothing is written.
pub fn advisory_scored(options: Vec<(String, i64)>) -> Result<Executed, String> {
    let scores: Vec<ScoredOption> = options
        .into_iter()
        .map(|(option_id, value)| ScoredOption {
            option_id,
            score: QuantisedValue {
                scale: QuantScaleTag::Q32,
                value,
            },
            probability: None,
        })
        .collect();
    let scores = BoundedVec::new(scores)
        .map_err(|detail| refusal(StatisticalErrorCode::CandidateSetTooLarge, detail))?;
    Ok(Executed {
        matrix: None,
        ladder: LadderResult {
            outcome: StatisticalOutcome::advisory(scores, false),
            calibration: None,
            explained: None,
            audit: None,
            logging: Vec::new(),
        },
        reading: None,
        seed: [0u8; 32],
        harness_contrast: None,
        family: None,
        family_premises: Vec::new(),
        route: None,
    })
}

/// An abstention that reports `refusal` under `kind`'s registered table.
pub fn abstained(
    kind: medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind,
    refusal: &(impl medulla_decision_statistical_types::decision::record::outcome::refusal::DecisionRefusal + ?Sized),
) -> Executed {
    use medulla_decision_types::decision::record::outcome::RefusalOrigin;
    use medulla_decision_types::decision::record::AbstainReason;
    let reason = AbstainReason::from_refusal(RefusalOrigin::Decide(kind), refusal);
    Executed {
        matrix: None,
        ladder: LadderResult {
            outcome: StatisticalOutcome::Abstained {
                reasons: BoundedVec::new(vec![reason]).expect("one reason is inside the bound"),
            },
            calibration: None,
            explained: None,
            audit: None,
            logging: Vec::new(),
        },
        reading: None,
        seed: [0u8; 32],
        harness_contrast: None,
        family: None,
        family_premises: Vec::new(),
        route: None,
    }
}

/// An abstention that reports every one of `refusals` under `kind`'s registered
/// table, in the order given; `refusals` is never empty.
pub fn abstained_all<R>(
    kind: medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind,
    refusals: &[R],
) -> Result<Executed, String>
where
    R: medulla_decision_statistical_types::decision::record::outcome::refusal::DecisionRefusal,
{
    use medulla_decision_types::decision::record::outcome::RefusalOrigin;
    use medulla_decision_types::decision::record::AbstainReason;
    let reasons: Vec<AbstainReason> = refusals
        .iter()
        .map(|refusal| AbstainReason::from_refusal(RefusalOrigin::Decide(kind), refusal))
        .collect();
    let reasons = BoundedVec::new(reasons)
        .map_err(|detail| refusal(StatisticalErrorCode::CandidateSetTooLarge, detail))?;
    let mut executed = abstained(kind, &refusals[0]);
    executed.ladder.outcome = StatisticalOutcome::Abstained { reasons };
    Ok(executed)
}

/// The text parameter `name`, if present.
pub fn text_param<'a>(request: &'a DecideRequest, name: &str) -> Result<Option<&'a str>, String> {
    match param(request, name)? {
        None => Ok(None),
        Some(TypedValue::Text(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(invalid(format!("parameter {name} is not text"))),
    }
}

/// The IRI-list parameter `name`, or empty when absent; any other type refuses.
pub fn iri_list_param<'a>(request: &'a DecideRequest, name: &str) -> Result<&'a [String], String> {
    match param(request, name)? {
        None => Ok(&[]),
        Some(TypedValue::IriList(list)) => Ok(list.as_slice()),
        Some(_) => Err(invalid(format!("parameter {name} is not an IRI list"))),
    }
}
