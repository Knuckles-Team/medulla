//! MEDULLA-IDENTITY-R763: a tenant principal reads and submits only its own tenant's
//! WorkItems on the control graph.
//!
//! Two tenant-role principals, one per tenant, call the five tenant-scoped WorkItem methods
//! on the one control graph through the served dispatch chokepoint. The graph gate admits
//! them although neither role holds a grant on that graph, and the per-row tenant rule keeps
//! each tenant to its own rows: a list holds only the caller's items, a get, cancel or submit
//! naming the other tenant is refused `ACCESS_DENIED` without naming that tenant, and the
//! other tenant's item is left unchanged.

#![cfg(all(feature = "server", feature = "security", feature = "redb"))]

use crate::common;
use crate::test_support;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::result_contract::coordination::{
    WorkItemCancelOutcome, WorkItemTransition,
};
use medulla_protocol_types_result_contract::support_04::{GraphType, Response, ResultPayload};
use medulla_result_types::epistemic_operations::{
    RequestContext, RequestContextAuthenticationMethod, RequestContextSchemaVersion,
};
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_auth::access::CONTROL_GRAPH;
use medulla_server_router::dispatch::request_boundary::dispatch_verified_request;
use medulla_work_types_orchestration::native_control::{
    NativeControlSchemaVersion, SubmitWorkItemRequest,
};
use medulla_work_types_orchestration::work_item_read::{WorkItemPage, WorkItemView};

const SECRET: &str = "control-workitem-tenant-isolation-secret";
const TENANT_A: &str = "alpha";
const TENANT_B: &str = "bravo";
const SCOPES: &[&str] = &["work:read", "work:submit", "work:write"];

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The tenant-role principal of `tenant`.
fn principal(tenant: &str) -> String {
    format!("tenant-user-{tenant}")
}

/// The other tenant of the pair.
fn other(tenant: &str) -> &'static str {
    if tenant == TENANT_A {
        TENANT_B
    } else {
        TENANT_A
    }
}

/// One served state holding the control graph and one tenant-role principal per tenant. The
/// tenant role is the one the engine provisions for a tenant's graphs: it reads and writes that
/// tenant's graphs and reads the commons, and holds no grant on the control graph.
async fn served() -> test_support::SharedState {
    let state = test_support::durable_state(SECRET, common::current_isolation());
    {
        let s = &mut *state.write().await;
        s.registry
            .create_graph(CONTROL_GRAPH, GraphType::Commons, None)
            .expect("create the control graph");
        for tenant in [TENANT_A, TENANT_B] {
            s.isolation
                .provision_tenant_graph_access(&format!("tenant__{tenant}__default"), None)
                .expect("provision the tenant role");
            s.isolation.register_agent(AgentIdentity {
                agent_id: principal(tenant),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles: vec![format!("tenant:{tenant}")],
            });
        }
    }
    state
}

/// `method` on the control graph as `tenant`'s verified session.
async fn call_as(state: &test_support::SharedState, tenant: &str, method: Method) -> Response {
    let agent = principal(tenant);
    let request = Request {
        id: next_id(),
        graph: CONTROL_GRAPH.to_string(),
        auth_token: String::new(),
        agent_id: Some(agent.clone()),
        method,
        trace_id: None,
    };
    let verified =
        VerifiedRequestContext::verified_for_test_with_scopes_unique(&agent, tenant, SCOPES);
    Box::pin(dispatch_verified_request(state, request, verified)).await
}

fn submit(caller: &str, named_tenant: &str, work_item_id: &str) -> Method {
    let agent = principal(caller);
    Method::SubmitWorkItem {
        request: Box::new(SubmitWorkItemRequest {
            conversation: None,
            run_id: None,
            child_input: None,
            workflow: None,
            schema_version: NativeControlSchemaVersion::V1,
            context: RequestContext {
                schema_version: RequestContextSchemaVersion::V2,
                request_id: format!("request-{work_item_id}"),
                subject_id: agent.clone(),
                tenant_id: named_tenant.to_string(),
                agent_id: agent,
                scopes: SCOPES.iter().map(|scope| scope.to_string()).collect(),
                audience: "medulla".to_string(),
                authentication_method: RequestContextAuthenticationMethod::WorkloadIdentity,
                policy_version: "policy-test".to_string(),
                graph: CONTROL_GRAPH.to_string(),
                placement_epoch: Some(0),
                trace_id: format!("trace-{work_item_id}"),
                issued_at_ms: 1_000,
                expires_at_ms: 61_000,
            },
            work_item_id: Some(work_item_id.to_string()),
            idempotency_key: format!("submit-{work_item_id}"),
            command_digest: "a".repeat(64),
            kind: "control-tenant-isolation".to_string(),
            priority: 0,
            depends_on: Vec::new(),
            input_ref: format!("input:{work_item_id}"),
            policy_digest: "b".repeat(64),
            catalog_digest: "c".repeat(64),
            model_digest: "d".repeat(64),
            max_attempts: 3,
            deadline_unix: None,
            metadata: BTreeMap::new(),
            provenance_refs: Vec::new(),
            max_tenant_in_flight: 64,
        }),
    }
}

fn get(named_tenant: &str, work_item_id: &str) -> Method {
    Method::GetWorkItem {
        tenant: named_tenant.to_string(),
        work_item_id: work_item_id.to_string(),
    }
}

fn list(named_tenant: &str) -> Method {
    Method::ListWorkItems {
        tenant: named_tenant.to_string(),
        cursor: None,
        limit: 50,
        kind: None,
        metadata_match: None,
    }
}

fn cancel(named_tenant: &str, work_item_id: &str) -> Method {
    Method::CancelWorkItem {
        tenant: named_tenant.to_string(),
        work_item_id: work_item_id.to_string(),
        idempotency_key: format!("cancel-{named_tenant}-{work_item_id}-{}", next_id()),
        reason_ref: None,
        now_ms: 2_000,
    }
}

fn raw<T: serde::de::DeserializeOwned>(response: &Response, label: &str) -> T {
    assert_eq!(
        response.refusal_text(),
        None,
        "{label} was refused: {response:?}"
    );
    let Some(ResultPayload::Raw(bytes)) = response.result.as_ref() else {
        panic!("{label} did not return a typed byte result: {response:?}");
    };
    medulla_types::msgpack::decode_bounded(
        bytes,
        medulla_types::msgpack::MsgpackLimits::new(1024 * 1024, 100_000, 32),
    )
    .unwrap_or_else(|error| panic!("decode {label}: {error:?}"))
}

fn cancel_outcome(response: &Response) -> WorkItemCancelOutcome {
    assert_eq!(response.refusal_text(), None, "cancel was refused");
    let Some(ResultPayload::Json(value)) = response.result.as_ref() else {
        panic!("cancel did not return a JSON result: {response:?}");
    };
    serde_json::from_value::<WorkItemTransition<WorkItemCancelOutcome>>(value.clone())
        .expect("decode the cancel transition")
        .outcome
}

/// The refusal is `ACCESS_DENIED` and its detail never names the other tenant.
fn assert_denied_without_naming(response: &Response, foreign: &str, label: &str) {
    let refusal = response
        .refusal_text()
        .unwrap_or_else(|| panic!("{label} was admitted: {response:?}"));
    assert!(refusal.contains("ACCESS_DENIED"), "{label}: {refusal}");
    assert!(
        !refusal.contains(foreign),
        "{label} names the other tenant: {refusal}"
    );
}

fn item_id(tenant: &str, index: u32) -> String {
    format!("control-item-{tenant}-{index}")
}

async fn view(state: &test_support::SharedState, tenant: &str, id: &str) -> WorkItemView {
    raw::<Option<WorkItemView>>(&call_as(state, tenant, get(tenant, id)).await, "own get")
        .unwrap_or_else(|| panic!("{tenant} cannot see its own item {id}"))
}

// spec: MEDULLA-IDENTITY-R763
#[tokio::test]
async fn a_tenant_sees_and_changes_only_its_own_control_work_items() {
    let state = served().await;

    // Each tenant submits its own items on the control graph and is admitted.
    for tenant in [TENANT_A, TENANT_B] {
        for index in 0..2 {
            let response = call_as(
                &state,
                tenant,
                submit(tenant, tenant, &item_id(tenant, index)),
            )
            .await;
            assert_eq!(
                response.refusal_text(),
                None,
                "{tenant}'s own submit on the control graph was refused"
            );
        }
    }

    for tenant in [TENANT_A, TENANT_B] {
        let foreign = other(tenant);

        // A list holds exactly the caller's items, never the other tenant's.
        let page: WorkItemPage = raw(&call_as(&state, tenant, list(tenant)).await, "own list");
        let mut ids: Vec<String> = page
            .items
            .into_iter()
            .map(|item| item.work_item_id)
            .collect();
        ids.sort();
        assert_eq!(
            ids,
            vec![item_id(tenant, 0), item_id(tenant, 1)],
            "{tenant}"
        );

        // Naming the other tenant is refused for a list, a get, a cancel and a submit.
        let foreign_item = item_id(foreign, 0);
        let before = view(&state, foreign, &foreign_item).await;
        for (label, method) in [
            ("foreign list", list(foreign)),
            ("foreign get", get(foreign, &foreign_item)),
            ("foreign cancel", cancel(foreign, &foreign_item)),
            (
                "foreign submit",
                submit(tenant, foreign, &format!("smuggled-{tenant}")),
            ),
        ] {
            let response = call_as(&state, tenant, method).await;
            assert_denied_without_naming(&response, foreign, label);
        }

        // Addressed under the caller's own tenant, the other tenant's item does not exist.
        let unseen: Option<WorkItemView> = raw(
            &call_as(&state, tenant, get(tenant, &foreign_item)).await,
            "own-tenant get of a foreign item",
        );
        assert_eq!(unseen, None, "{tenant} read another tenant's item");
        assert_eq!(
            cancel_outcome(&call_as(&state, tenant, cancel(tenant, &foreign_item)).await),
            WorkItemCancelOutcome::Missing,
            "{tenant} reached another tenant's item through its own tenant"
        );

        // Nothing the refused calls asked for happened.
        assert_eq!(
            view(&state, foreign, &foreign_item).await,
            before,
            "{tenant}'s refused calls changed another tenant's item"
        );
        let smuggled: Option<WorkItemView> = raw(
            &call_as(&state, foreign, get(foreign, &format!("smuggled-{tenant}"))).await,
            "the refused submit",
        );
        assert_eq!(smuggled, None, "a refused submit landed a row");
    }

    // The caller's own cancel still applies: the row rule narrows, it does not refuse.
    let own = item_id(TENANT_A, 1);
    assert_eq!(
        cancel_outcome(&call_as(&state, TENANT_A, cancel(TENANT_A, &own)).await),
        WorkItemCancelOutcome::Cancelled
    );
}
