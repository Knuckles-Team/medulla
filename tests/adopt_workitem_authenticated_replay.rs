//! Served WorkItem replay proof over the authenticated dispatch and Redb path.
//!
//! The lower-level Redb fixtures prove the kernel's nonce/idempotency rules,
//! while this target proves the caller contract that reaches that kernel: a
//! fresh authenticated nonce with the same stable envelope key replays one
//! submit or lease transition, exact nonce reuse is rejected, and a changed
//! payload under the same key is a conflict.

#![cfg(all(feature = "server", feature = "security", feature = "redb"))]

use crate::common;
use crate::test_support;

use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::{SystemTime, UNIX_EPOCH};

use medulla_core::registry::GraphRegistry;
use medulla_identity_core_types::acl::RequestContextClaims;
use medulla_persistence::redb_backend::RedbBackend;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_result_types::epistemic_operations::{
    ClaimWorkItemRequest, ClaimWorkItemRequestSchemaVersion, ClaimWorkItemResult, RequestContext,
    RequestContextAuthenticationMethod, RequestContextSchemaVersion,
};
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_auth::auth::compute_verified_envelope_token;
use medulla_server_auth::auth::VerifiedEnvelopeParams;
use medulla_work_types_orchestration::{
    native_control::NativeControlSchemaVersion, native_control::SubmitWorkItemRequest,
    native_control::SubmitWorkItemResult,
};

const SECRET: &str = "adopt-workitem-authenticated-replay-secret";
const GRAPH: &str = "adoptworkitemauthreplay";
const TENANT: &str = "integration-test-tenant";
const WORK_ITEM: &str = "work-item-auth-replay";
const WORKER: &str = "worker-auth-replay";
const AUDIENCE: &str = "medulla-integration-tests";
const POLICY_VERSION: &str = "integration-test-policy-v1";

fn state_with(backend: Arc<dyn PersistenceBackend>, dir: String) -> test_support::SharedState {
    let mut registry = GraphRegistry::new();
    registry
        .create_graph(
            GRAPH,
            medulla_protocol_types_result_contract::support_04::GraphType::Commons,
            None,
        )
        .expect("create graph");
    test_support::state_with_registry(
        SECRET,
        common::current_isolation(),
        registry,
        Some(dir),
        Some(backend),
    )
}

fn request_context(request_id: &str, trace_id: &str) -> RequestContext {
    RequestContext {
        schema_version: RequestContextSchemaVersion::V2,
        request_id: request_id.to_string(),
        subject_id: common::TEST_AGENT.to_string(),
        tenant_id: TENANT.to_string(),
        agent_id: common::TEST_AGENT.to_string(),
        scopes: vec!["*".to_string()],
        audience: AUDIENCE.to_string(),
        authentication_method: RequestContextAuthenticationMethod::WorkloadIdentity,
        policy_version: POLICY_VERSION.to_string(),
        graph: GRAPH.to_string(),
        placement_epoch: Some(0),
        trace_id: trace_id.to_string(),
        issued_at_ms: 1_000,
        expires_at_ms: 61_000,
    }
}

fn submit_method() -> Method {
    Method::SubmitWorkItem {
        request: Box::new(SubmitWorkItemRequest {
            conversation: None,
            run_id: None,
            child_input: None,
            workflow: None,
            submitter: None,
            schema_version: NativeControlSchemaVersion::V1,
            context: request_context("client-submit-request", "client-submit-trace"),
            work_item_id: Some(WORK_ITEM.to_string()),
            idempotency_key: "work-item-inner-key".to_string(),
            command_digest: "a".repeat(64),
            kind: "authenticated-replay-test".to_string(),
            priority: 0,
            depends_on: Vec::new(),
            input_ref: "input:authenticated-replay".to_string(),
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

fn claim_method(worker: &str) -> Method {
    Method::ClaimWorkItem {
        request: ClaimWorkItemRequest {
            schema_version: ClaimWorkItemRequestSchemaVersion::V1,
            tenant_ref: TENANT.to_string(),
            work_item_id: Some(WORK_ITEM.to_string()),
            queue_ref: None,
            resource_class: None,
            fairness_group: None,
            worker_ref: worker.to_string(),
            now_ms: 1_000,
            lease_ms: 5_000,
            expected_submitter: None,
            max_tenant_in_flight: 64,
        },
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after the epoch")
        .as_secs()
}

fn signed_request(id: u64, method: Method, idempotency_key: &str) -> Request {
    signed_request_as(id, method, idempotency_key, common::TEST_AGENT)
}

fn signed_request_as(id: u64, method: Method, idempotency_key: &str, principal: &str) -> Request {
    signed_request_with_agent(id, method, idempotency_key, principal, principal)
}

fn signed_request_with_agent(
    id: u64,
    method: Method,
    idempotency_key: &str,
    principal: &str,
    agent: &str,
) -> Request {
    common::configure_authority();
    static NONCE_SEQUENCE: AtomicU64 = AtomicU64::new(1);
    let context = RequestContextClaims {
        principal: principal.to_string(),
        tenant: TENANT.to_string(),
        audience: AUDIENCE.to_string(),
        agent_id: agent.to_string(),
        roles: Vec::new(),
        scopes: vec!["*".to_string()],
        policy_version: POLICY_VERSION.to_string(),
        delegation: if principal == agent {
            Vec::new()
        } else {
            vec![principal.into(), agent.into()]
        },
        node: None,
        priority: None,
        delegation_id: None,
    };
    let mut request = Request {
        id,
        graph: GRAPH.to_string(),
        auth_token: String::new(),
        agent_id: Some(agent.to_string()),
        method,
        trace_id: None,
    };
    let nonce = format!(
        "client-wire-{}-{}",
        std::process::id(),
        NONCE_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    );
    request.auth_token = compute_verified_envelope_token(
        SECRET,
        &request,
        &VerifiedEnvelopeParams {
            context: &context,
            timestamp: now_secs(),
            nonce: &nonce,
            idempotency_key,
        },
    );
    request
}

fn decode_raw<T: serde::de::DeserializeOwned>(response: &Response, label: &str) -> T {
    assert_eq!(
        response.error, None,
        "{label} returned an error: {response:?}"
    );
    let bytes = match response.result.as_ref() {
        Some(ResultPayload::Raw(bytes)) => bytes,
        other => panic!("{label} did not return a typed byte result: {other:?}"),
    };
    medulla_types::msgpack::decode_bounded(
        bytes,
        medulla_types::msgpack::MsgpackLimits::new(64 * 1024, 10_000, 32),
    )
    .unwrap_or_else(|error| panic!("decode {label} result: {error:?}"))
}

/// Decode a `Json<T>` result (the `IssueControlLease` and `TransitionControlLease`
/// contracts in `result_contract::coordination`).
fn decode_json<T: serde::de::DeserializeOwned>(response: &Response, label: &str) -> T {
    assert_eq!(
        response.error, None,
        "{label} returned an error: {response:?}"
    );
    match response.result.as_ref() {
        Some(ResultPayload::Json(value)) => serde_json::from_value(value.clone())
            .unwrap_or_else(|error| panic!("decode {label} result: {error:?}")),
        other => panic!("{label} did not return a typed JSON result: {other:?}"),
    }
}

async fn reopen(dir: &str) -> RedbBackend {
    for remaining in (0..=100).rev() {
        match RedbBackend::open(dir.to_string(), 8192) {
            Ok(backend) => return backend,
            Err(error) if remaining > 0 => {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                let _ = error;
            }
            Err(error) => panic!("reopen durable tier: {error:?}"),
        }
    }
    unreachable!("bounded reopen loop must return or panic")
}

fn temp_dir(label: &str) -> String {
    std::env::temp_dir()
        .join(format!(
            "{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock is after the epoch")
                .as_nanos()
        ))
        .to_string_lossy()
        .into_owned()
}

async fn assert_durable_row(
    backend: &RedbBackend,
    expected_status: &str,
    expected_worker: Option<&str>,
) {
    let blob = backend
        .read_node(GRAPH, WORK_ITEM)
        .await
        .expect("read durable WorkItem")
        .expect("WorkItem row must exist");
    let props: serde_json::Map<String, serde_json::Value> =
        rmp_serde::from_slice(&blob).expect("decode durable WorkItem row");
    assert_eq!(
        props.get("status").and_then(|value| value.as_str()),
        Some(expected_status)
    );
    assert_eq!(
        props
            .get("command_sequence")
            .and_then(|value| value.as_u64()),
        Some(1)
    );
    // MEDULLA-IDENTITY-R763.2: the submitter survives the restart and every transition.
    assert_eq!(
        props.get("work_item_submitter"),
        Some(&serde_json::json!({"principal": common::TEST_AGENT, "tenant": TENANT}))
    );
    match expected_worker {
        Some(worker) => assert_eq!(
            props.get("lease_owner").and_then(|value| value.as_str()),
            Some(worker)
        ),
        None => assert!(props.get("lease_owner").is_none() || props["lease_owner"].is_null()),
    }
}

#[tokio::test]
async fn authenticated_submit_dispatch_replays_once_in_redb() {
    let dir = temp_dir("medulla-workitem-auth-submit");
    let concrete = Arc::new(RedbBackend::open(dir.clone(), 8192).expect("open redb backend"));
    let backend: Arc<dyn PersistenceBackend> = concrete.clone();
    let state = state_with(backend, dir.clone());
    let first_request = signed_request(1, submit_method(), "work-submit-envelope-key");

    let first = test_support::dispatch(&state, first_request.clone()).await;
    let first_result: SubmitWorkItemResult = decode_raw(&first, "SubmitWorkItem(first)");
    assert!(first_result.created);
    assert!(!first_result.replayed);

    let exact = test_support::dispatch(&state, first_request).await;
    assert!(
        exact
            .error
            .as_deref()
            .is_some_and(|error| error == "REPLAY_NONCE_CONSUMED"),
        "exact authenticated retry must consume its nonce: {exact:?}"
    );

    let fresh = test_support::dispatch(
        &state,
        signed_request(2, submit_method(), "work-submit-envelope-key"),
    )
    .await;
    let replay: SubmitWorkItemResult = decode_raw(&fresh, "SubmitWorkItem(replay)");
    assert!(!replay.created);
    assert!(replay.replayed);
    assert_eq!(replay.work_item_id, WORK_ITEM);

    let mut changed = submit_method();
    if let Method::SubmitWorkItem { request } = &mut changed {
        request.command_digest = "e".repeat(64);
    }
    let conflict = test_support::dispatch(
        &state,
        signed_request(3, changed, "work-submit-envelope-key"),
    )
    .await;
    assert!(
        conflict.error.as_deref() == Some("IDEMPOTENCY_CONFLICT"),
        "same key with changed submit payload must conflict: {conflict:?}"
    );

    drop(state);
    concrete.shutdown();
    drop(concrete);
    let reopened = reopen(&dir).await;
    assert_durable_row(&reopened, "ready", None).await;
    reopened.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn authenticated_claim_dispatch_replays_once_in_redb() {
    let dir = temp_dir("medulla-workitem-auth-claim");
    let concrete = Arc::new(RedbBackend::open(dir.clone(), 8192).expect("open redb backend"));
    let backend: Arc<dyn PersistenceBackend> = concrete.clone();
    let state = state_with(backend, dir.clone());

    let seed = test_support::dispatch(
        &state,
        signed_request(1, submit_method(), "work-claim-seed-envelope-key"),
    )
    .await;
    assert!(seed.error.is_none(), "seed submit failed: {seed:?}");

    let first_request = signed_request(2, claim_method(WORKER), "work-claim-envelope-key");
    let first = test_support::dispatch(&state, first_request.clone()).await;
    let first_result: ClaimWorkItemResult = decode_raw(&first, "ClaimWorkItem(first)");
    assert!(first_result.claimed);
    assert_eq!(first_result.lease_epoch, Some(1));
    assert_eq!(first_result.fencing_token, Some(1));

    let exact = test_support::dispatch(&state, first_request).await;
    assert!(
        exact
            .error
            .as_deref()
            .is_some_and(|error| error == "REPLAY_NONCE_CONSUMED"),
        "exact authenticated claim retry must consume its nonce: {exact:?}"
    );

    let fresh = test_support::dispatch(
        &state,
        signed_request(3, claim_method(WORKER), "work-claim-envelope-key"),
    )
    .await;
    let replay: ClaimWorkItemResult = decode_raw(&fresh, "ClaimWorkItem(replay)");
    assert!(replay.claimed);
    assert_eq!(replay.lease_epoch, first_result.lease_epoch);
    assert_eq!(replay.fencing_token, first_result.fencing_token);

    let conflict = test_support::dispatch(
        &state,
        signed_request(
            4,
            claim_method("different-worker"),
            "work-claim-envelope-key",
        ),
    )
    .await;
    assert!(
        conflict.error.as_deref() == Some("IDEMPOTENCY_CONFLICT"),
        "same key with changed claim payload must conflict: {conflict:?}"
    );

    drop(state);
    concrete.shutdown();
    drop(concrete);
    let reopened = reopen(&dir).await;
    assert_durable_row(&reopened, "leased", Some(WORKER)).await;
    reopened.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

fn run_submit_method() -> Method {
    let mut method = submit_method();
    if let Method::SubmitWorkItem { request } = &mut method {
        request.run_id = Some("run-owner-admission".into());
        request.context.agent_id = "agent:delegated-run-worker".into();
        request.work_item_id = None;
        request
            .metadata
            .insert("principal".into(), "forged-body-owner".into());
    }
    method
}

async fn run_state_with(
    backend: Arc<dyn PersistenceBackend>,
    dir: String,
) -> test_support::SharedState {
    use {
        medulla_identity_core_types::acl::Grant, medulla_identity_core_types::acl::GrantEffect,
        medulla_identity_core_types::acl::RbacAction,
        medulla_identity_core_types::acl::ResourceSelector,
    };

    let state = state_with(backend, dir);
    let mut isolation = test_support::wire_isolation(&[
        common::TEST_AGENT,
        "agent:delegated-run-worker",
        "agent:foreign-owner",
    ]);
    for action in [RbacAction::Read, RbacAction::Write] {
        isolation.add_grant(Grant {
            role: "commons-user".into(),
            resource: ResourceSelector::Graph(GRAPH.into()),
            action,
            effect: GrantEffect::Allow,
        });
    }
    state.write().await.isolation = isolation;
    state
}

async fn fresh_run_state(label: &str) -> (String, Arc<RedbBackend>, test_support::SharedState) {
    let dir = temp_dir(label);
    let concrete = Arc::new(RedbBackend::open(dir.clone(), 8192).unwrap());
    let state = run_state_with(concrete.clone(), dir.clone()).await;
    (dir, concrete, state)
}

async fn reopen_run_state(
    state: test_support::SharedState,
    concrete: Arc<RedbBackend>,
    dir: &str,
) -> (Arc<RedbBackend>, test_support::SharedState) {
    drop(state);
    concrete.shutdown();
    drop(concrete);
    let reopened = Arc::new(reopen(dir).await);
    let restarted = run_state_with(reopened.clone(), dir.to_owned()).await;
    // Restore both rows and their durable version, as a serving restart must.
    let (snapshot, version) = reopened
        .read_authoritative_graph_snapshot(GRAPH)
        .await
        .unwrap()
        .expect("durable run graph snapshot");
    restarted
        .read()
        .await
        .registry
        .get(GRAPH)
        .unwrap()
        .core
        .install_committed_snapshot(snapshot, version)
        .unwrap();
    (reopened, restarted)
}

fn signed_run_request(id: u64, method: Method, idempotency_key: &str) -> Request {
    signed_request_with_agent(
        id,
        method,
        idempotency_key,
        common::TEST_AGENT,
        "agent:delegated-run-worker",
    )
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4
#[tokio::test]
async fn run_admission_binds_verified_owner_and_replays_without_row_changes() {
    use sha2::{Digest, Sha256};
    let (dir, concrete, state) = fresh_run_state("medulla-run-owner-admission").await;
    let first = test_support::dispatch(
        &state,
        signed_request_with_agent(
            401,
            run_submit_method(),
            "run-admit-key",
            common::TEST_AGENT,
            "agent:delegated-run-worker",
        ),
    )
    .await;
    let admitted: SubmitWorkItemResult = decode_raw(&first, "run admission");
    let before = concrete
        .read_node(GRAPH, &admitted.work_item_id)
        .await
        .unwrap()
        .unwrap();
    let props: serde_json::Value = rmp_serde::from_slice(&before).unwrap();
    let binding = &props["run_owner_binding"];
    assert_eq!(binding["run_id"], "run-owner-admission");
    assert_eq!(binding["work_item_id"], admitted.work_item_id);
    assert_eq!(binding["graph"], GRAPH);
    assert_eq!(binding["tenant"], TENANT);
    assert_eq!(
        binding["principal"],
        format!(
            "principal:sha256:{}",
            hex::encode(Sha256::digest(common::TEST_AGENT.as_bytes()))
        )
    );
    // MEDULLA-IDENTITY-R763.2: the principal submits, not the agent that carries the request.
    assert_eq!(
        props["work_item_submitter"],
        serde_json::json!({"principal": common::TEST_AGENT, "tenant": TENANT})
    );
    assert!(props["run_admission_request"].get("submitter").is_none());
    let replay = test_support::dispatch(
        &state,
        signed_run_request(402, run_submit_method(), "run-admit-key"),
    )
    .await;
    let replay: SubmitWorkItemResult = decode_raw(&replay, "run admission replay");
    assert!(replay.replayed);
    assert_eq!(replay.work_item_id, admitted.work_item_id);
    assert_eq!(
        concrete
            .read_node(GRAPH, &admitted.work_item_id)
            .await
            .unwrap()
            .unwrap(),
        before
    );
    let foreign = test_support::dispatch(
        &state,
        signed_request_with_agent(
            403,
            run_submit_method(),
            "run-admit-key",
            "agent:foreign-owner",
            "agent:delegated-run-worker",
        ),
    )
    .await;
    assert_eq!(
        foreign.error.as_deref(),
        Some("IDEMPOTENCY_CONFLICT"),
        "foreign owner receipt refusal: {foreign:?}"
    );
    for (index, case) in ["changed", "new-key", "attach", "tenant", "empty-run"]
        .into_iter()
        .enumerate()
    {
        let mut method = run_submit_method();
        if let Method::SubmitWorkItem { request } = &mut method {
            match case {
                "changed" => request.kind = "changed-effect-same-digest".into(),
                "new-key" => request.idempotency_key = "different-key".into(),
                "attach" => request.work_item_id = Some(admitted.work_item_id.clone()),
                "tenant" => request.context.tenant_id = "foreign-tenant".into(),
                "empty-run" => request.run_id = Some(String::new()),
                _ => unreachable!(),
            }
        }
        let refused = test_support::dispatch(
            &state,
            signed_run_request(410 + index as u64, method, "run-admit-key"),
        )
        .await;
        assert!(refused.error.is_some(), "{case} unexpectedly admitted");
        assert_eq!(
            concrete
                .read_node(GRAPH, &admitted.work_item_id)
                .await
                .unwrap()
                .unwrap(),
            before
        );
    }
    let mut another = run_submit_method();
    if let Method::SubmitWorkItem { request } = &mut another {
        request.run_id = Some("another-run-same-key".into());
    }
    let another =
        test_support::dispatch(&state, signed_run_request(430, another, "run-admit-key")).await;
    let another: SubmitWorkItemResult = decode_raw(&another, "independent run admission");
    assert!(another.created);
    assert_ne!(another.work_item_id, admitted.work_item_id);
    let (reopened, restarted) = reopen_run_state(state, concrete, &dir).await;
    let replay = test_support::dispatch(
        &restarted,
        signed_run_request(440, run_submit_method(), "run-admit-key"),
    )
    .await;
    let replay: SubmitWorkItemResult = decode_raw(&replay, "reopened admission replay");
    assert!(replay.replayed);
    assert_eq!(replay.work_item_id, admitted.work_item_id);
    drop(restarted);
    assert_eq!(
        reopened
            .read_node(GRAPH, &admitted.work_item_id)
            .await
            .unwrap()
            .unwrap(),
        before
    );
    reopened.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

/// Replay one run admission and a changed-`kind` retry, and check both against
/// the original result.
async fn assert_run_replay_and_conflict(
    state: &test_support::SharedState,
    original: &SubmitWorkItemResult,
    first_id: u64,
) {
    let replay = test_support::dispatch(
        state,
        signed_run_request(first_id, run_submit_method(), "run-replay-key"),
    )
    .await;
    let replay: SubmitWorkItemResult = decode_raw(&replay, "run admission replay");
    assert!(replay.replayed, "the retry was not a replay");
    // The replay contract: it answers created:false and replayed:true, and every other field
    // equals the original result.
    assert!(!replay.created, "a replay creates nothing");
    assert!(replay.replayed, "a replay is marked replayed");
    assert_eq!(
        SubmitWorkItemResult {
            created: original.created,
            replayed: original.replayed,
            ..replay
        },
        *original,
        "the replay differs from the original result in more than `created` and `replayed`"
    );
    let mut changed = run_submit_method();
    if let Method::SubmitWorkItem { request } = &mut changed {
        request.kind = "changed-kind-same-key".into();
    }
    let refused = test_support::dispatch(
        state,
        signed_run_request(first_id + 1, changed, "run-replay-key"),
    )
    .await;
    assert_eq!(
        refused.error.as_deref(),
        Some("IDEMPOTENCY_CONFLICT"),
        "a changed kind under the same key: {refused:?}"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.4
#[tokio::test]
async fn run_admission_replay_returns_the_original_result_and_conflicts_on_change() {
    let (dir, concrete, state) = fresh_run_state("medulla-run-admission-replay").await;
    let first = test_support::dispatch(
        &state,
        signed_run_request(501, run_submit_method(), "run-replay-key"),
    )
    .await;
    let original: SubmitWorkItemResult = decode_raw(&first, "run admission");
    assert!(original.created && !original.replayed);
    assert_run_replay_and_conflict(&state, &original, 502).await;

    let (reopened, restarted) = reopen_run_state(state, concrete, &dir).await;
    assert_run_replay_and_conflict(&restarted, &original, 510).await;
    drop(restarted);
    reopened.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

/// Claim a newly admitted run through its authenticated native request path.
/// Claim a run for its submitter: the agent that holds the lease is not the principal the run
/// belongs to, so the claim names whom it works for (MEDULLA-IDENTITY-R760.41).
async fn claim_admitted_run(
    state: &test_support::SharedState,
    admitted: &SubmitWorkItemResult,
    request_id: u64,
    envelope_key: &str,
    label: &str,
) -> ClaimWorkItemResult {
    let mut claim = claim_method(WORKER);
    if let Method::ClaimWorkItem { request } = &mut claim {
        request.work_item_id = Some(admitted.work_item_id.clone());
        request.now_ms = now_secs() * 1000;
        request.lease_ms = 60_000;
        request.expected_submitter = Some(common::TEST_AGENT.into());
    }
    decode_raw(
        &test_support::dispatch(state, signed_run_request(request_id, claim, envelope_key)).await,
        label,
    )
}

// spec: MEDULLA-DURABLE-KERNEL-R028.5
// spec: MEDULLA-DURABLE-KERNEL-R028.5.3
#[tokio::test]
async fn current_plan_native_publish_read_and_receipt_replay() {
    use medulla_decision_outcome_types::{
        current_plan::CurrentPlanPublished, current_plan::CurrentPlanSnapshot,
        current_plan::PlanItem, current_plan::PlanStatus, current_plan::PublishCurrentPlanRequest,
    };
    let dir = temp_dir("medulla-current-plan-native");
    let concrete = Arc::new(RedbBackend::open(dir.clone(), 8192).unwrap());
    let state = run_state_with(concrete.clone(), dir.clone()).await;
    let admitted: SubmitWorkItemResult = decode_raw(
        &test_support::dispatch(
            &state,
            signed_run_request(501, run_submit_method(), "admit-plan"),
        )
        .await,
        "admit plan run",
    );
    let claimed = claim_admitted_run(&state, &admitted, 502, "claim-plan", "claim plan run").await;
    assert!(claimed.claimed);
    let initial = PublishCurrentPlanRequest {
        tenant: TENANT.into(),
        worker_id: WORKER.into(),
        lease_epoch: claimed.lease_epoch.unwrap(),
        fencing_token: claimed.fencing_token.unwrap(),
        idempotency_key: "wire-key".into(),
        task_plan_proposal: None,
        snapshot: CurrentPlanSnapshot {
            run_id: "run-owner-admission".into(),
            revision: 0,
            observed_at_ms: now_secs() * 1000,
            expires_at_ms: now_secs() * 1000 + 30_000,
            items: vec![],
            task_plan: None,
        },
    };
    let publish = |request| Method::PublishCurrentPlan {
        request: Box::new(request),
    };
    let _: CurrentPlanPublished = decode_raw(
        &test_support::dispatch(
            &state,
            signed_run_request(503, publish(initial.clone()), "plan-zero"),
        )
        .await,
        "publish empty plan",
    );
    let mut updated = initial.clone();
    updated.snapshot.revision = 2;
    let attachment =
        medulla_decision_outcome_types::current_plan::sample_task_plan_publish_request();
    updated.snapshot.task_plan = attachment.snapshot.task_plan;
    updated.task_plan_proposal = attachment.task_plan_proposal;
    updated.snapshot.items = vec![
        PlanItem {
            text: "ordered first".into(),
            progress: PlanStatus::Done,
        },
        PlanItem {
            text: "ordered second".into(),
            progress: PlanStatus::InProgress,
        },
    ];
    let first: CurrentPlanPublished = decode_raw(
        &test_support::dispatch(
            &state,
            signed_run_request(504, publish(updated.clone()), "plan-two"),
        )
        .await,
        "publish updated plan",
    );
    let version_before = concrete.read_mutation_graph_version(GRAPH).await.unwrap();
    let receipt_id = current_plan_receipt_id("plan-two", 2);
    let outbox_before = serde_json::to_value(
        concrete
            .read_mutation_outbox(GRAPH, &receipt_id)
            .await
            .unwrap(),
    )
    .unwrap();
    let receipt_before = serde_json::to_value(
        concrete
            .read_mutation_batch(GRAPH, &receipt_id)
            .await
            .unwrap()
            .expect("publication has a durable receipt"),
    )
    .unwrap();
    let before = concrete
        .read_node(GRAPH, &admitted.work_item_id)
        .await
        .unwrap()
        .unwrap();
    let replay: CurrentPlanPublished = decode_raw(
        &test_support::dispatch(
            &state,
            signed_run_request(505, publish(updated.clone()), "plan-two"),
        )
        .await,
        "replay plan",
    );
    assert_eq!(first, replay);
    let get = || Method::GetCurrentPlan {
        tenant: TENANT.into(),
        run_id: initial.snapshot.run_id.clone(),
    };
    let read: Option<CurrentPlanSnapshot> = decode_raw(
        &test_support::dispatch(&state, signed_run_request(506, get(), "read-plan")).await,
        "read plan",
    );
    assert_eq!(read, Some(updated.snapshot.clone()));
    let foreign: Option<CurrentPlanSnapshot> = decode_raw(
        &test_support::dispatch(
            &state,
            signed_request_as(507, get(), "foreign-read", "agent:foreign-owner"),
        )
        .await,
        "foreign read",
    );
    assert!(foreign.is_none());
    let denied = test_support::dispatch(
        &state,
        signed_request_as(
            508,
            publish(updated.clone()),
            "plan-two",
            "agent:foreign-owner",
        ),
    )
    .await;
    assert!(denied.error.is_some());
    let mut changed = updated.clone();
    changed.task_plan_proposal.as_mut().unwrap().max_concurrency = 1;
    changed.snapshot.task_plan = Some(
        medulla_decision_program_types::decision::task_plan::plan_explicit_tasks(
            changed.task_plan_proposal.as_ref().unwrap(),
        )
        .unwrap(),
    );
    let conflict = test_support::dispatch(
        &state,
        signed_run_request(509, publish(changed.clone()), "plan-two"),
    )
    .await;
    assert!(conflict.error.is_some());
    changed.snapshot.revision = 3;
    let immutable_conflict = test_support::dispatch(
        &state,
        signed_run_request(513, publish(changed), "changed-task-plan"),
    )
    .await;
    assert!(immutable_conflict.error.is_some());
    let regression = test_support::dispatch(
        &state,
        signed_run_request(510, publish(updated.clone()), "new-key-same-revision"),
    )
    .await;
    assert!(regression.error.is_some());
    assert_eq!(
        concrete
            .read_node(GRAPH, &admitted.work_item_id)
            .await
            .unwrap()
            .unwrap(),
        before
    );
    let after_refusal: Option<CurrentPlanSnapshot> = decode_raw(
        &test_support::dispatch(&state, signed_run_request(512, get(), "after-refusal-read")).await,
        "read after refusals",
    );
    assert_eq!(after_refusal, Some(updated.snapshot.clone()));
    assert_eq!(
        concrete.read_mutation_graph_version(GRAPH).await.unwrap(),
        version_before
    );
    assert_eq!(
        serde_json::to_value(
            concrete
                .read_mutation_outbox(GRAPH, &receipt_id)
                .await
                .unwrap()
        )
        .unwrap(),
        outbox_before
    );
    assert_eq!(
        serde_json::to_value(
            concrete
                .read_mutation_batch(GRAPH, &receipt_id)
                .await
                .unwrap()
                .unwrap()
        )
        .unwrap(),
        receipt_before
    );
    let (reopened, restarted) = reopen_run_state(state, concrete, &dir).await;
    let recovered: Option<CurrentPlanSnapshot> = decode_raw(
        &test_support::dispatch(&restarted, signed_run_request(511, get(), "reopened-read")).await,
        "reopened plan",
    );
    assert_eq!(recovered, Some(updated.snapshot.clone()));
    assert_eq!(
        reopened
            .read_node(GRAPH, &admitted.work_item_id)
            .await
            .unwrap()
            .unwrap(),
        before
    );
    current_plan_expired_replay(
        &restarted,
        &reopened,
        &admitted.work_item_id,
        updated,
        first,
    )
    .await;
    drop(restarted);
    reopened.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

// Locate the native receipt independently of the transport request number.
fn current_plan_receipt_id(key: &str, revision: u64) -> String {
    work_item_receipt_id(&[
        GRAPH,
        TENANT,
        key,
        "publish",
        "run-owner-admission",
        &revision.to_string(),
    ])
}

fn work_item_receipt_id(fields: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"epistemic-graph.work-item-terminal.v1");
    for field in fields {
        hash.update((field.len() as u64).to_be_bytes());
        hash.update(field.as_bytes());
    }
    format!("work:{}", hex::encode(hash.finalize()))
}

async fn current_plan_expired_replay(
    state: &test_support::SharedState,
    backend: &RedbBackend,
    work_item_id: &str,
    published: medulla_decision_outcome_types::current_plan::PublishCurrentPlanRequest,
    receipt: medulla_decision_outcome_types::current_plan::CurrentPlanPublished,
) {
    use medulla_decision_outcome_types::{
        current_plan::CurrentPlanPublished, current_plan::CurrentPlanSnapshot,
    };
    let renew = Method::RenewWorkItemLease {
        tenant: TENANT.into(),
        work_item_id: work_item_id.into(),
        worker_id: WORKER.into(),
        lease_epoch: published.lease_epoch,
        fencing_token: published.fencing_token,
        now_ms: now_secs() * 1000,
        lease_ms: 1,
    };
    let response =
        test_support::dispatch(state, signed_run_request(520, renew, "expire-plan-lease")).await;
    assert!(
        response.error.is_none(),
        "renew to short lease: {response:?}"
    );
    assert!(
        matches!(response.result, Some(ResultPayload::Json(ref value)) if value["renewed"] == true)
    );
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let version = backend.read_mutation_graph_version(GRAPH).await.unwrap();
    let receipt_id = current_plan_receipt_id("plan-two", 2);
    let outbox = serde_json::to_value(
        backend
            .read_mutation_outbox(GRAPH, &receipt_id)
            .await
            .unwrap(),
    )
    .unwrap();
    let method = Method::PublishCurrentPlan {
        request: Box::new(published),
    };
    let replay: CurrentPlanPublished = decode_raw(
        &test_support::dispatch(state, signed_run_request(521, method.clone(), "plan-two")).await,
        "expired historical replay",
    );
    assert_eq!(receipt, replay);
    let read: Option<CurrentPlanSnapshot> = decode_raw(
        &test_support::dispatch(
            state,
            signed_run_request(
                522,
                Method::GetCurrentPlan {
                    tenant: TENANT.into(),
                    run_id: "run-owner-admission".into(),
                },
                "expired-plan-read",
            ),
        )
        .await,
        "expired plan read",
    );
    assert!(read.is_none());
    let denied = test_support::dispatch(
        state,
        signed_request_as(523, method, "plan-two", "agent:foreign-owner"),
    )
    .await;
    assert!(denied.error.is_some());
    assert_eq!(
        backend.read_mutation_graph_version(GRAPH).await.unwrap(),
        version
    );
    assert_eq!(
        serde_json::to_value(
            backend
                .read_mutation_outbox(GRAPH, &receipt_id)
                .await
                .unwrap()
        )
        .unwrap(),
        outbox
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R028.1.1
#[tokio::test]
async fn checkpoint_native_authenticated_cas_replay_and_owner_isolation() {
    use medulla_work_types::{
        run_checkpoint::CheckpointContent, run_checkpoint::GetRunCheckpointRequest,
        run_checkpoint::PublishRunCheckpointRequest, run_checkpoint::RunCheckpointPublished,
        run_checkpoint::RunCheckpointRead,
    };
    use sha2::{Digest, Sha256};
    let dir = temp_dir("medulla-checkpoint-native");
    let concrete = Arc::new(RedbBackend::open(dir.clone(), 8192).unwrap());
    let state = run_state_with(concrete.clone(), dir.clone()).await;
    let mut submission = run_submit_method();
    if let Method::SubmitWorkItem { request } = &mut submission {
        request.conversation = Some(Box::new(
            medulla_work_types_orchestration::native_control::ConversationTurnAdmission {
                schema_version: NativeControlSchemaVersion::V1,
                context_id: "checkpoint-context".into(),
                expected_revision: 0,
                predecessor_run_id: None,
            },
        ));
    }
    let admitted: SubmitWorkItemResult = decode_raw(
        &test_support::dispatch(
            &state,
            signed_run_request(901, submission, "admit-checkpoint"),
        )
        .await,
        "admit checkpoint run",
    );
    let claimed = claim_admitted_run(
        &state,
        &admitted,
        902,
        "claim-checkpoint",
        "claim checkpoint run",
    )
    .await;
    assert!(claimed.claimed);
    let content = r#"{"phase":"step_inflight","next_step":0,"messages":[]}"#.to_string();
    let request = PublishRunCheckpointRequest {
        tenant: TENANT.into(),
        work_item_id: admitted.work_item_id.clone(),
        run_id: "run-owner-admission".into(),
        context_id: "checkpoint-context".into(),
        worker_id: WORKER.into(),
        lease_epoch: claimed.lease_epoch.unwrap(),
        fencing_token: claimed.fencing_token.unwrap(),
        expected_revision: None,
        idempotency_key: "body-key-replaced-by-envelope".into(),
        snapshot: CheckpointContent {
            payload_digest: hex::encode(Sha256::digest(content.as_bytes())),
            content,
            short_term: vec![],
            long_term: vec![],
        },
    };
    let publish = |request| Method::PublishRunCheckpoint { request };
    let authenticated = signed_run_request(903, publish(request.clone()), "checkpoint-write");
    let fresh: RunCheckpointPublished = decode_raw(
        &test_support::dispatch(&state, authenticated.clone()).await,
        "publish checkpoint",
    );
    assert!(!fresh.replayed);
    assert_eq!(fresh.revision, 1);
    assert_eq!(
        fresh.changed_work_item_ids,
        vec![admitted.work_item_id.clone()]
    );
    let exact = test_support::dispatch(&state, authenticated).await;
    assert_eq!(
        exact.error.as_deref(),
        Some("REPLAY_NONCE_CONSUMED"),
        "{exact:?}"
    );
    let version = concrete.read_mutation_graph_version(GRAPH).await.unwrap();
    let replay: RunCheckpointPublished = decode_raw(
        &test_support::dispatch(
            &state,
            signed_run_request(904, publish(request.clone()), "checkpoint-write"),
        )
        .await,
        "replay checkpoint receipt",
    );
    assert!(replay.replayed);
    assert_eq!(replay.revision, fresh.revision);
    let loser = test_support::dispatch(
        &state,
        signed_run_request(905, publish(request.clone()), "other-executor-key"),
    )
    .await;
    assert_eq!(
        loser.error.as_deref(),
        Some("CONFLICT"),
        "distinct executor must lose the expected-head CAS: {loser:?}"
    );
    let foreign_retry = test_support::dispatch(
        &state,
        signed_request_as(
            906,
            publish(request.clone()),
            "checkpoint-write",
            "agent:foreign-owner",
        ),
    )
    .await;
    assert!(
        foreign_retry.error.is_some(),
        "owner check must precede receipt replay"
    );

    for (index, field) in ["content", "refs", "fence"].into_iter().enumerate() {
        let mut changed = request.clone();
        match field {
            "content" => {
                changed.snapshot.content = "{}".into();
                changed.snapshot.payload_digest = hex::encode(Sha256::digest(b"{}"));
            }
            "refs" => changed.snapshot.short_term.push(
                medulla_work_types::run_checkpoint::CheckpointMemoryRef {
                    document_id: "private-memory".into(),
                    owner: None,
                    revision: 1,
                    digest: "a".repeat(64),
                },
            ),
            _ => changed.fencing_token += 1,
        }
        let collision = test_support::dispatch(
            &state,
            signed_run_request(920 + index as u64, publish(changed), "checkpoint-write"),
        )
        .await;
        assert_eq!(
            collision.error.as_deref(),
            Some("IDEMPOTENCY_CONFLICT"),
            "{field}: {collision:?}"
        );
    }
    for (index, field) in ["context", "tenant", "run"].into_iter().enumerate() {
        let mut changed = request.clone();
        match field {
            "context" => changed.context_id = "foreign".into(),
            "tenant" => changed.tenant = "foreign".into(),
            _ => changed.run_id = "foreign".into(),
        }
        let denied = test_support::dispatch(
            &state,
            signed_run_request(930 + index as u64, publish(changed), "checkpoint-write"),
        )
        .await;
        assert!(
            denied.error.is_some(),
            "preflight must reject {field} before replay"
        );
    }
    let get = || Method::GetRunCheckpoint {
        request: GetRunCheckpointRequest {
            tenant: TENANT.into(),
            work_item_id: admitted.work_item_id.clone(),
            run_id: request.run_id.clone(),
            context_id: request.context_id.clone(),
            current_claim: None,
        },
    };
    let read: Option<RunCheckpointRead> = decode_raw(
        &test_support::dispatch(&state, signed_run_request(907, get(), "checkpoint-read")).await,
        "read checkpoint",
    );
    let read = read.expect("owner sees checkpoint");
    assert_eq!(read.work_item.work_item_id, admitted.work_item_id);
    assert_eq!(read.snapshot.content, request.snapshot.content);
    let foreign: Option<RunCheckpointRead> = decode_raw(
        &test_support::dispatch(
            &state,
            signed_request_as(908, get(), "foreign-checkpoint-read", "agent:foreign-owner"),
        )
        .await,
        "foreign checkpoint read",
    );
    assert!(foreign.is_none());
    assert_eq!(
        concrete.read_mutation_graph_version(GRAPH).await.unwrap(),
        version
    );
    let expire = Method::RenewWorkItemLease {
        tenant: TENANT.into(),
        work_item_id: admitted.work_item_id.clone(),
        worker_id: WORKER.into(),
        lease_epoch: request.lease_epoch,
        fencing_token: request.fencing_token,
        now_ms: now_secs() * 1000,
        lease_ms: 1,
    };
    let expired = test_support::dispatch(
        &state,
        signed_run_request(940, expire, "expire-checkpoint-lease"),
    )
    .await;
    assert!(expired.error.is_none());
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let Method::GetRunCheckpoint {
        request: mut claimed_read,
    } = get()
    else {
        unreachable!("checkpoint read fixture")
    };
    claimed_read.current_claim = Some(medulla_work_types::run_checkpoint::CheckpointClaim {
        worker_id: request.worker_id.clone(),
        lease_epoch: request.lease_epoch,
        fencing_token: request.fencing_token,
    });
    let refused_read = test_support::dispatch(
        &state,
        signed_run_request(
            943,
            Method::GetRunCheckpoint {
                request: claimed_read,
            },
            "expired-claim-read",
        ),
    )
    .await;
    assert_eq!(
        refused_read.error.as_deref(),
        Some("CHECKPOINT_FENCE_STALE"),
        "{refused_read:?}"
    );
    let before_replay = concrete.read_mutation_graph_version(GRAPH).await.unwrap();
    let historical: RunCheckpointPublished = decode_raw(
        &test_support::dispatch(
            &state,
            signed_run_request(941, publish(request.clone()), "checkpoint-write"),
        )
        .await,
        "historical checkpoint replay",
    );
    assert!(historical.replayed);
    assert_eq!(historical.revision, fresh.revision);
    assert_eq!(
        concrete.read_mutation_graph_version(GRAPH).await.unwrap(),
        before_replay
    );
    let (reopened_backend, reopened) = reopen_run_state(state, concrete, &dir).await;
    let recovered: RunCheckpointPublished = decode_raw(
        &test_support::dispatch(
            &reopened,
            signed_run_request(942, publish(request.clone()), "checkpoint-write"),
        )
        .await,
        "reopened checkpoint receipt",
    );
    assert_eq!(recovered, historical);
    let durable: Option<RunCheckpointRead> = decode_raw(
        &test_support::dispatch(
            &reopened,
            signed_run_request(909, get(), "checkpoint-reopened"),
        )
        .await,
        "reopen checkpoint",
    );
    assert_eq!(
        durable.expect("checkpoint survives reopen").snapshot,
        read.snapshot
    );
    drop(reopened);
    reopened_backend.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

// spec: MEDULLA-DURABLE-KERNEL-R028.1.2.3
#[tokio::test]
async fn stale_holder_cannot_read_the_checkpoint_head() {
    use medulla_work_types::{
        run_checkpoint::CheckpointClaim, run_checkpoint::CheckpointContent,
        run_checkpoint::GetRunCheckpointRequest, run_checkpoint::PublishRunCheckpointRequest,
        run_checkpoint::RunCheckpointPublished, run_checkpoint::RunCheckpointRead,
    };
    use sha2::{Digest, Sha256};
    let dir = temp_dir("medulla-checkpoint-stale-holder");
    let concrete = Arc::new(RedbBackend::open(dir.clone(), 8192).unwrap());
    let state = run_state_with(concrete.clone(), dir.clone()).await;
    let mut submission = run_submit_method();
    if let Method::SubmitWorkItem { request } = &mut submission {
        request.conversation = Some(Box::new(
            medulla_work_types_orchestration::native_control::ConversationTurnAdmission {
                schema_version: NativeControlSchemaVersion::V1,
                context_id: "fence-context".into(),
                expected_revision: 0,
                predecessor_run_id: None,
            },
        ));
    }
    let admitted: SubmitWorkItemResult = decode_raw(
        &test_support::dispatch(&state, signed_run_request(951, submission, "admit-fence")).await,
        "admit fence run",
    );
    let claimed =
        claim_admitted_run(&state, &admitted, 952, "claim-fence", "claim fence run").await;
    let content = r#"{"phase":"step_inflight","next_step":0,"messages":[]}"#.to_string();
    let request = PublishRunCheckpointRequest {
        tenant: TENANT.into(),
        work_item_id: admitted.work_item_id.clone(),
        run_id: "run-owner-admission".into(),
        context_id: "fence-context".into(),
        worker_id: WORKER.into(),
        lease_epoch: claimed.lease_epoch.unwrap(),
        fencing_token: claimed.fencing_token.unwrap(),
        expected_revision: None,
        idempotency_key: "fence-body-key".into(),
        snapshot: CheckpointContent {
            payload_digest: hex::encode(Sha256::digest(content.as_bytes())),
            content,
            short_term: vec![],
            long_term: vec![],
        },
    };
    let _: RunCheckpointPublished = decode_raw(
        &test_support::dispatch(
            &state,
            signed_run_request(
                953,
                Method::PublishRunCheckpoint {
                    request: request.clone(),
                },
                "fence-write",
            ),
        )
        .await,
        "publish fence checkpoint",
    );
    let read_as = |id: u64, key: &str, fencing_token: u64| {
        signed_run_request(
            id,
            Method::GetRunCheckpoint {
                request: GetRunCheckpointRequest {
                    tenant: TENANT.into(),
                    work_item_id: admitted.work_item_id.clone(),
                    run_id: request.run_id.clone(),
                    context_id: request.context_id.clone(),
                    current_claim: Some(CheckpointClaim {
                        worker_id: request.worker_id.clone(),
                        lease_epoch: request.lease_epoch,
                        fencing_token,
                    }),
                },
            },
            key,
        )
    };
    let current: Option<RunCheckpointRead> = decode_raw(
        &test_support::dispatch(
            &state,
            read_as(954, "fence-read-live", request.fencing_token),
        )
        .await,
        "live holder read",
    );
    assert_eq!(current.expect("live holder reads").snapshot.revision, 1);
    let stale = test_support::dispatch(
        &state,
        read_as(955, "fence-read-stale", request.fencing_token + 1),
    )
    .await;
    assert_eq!(
        stale.error.as_deref(),
        Some("CHECKPOINT_FENCE_STALE"),
        "{stale:?}"
    );
    assert!(
        stale.result.is_none(),
        "a stale holder receives no head or payload: {stale:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

// spec: MEDULLA-DURABLE-KERNEL-R028.1.2.2
#[tokio::test]
async fn cross_tenant_memory_ref_is_indistinguishable_from_absent() {
    use medulla_work_types::{
        run_checkpoint::CheckpointContent, run_checkpoint::CheckpointMemoryRef,
        run_checkpoint::GetRunCheckpointRequest, run_checkpoint::PublishRunCheckpointRequest,
        run_checkpoint::RunCheckpointRead,
    };
    use sha2::{Digest, Sha256};
    let dir = temp_dir("medulla-checkpoint-memory-ref");
    let concrete = Arc::new(RedbBackend::open(dir.clone(), 8192).unwrap());
    let state = run_state_with(concrete.clone(), dir.clone()).await;
    let mut submission = run_submit_method();
    if let Method::SubmitWorkItem { request } = &mut submission {
        request.conversation = Some(Box::new(
            medulla_work_types_orchestration::native_control::ConversationTurnAdmission {
                schema_version: NativeControlSchemaVersion::V1,
                context_id: "memory-context".into(),
                expected_revision: 0,
                predecessor_run_id: None,
            },
        ));
    }
    let admitted: SubmitWorkItemResult = decode_raw(
        &test_support::dispatch(&state, signed_run_request(961, submission, "admit-memory")).await,
        "admit memory run",
    );
    let claimed =
        claim_admitted_run(&state, &admitted, 962, "claim-memory", "claim memory run").await;
    let content = r#"{"phase":"step_inflight","next_step":0,"messages":[]}"#.to_string();
    let with_ref = |document_id: &str| PublishRunCheckpointRequest {
        tenant: TENANT.into(),
        work_item_id: admitted.work_item_id.clone(),
        run_id: "run-owner-admission".into(),
        context_id: "memory-context".into(),
        worker_id: WORKER.into(),
        lease_epoch: claimed.lease_epoch.unwrap(),
        fencing_token: claimed.fencing_token.unwrap(),
        expected_revision: None,
        idempotency_key: "memory-body-key".into(),
        snapshot: CheckpointContent {
            payload_digest: hex::encode(Sha256::digest(content.as_bytes())),
            content: content.clone(),
            short_term: vec![CheckpointMemoryRef {
                document_id: document_id.into(),
                owner: None,
                revision: 1,
                digest: "a".repeat(64),
            }],
            long_term: vec![],
        },
    };
    // A document that was never written here and one that exists only under
    // another tenant's graph are the same case for this graph: no row.
    let mut refusals = Vec::new();
    for (index, doc) in ["notes/absent.md", "tenant-b/notes/a.md"]
        .into_iter()
        .enumerate()
    {
        let refused = test_support::dispatch(
            &state,
            signed_run_request(
                963 + index as u64,
                Method::PublishRunCheckpoint {
                    request: with_ref(doc),
                },
                &format!("memory-write-{index}"),
            ),
        )
        .await;
        assert_eq!(
            refused.error.as_deref(),
            Some("CHECKPOINT_MEMORY_REF_MISSING"),
            "{refused:?}"
        );
        refusals.push(refused.error);
    }
    assert_eq!(refusals[0], refusals[1]);
    let head: Option<RunCheckpointRead> = decode_raw(
        &test_support::dispatch(
            &state,
            signed_run_request(
                970,
                Method::GetRunCheckpoint {
                    request: GetRunCheckpointRequest {
                        tenant: TENANT.into(),
                        work_item_id: admitted.work_item_id.clone(),
                        run_id: "run-owner-admission".into(),
                        context_id: "memory-context".into(),
                        current_claim: None,
                    },
                },
                "memory-read",
            ),
        )
        .await,
        "read after refusal",
    );
    assert!(head.is_none(), "a refused publish leaves no head");
    let _ = std::fs::remove_dir_all(dir);
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.1
#[tokio::test]
async fn run_admission_owner_read_survives_native_changes_and_restart() {
    use medulla_work_types_orchestration::work_item_read::RunWorkItemView;
    let (dir, concrete, state) = fresh_run_state("medulla-run-admission-read").await;
    let Method::SubmitWorkItem { request: original } = run_submit_method() else {
        unreachable!()
    };
    let original = *original;
    let admitted: SubmitWorkItemResult = decode_raw(
        &test_support::dispatch(
            &state,
            signed_run_request(
                900,
                Method::SubmitWorkItem {
                    request: Box::new(original.clone()),
                },
                "recover-admission",
            ),
        )
        .await,
        "admit recovery run",
    );
    let get = || Method::GetRunWorkItem {
        tenant: TENANT.into(),
        run_id: original.run_id.clone().unwrap(),
    };
    assert_original_admission_reads(&state, &original, &admitted, concrete.as_ref()).await;
    change_and_cancel_admission(&state, &original, &admitted).await;
    let (reopened, restarted) = reopen_run_state(state, concrete, &dir).await;
    let restored: Option<RunWorkItemView> = decode_raw(
        &test_support::dispatch(&restarted, signed_run_request(908, get(), "restart-read")).await,
        "read terminal run after restart",
    );
    let restored = restored.unwrap();
    assert_eq!(restored.admission, original);
    assert_eq!(
        restored.work_item.metadata,
        serde_json::json!({"changed":true})
            .as_object()
            .unwrap()
            .clone()
    );
    assert_eq!(restored.work_item.status.as_stored(), "cancelled");
    drop(restarted);
    reopened.shutdown();
    let _ = std::fs::remove_dir_all(dir);
}

async fn assert_original_admission_reads(
    state: &test_support::SharedState,
    original: &SubmitWorkItemRequest,
    admitted: &SubmitWorkItemResult,
    backend: &RedbBackend,
) {
    use medulla_work_types_orchestration::work_item_read::RunWorkItemView;
    let get = || Method::GetRunWorkItem {
        tenant: TENANT.into(),
        run_id: original.run_id.clone().unwrap(),
    };
    let found: Option<RunWorkItemView> = decode_raw(
        &test_support::dispatch(state, signed_run_request(901, get(), "read-admission")).await,
        "read immutable admission",
    );
    let found = found.unwrap();
    assert_eq!(&found.admission, original);
    assert_eq!(found.work_item.work_item_id, admitted.work_item_id);
    let version = backend.read_mutation_graph_version(GRAPH).await.unwrap();
    let foreign: Option<RunWorkItemView> = decode_raw(
        &test_support::dispatch(
            state,
            signed_request_as(902, get(), "foreign-read", "agent:foreign-owner"),
        )
        .await,
        "foreign owner read",
    );
    assert!(foreign.is_none());
    let absent: Option<RunWorkItemView> = decode_raw(
        &test_support::dispatch(
            state,
            signed_run_request(
                903,
                Method::GetRunWorkItem {
                    tenant: TENANT.into(),
                    run_id: "missing".into(),
                },
                "missing-read",
            ),
        )
        .await,
        "missing run read",
    );
    assert_eq!(foreign, absent);
    let mismatch = test_support::dispatch(
        state,
        signed_run_request(
            904,
            Method::GetRunWorkItem {
                tenant: "foreign-tenant".into(),
                run_id: original.run_id.clone().unwrap(),
            },
            "tenant-read",
        ),
    )
    .await;
    assert!(mismatch.error.as_deref().unwrap().contains("ACCESS_DENIED"));
    // The ledger still refuses refreshed context under the old mutation key.
    let mut refreshed = original.clone();
    refreshed.context.issued_at_ms += 1;
    refreshed.context.expires_at_ms += 1;
    let conflict = test_support::dispatch(
        state,
        signed_run_request(
            905,
            Method::SubmitWorkItem {
                request: Box::new(refreshed),
            },
            "recover-admission",
        ),
    )
    .await;
    assert!(conflict
        .error
        .as_deref()
        .unwrap()
        .contains("IDEMPOTENCY_CONFLICT"));
    assert_eq!(
        backend.read_mutation_graph_version(GRAPH).await.unwrap(),
        version
    );
}

async fn change_and_cancel_admission(
    state: &test_support::SharedState,
    original: &SubmitWorkItemRequest,
    admitted: &SubmitWorkItemResult,
) {
    use medulla_result_types::{
        epistemic_operations_ext::CasWorkItemMetadataRequest,
        epistemic_operations_ext::CasWorkItemMetadataRequestSchemaVersion,
    };
    let changed = test_support::dispatch(
        state,
        signed_run_request(
            906,
            Method::CasWorkItemMetadata {
                request: CasWorkItemMetadataRequest {
                    schema_version: CasWorkItemMetadataRequestSchemaVersion::V1,
                    tenant_ref: TENANT.into(),
                    work_item_id: admitted.work_item_id.clone(),
                    expected_lease: None,
                    expected_status: vec!["ready".into()],
                    expected_checkpoint_id: None,
                    set_checkpoint_id: None,
                    expected_metadata_msgpack: Some(
                        rmp_serde::to_vec_named(&original.metadata).unwrap(),
                    ),
                    set_metadata_msgpack: Some(
                        rmp_serde::to_vec_named(&serde_json::json!({"changed":true})).unwrap(),
                    ),
                    expected_prio_bucket: None,
                    set_prio_bucket: None,
                    now_ms: 0,
                },
            },
            "change-metadata",
        ),
    )
    .await;
    assert!(changed.error.is_none(), "metadata CAS: {changed:?}");
    let cancelled = test_support::dispatch(
        state,
        signed_run_request(
            907,
            Method::CancelWorkItem {
                tenant: TENANT.into(),
                work_item_id: admitted.work_item_id.clone(),
                idempotency_key: "cancel-recovery-run".into(),
                reason_ref: None,
                now_ms: 0,
                canceller: None,
            },
            "cancel-recovery-run",
        ),
    )
    .await;
    assert!(cancelled.error.is_none(), "cancel: {cancelled:?}");
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.1
#[tokio::test]
async fn run_admission_concurrent_retry_recovers_exact_winner() {
    use medulla_work_types_orchestration::work_item_read::RunWorkItemView;
    let (dir, concrete, state) = fresh_run_state("medulla-run-admission-race").await;
    let Method::SubmitWorkItem { request: original } = run_submit_method() else {
        unreachable!()
    };
    let original = *original;
    let mut refreshed = original.clone();
    refreshed.context.issued_at_ms += 1;
    refreshed.context.expires_at_ms += 1;
    let a = signed_run_request(
        920,
        Method::SubmitWorkItem {
            request: Box::new(original.clone()),
        },
        "racing-admission",
    );
    let b = signed_run_request(
        921,
        Method::SubmitWorkItem {
            request: Box::new(refreshed.clone()),
        },
        "racing-admission",
    );
    let (a, b) = tokio::join!(
        test_support::dispatch(&state, a),
        test_support::dispatch(&state, b)
    );
    let (winner, loser, expected) = if a.error.is_none() {
        (&a, &b, original)
    } else {
        (&b, &a, refreshed)
    };
    let admitted: SubmitWorkItemResult = decode_raw(winner, "race winner");
    assert!(loser
        .error
        .as_deref()
        .unwrap()
        .contains("IDEMPOTENCY_CONFLICT"));
    // A lost submit response needs only an owner read, never a rewritten historical request.
    let recovered: Option<RunWorkItemView> = decode_raw(
        &test_support::dispatch(
            &state,
            signed_run_request(
                922,
                Method::GetRunWorkItem {
                    tenant: TENANT.into(),
                    run_id: expected.run_id.clone().unwrap(),
                },
                "race-recovery",
            ),
        )
        .await,
        "race recovery",
    );
    let recovered = recovered.unwrap();
    assert_eq!(recovered.admission, expected);
    assert_eq!(recovered.work_item.work_item_id, admitted.work_item_id);
    drop(state);
    concrete.shutdown();
    drop(concrete);
    let _ = std::fs::remove_dir_all(dir);
}

fn admission_receipt_id() -> String {
    work_item_receipt_id(&[
        GRAPH,
        TENANT,
        "work-item-inner-key",
        "admit",
        "admission",
        "run-owner-admission",
    ])
}

async fn admission_durable_bytes(backend: &RedbBackend, item: &str) -> Vec<u8> {
    let receipt = admission_receipt_id();
    let record = backend.read_mutation_batch(GRAPH, &receipt).await.unwrap();
    assert!(
        record.is_some(),
        "the canonical admission receipt must exist"
    );
    let version = backend.read_mutation_graph_version(GRAPH).await.unwrap();
    let row = backend.read_node(GRAPH, item).await.unwrap();
    assert!(
        version.is_some_and(|value| value > 0),
        "admission must advance the durable graph version"
    );
    assert!(row.is_some(), "the admitted WorkItem row must exist");
    serde_json::to_vec(&(
        record,
        backend.read_mutation_outbox(GRAPH, &receipt).await.unwrap(),
        version,
        row,
    ))
    .unwrap()
}

fn altered_admission(case: &str) -> Method {
    let mut method = run_submit_method();
    let Method::SubmitWorkItem { request } = &mut method else {
        unreachable!()
    };
    match case {
        "policy" => request.policy_digest = "e".repeat(64),
        "input" => request.input_ref = "changed-input".into(),
        "command" => request.command_digest = "f".repeat(64),
        "request" => request.context.request_id = "fresh-request".into(),
        "trace" => request.context.trace_id = "fresh-trace".into(),
        "issued" => request.context.issued_at_ms += 1,
        "expires" => request.context.expires_at_ms += 1,
        "placement" => request.context.placement_epoch = Some(1),
        _ => panic!("unknown admission mutation"),
    }
    method
}

async fn assert_strict_admission_recovery(
    state: &test_support::SharedState,
    backend: &RedbBackend,
    admitted: &SubmitWorkItemResult,
    first_id: u64,
    original_bytes: &[u8],
) {
    let replay: SubmitWorkItemResult = decode_raw(
        &test_support::dispatch(
            state,
            signed_run_request(first_id, run_submit_method(), "strict-admission"),
        )
        .await,
        "fresh outer nonce preserves exact submission replay",
    );
    assert!(replay.replayed);
    assert!(!replay.created);
    assert_eq!(replay.work_item_id, admitted.work_item_id);
    assert_eq!(
        admission_durable_bytes(backend, &admitted.work_item_id).await,
        original_bytes
    );
    for (index, case) in [
        "policy",
        "input",
        "command",
        "request",
        "trace",
        "issued",
        "expires",
        "placement",
    ]
    .into_iter()
    .enumerate()
    {
        let response = test_support::dispatch(
            state,
            signed_run_request(
                first_id + 1 + index as u64,
                altered_admission(case),
                "strict-admission",
            ),
        )
        .await;
        assert!(
            response
                .error
                .as_deref()
                .unwrap_or("")
                .contains("IDEMPOTENCY_CONFLICT"),
            "{case}: {response:?}"
        );
        assert_eq!(
            admission_durable_bytes(backend, &admitted.work_item_id).await,
            original_bytes,
            "{case} must not mutate receipt, outbox, version or row"
        );
    }
    let found: Option<medulla_work_types_orchestration::work_item_read::RunWorkItemView> =
        decode_raw(
            &test_support::dispatch(
                state,
                signed_run_request(
                    first_id + 20,
                    Method::GetRunWorkItem {
                        tenant: TENANT.into(),
                        run_id: "run-owner-admission".into(),
                    },
                    "strict-owner-read",
                ),
            )
            .await,
            "owner recovery after refused changed submissions",
        );
    let Method::SubmitWorkItem { request: original } = run_submit_method() else {
        unreachable!()
    };
    let original = *original;
    let found = found.unwrap();
    assert_eq!(found.admission, original);
    assert_eq!(found.work_item.work_item_id, admitted.work_item_id);
    assert_eq!(
        admission_durable_bytes(backend, &admitted.work_item_id).await,
        original_bytes
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R028.4.1
#[tokio::test]
async fn strict_run_admission_refusals_preserve_durable_evidence_after_restart() {
    let (dir, concrete, state) = fresh_run_state("medulla-strict-run-admission").await;
    let admitted: SubmitWorkItemResult = decode_raw(
        &test_support::dispatch(
            &state,
            signed_run_request(1000, run_submit_method(), "strict-admission"),
        )
        .await,
        "original strict admission",
    );
    let original_bytes = admission_durable_bytes(concrete.as_ref(), &admitted.work_item_id).await;
    assert_strict_admission_recovery(&state, concrete.as_ref(), &admitted, 1001, &original_bytes)
        .await;
    let (reopened, restarted) = reopen_run_state(state, concrete, &dir).await;
    assert_strict_admission_recovery(
        &restarted,
        reopened.as_ref(),
        &admitted,
        1100,
        &original_bytes,
    )
    .await;
    drop(restarted);
    reopened.shutdown();
    drop(reopened);
    let _ = std::fs::remove_dir_all(dir);
}

fn control_lease_issue(lease_id: &str, issued_at_ms: u64, expires_at_ms: u64) -> Method {
    use medulla_work_types_orchestration::control_lease::IssueControlLeaseRequest;
    let mut grant = serde_json::Map::new();
    grant.insert("tool_ids".into(), serde_json::json!(["click"]));
    Method::IssueControlLease {
        request: IssueControlLeaseRequest {
            pending_call_registration: None,
            tenant: TENANT.into(),
            lease_id: lease_id.into(),
            kind: "browser.control".into(),
            grant,
            issued_at_ms,
            expires_at_ms,
            hard_expires_at_ms: expires_at_ms,
            idempotency_key: format!("issue:{lease_id}"),
        },
    }
}

fn control_lease_end(
    lease_id: &str,
    expected_revision: u64,
    to: medulla_work_types_orchestration::control_lease::ControlLeaseTarget,
) -> Method {
    use medulla_work_types_orchestration::control_lease::TransitionControlLeaseRequest;
    Method::TransitionControlLease {
        request: TransitionControlLeaseRequest {
            pending_call_consumption: None,
            tenant: TENANT.into(),
            lease_id: lease_id.into(),
            expected_revision,
            to,
            idempotency_key: format!("end:{lease_id}:{expected_revision}:{to:?}"),
            decided_by: String::new(),
        },
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R039.2
#[tokio::test]
async fn lease_consumption_expiry_through_signed_dispatch() {
    use medulla_work_types_orchestration::control_lease::{
        ControlLeaseIssueOutcome, ControlLeaseIssued, ControlLeaseStatus, ControlLeaseTarget,
        ControlLeaseTransition, ControlLeaseTransitionOutcome, ControlLeaseView,
    };
    let dir = temp_dir("medulla-lease-consumption-expiry");
    let concrete = Arc::new(RedbBackend::open(dir.clone(), 8192).expect("open redb backend"));
    let backend: Arc<dyn PersistenceBackend> = concrete.clone();
    let state = state_with(backend, dir.clone());
    let now_ms = now_secs() * 1000;
    let cases = [
        ("lease-live", now_ms - 1_000, now_ms + 600_000),
        ("lease-lapsed", now_ms - 2_000, now_ms - 1_000),
    ];
    for (index, (lease_id, issued, expires)) in cases.into_iter().enumerate() {
        let issued: ControlLeaseIssued = decode_json(
            &test_support::dispatch(
                &state,
                signed_request(
                    7000 + index as u64,
                    control_lease_issue(lease_id, issued, expires),
                    &format!("lease-issue-{lease_id}"),
                ),
            )
            .await,
            "IssueControlLease",
        );
        assert_eq!(issued.outcome, ControlLeaseIssueOutcome::Issued);
    }
    let get = |id: u64, lease_id: &'static str| {
        signed_request(
            id,
            Method::GetControlLease {
                tenant: TENANT.into(),
                lease_id: lease_id.into(),
            },
            &format!("lease-get-{id}"),
        )
    };

    let live: ControlLeaseTransition = decode_json(
        &test_support::dispatch(
            &state,
            signed_request(
                7100,
                control_lease_end("lease-live", 1, ControlLeaseTarget::Consumed),
                "lease-consume-live",
            ),
        )
        .await,
        "consume(live)",
    );
    assert_eq!(live.outcome, ControlLeaseTransitionOutcome::Applied);
    assert_eq!(live.lease.unwrap().status, ControlLeaseStatus::Consumed);

    let before: Option<ControlLeaseView> = decode_raw(
        &test_support::dispatch(&state, get(7200, "lease-lapsed")).await,
        "GetControlLease(before)",
    );
    let before = before.expect("lapsed lease is readable");
    let lapsed: ControlLeaseTransition = decode_json(
        &test_support::dispatch(
            &state,
            signed_request(
                7101,
                control_lease_end("lease-lapsed", 1, ControlLeaseTarget::Consumed),
                "lease-consume-lapsed",
            ),
        )
        .await,
        "consume(lapsed)",
    );
    assert_eq!(lapsed.outcome, ControlLeaseTransitionOutcome::Conflict);
    assert!(lapsed.changed_work_item_ids.is_empty());
    assert_eq!(lapsed.lease.as_ref(), Some(&before));
    let after: Option<ControlLeaseView> = decode_raw(
        &test_support::dispatch(&state, get(7201, "lease-lapsed")).await,
        "GetControlLease(after)",
    );
    assert_eq!(after, Some(before.clone()));
    assert_eq!(
        (after.unwrap().status, before.revision),
        (ControlLeaseStatus::Active, 1)
    );

    let revoked: ControlLeaseTransition = decode_json(
        &test_support::dispatch(
            &state,
            signed_request(
                7102,
                control_lease_end("lease-lapsed", 1, ControlLeaseTarget::Revoked),
                "lease-revoke-lapsed",
            ),
        )
        .await,
        "revoke(lapsed)",
    );
    assert_eq!(revoked.outcome, ControlLeaseTransitionOutcome::Applied);

    drop(state);
    concrete.shutdown();
    drop(concrete);
    let _ = std::fs::remove_dir_all(dir);
}

/// The served profile accepts only its own configured value, and a namespace keeps the
/// class it declared: redeclaring a durable namespace `ephemeral` is refused and its
/// rows stay readable (MEDULLA-DURABLE-KERNEL-R038.100).
// spec: MEDULLA-DURABLE-KERNEL-R038.100
#[cfg(feature = "kv")]
#[tokio::test]
async fn served_profile_keeps_declared_class_and_refuses_mismatch() {
    use clap::Parser;
    use medulla_protocol_types_result_contract::storage_wire::{KvEntry, KvNamespaceClass};
    use medulla_server::server_startup::{validate_deployment_profile, ServerArgs};
    use medulla_server_blob::kv::KvStateExt;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        args: ServerArgs,
    }
    let parse = |profile: Option<&str>| {
        let mut argv = vec!["medulla"];
        if let Some(profile) = profile {
            argv.extend(["--deployment-profile", profile]);
        }
        Cli::try_parse_from(argv).expect("server args").args
    };
    validate_deployment_profile(&parse(None)).expect("served is the default");
    validate_deployment_profile(&parse(Some("served"))).expect("served");
    let unknown = validate_deployment_profile(&parse(Some("cluster"))).unwrap_err();
    assert!(
        unknown
            .to_string()
            .starts_with("DEPLOYMENT_PROFILE_UNKNOWN: "),
        "{unknown}"
    );

    let dir = temp_dir("medulla-served-profile-kv");
    let concrete = Arc::new(RedbBackend::open(dir.clone(), 8192).expect("open redb backend"));
    let backend: Arc<dyn PersistenceBackend> = concrete.clone();
    let state = state_with(backend, dir.clone());
    let kv = Arc::new(medulla_server_blob::kv::KvStore::open(Some(&dir)).expect("kv store"));
    state.write().await.set_kv_store(Some(kv));

    let call = |id: u64, key: &str, method: Method| {
        let state = state.clone();
        let request = signed_request(id, method, key);
        async move { test_support::dispatch(&state, request).await }
    };
    let declared = call(
        1,
        "profile-declare",
        Method::KvDeclareNamespace {
            namespace: "ledger".into(),
            class: "sync".into(),
            shared: false,
        },
    )
    .await;
    let declared: KvNamespaceClass = decode_raw(&declared, "KvDeclareNamespace");
    assert_eq!(declared.class, "sync");
    let put = call(
        2,
        "profile-put",
        Method::KvPut {
            namespace: "ledger".into(),
            key: "k".into(),
            value: b"v".to_vec(),
            shared: false,
        },
    )
    .await;
    assert!(put.error.is_none(), "{:?}", put.error);
    let mismatch = call(
        3,
        "profile-mismatch",
        Method::KvDeclareNamespace {
            namespace: "ledger".into(),
            class: "ephemeral".into(),
            shared: false,
        },
    )
    .await;
    assert_eq!(mismatch.error.as_deref(), Some("DURABILITY_CLASS_MISMATCH"));
    let read = call(
        4,
        "profile-get",
        Method::KvGet {
            namespace: "ledger".into(),
            key: "k".into(),
            shared: false,
        },
    )
    .await;
    let entry: Option<KvEntry> = decode_raw(&read, "KvGet");
    assert_eq!(entry.map(|e| e.value), Some(b"v".to_vec()));
}
