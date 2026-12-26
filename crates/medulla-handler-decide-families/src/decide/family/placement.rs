//! The `placement` question family (MEDULLA-DECISION-ENGINE-R001.101,
//! MEDULLA-PLACEMENT-R001.7).
//!
//! The cheapest feasible deployment target for one workload. The family
//! concludes through `stat_placement`: the pure feasibility function over the
//! target facts and capacity headroom the server recorded in the question,
//! under the pinned policy's `placement.*` caps. Evaluate-only.

use medulla_decision_types::decision::statistical::outcome::FamilyAnswer;
use medulla_decision_types::decision::statistical::DecideRequest;
use medulla_graph_core::graph::GraphView;
use {
    medulla_decision_statistical_types::decision::record::premise::PremiseRef,
    medulla_decision_statistical_types::decision::DecisionPolicy,
};

use medulla_handler_decide_ladder::decide::stat_executor::{
    Executed, ExecutionContext, FamilyExecuted,
};
use medulla_handler_decide_ladder::decide::stat_placement::{
    placement_outcome, premises, question_of,
};

use medulla_handler_decide_ladder::decide::family::DecisionFamily;

/// The family of the `placement` question kind.
pub struct PlacementFamily;

impl DecisionFamily for PlacementFamily {
    fn constraints(&self, request: &DecideRequest) -> Result<(), String> {
        question_of(request).map(|_| ())
    }

    fn conclude(
        &self,
        _ctx: &ExecutionContext,
        request: &DecideRequest,
        policy: &DecisionPolicy,
        _graph_view: Option<&GraphView>,
    ) -> Option<Result<Executed, String>> {
        Some(placement_outcome(request, policy).map(|(outcome, answer)| {
            Executed::from_family(
                outcome,
                answer.map(|answer| FamilyExecuted {
                    answer: Some(FamilyAnswer::Placement(Box::new(answer))),
                    premises: Vec::new(),
                    resolution: None,
                    evidence: None,
                }),
            )
        }))
    }

    fn premises(
        &self,
        request: &DecideRequest,
        _executed: &Executed,
        _policy_digest: &str,
    ) -> Vec<PremiseRef> {
        premises(request)
    }
}
