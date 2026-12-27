//! MEDULLA-IDENTITY-R763.2 to MEDULLA-IDENTITY-R763.6 over the served dispatch: the engine
//! records who submitted a WorkItem, a claim can name the submitter it expects, and a person
//! reads and cancels its own items.

#![cfg(all(feature = "server", feature = "security", feature = "redb"))]

use crate::common;
use crate::test_support;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use medulla_identity_core_types::acl::{
    AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector,
};
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::result_contract::coordination::{
    WorkItemCancelOutcome, WorkItemCommitOutcome, WorkItemTransition,
};
use medulla_protocol_types_result_contract::support_04::{GraphType, Response, ResultPayload};
use medulla_result_types::epistemic_operations::{
    ClaimWorkItemRequest, ClaimWorkItemRequestSchemaVersion, ClaimWorkItemResult, RequestContext,
    RequestContextAuthenticationMethod, RequestContextSchemaVersion, WorkItemActor,
    WorkItemSubmitter,
};
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_auth::access::CONTROL_GRAPH;
use medulla_server_router::dispatch::request_boundary::dispatch_verified_request;
use medulla_work_types_orchestration::native_control::{
    NativeControlSchemaVersion, SubmitWorkItemRequest, SubmitWorkItemsRequest,
};
use medulla_work_types_orchestration::work_item_read::{WorkItemPage, WorkItemView};

const SECRET: &str = "work-item-submitter-secret";
const SCOPES: &[&str] = &[
    "kg:read",
    "work:claim",
    "work:read",
    "work:submit",
    "work:write",
];
const TENANT: &str = "alpha";

/// One caller: its agent id and its tenant.
type Caller = (&'static str, &'static str);
/// A registered person, a person of the directory, a person of another tenant, and the
/// process that works the tenant's items.
const ANN: Caller = ("ann", TENANT);
const BEN: Caller = ("ben", TENANT);
const EVE: Caller = ("eve", "bravo");
const WORKER: Caller = ("worker", TENANT);
/// A person whose own role holds Admin on the control graph.
const ADA: Caller = ("ada", TENANT);

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    u64::try_from(now.as_millis()).unwrap()
}

/// The principal the verified context of `caller` carries.
fn principal(caller: Caller) -> String {
    format!("principal:{}", caller.0)
}

fn stamp_of(caller: Caller) -> WorkItemSubmitter {
    WorkItemSubmitter {
        principal: principal(caller),
        tenant: caller.1.to_string(),
    }
}

async fn served() -> test_support::SharedState {
    let state = test_support::durable_state(SECRET, common::current_isolation());
    {
        let s = &mut *state.write().await;
        s.registry
            .create_graph(CONTROL_GRAPH, GraphType::Commons, None)
            .expect("create the control graph");
        for (caller, role, roles) in [
            (ANN, AgentRole::Agent, vec!["tenant:alpha".to_string()]),
            (BEN, AgentRole::Agent, vec!["idm:tenant:alpha".to_string()]),
            (EVE, AgentRole::Agent, vec!["tenant:bravo".to_string()]),
            (WORKER, AgentRole::System, Vec::new()),
            (
                ADA,
                AgentRole::Agent,
                vec!["tenant:alpha".to_string(), "idm:administrator".to_string()],
            ),
        ] {
            s.isolation.register_agent(AgentIdentity {
                agent_id: caller.0.to_string(),
                role,
                teams: Vec::new(),
                roles,
            });
        }
        s.isolation
            .add_grant(on_control("idm:administrator", RbacAction::Admin));
    }
    state
}

fn on_control(role: &str, action: RbacAction) -> Grant {
    Grant {
        role: role.to_string(),
        resource: ResourceSelector::Graph(CONTROL_GRAPH.to_string()),
        action,
        effect: GrantEffect::Allow,
    }
}

async fn call(state: &test_support::SharedState, caller: Caller, method: Method) -> Response {
    call_keyed(state, caller, &format!("call-{}", next_id()), method).await
}

async fn call_keyed(
    state: &test_support::SharedState,
    caller: Caller,
    key: &str,
    method: Method,
) -> Response {
    let request = Request {
        id: next_id(),
        graph: CONTROL_GRAPH.to_string(),
        auth_token: String::new(),
        agent_id: Some(caller.0.to_string()),
        method,
        trace_id: None,
    };
    let verified = VerifiedRequestContext::verified_for_test_with_scopes_and_idempotency_key(
        caller.0, caller.1, SCOPES, key,
    );
    Box::pin(dispatch_verified_request(state, request, verified)).await
}

fn submission(caller: Caller, id: &str) -> SubmitWorkItemRequest {
    SubmitWorkItemRequest {
        conversation_id: None,
        conversation: None,
        run_id: None,
        child_input: None,
        workflow: None,
        submitter: None,
        schema_version: NativeControlSchemaVersion::V1,
        context: RequestContext {
            schema_version: RequestContextSchemaVersion::V2,
            request_id: format!("request-{id}"),
            subject_id: caller.0.to_string(),
            tenant_id: caller.1.to_string(),
            agent_id: caller.0.to_string(),
            scopes: SCOPES.iter().map(|scope| scope.to_string()).collect(),
            audience: "medulla".to_string(),
            authentication_method: RequestContextAuthenticationMethod::WorkloadIdentity,
            policy_version: "policy-test".to_string(),
            graph: CONTROL_GRAPH.to_string(),
            placement_epoch: Some(0),
            trace_id: format!("trace-{id}"),
            issued_at_ms: 1_000,
            expires_at_ms: 61_000,
        },
        work_item_id: Some(id.to_string()),
        idempotency_key: format!("submit-{id}"),
        command_digest: "a".repeat(64),
        kind: "authenticated-replay-test".to_string(),
        priority: 0,
        depends_on: Vec::new(),
        input_ref: format!("input:{id}"),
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

fn single(request: SubmitWorkItemRequest) -> Method {
    Method::SubmitWorkItem {
        request: Box::new(request),
    }
}

fn batch(requests: Vec<SubmitWorkItemRequest>) -> Method {
    Method::SubmitWorkItems {
        request: SubmitWorkItemsRequest {
            schema_version: NativeControlSchemaVersion::V1,
            context: requests[0].context.clone(),
            idempotency_key: format!("batch-{}", next_id()),
            requests,
            enrichment_budget: None,
        },
    }
}

fn claim(id: Option<&str>, expected: Option<String>, lease_ms: u64) -> Method {
    Method::ClaimWorkItem {
        request: ClaimWorkItemRequest {
            schema_version: ClaimWorkItemRequestSchemaVersion::V1,
            tenant_ref: TENANT.to_string(),
            work_item_id: id.map(str::to_string),
            queue_ref: None,
            resource_class: None,
            fairness_group: None,
            worker_ref: format!("worker-{}", next_id()),
            now_ms: now_ms(),
            lease_ms,
            expected_submitter: expected,
            max_tenant_in_flight: 64,
        },
    }
}

fn raw_bytes<'a>(response: &'a Response, label: &str) -> &'a [u8] {
    assert_eq!(response.refusal_text(), None, "{label}: {response:?}");
    match response.result.as_ref() {
        Some(ResultPayload::Raw(bytes)) => bytes,
        _ => panic!("{label} did not return a typed byte result: {response:?}"),
    }
}

fn raw<T: serde::de::DeserializeOwned>(response: &Response, label: &str) -> T {
    medulla_types::msgpack::decode_bounded(
        raw_bytes(response, label),
        medulla_types::msgpack::MsgpackLimits::new(1024 * 1024, 100_000, 32),
    )
    .unwrap_or_else(|error| panic!("decode {label}: {error:?}"))
}

fn refusal(response: &Response, label: &str) -> String {
    response
        .refusal_text()
        .unwrap_or_else(|| panic!("{label} was admitted: {response:?}"))
        .to_string()
}

fn get(caller: Caller, id: &str, include_submitter: bool) -> Method {
    Method::GetWorkItem {
        tenant: caller.1.to_string(),
        work_item_id: id.to_string(),
        include_submitter,
        include_lease_expiry: false,
    }
}

fn list(caller: Caller, submitter: Option<String>, include_submitter: bool) -> Method {
    Method::ListWorkItems {
        states: Vec::new(),
        lease_ended_before_ms: None,
        conversation_id: None,
        tenant: caller.1.to_string(),
        cursor: None,
        limit: 50,
        kind: None,
        metadata_match: None,
        submitter,
        include_submitter,
        include_lease_expiry: false,
    }
}

async fn seen(state: &test_support::SharedState, caller: Caller, id: &str) -> Option<WorkItemView> {
    raw(&call(state, caller, get(caller, id, true)).await, "get")
}

// spec: MEDULLA-IDENTITY-R763.2
#[tokio::test]
async fn every_submit_records_the_verified_submitter_and_none_it_names() {
    let state = served().await;
    for caller in [ANN, BEN, EVE] {
        let id = |form: &str| format!("{form}-{}", caller.0);
        // A copied value in the metadata stays metadata.
        let forged = serde_json::json!({"principal": "principal:somebody", "tenant": TENANT});
        let mut copied = submission(caller, &id("single"));
        for key in ["submitter", "work_item_submitter"] {
            copied.metadata.insert(key.to_string(), forged.clone());
        }
        let made = call(&state, caller, single(copied)).await;
        assert_eq!(made.refusal_text(), None);
        let children = vec![
            submission(caller, &id("first")),
            submission(caller, &id("second")),
        ];
        let made = call(&state, caller, batch(children)).await;
        assert_eq!(made.refusal_text(), None);
        for form in ["single", "first", "second"] {
            let view = seen(&state, caller, &id(form)).await.expect("own item");
            assert_eq!(view.submitter, Some(stamp_of(caller)), "{form}");
        }

        // A submit that names a submitter is refused, its own name included.
        for (index, named) in [stamp_of(ANN), stamp_of(caller)].into_iter().enumerate() {
            let late = id(&format!("late-{index}"));
            let mut request = submission(caller, &late);
            request.submitter = Some(Box::new(WorkItemActor {
                principal: named.principal,
                tenant: named.tenant,
                any_item: true,
            }));
            let plain = submission(caller, &format!("{late}-plain"));
            for method in [single(request.clone()), batch(vec![plain, request])] {
                let refused = refusal(&call(&state, caller, method).await, "named submitter");
                assert!(refused.contains("INVALID_ARGUMENT"), "{refused}");
            }
            for absent in [late.clone(), format!("{late}-plain")] {
                assert_eq!(seen(&state, caller, &absent).await, None);
            }
        }
    }
}

// spec: MEDULLA-IDENTITY-R763.2
#[tokio::test]
async fn a_read_carries_the_submitter_only_on_request() {
    let state = served().await;
    for caller in [ANN, BEN] {
        let made = call(&state, caller, single(submission(caller, caller.0))).await;
        assert_eq!(made.refusal_text(), None);
    }
    let named = b"submitter";
    let holds = |bytes: &[u8]| bytes.windows(named.len()).any(|part| part == named);
    for (method, asked) in [
        (get(ANN, "ann", false), false),
        (get(ANN, "ann", true), true),
        (list(ANN, None, false), false),
        (list(ANN, None, true), true),
    ] {
        let response = call(&state, ANN, method).await;
        assert_eq!(holds(raw_bytes(&response, "read")), asked);
    }
    let page: WorkItemPage = raw(
        &call(&state, WORKER, list(WORKER, Some(principal(BEN)), true)).await,
        "list by submitter",
    );
    let found: Vec<_> = page.items.iter().map(|item| &item.work_item_id).collect();
    assert_eq!(found, ["ben"]);
}

// spec: MEDULLA-IDENTITY-R763.2
#[tokio::test]
async fn a_repeated_submit_keeps_its_first_submitter() {
    let state = served().await;
    let first = submission(ANN, "shared");
    let made = call_keyed(&state, ANN, "one-key", single(first.clone())).await;
    assert_eq!(made.refusal_text(), None);
    let again = call_keyed(&state, ANN, "one-key", single(first)).await;
    assert_eq!(again.refusal_text(), None);

    for key in ["one-key", "another-key"] {
        let taken = call_keyed(&state, BEN, key, single(submission(BEN, "shared"))).await;
        let refused = refusal(&taken, "somebody else's item");
        assert!(refused.contains("IDEMPOTENCY_CONFLICT"), "{refused}");
        assert!(taken.result.is_none(), "the refusal returns the item");
    }
    let view = seen(&state, WORKER, "shared").await.expect("the item");
    assert_eq!(view.submitter, Some(stamp_of(ANN)));
}

// spec: MEDULLA-IDENTITY-R763.3
#[tokio::test]
async fn a_claim_takes_only_the_item_of_the_submitter_it_names() {
    let state = served().await;
    let mut copied = submission(BEN, "copied");
    copied.metadata.insert(
        "submitter".to_string(),
        serde_json::Value::String(principal(ANN)),
    );
    for (caller, method) in [
        (ANN, single(submission(ANN, "own"))),
        (BEN, single(copied)),
        (EVE, single(submission(EVE, "elsewhere"))),
    ] {
        assert_eq!(call(&state, caller, method).await.refusal_text(), None);
    }

    // Another person's item, one that copied the name, another tenant's and an absent one.
    let mut refusals = Vec::new();
    for (id, expected) in [
        ("own", principal(BEN)),
        ("copied", principal(ANN)),
        ("elsewhere", principal(EVE)),
        ("absent", principal(ANN)),
    ] {
        let before = seen(&state, WORKER, id).await;
        let answer = call(&state, WORKER, claim(Some(id), Some(expected), 60_000)).await;
        refusals.push(refusal(&answer, id));
        assert_eq!(seen(&state, WORKER, id).await, before, "{id}");
    }
    assert!(refusals[0].contains("WORK_ITEM_SUBMITTER_MISMATCH"));
    assert!(
        refusals.iter().all(|text| *text == refusals[0]),
        "{refusals:?}"
    );

    let answer = call(&state, WORKER, claim(None, Some(principal(ANN)), 60_000)).await;
    assert!(refusal(&answer, "no item named").contains("INVALID_ARGUMENT"));

    let answer = call(
        &state,
        WORKER,
        claim(Some("own"), Some(principal(ANN)), 60_000),
    )
    .await;
    let held: ClaimWorkItemResult = raw(&answer, "claim");
    assert!(held.claimed);
    assert_eq!(held.submitter, Some(stamp_of(ANN)));

    // Held by another worker is an answer of its own, not a mismatch.
    let answer = call(
        &state,
        WORKER,
        claim(Some("own"), Some(principal(ANN)), 60_000),
    )
    .await;
    let second: ClaimWorkItemResult = raw(&answer, "second claim");
    assert!(!second.claimed);

    // A claim that names nobody is the claim of a released client.
    let answer = call(&state, WORKER, claim(Some("copied"), None, 60_000)).await;
    let plain: ClaimWorkItemResult = raw(&answer, "plain claim");
    assert!(plain.claimed);
    assert_eq!(plain.submitter, None);
}

// spec: MEDULLA-IDENTITY-R763.3
#[tokio::test]
async fn a_worker_that_lost_its_lease_commits_nothing_to_the_item() {
    let state = served().await;
    let made = call(&state, ANN, single(submission(ANN, "own"))).await;
    assert_eq!(made.refusal_text(), None);
    let take = |lease_ms| claim(Some("own"), Some(principal(ANN)), lease_ms);
    let old: ClaimWorkItemResult = raw(&call(&state, WORKER, take(1)).await, "first");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let new: ClaimWorkItemResult = raw(&call(&state, WORKER, take(60_000)).await, "second");
    assert!(old.claimed && new.claimed);
    assert_eq!(new.submitter, Some(stamp_of(ANN)));

    for (hold, expected) in [
        (&old, WorkItemCommitOutcome::Fenced),
        (&new, WorkItemCommitOutcome::Succeeded),
    ] {
        let commit = Method::CommitWorkItemResult {
            tenant: TENANT.to_string(),
            work_item_id: "own".to_string(),
            worker_id: hold.lease_holder_ref.clone().unwrap(),
            lease_epoch: hold.lease_epoch.unwrap(),
            fencing_token: hold.fencing_token.unwrap(),
            idempotency_key: format!("commit-{}", next_id()),
            outcome: "succeeded".to_string(),
            result_ref: None,
            outcome_extension: None,
            run_completion: None,
            error_ref: None,
            retryable: false,
            now_ms: now_ms(),
        };
        let response = call(&state, WORKER, commit).await;
        assert_eq!(response.refusal_text(), None);
        let Some(ResultPayload::Json(value)) = response.result else {
            panic!("commit did not return a JSON result");
        };
        let transition: WorkItemTransition<WorkItemCommitOutcome> =
            serde_json::from_value(value).expect("decode the commit");
        assert_eq!(transition.outcome, expected);
    }
    let view = seen(&state, ANN, "own").await.expect("the item");
    assert_eq!(view.submitter, Some(stamp_of(ANN)));
}

/// Every read that names one item, as `(label, method)`.
fn reads_of(caller: Caller, id: &str) -> Vec<(&'static str, Method)> {
    let tenant = caller.1.to_string();
    let work_item_id = id.to_string();
    let key = medulla_work_types_orchestration::work_item_read::EffectRecordKey {
        tenant: tenant.clone(),
        session_ref: None,
        work_item_id: work_item_id.clone(),
        attempt: 1,
    };
    vec![
        ("get", get(caller, id, true)),
        (
            "transitions",
            Method::ListWorkItemTransitions {
                tenant: tenant.clone(),
                work_item_id: work_item_id.clone(),
                cursor: None,
                limit: 10,
            },
        ),
        (
            "outcome",
            Method::GetWorkItemOutcome {
                tenant,
                work_item_id,
            },
        ),
        (
            "receipt",
            Method::GetEffectReceipt {
                request: key.clone(),
            },
        ),
        ("request", Method::GetAdmittedRequest { request: key }),
    ]
}

fn cancel(caller: Caller, id: &str) -> Method {
    Method::CancelWorkItem {
        tenant: caller.1.to_string(),
        work_item_id: id.to_string(),
        reason_ref: None,
        idempotency_key: format!("cancel-{}", next_id()),
        canceller: None,
        now_ms: now_ms(),
    }
}

async fn cancelled(state: &test_support::SharedState, caller: Caller, id: &str) -> String {
    let response = call(state, caller, cancel(caller, id)).await;
    assert_eq!(response.refusal_text(), None);
    let Some(ResultPayload::Json(value)) = response.result else {
        panic!("cancel did not return a JSON result");
    };
    let transition: WorkItemTransition<WorkItemCancelOutcome> =
        serde_json::from_value(value).expect("decode the cancel");
    format!("{:?}", transition.outcome)
}

async fn ids(state: &test_support::SharedState, caller: Caller, method: Method) -> Vec<String> {
    let page: WorkItemPage = raw(&call(state, caller, method).await, "list");
    page.items
        .into_iter()
        .map(|item| item.work_item_id)
        .collect()
}

const TASK: &str = "the-task-of-ann";

async fn with_a_task_of_ann(id: &str) -> test_support::SharedState {
    let state = served().await;
    let mut request = submission(ANN, id);
    request.input_ref = format!("input:{TASK}");
    request
        .metadata
        .insert("task".to_string(), serde_json::json!(TASK));
    let made = call(&state, ANN, single(request)).await;
    assert_eq!(made.refusal_text(), None);
    state
}

// spec: MEDULLA-IDENTITY-R763.4
#[tokio::test]
async fn a_person_reads_the_item_of_another_without_its_content() {
    let state = with_a_task_of_ann("anns").await;
    for caller in [ANN, WORKER, ADA] {
        let view = seen(&state, caller, "anns").await.expect("the item");
        assert_eq!(view.input_ref, format!("input:{TASK}"), "{caller:?}");
        assert_eq!(view.metadata["task"], TASK);
        assert_eq!(view.submitter, Some(stamp_of(ANN)));
    }

    let whole = seen(&state, ANN, "anns").await.expect("own item");
    let outline = seen(&state, BEN, "anns").await.expect("an outline");
    assert_eq!(
        outline,
        WorkItemView {
            input_ref: String::new(),
            metadata: Default::default(),
            submitter: None,
            ..whole
        }
    );
    assert_eq!(seen(&state, EVE, "anns").await, None);

    // A filter on what a reader does not see does not tell that it is there.
    for (caller, found) in [(ANN, 1), (BEN, 0), (EVE, 0), (WORKER, 1), (ADA, 1)] {
        let mut by_task = list(caller, None, false);
        if let Method::ListWorkItems { metadata_match, .. } = &mut by_task {
            *metadata_match = serde_json::json!({"task": TASK}).as_object().cloned();
        }
        for method in [by_task, list(caller, Some(principal(ANN)), false)] {
            assert_eq!(ids(&state, caller, method).await.len(), found, "{caller:?}");
        }
    }
    assert_eq!(ids(&state, BEN, list(BEN, None, false)).await, ["anns"]);
}

// spec: MEDULLA-IDENTITY-R763.4
#[tokio::test]
async fn a_read_right_of_the_tenant_role_opens_no_item_of_another() {
    let state = with_a_task_of_ann("anns").await;
    {
        let s = &mut *state.write().await;
        for role in ["tenant:alpha", "idm:tenant:alpha"] {
            s.isolation.add_grant(on_control(role, RbacAction::Read));
        }
    }
    let answer = |caller: Caller, id: &'static str| {
        let state = state.clone();
        async move {
            let mut answers = Vec::new();
            for (label, method) in reads_of(caller, id) {
                let response = call(&state, caller, method).await;
                answers.push((label, raw_bytes(&response, label).to_vec()));
            }
            answers
        }
    };
    let holds = |bytes: &[u8]| {
        bytes
            .windows(TASK.len())
            .any(|part| part == TASK.as_bytes())
    };
    let foreign = answer(BEN, "anns").await;
    let absent = answer(BEN, "no-such-item").await;
    // The outline of an item is visible; everything that hangs on it reads as absent.
    assert_eq!(foreign[1..], absent[1..]);
    assert!(foreign.iter().all(|(_, bytes)| !holds(bytes)));
    let own = answer(ANN, "anns").await;
    assert!(holds(&own[0].1));
    assert_ne!(own[1], absent[1], "the submitter reads its transitions");
}

// spec: MEDULLA-IDENTITY-R763.4
#[tokio::test]
async fn an_administrator_with_read_sees_all_that_hangs_on_an_item() {
    let state = with_a_task_of_ann("anns").await;
    state
        .write()
        .await
        .isolation
        .add_grant(on_control("idm:administrator", RbacAction::Read));
    let hold: ClaimWorkItemResult = raw(
        &call(&state, WORKER, claim(Some("anns"), None, 60_000)).await,
        "claim",
    );
    let commit = Method::CommitWorkItemResult {
        tenant: TENANT.to_string(),
        work_item_id: "anns".to_string(),
        worker_id: hold.lease_holder_ref.clone().unwrap(),
        lease_epoch: hold.lease_epoch.unwrap(),
        fencing_token: hold.fencing_token.unwrap(),
        idempotency_key: "commit-anns".to_string(),
        outcome: "succeeded".to_string(),
        result_ref: None,
        outcome_extension: None,
        run_completion: None,
        error_ref: None,
        retryable: false,
        now_ms: now_ms(),
    };
    assert_eq!(call(&state, WORKER, commit).await.refusal_text(), None);

    for (position, (label, _)) in reads_of(ANN, "anns").into_iter().enumerate() {
        let mut answers = Vec::new();
        for (caller, id) in [
            (ADA, "anns"),
            (WORKER, "anns"),
            (BEN, "anns"),
            (BEN, "none"),
        ] {
            let method = reads_of(caller, id).remove(position).1;
            let response = call(&state, caller, method).await;
            if caller == BEN && label != "get" {
                // Only the five calls of a tenant session pass without a right on the graph, so
                // the other reads refuse him before any item is looked up.
                let refused = refusal(&response, label);
                assert!(refused.starts_with("ACCESS_DENIED"), "{label}: {refused}");
                answers.push(refused.into_bytes());
                continue;
            }
            answers.push(raw_bytes(&response, label).to_vec());
        }
        assert_eq!(
            answers[0], answers[1],
            "{label}: the administrator reads it all"
        );
        if ["transitions", "outcome"].contains(&label) {
            assert_ne!(
                answers[0], answers[3],
                "{label}: there is something to read"
            );
        }
        if label != "get" {
            assert_eq!(answers[2], answers[3], "{label}: absent for anybody else");
        }
    }
}

// spec: MEDULLA-IDENTITY-R763.5
#[tokio::test]
async fn only_the_submitter_or_an_administrator_cancels() {
    let state = with_a_task_of_ann("anns").await;
    let made = call(&state, ANN, single(submission(ANN, "second"))).await;
    assert_eq!(made.refusal_text(), None);
    let before = seen(&state, WORKER, "anns").await;
    let unknown = cancelled(&state, BEN, "no-such-item").await;
    for caller in [BEN, EVE] {
        assert_eq!(cancelled(&state, caller, "anns").await, unknown);
    }
    let mut forged = cancel(BEN, "anns");
    if let Method::CancelWorkItem { canceller, .. } = &mut forged {
        *canceller = Some(Box::new(WorkItemActor {
            principal: principal(ANN),
            tenant: TENANT.to_string(),
            any_item: true,
        }));
    }
    let refused = refusal(&call(&state, BEN, forged).await, "named canceller");
    assert!(refused.contains("INVALID_ARGUMENT"), "{refused}");
    assert_eq!(seen(&state, WORKER, "anns").await, before);

    // The key of somebody's cancel gives its answer to nobody else.
    let own = cancel(ANN, "anns");
    let first = call_keyed(&state, ANN, "cancel-key", own.clone()).await;
    assert_eq!(first.refusal_text(), None);
    let again = call_keyed(&state, ANN, "cancel-key", own.clone()).await;
    assert_eq!(again.refusal_text(), None);
    let taken = call_keyed(&state, BEN, "cancel-key", own).await;
    assert!(refusal(&taken, "a taken key").contains("IDEMPOTENCY_CONFLICT"));
    assert!(taken.result.is_none());

    assert_ne!(cancelled(&state, ADA, "second").await, unknown);
    for id in ["anns", "second"] {
        let view = seen(&state, ANN, id).await.expect("own item");
        assert_eq!(serde_json::to_value(view.status).unwrap(), "cancelled");
    }
}

// spec: MEDULLA-IDENTITY-R763.5
#[tokio::test]
async fn nobody_waits_for_an_item_of_another() {
    let state = with_a_task_of_ann("anns").await;
    let after = |caller: Caller, on: &str| {
        let mut request = submission(caller, &format!("{}-after-{on}", caller.0));
        request.depends_on = vec![on.to_string()];
        request
    };
    let mut refusals = Vec::new();
    for on in ["anns", "no-such-item"] {
        for method in [single(after(BEN, on)), batch(vec![after(BEN, on)])] {
            let refused = refusal(&call(&state, BEN, method).await, on);
            refusals.push(refused.replace(on, "ITEM"));
        }
        assert_eq!(seen(&state, BEN, &format!("ben-after-{on}")).await, None);
    }
    assert_eq!(refusals[..2], refusals[2..]);
    for refused in &refusals {
        assert!(refused.contains("INVALID_ARGUMENT"), "{refused}");
    }
    for caller in [ANN, ADA] {
        let made = call(&state, caller, single(after(caller, "anns"))).await;
        assert_eq!(made.refusal_text(), None, "{caller:?}");
    }
}

// spec: MEDULLA-IDENTITY-R763.6
#[tokio::test]
async fn the_end_of_a_lease_is_told_to_a_reader_of_all_items_on_request() {
    let state = with_a_task_of_ann("anns").await;
    let expiry = |caller: Caller, include_lease_expiry: bool| {
        let state = state.clone();
        async move {
            let method = Method::GetWorkItem {
                tenant: caller.1.to_string(),
                work_item_id: "anns".to_string(),
                include_submitter: false,
                include_lease_expiry,
            };
            let view: Option<WorkItemView> = raw(&call(&state, caller, method).await, "get");
            view.expect("the item").lease_expires_at_ms
        }
    };
    assert_eq!(expiry(WORKER, true).await, None, "nobody holds the item");
    let held: ClaimWorkItemResult = raw(
        &call(&state, WORKER, claim(Some("anns"), None, 1)).await,
        "claim",
    );
    assert!(held.claimed);
    tokio::time::sleep(Duration::from_millis(50)).await;
    // A lease that ran out is still told, so its item is found.
    let ended = expiry(WORKER, true).await.expect("a held item");
    assert!(ended < now_ms());
    assert_eq!(expiry(ADA, true).await, Some(ended));
    for (caller, asked) in [(WORKER, false), (ANN, true), (BEN, true)] {
        assert_eq!(expiry(caller, asked).await, None, "{caller:?}");
    }
}
