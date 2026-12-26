//! The `capacity_proposal` question family (MEDULLA-DECISION-ENGINE-R824).
//!
//! The verdict on one capacity adjustment proposal against the headroom and
//! epoch the engine read from the capacity ledger (see `stat_capacity` and
//! `decision::statistical::capacity`). The answer is `allow` or
//! `refuse:<CODE>`: a refused proposal is a decided verdict, sealed in the
//! record. Advisory; `Decide` writes nothing.

use medulla_decision_statistical_types::decision::statistical::declared::DeclaredOption;
use medulla_decision_types::decision::statistical::DecideRequest;
use medulla_graph_core::graph::GraphView;
use {
    medulla_decision_policy_types::decision::statistical::capacity::judge,
    medulla_decision_policy_types::decision::statistical::capacity::CapacityAdjustmentProposal,
    medulla_decision_policy_types::decision::statistical::capacity::Observation,
    medulla_decision_policy_types::decision::statistical::capacity::PARAM_OBSERVATION,
    medulla_decision_policy_types::decision::statistical::capacity::PARAM_PROPOSAL,
    medulla_decision_policy_types::decision::statistical::capacity::VERDICT_OPTION,
};
use {
    medulla_decision_statistical_types::decision::record::premise::PremiseClass,
    medulla_decision_statistical_types::decision::record::premise::PremiseRef,
    medulla_decision_statistical_types::decision::DecisionPolicy,
};

use {
    medulla_handler_decide_ladder::decide::stat_executor::Executed,
    medulla_handler_decide_ladder::decide::stat_executor::ExecutionContext,
    medulla_handler_decide_ladder::decide::stat_executor::FamilyPremise,
    medulla_handler_decide_ladder::decide::stat_executor::FamilyPremiseSource,
};

use medulla_handler_decide_ladder::decide::family::DecisionFamily;
use {
    medulla_handler_decide_ladder::decide::family::support::advisory,
    medulla_handler_decide_ladder::decide::family::support::invalid,
    medulla_handler_decide_ladder::decide::family::support::json_param,
    medulla_handler_decide_ladder::decide::family::support::single_option,
};

/// The family of the `capacity_proposal` question kind.
pub struct CapacityProposalFamily;

fn conclude_verdict(ctx: &ExecutionContext, request: &DecideRequest) -> Result<Executed, String> {
    let proposal: CapacityAdjustmentProposal = json_param(request, PARAM_PROPOSAL)?;
    let observation: Observation = json_param(request, PARAM_OBSERVATION).map_err(|_| {
        invalid("a capacity_proposal question is decided only after the ledger read")
    })?;
    let verdict = judge(&proposal, ctx.tenant_id, &observation);
    let mut executed = advisory(vec![verdict.option_id()])?;
    executed.family_premises = vec![FamilyPremise {
        subject: "capacity".into(),
        fact: format!(
            "headroom:{}:{}:epoch={}",
            proposal.resource_class_iri, observation.available, observation.epoch
        ),
        class: PremiseClass::Observation,
        source: FamilyPremiseSource::Observation(proposal.resource_class_iri.clone()),
    }];
    Ok(executed)
}

impl DecisionFamily for CapacityProposalFamily {
    fn validate_candidates(
        &self,
        options: &[DeclaredOption],
        _principal: &str,
    ) -> Result<(), String> {
        single_option(options, VERDICT_OPTION)
    }

    fn conclude(
        &self,
        ctx: &ExecutionContext,
        request: &DecideRequest,
        _policy: &DecisionPolicy,
        _graph_view: Option<&GraphView>,
    ) -> Option<Result<Executed, String>> {
        Some(conclude_verdict(ctx, request))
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
}
