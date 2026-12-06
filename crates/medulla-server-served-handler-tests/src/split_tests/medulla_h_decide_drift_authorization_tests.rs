//! The authorization of a drift evaluation is the dispatch chokepoint's
//! (MEDULLA-DECISION-ENGINE-R174.8.4): the governance action is checked against the verified
//! caller's scopes before any handler runs.

use medulla_decision_policy_types::decision::statistical::retrieval_drift::RefreshPriority;
use medulla_decision_types_decision_fixtures::decision::statistical::log::DecisionLogOp;
use medulla_decision_types_decision_fixtures::decision::statistical::retrieval::LearningWrite;
use medulla_h_decide::decide::stat_test_support::{Harness, TENANT};
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

async fn evaluate_as(h: &Harness, who: &str, scopes: &[&str]) -> Response {
    let method = Method::DecisionLog {
        op: Box::new(DecisionLogOp::Learn {
            tenant_id: TENANT.to_string(),
            write: LearningWrite::EvaluateDrift {
                logical_graph: "drift-authorization".to_string(),
                capacity_cell: "cell-drift".to_string(),
                priority: RefreshPriority::OnDemand,
            },
        }),
    };
    let method = rmp_serde::from_slice(&rmp_serde::to_vec_named(&method).unwrap()).unwrap();
    Box::pin(
        medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
            &h.state,
            Request {
                id: 8_405,
                graph: "__commons__".into(),
                auth_token: String::new(),
                agent_id: Some(who.into()),
                method,
                trace_id: None,
            },
            VerifiedRequestContext::verified_for_test_with_scopes_unique(who, TENANT, scopes),
        ),
    )
    .await
}

// spec: MEDULLA-DECISION-ENGINE-R174.8.4
#[tokio::test]
async fn an_on_demand_drift_plan_needs_the_governance_scope() {
    let h = Harness::with_isolation(ServerState::test_isolation("decider")).await;

    // A caller without admin:decision-head is refused at the chokepoint.
    let denied = evaluate_as(
        &h,
        "stranger",
        &["kg:read", "agent:decision-write", "agent:decision-read"],
    )
    .await;
    let text = denied.refusal_text().expect("the stranger is refused");
    assert!(text.starts_with("ACCESS_DENIED"), "{text}");

    // The same request with the scope passes the chokepoint: whatever it answers, it is not an
    // authorization refusal.
    let admitted = evaluate_as(
        &h,
        "decider",
        &["kg:read", "agent:decision-read", "admin:decision-head"],
    )
    .await;
    assert!(
        !admitted
            .refusal_text()
            .is_some_and(|text| text.starts_with("ACCESS_DENIED")),
        "{:?}",
        admitted.refusal_text()
    );
}
