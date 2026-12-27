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

use medulla_decision_outcome_types::current_plan::{
    CurrentPlanSnapshot, PlanItem, PlanStatus, PublishCurrentPlanRequest,
};
use medulla_identity_core_types::acl::{AgentIdentity, AgentRole, RequestContextClaims};
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::result_contract::coordination::{
    WorkItemCancelOutcome, WorkItemTransition,
};
use medulla_protocol_types_result_contract::support_04::{GraphType, Response, ResultPayload};
use medulla_result_types::epistemic_operations::{
    ClaimWorkItemRequest, ClaimWorkItemResult, RequestContext, RequestContextAuthenticationMethod,
    RequestContextSchemaVersion,
};
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_auth::access::CONTROL_GRAPH;
use medulla_server_router::dispatch::request_boundary::dispatch_verified_request;
use medulla_work_types::run_checkpoint::GetRunCheckpointRequest;
use medulla_work_types::run_usage::SessionUsage;
use medulla_work_types_orchestration::native_control::{
    NativeControlSchemaVersion, SubmitWorkItemRequest, SubmitWorkItemResult, SubmitWorkItemsRequest,
};
use medulla_work_types_orchestration::run_completion::{RunCompletionInput, RunUsage};
use medulla_work_types_orchestration::work_item_read::{
    RunWorkItemView, WorkItemPage, WorkItemView,
};

const SECRET: &str = "control-workitem-tenant-isolation-secret";
const TENANT_A: &str = "alpha";
const TENANT_B: &str = "bravo";
const SCOPES: &[&str] = &["kg:read", "work:read", "work:submit", "work:write"];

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
/// tenant role is the engine's issued membership authority (MEDULLA-IDENTITY-R765.4): the
/// caller holds it, so the R763 per-row tenant rule admits the five tenant-scoped WorkItem
/// calls on the control graph and the row rules decide them. No grant is written anywhere.
/// `naming` is the form of the role: as bound, or as the directory projects it for a person.
async fn served(naming: &str) -> test_support::SharedState {
    let state = test_support::durable_state(SECRET, common::current_isolation());
    {
        let s = &mut *state.write().await;
        s.registry
            .create_graph(CONTROL_GRAPH, GraphType::Commons, None)
            .expect("create the control graph");
        for tenant in [TENANT_A, TENANT_B] {
            s.isolation.register_agent(AgentIdentity {
                agent_id: principal(tenant),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles: vec![format!("{naming}tenant:{tenant}")],
            });
        }
    }
    state
}

/// `method` on the control graph as `tenant`'s verified session.
async fn call_as(state: &test_support::SharedState, tenant: &str, method: Method) -> Response {
    call_on(state, tenant, CONTROL_GRAPH, method).await
}

async fn call_on(
    state: &test_support::SharedState,
    tenant: &str,
    graph: &str,
    method: Method,
) -> Response {
    let agent = principal(tenant);
    let request = Request {
        id: next_id(),
        graph: graph.to_string(),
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
    Method::SubmitWorkItem {
        request: Box::new(submission(caller, named_tenant, work_item_id)),
    }
}

fn submit_batch(caller: &str, named_tenant: &str, work_item_id: &str) -> Method {
    let request = submission(caller, named_tenant, work_item_id);
    Method::SubmitWorkItems {
        request: SubmitWorkItemsRequest {
            schema_version: NativeControlSchemaVersion::V1,
            context: request.context.clone(),
            idempotency_key: format!("batch-{work_item_id}"),
            requests: vec![request],
            enrichment_budget: None,
        },
    }
}

fn submission(caller: &str, named_tenant: &str, work_item_id: &str) -> SubmitWorkItemRequest {
    let agent = principal(caller);
    SubmitWorkItemRequest {
        conversation: None,
        run_id: None,
        child_input: None,
        workflow: None,
        submitter: None,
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
        kind: "authenticated-replay-test".to_string(),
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
    }
}

fn get(named_tenant: &str, work_item_id: &str) -> Method {
    Method::GetWorkItem {
        tenant: named_tenant.to_string(),
        work_item_id: work_item_id.to_string(),
        include_submitter: false,
        include_lease_expiry: false,
    }
}

fn list(named_tenant: &str) -> Method {
    Method::ListWorkItems {
        tenant: named_tenant.to_string(),
        cursor: None,
        limit: 50,
        kind: None,
        metadata_match: None,
        submitter: None,
        include_submitter: false,
        include_lease_expiry: false,
    }
}

fn cancel(named_tenant: &str, work_item_id: &str) -> Method {
    Method::CancelWorkItem {
        tenant: named_tenant.to_string(),
        work_item_id: work_item_id.to_string(),
        idempotency_key: format!("cancel-{named_tenant}-{work_item_id}-{}", next_id()),
        reason_ref: None,
        now_ms: 2_000,
        canceller: None,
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
    only_own_control_work_items(served("").await).await;
}

// spec: MEDULLA-IDENTITY-R763
#[tokio::test]
async fn a_person_of_the_directory_sees_and_changes_only_the_work_items_of_its_tenant() {
    only_own_control_work_items(served("idm:").await).await;
}

// spec: MEDULLA-IDENTITY-R763
#[tokio::test]
async fn a_person_of_the_directory_makes_no_other_call_and_none_without_the_role() {
    let state = served("idm:").await;
    let item = item_id(TENANT_A, 0);
    let made = call_as(&state, TENANT_A, submit(TENANT_A, TENANT_A, &item)).await;
    assert_eq!(made.refusal_text(), None);

    // Another call on the control graph, and one of the five calls on another graph.
    let outcome = Method::GetWorkItemOutcome {
        tenant: TENANT_A.into(),
        work_item_id: item.clone(),
    };
    let elsewhere = "work-elsewhere";
    state
        .write()
        .await
        .registry
        .create_graph(elsewhere, GraphType::Commons, None)
        .expect("create another graph");
    for (label, graph, method) in [
        ("outcome", CONTROL_GRAPH, outcome),
        ("count", CONTROL_GRAPH, Method::NodeCount),
        ("list elsewhere", elsewhere, list(TENANT_A)),
    ] {
        let response = call_on(&state, TENANT_A, graph, method).await;
        assert_denied_without_naming(&response, TENANT_B, label);
    }

    // The same person without the role: a person that is disabled or left the tenant.
    state.write().await.isolation.register_agent(AgentIdentity {
        agent_id: principal(TENANT_A),
        role: AgentRole::Agent,
        teams: Vec::new(),
        roles: vec!["idm:reader".into()],
    });
    for (label, method) in [
        ("submit", submit(TENANT_A, TENANT_A, "late")),
        ("batch", submit_batch(TENANT_A, TENANT_A, "late-batch")),
        ("get", get(TENANT_A, &item)),
        ("list", list(TENANT_A)),
        ("cancel", cancel(TENANT_A, &item)),
    ] {
        let response = call_as(&state, TENANT_A, method).await;
        assert_denied_without_naming(&response, TENANT_B, label);
    }
}

const RUN: &str = "own-run";
const CONTEXT: &str = "own-context";

/// The three reads of an own run, for `named_tenant`.
fn own_run_reads(named_tenant: &str) -> [(&'static str, Method); 3] {
    let tenant = || named_tenant.to_string();
    [
        (
            "admission",
            Method::GetRunWorkItem {
                tenant: tenant(),
                run_id: RUN.into(),
            },
        ),
        (
            "usage",
            Method::GetSessionUsage {
                tenant: tenant(),
                context_id: CONTEXT.into(),
            },
        ),
        (
            "plan",
            Method::GetCurrentPlan {
                tenant: tenant(),
                run_id: RUN.into(),
            },
        ),
    ]
}

/// `method` on the control graph as `agent` of `tenant`, with the right to read usage.
async fn read_as(
    state: &test_support::SharedState,
    agent: &str,
    tenant: &str,
    method: Method,
) -> Response {
    let request = Request {
        id: next_id(),
        graph: CONTROL_GRAPH.to_string(),
        auth_token: String::new(),
        agent_id: Some(agent.to_string()),
        method,
        trace_id: None,
    };
    let scopes = [SCOPES, &["usage:read"]].concat();
    let verified =
        VerifiedRequestContext::verified_for_test_with_scopes_unique(agent, tenant, &scopes);
    Box::pin(dispatch_verified_request(state, request, verified)).await
}

// spec: MEDULLA-IDENTITY-R763.7
#[tokio::test]
async fn a_person_reads_only_the_own_run() {
    let state = served("idm:").await;
    let colleague = "tenant-user-alpha-colleague";
    state.write().await.isolation.register_agent(AgentIdentity {
        agent_id: colleague.to_string(),
        role: AgentRole::Agent,
        teams: Vec::new(),
        roles: vec![format!("idm:tenant:{TENANT_A}")],
    });
    let mut request = submission(TENANT_A, TENANT_A, RUN);
    request.work_item_id = None;
    request.run_id = Some(RUN.into());
    request
        .metadata
        .insert("a2a_context_id".into(), serde_json::json!(CONTEXT));
    let made = call_as(
        &state,
        TENANT_A,
        Method::SubmitWorkItem {
            request: Box::new(request),
        },
    )
    .await;
    assert_eq!(made.refusal_text(), None, "the run was not admitted");

    let owner = principal(TENANT_A);
    for (agent, tenant) in [
        (owner.as_str(), TENANT_A),
        (colleague, TENANT_A),
        (principal(TENANT_B).as_str(), TENANT_B),
    ] {
        let [(_, admission), (_, usage), (_, plan)] = own_run_reads(tenant);
        let run: Option<RunWorkItemView> = raw(
            &read_as(&state, agent, tenant, admission).await,
            "admission",
        );
        assert_eq!(
            run.and_then(|run| run.admission.run_id).as_deref(),
            (agent == owner).then_some(RUN),
            "{agent}"
        );
        // The run has not ended and has no plan, so there is nothing to tell anybody.
        let usage: SessionUsage = raw(&read_as(&state, agent, tenant, usage).await, "usage");
        assert_eq!(
            (usage.expected_runs, usage.recorded_runs),
            (0, 0),
            "{agent}"
        );
        let plan: Option<CurrentPlanSnapshot> =
            raw(&read_as(&state, agent, tenant, plan).await, "plan");
        assert!(plan.is_none(), "{agent}");
    }

    // Another tenant's name is refused, and the gate admits no other read of a run.
    for (label, method) in own_run_reads(TENANT_A) {
        let response = read_as(&state, &principal(TENANT_B), TENANT_B, method).await;
        assert_denied_without_naming(&response, TENANT_A, label);
    }
    let checkpoint = Method::GetRunCheckpoint {
        request: GetRunCheckpointRequest {
            tenant: TENANT_A.into(),
            work_item_id: "item".into(),
            run_id: RUN.into(),
            context_id: CONTEXT.into(),
            current_claim: None,
        },
    };
    let response = read_as(&state, &owner, TENANT_A, checkpoint).await;
    assert_denied_without_naming(&response, TENANT_B, "checkpoint");
}

/// The worker that runs the runs of the owner: a service of the engine that acts for the person.
const WORKER: &str = "run-worker";

/// One served state with a colleague of the owner in the same tenant and the worker.
async fn served_with_a_worker(colleague: &str) -> test_support::SharedState {
    let state = served("idm:").await;
    for (agent, role, roles) in [
        (
            colleague,
            AgentRole::Agent,
            vec![format!("idm:tenant:{TENANT_A}")],
        ),
        (WORKER, AgentRole::System, Vec::new()),
    ] {
        state.write().await.isolation.register_agent(AgentIdentity {
            agent_id: agent.to_string(),
            role,
            teams: Vec::new(),
            roles,
        });
    }
    state
}

/// `method` on the control graph as the worker, which acts for the owner of the runs.
async fn work(state: &test_support::SharedState, method: Method) -> Response {
    let id = next_id();
    let claims = RequestContextClaims {
        // As the verified session of the owner names its principal.
        principal: format!("principal:{}", principal(TENANT_A)),
        agent_id: WORKER.into(),
        tenant: TENANT_A.into(),
        audience: "medulla".into(),
        policy_version: "policy-test".into(),
        scopes: vec!["*".into()],
        ..RequestContextClaims::default()
    };
    let request = Request {
        id,
        graph: CONTROL_GRAPH.to_string(),
        auth_token: String::new(),
        agent_id: Some(WORKER.to_string()),
        method,
        trace_id: None,
    };
    let verified = VerifiedRequestContext::from_verified_claims(claims, format!("work-{id}"));
    Box::pin(dispatch_verified_request(state, request, verified)).await
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after 1970")
        .as_millis() as u64
}

/// The run `RUN` of the owner, admitted by the owner and claimed by the worker.
async fn claimed_run(state: &test_support::SharedState) -> (String, ClaimWorkItemResult) {
    let mut request = submission(TENANT_A, TENANT_A, RUN);
    request.work_item_id = None;
    request.run_id = Some(RUN.into());
    request
        .metadata
        .insert("a2a_context_id".into(), serde_json::json!(CONTEXT));
    let method = Method::SubmitWorkItem {
        request: Box::new(request),
    };
    let made: SubmitWorkItemResult = raw(&call_as(state, TENANT_A, method).await, "submit");
    let claim: ClaimWorkItemRequest = serde_json::from_value(serde_json::json!({
        "schema_version": "1", "tenant_ref": TENANT_A, "work_item_id": made.work_item_id,
        "queue_ref": null, "resource_class": null, "fairness_group": null,
        "worker_ref": WORKER, "now_ms": now_ms(), "lease_ms": 600_000,
        "max_tenant_in_flight": 64, "expected_submitter": format!("principal:{}", principal(TENANT_A))
    }))
    .expect("a claim");
    let held: ClaimWorkItemResult = raw(
        &work(state, Method::ClaimWorkItem { request: claim }).await,
        "claim",
    );
    assert!(held.claimed, "{held:?}");
    (made.work_item_id, held)
}

// spec: MEDULLA-IDENTITY-R763.7
#[tokio::test]
async fn a_person_reads_the_usage_of_the_own_finished_run_and_a_colleague_nothing() {
    let colleague = "tenant-user-alpha-colleague";
    let state = served_with_a_worker(colleague).await;
    let (work_item_id, held) = claimed_run(&state).await;
    let finished = Method::CommitWorkItemResult {
        tenant: TENANT_A.into(),
        work_item_id,
        worker_id: WORKER.into(),
        lease_epoch: held.lease_epoch.expect("a lease"),
        fencing_token: held.fencing_token.expect("a fence"),
        idempotency_key: "finish-own-run".into(),
        outcome: "succeeded".into(),
        result_ref: Some("answer:own".into()),
        error_ref: None,
        retryable: false,
        now_ms: now_ms(),
        outcome_extension: None,
        run_completion: Some(Box::new(RunCompletionInput {
            schema_version: 1,
            run_id: RUN.into(),
            usage: Some(RunUsage {
                requests: Some(3),
                input_tokens: Some(70),
                output_tokens: Some(7),
                total_tokens: Some(77),
                ..RunUsage::default()
            }),
            timings: Vec::new(),
        })),
    };
    assert_eq!(work(&state, finished).await.refusal_text(), None);

    let usage = |context: &str| Method::GetSessionUsage {
        tenant: TENANT_A.into(),
        context_id: context.into(),
    };
    let owner = principal(TENANT_A);
    let own: SessionUsage = raw(
        &read_as(&state, &owner, TENANT_A, usage(CONTEXT)).await,
        "own usage",
    );
    assert_eq!((own.expected_runs, own.recorded_runs), (1, 1));
    assert_eq!(own.counts.get("total_tokens"), Some(&77));
    assert!(own.inventory_complete);

    // The colleague gets the answer for a session that does not exist, but for its name.
    let of = |context: &'static str| {
        let state = &state;
        let method = usage(context);
        async move {
            let answer = read_as(state, colleague, TENANT_A, method).await;
            let mut usage: serde_json::Value =
                serde_json::to_value(raw::<SessionUsage>(&answer, "usage of a colleague"))
                    .expect("a usage answer");
            assert_eq!(
                usage
                    .as_object_mut()
                    .and_then(|row| row.remove("context_id")),
                Some(serde_json::json!(context))
            );
            usage
        }
    };
    let seen = of(CONTEXT).await;
    assert_eq!(seen["expected_runs"], 0);
    assert_eq!(seen, of("no-such-context").await);
}

// spec: MEDULLA-IDENTITY-R763.7
#[tokio::test]
async fn a_person_reads_the_stored_plan_of_the_own_run_and_a_colleague_nothing() {
    let colleague = "tenant-user-alpha-colleague";
    let state = served_with_a_worker(colleague).await;
    let (_, held) = claimed_run(&state).await;
    let lease: Lease = (
        WORKER.into(),
        held.lease_epoch.expect("a lease"),
        held.fencing_token.expect("a fence"),
    );
    // The first plan of a run is the empty revision zero; the steps follow.
    let first = plan_write(TENANT_A, &lease, 0, &[]);
    assert_eq!(work(&state, first).await.refusal_text(), None);
    let publish = plan_write(TENANT_A, &lease, 1, &["a private step"]);
    let Method::PublishCurrentPlan { request } = &publish else {
        unreachable!("a plan write")
    };
    let plan = request.snapshot.clone();
    assert_eq!(work(&state, publish).await.refusal_text(), None);

    let owner = principal(TENANT_A);
    for (agent, run, expected) in [
        (owner.as_str(), RUN, Some(plan)),
        (colleague, RUN, None),
        (colleague, "no-such-run", None),
    ] {
        let read = Method::GetCurrentPlan {
            tenant: TENANT_A.into(),
            run_id: run.into(),
        };
        let seen: Option<CurrentPlanSnapshot> =
            raw(&read_as(&state, agent, TENANT_A, read).await, "plan");
        assert_eq!(seen, expected, "{agent} {run}");
    }
}

/// The live claim and lease a call on a run names.
type Lease = (String, u64, u64);

fn plan_write(tenant: &str, lease: &Lease, revision: u64, texts: &[&str]) -> Method {
    let observed_at_ms = now_ms();
    Method::PublishCurrentPlan {
        request: Box::new(PublishCurrentPlanRequest {
            tenant: tenant.into(),
            worker_id: lease.0.clone(),
            lease_epoch: lease.1,
            fencing_token: lease.2,
            idempotency_key: format!("plan-{revision}"),
            task_plan_proposal: None,
            snapshot: CurrentPlanSnapshot {
                run_id: RUN.into(),
                revision,
                observed_at_ms,
                expires_at_ms: observed_at_ms + 60_000,
                items: texts
                    .iter()
                    .map(|text| PlanItem {
                        text: text.to_string(),
                        progress: PlanStatus::InProgress,
                    })
                    .collect(),
                task_plan: None,
            },
        }),
    }
}

fn checkpoint_write(
    tenant: &str,
    item: &str,
    lease: &Lease,
    expected_revision: Option<u64>,
    content: &str,
) -> Method {
    use sha2::{Digest, Sha256};
    let request = serde_json::json!({
        "tenant": tenant, "work_item_id": item, "run_id": RUN, "context_id": CONTEXT,
        "worker_id": lease.0, "lease_epoch": lease.1, "fencing_token": lease.2,
        "expected_revision": expected_revision,
        "idempotency_key": format!("checkpoint-{expected_revision:?}"),
        "snapshot": {
            "content": content, "payload_digest": hex::encode(Sha256::digest(content)),
            "short_term": [], "long_term": [],
        },
    });
    Method::PublishRunCheckpoint {
        request: serde_json::from_value(request).expect("a checkpoint"),
    }
}

fn checkpoint_read(tenant: &str, item: &str, lease: Option<&Lease>) -> Method {
    let claim = lease.map(|(worker, epoch, token)| {
        serde_json::json!({"worker_id": worker, "lease_epoch": epoch, "fencing_token": token})
    });
    let request = serde_json::json!({
        "tenant": tenant, "work_item_id": item, "run_id": RUN, "context_id": CONTEXT,
        "current_claim": claim,
    });
    Method::GetRunCheckpoint {
        request: serde_json::from_value(request).expect("a checkpoint read"),
    }
}

/// The content of the checkpoint `agent` reads back under `lease`; the refusal when refused.
async fn restored(
    state: &test_support::SharedState,
    agent: &str,
    item: &str,
    lease: &Lease,
) -> Result<Option<String>, String> {
    let read = checkpoint_read(TENANT_A, item, Some(lease));
    let answer = read_as(state, agent, TENANT_A, read).await;
    match answer.refusal_text() {
        Some(refusal) => Err(refusal),
        None => Ok(
            raw::<Option<medulla_work_types::run_checkpoint::RunCheckpointRead>>(
                &answer,
                "checkpoint",
            )
            .map(|read| read.snapshot.content),
        ),
    }
}

// spec: MEDULLA-IDENTITY-R763.8
#[tokio::test]
async fn a_person_stores_plan_and_checkpoint_of_the_own_run_under_its_live_claim_only() {
    let colleague = "tenant-user-alpha-colleague";
    let state = served_with_a_worker(colleague).await;
    let (item, held) = claimed_run(&state).await;
    let owner = principal(TENANT_A);
    let (epoch, token) = (
        held.lease_epoch.expect("a lease"),
        held.fencing_token.expect("a fence"),
    );
    let live: Lease = (WORKER.into(), epoch, token);
    let plan_of = |agent: &'static str| {
        let state = &state;
        async move {
            let read = Method::GetCurrentPlan {
                tenant: TENANT_A.into(),
                run_id: RUN.into(),
            };
            let agent = if agent == "owner" {
                principal(TENANT_A)
            } else {
                agent.to_string()
            };
            raw::<Option<CurrentPlanSnapshot>>(
                &read_as(state, &agent, TENANT_A, read).await,
                "plan",
            )
            .map(|plan| (plan.revision, plan.items.len()))
        }
    };

    // The process that claimed the run for the owner stores both, twice; the owner reads them.
    let (first, second) = (r#"{"step":1}"#, r#"{"step":2}"#);
    for method in [
        plan_write(TENANT_A, &live, 0, &[]),
        plan_write(TENANT_A, &live, 1, &["a private step"]),
        checkpoint_write(TENANT_A, &item, &live, None, first),
        checkpoint_write(TENANT_A, &item, &live, Some(1), second),
    ] {
        let label = format!("{method:?}");
        let answer = work(&state, method).await;
        assert_eq!(answer.refusal_text(), None, "{label}");
    }
    assert_eq!(plan_of("owner").await, Some((1, 1)));
    assert_eq!(
        restored(&state, &owner, &item, &live).await,
        Ok(Some(second.into()))
    );

    // What nobody but the holder of the lease may do, and what stays as it was after it.
    let refused = |agent: String, tenant: &'static str, lease: Lease| {
        let (state, item) = (&state, &item);
        async move {
            for method in [
                plan_write(tenant, &lease, 2, &["forged"]),
                checkpoint_write(tenant, item, &lease, Some(2), r#"{"step":"forged"}"#),
            ] {
                let label = format!("{agent} {lease:?} {method:?}");
                let answer = read_as(state, &agent, tenant, method).await;
                assert!(answer.refusal_text().is_some(), "{label}");
            }
        }
    };
    // The owner did not claim the run, so its live claim writes nothing in the owner's hand.
    refused(owner.clone(), TENANT_A, live.clone()).await;
    // A claim that is not the live one: another worker, an older lease, another fence.
    for stale in [
        ("another-worker".to_string(), epoch, token),
        (WORKER.to_string(), epoch + 1, token),
        (WORKER.to_string(), epoch, token + 1),
    ] {
        for method in [
            plan_write(TENANT_A, &stale, 2, &["forged"]),
            checkpoint_write(TENANT_A, &item, &stale, Some(2), r#"{"step":"forged"}"#),
        ] {
            let answer = work(&state, method).await;
            assert!(answer.refusal_text().is_some(), "{stale:?}");
        }
        refused(owner.clone(), TENANT_A, stale.clone()).await;
        let read = restored(&state, &owner, &item, &stale).await;
        assert!(
            read.as_ref()
                .is_err_and(|refusal| refusal.contains("CHECKPOINT_FENCE_STALE")),
            "{stale:?} {read:?}"
        );
    }
    // Without a claim the read stays refused at the gate.
    let bare = checkpoint_read(TENANT_A, &item, None);
    assert_denied_without_naming(
        &read_as(&state, &owner, TENANT_A, bare).await,
        TENANT_B,
        "checkpoint without a claim",
    );
    // A colleague and another tenant know the claim, and get nothing with it.
    refused(colleague.to_string(), TENANT_A, live.clone()).await;
    assert_eq!(restored(&state, colleague, &item, &live).await, Ok(None));
    assert_eq!(plan_of(colleague).await, None);
    refused(principal(TENANT_B), TENANT_B, live.clone()).await;
    refused(principal(TENANT_B), TENANT_A, live.clone()).await;
    let foreign = checkpoint_read(TENANT_A, &item, Some(&live));
    assert_denied_without_naming(
        &read_as(&state, &principal(TENANT_B), TENANT_B, foreign).await,
        TENANT_A,
        "checkpoint of another tenant",
    );
    // A plan and a checkpoint above their limits are refused, also for the holder.
    let long = "x".repeat(1024 * 1024 + 1);
    let content = serde_json::json!({ "step": long }).to_string();
    for method in [
        plan_write(TENANT_A, &live, 2, &[long.as_str()]),
        checkpoint_write(TENANT_A, &item, &live, Some(2), &content),
    ] {
        let answer = work(&state, method).await;
        assert!(answer.refusal_text().is_some());
    }
    assert_eq!(plan_of("owner").await, Some((1, 1)));
    assert_eq!(
        restored(&state, &owner, &item, &live).await,
        Ok(Some(second.into()))
    );

    // After the end of the run its claim is no longer live.
    let finished = Method::CommitWorkItemResult {
        tenant: TENANT_A.into(),
        work_item_id: item.clone(),
        worker_id: WORKER.into(),
        lease_epoch: epoch,
        fencing_token: token,
        idempotency_key: "finish-own-run".into(),
        outcome: "succeeded".into(),
        result_ref: Some("answer:own".into()),
        error_ref: None,
        retryable: false,
        now_ms: now_ms(),
        outcome_extension: None,
        run_completion: Some(Box::new(RunCompletionInput {
            schema_version: 1,
            run_id: RUN.into(),
            usage: Some(RunUsage::default()),
            timings: Vec::new(),
        })),
    };
    assert_eq!(work(&state, finished).await.refusal_text(), None);
    refused(owner.clone(), TENANT_A, live.clone()).await;
    let read = restored(&state, &owner, &item, &live).await;
    assert!(
        read.as_ref()
            .is_err_and(|refusal| refusal.contains("CHECKPOINT_FENCE_STALE")),
        "{read:?}"
    );
}

async fn only_own_control_work_items(state: test_support::SharedState) {
    // Each tenant submits its own items on the control graph, one alone and one in a batch,
    // and is admitted.
    for tenant in [TENANT_A, TENANT_B] {
        for (index, submission) in [
            (0, submit as fn(&str, &str, &str) -> Method),
            (1, submit_batch as fn(&str, &str, &str) -> Method),
        ] {
            let method = submission(tenant, tenant, &item_id(tenant, index));
            let response = call_as(&state, tenant, method).await;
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
            (
                "foreign batch",
                submit_batch(tenant, foreign, &format!("smuggled-{tenant}")),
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
