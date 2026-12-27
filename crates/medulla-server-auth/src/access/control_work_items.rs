//! Tenant principals on the control graph's WorkItems (MEDULLA-IDENTITY-R763).
//!
//! The control graph holds every tenant's WorkItems, so no tenant role carries a graph grant
//! on it: a tenant role reads only its own tenant's graphs and the commons. The five WorkItem
//! calls a tenant session makes for its own work are still the caller's business, because
//! every row they touch is bound to the caller's verified tenant below the graph gate: a read
//! names its tenant and is refused unless that is the verified tenant, and reads only that
//! tenant's rows; a submit or cancel naming another tenant is refused before anything is
//! written. The reads of a run's admission, usage and plan answer only for the verified owner
//! of the run in its verified tenant (MEDULLA-IDENTITY-R763.7). The owner of a run also stores its
//! plan and checkpoint and reads the checkpoint back, each under the live claim and lease the call
//! names, which the store checks (MEDULLA-IDENTITY-R763.8). This rule admits exactly those calls,
//! on exactly that graph, for a caller holding a tenant role, and leaves the row rules to
//! decide. It never widens any other method, graph or principal, and a principal that
//! passes the graph grant is unaffected by it.

use medulla_identity_core_types::acl::RbacAction;
use medulla_isolation::isolation::IsolationLayer;
use medulla_protocol_types::protocol::Method;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

/// The global graph that holds every tenant's WorkItems.
pub const CONTROL_GRAPH: &str = "__control__";

/// Whether the graph gate admits `method` on `graph_name` for `caller` because the per-row
/// tenant rule decides it: one of the five tenant-scoped WorkItem calls, of the three reads of
/// an own run or of the calls of its live claim, on the control graph, by a verified caller
/// holding a tenant role.
pub fn admits_tenant_control_work_item(
    isolation: &IsolationLayer,
    caller: Option<&str>,
    graph_name: &str,
    method: &Method,
) -> bool {
    graph_name == CONTROL_GRAPH
        && (is_tenant_scoped_work_item_call(method)
            || is_own_run_read(method)
            || is_own_live_run_call(method))
        && caller
            .filter(|agent| !agent.trim().is_empty())
            .is_some_and(|agent| isolation.holds_tenant_role(agent))
}

/// Whether the caller of `context` holds `action` on every WorkItem of its verified tenant that
/// `graph_name` holds (MEDULLA-IDENTITY-R763.4): by [`IsolationLayer::holds_standing_right`] on
/// that graph, or by Admin on it. A request an agent carries for a principal needs the right of
/// both. A build without the `security` feature has no identities, so one owner.
pub fn holds_right_on_all_work_items(
    isolation: &IsolationLayer,
    context: &VerifiedRequestContext,
    graph_name: &str,
    action: RbacAction,
) -> bool {
    let holds = |agent: &str| {
        [action, RbacAction::Admin]
            .into_iter()
            .any(|action| isolation.holds_standing_right(agent, graph_name, action))
    };
    if cfg!(not(feature = "security")) {
        return true;
    }
    holds(context.agent_id())
        && (context.claims().delegation.is_empty() || holds(context.principal()))
}

/// The five WorkItem calls whose every row is bound to the caller's verified tenant.
fn is_tenant_scoped_work_item_call(method: &Method) -> bool {
    matches!(
        method,
        Method::SubmitWorkItem { .. }
            | Method::SubmitWorkItems { .. }
            | Method::GetWorkItem { .. }
            | Method::ListWorkItems { .. }
            | Method::CancelWorkItem { .. }
    )
}

/// The three reads that answer only for the verified owner of a run
/// (MEDULLA-IDENTITY-R763.7).
fn is_own_run_read(method: &Method) -> bool {
    matches!(
        method,
        Method::GetRunWorkItem { .. }
            | Method::GetSessionUsage { .. }
            | Method::GetCurrentPlan { .. }
    )
}

/// The calls the store answers only for the verified owner of a run who names its live claim and
/// lease (MEDULLA-IDENTITY-R763.8). A checkpoint read that names no claim is none of them.
fn is_own_live_run_call(method: &Method) -> bool {
    match method {
        Method::PublishCurrentPlan { .. } | Method::PublishRunCheckpoint { .. } => true,
        Method::GetRunCheckpoint { request } => request.current_claim.is_some(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};

    fn layer_with(agent: &str, roles: &[&str]) -> IsolationLayer {
        let mut isolation = IsolationLayer::new();
        isolation.register_agent(AgentIdentity {
            agent_id: agent.to_string(),
            role: AgentRole::Agent,
            teams: Vec::new(),
            roles: roles.iter().map(|role| role.to_string()).collect(),
        });
        isolation
    }

    fn get() -> Method {
        Method::GetWorkItem {
            tenant: "acme".into(),
            work_item_id: "item".into(),
            include_submitter: false,
            include_lease_expiry: false,
        }
    }

    fn list() -> Method {
        Method::ListWorkItems {
            tenant: "acme".into(),
            cursor: None,
            limit: 10,
            kind: None,
            metadata_match: Default::default(),
            submitter: None,
            include_submitter: false,
            include_lease_expiry: false,
            states: Vec::new(),
            lease_ended_before_ms: None,
            conversation_id: None,
        }
    }

    fn cancel() -> Method {
        Method::CancelWorkItem {
            tenant: "acme".into(),
            work_item_id: "item".into(),
            idempotency_key: "cancel-key".into(),
            reason_ref: None,
            now_ms: 1,
            canceller: None,
        }
    }

    fn own_run_reads() -> [Method; 3] {
        [
            Method::GetRunWorkItem {
                tenant: "acme".into(),
                run_id: "run".into(),
            },
            Method::GetSessionUsage {
                tenant: "acme".into(),
                context_id: "context".into(),
            },
            Method::GetCurrentPlan {
                tenant: "acme".into(),
                run_id: "run".into(),
            },
        ]
    }

    fn checkpoint_read(current_claim: serde_json::Value) -> Method {
        let request = serde_json::json!({
            "tenant": "acme", "work_item_id": "item", "run_id": "run", "context_id": "context",
            "current_claim": current_claim,
        });
        Method::GetRunCheckpoint {
            request: serde_json::from_value(request).expect("a checkpoint read"),
        }
    }

    fn own_live_run_calls() -> [Method; 3] {
        let claim = serde_json::json!({"worker_id": "w", "lease_epoch": 1, "fencing_token": 1});
        let plan = serde_json::json!({
            "tenant": "acme", "worker_id": "w", "lease_epoch": 1, "fencing_token": 1,
            "idempotency_key": "plan-key",
            "snapshot": {
                "run_id": "run", "revision": 0, "observed_at_ms": 1, "expires_at_ms": 2,
                "items": [],
            },
        });
        let checkpoint = serde_json::json!({
            "tenant": "acme", "work_item_id": "item", "run_id": "run", "context_id": "context",
            "worker_id": "w", "lease_epoch": 1, "fencing_token": 1, "expected_revision": null,
            "idempotency_key": "checkpoint-key",
            "snapshot": {"content": "x", "payload_digest": "d", "short_term": [], "long_term": []},
        });
        [
            Method::PublishCurrentPlan {
                request: serde_json::from_value(plan).expect("a plan"),
            },
            Method::PublishRunCheckpoint {
                request: serde_json::from_value(checkpoint).expect("a checkpoint"),
            },
            checkpoint_read(claim),
        ]
    }

    // spec: MEDULLA-IDENTITY-R763
    // spec: MEDULLA-IDENTITY-R763.7
    // spec: MEDULLA-IDENTITY-R763.8
    #[test]
    fn only_a_tenant_role_on_the_control_graph_is_admitted_for_the_tenant_scoped_calls() {
        for role in [
            "tenant:acme",
            "idm:tenant:acme",
            "tenant-sha256:00ff",
            "idm:tenant-sha256:00ff",
        ] {
            only_the_tenant_scoped_calls_are_admitted_for(role);
        }
        for role in ["graph-reader-acme", "idm:reader", "idm:tenant:", "idm:", ""] {
            let other = layer_with("graph-user", &[role]);
            assert!(
                !admits_tenant_control_work_item(&other, Some("graph-user"), CONTROL_GRAPH, &get()),
                "{role}"
            );
        }
        let nobody = layer_with("graph-user", &[]);
        assert!(!admits_tenant_control_work_item(
            &nobody,
            Some("graph-user"),
            CONTROL_GRAPH,
            &get()
        ));
    }

    fn only_the_tenant_scoped_calls_are_admitted_for(role: &str) {
        let tenant = layer_with("tenant-user", &[role]);
        for method in [get(), list(), cancel()]
            .into_iter()
            .chain(own_run_reads())
            .chain(own_live_run_calls())
        {
            assert!(admits_tenant_control_work_item(
                &tenant,
                Some("tenant-user"),
                CONTROL_GRAPH,
                &method
            ));
            assert!(!admits_tenant_control_work_item(
                &tenant,
                Some("tenant-user"),
                "tenant__acme__default",
                &method
            ));
            assert!(!admits_tenant_control_work_item(
                &tenant,
                None,
                CONTROL_GRAPH,
                &method
            ));
            assert!(!admits_tenant_control_work_item(
                &tenant,
                Some("unregistered"),
                CONTROL_GRAPH,
                &method
            ));
        }
        let outcome = Method::GetWorkItemOutcome {
            tenant: "acme".into(),
            work_item_id: "item".into(),
        };
        for other in [outcome, checkpoint_read(serde_json::Value::Null)] {
            assert!(!admits_tenant_control_work_item(
                &tenant,
                Some("tenant-user"),
                CONTROL_GRAPH,
                &other
            ));
        }
    }
}
