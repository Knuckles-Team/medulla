//! What one evaluation of a logged decision counts for: the one rule of every outcome statistic.

use super::log::StoredEvaluation;
use medulla_decision_policy_types::decision::statistical::dataset::OutcomeFidelity;
use medulla_decision_statistical_types::decision::TraceFidelityLevel;
use medulla_types::evidence_class::EvidenceClass;

/// The least complete trace the engine's default policy counts.
pub const DEFAULT_OUTCOME_FIDELITY: TraceFidelityLevel = TraceFidelityLevel::ToolCalls;

/// How complete an outcome's trace is, 0 = full step; `None` for an outcome
/// that carries no usable trace.
pub fn fidelity_rank(fidelity: OutcomeFidelity) -> Option<u8> {
    match fidelity {
        OutcomeFidelity::FullStep => Some(0),
        OutcomeFidelity::ToolCalls => Some(1),
        OutcomeFidelity::FinalOutput => Some(2),
        OutcomeFidelity::TraceIncomplete
        | OutcomeFidelity::OutcomeUncertain
        | OutcomeFidelity::Cancelled => None,
    }
}

/// The least-complete trace a policy's fidelity floor still admits.
pub fn floor_rank(floor: TraceFidelityLevel) -> u8 {
    match floor {
        TraceFidelityLevel::FullStep => 0,
        TraceFidelityLevel::ToolCalls => 1,
        TraceFidelityLevel::FinalOutput => 2,
    }
}

fn independent(stored: &StoredEvaluation, decider: &str) -> bool {
    let e = &stored.evaluation;
    stored.producer != e.selected_agent
        && stored.producer != e.lease_holder
        && stored.producer != decider
}

/// What one evaluation is to the outcome statistics (the ONE label rule the
/// aggregate and the learned reputation both read).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelUse {
    /// Untraced or neither success nor failure: no label, no refusal.
    Censored,
    /// A claim, a self-report (by the selected agent, its lease holder or the
    /// decider), or traced below the fidelity floor.
    Refused,
    /// An independent observation: the outcome.
    Label(bool),
}

/// Classify `stored` as a label of a record `decider` decided.
pub fn label_use(
    stored: &StoredEvaluation,
    decider: &str,
    fidelity_floor: TraceFidelityLevel,
) -> LabelUse {
    let e = &stored.evaluation;
    let (Some(rank), Some(success)) = (fidelity_rank(e.fidelity), e.success) else {
        return LabelUse::Censored;
    };
    let label = e.class != EvidenceClass::Claim
        && independent(stored, decider)
        && rank <= floor_rank(fidelity_floor);
    if label {
        LabelUse::Label(success)
    } else {
        LabelUse::Refused
    }
}
