//! MEDULLA-IDENTITY-R763.2 and MEDULLA-IDENTITY-R763.3 over the served dispatch: the engine
//! records who submitted a WorkItem, and a claim can name the submitter it expects.

#![cfg(all(feature = "server", feature = "security", feature = "redb"))]

use crate::common;
use crate::test_support;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::result_contract::coordination::{
    WorkItemCommitOutcome, WorkItemTransition,
};
use medulla_protocol_types_result_contract::support_04::{GraphType, Response, ResultPayload};
use medulla_result_types::epistemic_operations::{
    ClaimWorkItemRequest, ClaimWorkItemRequestSchemaVersion, ClaimWorkItemResult, RequestContext,
    RequestContextAuthenticationMethod, RequestContextSchemaVersion, WorkItemSubmitter,
};
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_auth::access::CONTROL_GRAPH;
use medulla_server_router::dispatch::request_boundary::dispatch_verified_request;
use medulla_work_types_orchestration::native_control::{
    NativeControlSchemaVersion, SubmitWorkItemRequest, SubmitWorkItemsRequest,
};
use medulla_work_types_orchestration::work_item_read::{WorkItemPage, WorkItemView};

const SECRET: &str = "work-item-submitter-secret";
const SCOPES: &[&str] = &["kg:read", "work:read", "work:submit", "work:write"];
const TENANT: &str = "alpha";

/// One caller: its agent id and its tenant.
type Caller = (&'static str, &'static str);
/// A registered person, a person of the directory, a person of another tenant, and the
/// process that works the tenant's items.
const ANN: Caller = ("ann", TENANT);
const BEN: Caller = ("ben", TENANT);
const EVE: Caller = ("eve", "bravo");
const WORKER: Caller = ("worker", TENANT);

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
        ] {
            s.isolation.register_agent(AgentIdentity {
                agent_id: caller.0.to_string(),
                role,
                teams: Vec::new(),
                roles,
            });
        }
    }
    state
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
    }
}

fn list(caller: Caller, submitter: Option<String>, include_submitter: bool) -> Method {
    Method::ListWorkItems {
        tenant: caller.1.to_string(),
        cursor: None,
        limit: 50,
        kind: None,
        metadata_match: None,
        submitter,
        include_submitter,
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
            request.submitter = Some(Box::new(named));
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
