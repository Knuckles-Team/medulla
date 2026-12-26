//! The `harness_contrast` question family (MEDULLA-DECISION-ENGINE-R001.101).
//!
//! The contrastive harness composition decision (MEDULLA-DECISION-ENGINE-R803):
//! the family concludes through `stat_harness_contrast`.

use medulla_decision_statistical_types::decision::DecisionPolicy;
use medulla_decision_types::decision::statistical::DecideRequest;
use medulla_graph_core::graph::GraphView;

use medulla_handler_decide_ladder::decide::stat_executor::{Executed, ExecutionContext};

use medulla_handler_decide_ladder::decide::family::DecisionFamily;

/// The family of the `harness_contrast` question kind.
pub struct HarnessContrastFamily;

impl DecisionFamily for HarnessContrastFamily {
    fn conclude(
        &self,
        ctx: &ExecutionContext,
        request: &DecideRequest,
        policy: &DecisionPolicy,
        graph_view: Option<&GraphView>,
    ) -> Option<Result<Executed, String>> {
        medulla_handler_decide_ladder::decide::stat_harness_contrast::contrast_executed(
            ctx, request, policy, graph_view,
        )
    }
}
