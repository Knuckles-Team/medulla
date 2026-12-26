//! The `tool_action_admission` question family (MEDULLA-DECISION-ENGINE-R038.2).
//!
//! The harness asks whether an action of a listed class may follow content it
//! read. The content is a node of the graph the question names, opened through
//! the caller's access check and row-level filter; its recorded `trust_mark`
//! decides: an action following `untrusted` content is denied, any other
//! answer is `admit`. A mark that is missing from the caller's view abstains.
//! The verdict is advisory: it never grants a human approval, and `Decide`
//! writes nothing.

use medulla_decision_statistical_types::decision::record::outcome::refusal::DecisionRefusal;
use medulla_decision_statistical_types::decision::statistical::declared::DeclaredOption;
use medulla_decision_types::decision::statistical::outcome::FamilyAnswer;
use medulla_graph_core::graph::GraphView;
use {
    medulla_decision_policy_types::decision::tool_action::ActionClass,
    medulla_decision_policy_types::decision::tool_action::ToolActionAnswer,
    medulla_decision_policy_types::decision::tool_action::ToolActionAnswerVerdict,
    medulla_decision_policy_types::decision::tool_action::ToolActionRefusal,
    medulla_decision_policy_types::decision::tool_action::ToolActionVerdict,
};
use {
    medulla_decision_statistical_types::decision::record::premise::PremiseClass,
    medulla_decision_statistical_types::decision::record::premise::PremiseRef,
    medulla_decision_statistical_types::decision::DecisionPolicy,
};
use {
    medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind,
    medulla_decision_types::decision::statistical::DecideRequest,
};

use medulla_handler_decide_ladder::decide::stat_support::filtered_view;
use {
    medulla_handler_decide_ladder::decide::stat_executor::Executed,
    medulla_handler_decide_ladder::decide::stat_executor::ExecutionContext,
    medulla_handler_decide_ladder::decide::stat_executor::FamilyExecuted,
    medulla_handler_decide_ladder::decide::stat_executor::FamilyPremise,
    medulla_handler_decide_ladder::decide::stat_executor::FamilyPremiseSource,
};

use medulla_handler_decide_ladder::decide::family::DecisionFamily;
use {
    medulla_handler_decide_ladder::decide::family::support::abstained,
    medulla_handler_decide_ladder::decide::family::support::advisory,
    medulla_handler_decide_ladder::decide::family::support::invalid,
    medulla_handler_decide_ladder::decide::family::support::single_option,
    medulla_handler_decide_ladder::decide::family::support::text_param,
};

/// The one option a tool-action admission question declares.
pub const ADMISSION_OPTION: &str = "admission";

/// The family of the `tool_action_admission` question kind.
pub struct ToolActionAdmissionFamily;

/// The text parameter `name`, required and non-empty.
fn required<'a>(request: &'a DecideRequest, name: &str) -> Result<&'a str, String> {
    text_param(request, name)?
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| invalid(format!("a tool_action_admission question requires {name}")))
}

/// Open the graph holding the referenced content before any read, through the
/// caller's row-level filter.
pub async fn admission_view(
    state: &std::sync::Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    verified: &medulla_server_request_identity::authority_context::VerifiedRequestContext,
    request: &DecideRequest,
) -> Result<GraphView, String> {
    filtered_view(state, verified, required(request, "graph")?).await
}

impl DecisionFamily for ToolActionAdmissionFamily {
    fn validate_candidates(
        &self,
        options: &[DeclaredOption],
        _principal: &str,
    ) -> Result<(), String> {
        single_option(options, ADMISSION_OPTION)
    }

    fn constraints(&self, request: &DecideRequest) -> Result<(), String> {
        for name in [
            "graph",
            "pending_call_id",
            "params_digest",
            "trust_mark_ref",
        ] {
            required(request, name)?;
        }
        let class = required(request, "action_class")?;
        ActionClass::parse(class).map(|_| ()).ok_or_else(|| {
            invalid(format!(
                "ACTION_CLASS_UNKNOWN: `{class}` is not egress, privileged_call or delegation"
            ))
        })
    }

    fn conclude(
        &self,
        _ctx: &ExecutionContext,
        request: &DecideRequest,
        _policy: &DecisionPolicy,
        graph_view: Option<&GraphView>,
    ) -> Option<Result<Executed, String>> {
        Some(admit(request, graph_view))
    }

    fn premises(
        &self,
        _request: &DecideRequest,
        executed: &Executed,
        policy_digest: &str,
    ) -> Vec<PremiseRef> {
        executed
            .family_premises
            .iter()
            .map(|premise| premise.seal(policy_digest))
            .collect()
    }

    fn evidence_class(
        &self,
        outcome: &medulla_decision_types::decision::statistical::StatisticalOutcome,
    ) -> Option<medulla_types::evidence_class::EvidenceClass> {
        use medulla_decision_types::decision::statistical::StatisticalOutcome;
        matches!(outcome, StatisticalOutcome::Advisory { .. })
            .then_some(medulla_types::evidence_class::EvidenceClass::Observation)
    }
}

fn admit(request: &DecideRequest, view: Option<&GraphView>) -> Result<Executed, String> {
    let content_ref = required(request, "trust_mark_ref")?;
    let view = view.ok_or_else(|| invalid("a tool_action_admission question reads a graph"))?;
    let mark = view.node_row_object(content_ref).and_then(|props| {
        props
            .get("trust_mark")
            .and_then(|v| v.as_str().map(str::to_string))
    });
    // The pending call the verdict governs; the decision ref is the sealing
    // record's id, filled in when the record is sealed.
    let approval_ref = required(request, "pending_call_id")?.to_string();
    let Some(verdict) = mark.as_deref().and_then(ToolActionVerdict::for_mark) else {
        let refusal = ToolActionRefusal::TrustMarkMissing {
            content_ref: content_ref.to_string(),
        };
        let mut executed = abstained(QuestionKind::ToolActionAdmission, &refusal);
        executed.family = Some(answer_of(ToolActionAnswer {
            verdict: ToolActionAnswerVerdict::Abstain,
            approval_ref,
            decision_ref: String::new(),
            reason: Some(refusal.code().as_str().to_string()),
        }));
        return Ok(executed);
    };
    let mut executed = advisory(vec![verdict.option_id().to_string()])?;
    executed.family = Some(answer_of(ToolActionAnswer {
        verdict: match verdict {
            ToolActionVerdict::Admit => ToolActionAnswerVerdict::Admit,
            ToolActionVerdict::Deny => ToolActionAnswerVerdict::Deny,
        },
        approval_ref,
        decision_ref: String::new(),
        reason: None,
    }));
    executed.family_premises = vec![FamilyPremise {
        subject: "tool_action".into(),
        fact: format!("trust_mark:{content_ref}"),
        class: PremiseClass::Observation,
        source: FamilyPremiseSource::Observation(content_ref.to_string()),
    }];
    Ok(executed)
}

/// The typed answer a question seals; the decision ref is set with the record.
fn answer_of(answer: ToolActionAnswer) -> FamilyExecuted {
    FamilyExecuted {
        answer: Some(FamilyAnswer::ToolActionAdmission(Box::new(answer))),
        premises: Vec::new(),
        resolution: None,
        evidence: None,
    }
}
