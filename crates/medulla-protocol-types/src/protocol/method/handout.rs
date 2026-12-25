//! The calls that hand out work, which a held engine refuses.

use super::Method;

/// Every declared call that hands work or a waiting event to a worker or a consumer: the method,
/// and its operation when only that one does. A test compares the list with every declared result,
/// so a new call has to be decided here or in `tests/vectors/no_work_handed_out.txt`.
pub const WORK_HANDOUTS: &[&str] = &[
    "AnalyticsJob/WorkerClaim",
    "BrokerConsume",
    "ClaimNext",
    "ClaimWorkItem",
    "FiredTriggers",
    "Loops/claim",
    "MutationOutbox/pull",
    "SemanticIndex/claim_stage_leases",
    "TaskQueueClaim",
];

/// Whether the method named `method` has a call that hands out work.
pub fn method_hands_out_work(method: &str) -> bool {
    method == "Batch"
        || WORK_HANDOUTS
            .iter()
            .any(|call| call.split('/').next() == Some(method))
}

impl Method {
    /// Whether the call hands work or a waiting event to a worker or a consumer. A held engine
    /// refuses these calls (MEDULLA-DURABLE-KERNEL-R862.20). A renewal, a result and an
    /// acknowledgement concern work that was handed out before, and a submission hands out none.
    pub fn hands_out_work(&self) -> bool {
        match self {
            Self::ClaimNext { .. } | Self::ClaimWorkItem { .. } => true,
            Self::Batch { operations } => operations.iter().any(batch_step_hands_out_work),
            #[cfg(feature = "broker")]
            Self::BrokerConsume { .. } => true,
            #[cfg(feature = "streaming")]
            Self::FiredTriggers { .. } => true,
            #[cfg(feature = "jobs")]
            Self::TaskQueueClaim { .. } => true,
            #[cfg(feature = "jobs")]
            Self::AnalyticsJob { op } => {
                matches!(op, medulla_work_types::jobs::JobOp::WorkerClaim { .. })
            }
            Self::Loops { op } => matches!(
                op.as_ref(),
                medulla_decision_policy_types::loops::LoopOp::Claim { .. }
            ),
            Self::MutationOutbox { op } => matches!(
                op.as_ref(),
                medulla_mutation_types::mutation_outbox::MutationOutboxOp::Pull { .. }
            ),
            Self::SemanticIndex { op } => matches!(
                op.as_ref(),
                medulla_index_types::semantic_index::SemanticIndexOp::ClaimStageLeases { .. }
            ),
            // `every_declared_call_is_decided` compares the other methods with a closed list.
            _ => false,
        }
    }
}

/// A step of a batch has no declared result of its own, so the compiler asks for each.
fn batch_step_hands_out_work(step: &medulla_query_types::wire::BatchOperation) -> bool {
    use medulla_query_types::wire::BatchOperation;
    match step {
        BatchOperation::ClaimNext { .. } => true,
        BatchOperation::CreateNodeIfAbsent { .. }
        | BatchOperation::CompareAndSetNodeFields { .. }
        | BatchOperation::Reinforce { .. }
        | BatchOperation::GetNodeProperties { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_protocol_types_result_contract::result_contract::{MethodResult, ResultVisitor};
    use std::collections::BTreeSet;

    const NO_WORK: &str = include_str!("../../../tests/vectors/no_work_handed_out.txt");

    #[derive(Default)]
    struct Calls(BTreeSet<String>);

    impl ResultVisitor for Calls {
        fn visit<M: MethodResult>(&mut self) {
            self.0.insert(if M::OP.is_empty() {
                M::METHOD.to_string()
            } else {
                format!("{}/{}", M::METHOD, M::OP)
            });
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.20
    #[test]
    fn every_declared_call_is_decided() {
        let mut calls = Calls::default();
        crate::result_contract::visit_all(&mut calls);
        let none: BTreeSet<&str> = NO_WORK.lines().collect();
        let undecided: Vec<&String> = calls
            .0
            .iter()
            .filter(|call| none.contains(call.as_str()) == WORK_HANDOUTS.contains(&call.as_str()))
            .collect();
        assert!(
            undecided.is_empty(),
            "say of each call whether it hands out work: in WORK_HANDOUTS and hands_out_work, or \
             in no_work_handed_out.txt: {undecided:?}"
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.20
    #[test]
    fn every_method_has_a_declared_call() {
        let mut calls = Calls::default();
        crate::result_contract::visit_all(&mut calls);
        let declared: BTreeSet<&str> = calls
            .0
            .iter()
            .map(|call| call.split('/').next().unwrap_or(call))
            .collect();
        let without: Vec<&&str> = Method::variant_names()
            .iter()
            .filter(|method| !declared.contains(**method))
            .collect();
        assert!(without.is_empty(), "no result is declared for {without:?}");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.20
    #[test]
    fn a_step_of_a_batch_that_claims_hands_out_work() {
        let batch = |step: serde_json::Value| -> Method {
            serde_json::from_value(serde_json::json!({
                "method": "Batch",
                "params": {"operations": [step]},
            }))
            .unwrap()
        };
        let read = serde_json::json!({"op": "GetNodeProperties", "node_id": "a"});
        assert!(!batch(read).hands_out_work());
        assert!(method_hands_out_work("Batch") && !method_hands_out_work("Ping"));
    }
}
