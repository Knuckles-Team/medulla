//! The `thought_search` question family (MEDULLA-DECISION-ENGINE-R001.101,
//! R750.754).
//!
//! Bounded multi-step reasoning search: the family concludes which frontier
//! leaves to expand next, or a stop with the best-so-far node, from the typed
//! `thought_search` parameter, the pinned policy's strategy and the
//! `thought_search.*` knobs. Evaluate-only. Scores are caller claims, so the
//! record is a `Claim` resolved as an `Optimization`.

use medulla_decision_stats::decision::ladder::LadderResult;
use medulla_decision_types::decision::statistical::{DecideRequest, StatisticalOutcome};
use medulla_graph_core::graph::GraphView;
use medulla_types::evidence_class::EvidenceClass;
use {
    medulla_decision_statistical_types::decision::DecisionPolicy,
    medulla_decision_types::decision::record::ResolutionKind,
};

use medulla_handler_decide_ladder::decide::stat_executor::{Executed, ExecutionContext};

use medulla_handler_decide_ladder::decide::family::DecisionFamily;

/// The family of the `thought_search` question kind.
pub struct ThoughtSearchFamily;

impl DecisionFamily for ThoughtSearchFamily {
    fn constraints(&self, request: &DecideRequest) -> Result<(), String> {
        crate::decide::stat_thought_search::parse(request).map(|_| ())
    }

    fn conclude(
        &self,
        _ctx: &ExecutionContext,
        request: &DecideRequest,
        policy: &DecisionPolicy,
        _graph_view: Option<&GraphView>,
    ) -> Option<Result<Executed, String>> {
        Some(
            crate::decide::stat_thought_search::conclude(request, policy).map(
                |(outcome, family)| Executed {
                    matrix: None,
                    ladder: LadderResult {
                        outcome,
                        calibration: None,
                        explained: None,
                        audit: None,
                        logging: Vec::new(),
                    },
                    reading: None,
                    seed: [0u8; 32],
                    harness_contrast: None,
                    family,
                    family_premises: Vec::new(),
                    route: None,
                },
            ),
        )
    }

    fn resolution_kind(&self, _outcome: &StatisticalOutcome) -> Option<ResolutionKind> {
        Some(ResolutionKind::Optimization)
    }

    fn evidence_class(&self, _outcome: &StatisticalOutcome) -> Option<EvidenceClass> {
        Some(EvidenceClass::Claim)
    }
}
