//! MEDULLA-IDENTITY-R742: a WorkItem that names an agent-run delegation runs only while the
//! delegation is active. The request boundary refuses `DELEGATION_INVALID` for a revoked one,
//! for one of another tenant and for an id with no record, all alike (no oracle).

use super::*;
use medulla_protocol_types::protocol::Request;
use medulla_result_types::epistemic_operations::{
    RequestContext, RequestContextAuthenticationMethod, RequestContextSchemaVersion,
};
use medulla_server_identity::dispatch::identity_store::resolution_context::record_tenant;
use medulla_server_router_arms_request_boundary::dispatch::request_boundary::authorization::{
    check_work_item_start, DispatchAuthority,
};
use medulla_work_types_orchestration::native_control::{
    NativeControlSchemaVersion, SubmitWorkItemRequest,
};
use std::collections::BTreeMap;

const OWNER: &str = "usr:owner";
const DELEGATION: &str = "delegation:run-1";

fn admin() -> VerifiedRequestContext {
    context(BOOTSTRAP_PRINCIPAL, &[IDENTITY_ADMIN_SCOPE])
}

fn submit(tenant: &str, delegation_id: &str) -> Request {
    let context = RequestContext {
        schema_version: RequestContextSchemaVersion::V2,
        request_id: "req-1".to_string(),
        subject_id: OWNER.to_string(),
        tenant_id: tenant.to_string(),
        agent_id: OWNER.to_string(),
        scopes: Vec::new(),
        audience: "medulla-test".to_string(),
        authentication_method: RequestContextAuthenticationMethod::LocalProcess,
        policy_version: "policy-test".to_string(),
        graph: "__commons__".to_string(),
        placement_epoch: None,
        trace_id: "trace-1".to_string(),
        issued_at_ms: 1,
        expires_at_ms: 2,
    };
    let request = SubmitWorkItemRequest {
        child_input: None,
        conversation: None,
        run_id: None,
        workflow: None,
        submitter: None,
        schema_version: NativeControlSchemaVersion::V1,
        context,
        work_item_id: Some("wi-run-1".to_string()),
        idempotency_key: "key-1".to_string(),
        command_digest: "sha256:0".to_string(),
        kind: "agent_turn".to_string(),
        priority: 0,
        depends_on: Vec::new(),
        input_ref: "input-1".to_string(),
        policy_digest: "sha256:1".to_string(),
        catalog_digest: "sha256:2".to_string(),
        model_digest: "sha256:3".to_string(),
        max_attempts: 3,
        deadline_unix: None,
        metadata: BTreeMap::from([(
            "delegation_id".to_string(),
            serde_json::Value::String(delegation_id.to_string()),
        )]),
        provenance_refs: Vec::new(),
        max_tenant_in_flight: 0,
    };
    Request {
        id: 7,
        graph: "__commons__".to_string(),
        auth_token: String::new(),
        agent_id: Some(OWNER.to_string()),
        method: Method::SubmitWorkItem {
            request: Box::new(request),
        },
        trace_id: None,
    }
}

async fn gate(state: &Arc<RwLock<ServerState>>, request: &Request) -> Result<(), Box<Response>> {
    check_work_item_start(
        state,
        request,
        &context(OWNER, &[]),
        DispatchAuthority {
            state_machine_authorized: false,
            identity_bootstrap: false,
        },
    )
    .await
}

// spec: MEDULLA-IDENTITY-R742
#[tokio::test]
async fn a_work_item_under_a_revoked_a_foreign_or_an_unknown_delegation_is_refused() {
    let state = state();
    for (context, op) in [
        (broker(), initialize(PASSWORD)),
        (
            admin(),
            medulla_identity_core_types::identity_fixtures::identity::create_administrator_op(
                "owner", OWNER,
            ),
        ),
    ] {
        let response = send(&state, context, op).await;
        assert!(response.error.is_none(), "{:?}", response.error);
    }
    let tenant = record_tenant(
        &medulla_server_api_knob_config::server_context::ServerContext::fixture(),
        &context(OWNER, &[]),
    )
    .expect("verified tenant");
    let record = IdentityOp::Delegation(DelegationOp::Record {
        request: DelegationRecordWrite {
            work_item_id: DELEGATION.to_string(),
            record: DelegationRecord {
                tenant: tenant.clone(),
                principal: OWNER.to_string(),
                expires_at: medulla_kernel::kernel::dispatch_support::authoritative_now_ms()
                    + 3_600_000,
                kind: DelegationKind::AgentRun,
                run_id: Some("run-1".to_string()),
                agent: None,
                operations: [IDENTITY_ADMIN_SCOPE.to_string()].into_iter().collect(),
                ..DelegationRecord::default()
            },
        },
    });
    let written = send(&state, admin(), record).await;
    assert!(written.error.is_none(), "{:?}", written.error);

    assert!(gate(&state, &submit(&tenant, DELEGATION)).await.is_ok());

    let revoked = send(
        &state,
        admin(),
        IdentityOp::Delegation(DelegationOp::Revoke {
            request: ObjectRef {
                id: DELEGATION.to_string(),
            },
        }),
    )
    .await;
    assert!(revoked.error.is_none(), "{:?}", revoked.error);
    // The one that was revoked, one of another tenant, an id with no record and an empty one: the
    // same refusal, so it tells nothing of what is recorded.
    for (tenant, id) in [
        (tenant.as_str(), DELEGATION),
        ("tenant-foreign", DELEGATION),
        (tenant.as_str(), "delegation:no-such"),
        (tenant.as_str(), ""),
    ] {
        let refused = gate(&state, &submit(tenant, id)).await;
        let refused = refused.expect_err("the item is refused");
        assert_eq!(
            refused.refusal_text().as_deref(),
            Some("DELEGATION_INVALID: the agent-run delegation is not active"),
            "{tenant} {id}: {refused:?}"
        );
    }

    // A value that is no text names no record either, and an item that names nothing goes on.
    let mut request = submit(&tenant, DELEGATION);
    let Method::SubmitWorkItem { request: item } = &mut request.method else {
        unreachable!("a submit");
    };
    item.metadata
        .insert("delegation_id".to_string(), serde_json::json!(7));
    assert!(gate(&state, &request).await.is_err());
    let Method::SubmitWorkItem { request: item } = &mut request.method else {
        unreachable!("a submit");
    };
    item.metadata.clear();
    assert!(gate(&state, &request).await.is_ok());
}

/// A signed host request that names `delegation_id`, with the claims of `base` otherwise.
fn claiming(base: &VerifiedRequestContext, delegation_id: &str) -> VerifiedRequestContext {
    let mut claims = base.claims().clone();
    claims.delegation_id = Some(delegation_id.to_string());
    VerifiedRequestContext::from_verified_claims(claims, "idem-delegated".to_string())
}

// spec: MEDULLA-IDENTITY-R744
#[tokio::test]
async fn an_envelope_naming_a_delegation_runs_as_its_principal_bounded_to_its_operations() {
    use medulla_server_router_arms_request_boundary::dispatch::request_boundary::delegated_actor::{
        resolve_delegated_actor, DELEGATE_SCOPE,
    };
    let state = state();
    for (context, op) in [
        (broker(), initialize(PASSWORD)),
        (
            admin(),
            medulla_identity_core_types::identity_fixtures::identity::create_administrator_op(
                "owner", OWNER,
            ),
        ),
    ] {
        let response = send(&state, context, op).await;
        assert!(response.error.is_none(), "{:?}", response.error);
    }
    let tenant = record_tenant(
        &medulla_server_api_knob_config::server_context::ServerContext::fixture(),
        &context(OWNER, &[]),
    )
    .expect("verified tenant");
    let written = send(
        &state,
        admin(),
        IdentityOp::Delegation(DelegationOp::Record {
            request: DelegationRecordWrite {
                work_item_id: DELEGATION.to_string(),
                record: DelegationRecord {
                    tenant: tenant.clone(),
                    principal: OWNER.to_string(),
                    expires_at: medulla_kernel::kernel::dispatch_support::authoritative_now_ms()
                        + 3_600_000,
                    kind: DelegationKind::AgentRun,
                    run_id: Some("run-1".to_string()),
                    agent: None,
                    operations: [IDENTITY_ADMIN_SCOPE.to_string()].into_iter().collect(),
                    ..DelegationRecord::default()
                },
            },
        }),
    )
    .await;
    assert!(written.error.is_none(), "{:?}", written.error);
    let request = submit(&tenant, DELEGATION);
    let host = context("svc:host", &[DELEGATE_SCOPE, "graph:read"]);

    // A request that names no delegation is unchanged.
    let plain = resolve_delegated_actor(&state, &request, host.clone())
        .await
        .expect("no claim, no change");
    assert_eq!(plain.principal(), "svc:host");
    assert!(plain.acting_host().is_none());

    // A host without the delegation scope is refused like one that names no known delegation.
    let weak = claiming(&context("svc:weak", &["graph:read"]), DELEGATION);
    let denied = resolve_delegated_actor(&state, &request, weak)
        .await
        .expect_err("the host needs identity:delegate");
    let denied = denied.error.unwrap_or_default();

    let dir = tempfile::tempdir().unwrap();
    let store = medulla_persistence::redb_backend::RedbBackend::open(
        dir.path().to_string_lossy().into_owned(),
        16,
    );
    state.write().await.persistence = Some(Arc::new(store.unwrap()));

    // The claim runs the request as the principal, bounded to the delegation's operations.
    let acting = resolve_delegated_actor(&state, &request, claiming(&host, DELEGATION))
        .await
        .expect("an active delegation names its principal");
    assert_eq!(acting.principal(), OWNER);
    assert_eq!(acting.agent_id(), OWNER);
    assert_eq!(acting.tenant(), host.tenant());
    assert!(acting.allows_method(IDENTITY_ADMIN_SCOPE, true));
    assert!(
        !acting.allows_method("graph:read", false),
        "the host's own scopes do not carry over"
    );
    let recorded = acting.acting_host().expect("the host is recorded");
    assert_eq!(
        (recorded.principal.as_str(), recorded.agent_id.as_str()),
        ("svc:host", "svc:host")
    );

    // MEDULLA-IDENTITY-R760.29: what the request was admitted on is asked again at its commit.
    let rights = medulla_server_api::request_scope::admitted_rights(
        &state,
        acting.agent_id(),
        Some(&acting),
    )
    .await
    .expect("the engine has a policy store");
    assert_eq!(rights.still_stand(), Ok(()));

    // The audit chain holds who acted for whom: the reservation and the outcome.
    let written = std::time::Duration::from_secs(20);
    assert!(medulla_persistence::read_audit::settle(written).await);
    let chain = medulla_store::redb_store::read_audit_chain_scope(host.tenant(), "__commons__");
    let persistence = state.read().await.persistence.clone().unwrap();
    let page = medulla_persistence::AsRedb::as_redb(&*persistence)
        .unwrap()
        .audit_list(chain.as_str(), host.tenant(), None, None, None, 10)
        .await
        .unwrap();
    assert_eq!(page.records.len(), 2, "{page:?}");
    for (record, status) in page.records.iter().zip(["reserved", "ok"]) {
        let line = &record.event_line;
        assert!(line.contains("|op=delegated_acting|"), "{line}");
        assert!(line.contains(&acting.principal_persistence_id()), "{line}");
        assert!(line.contains(&format!("|status={status}|")), "{line}");
    }
    // Every way the delegation is unusable refuses the same text.
    let same = |response: Box<Response>| response.error.unwrap_or_default();
    let unknown = same(
        resolve_delegated_actor(&state, &request, claiming(&host, "delegation:no-such"))
            .await
            .expect_err("no such record"),
    );
    assert!(unknown.starts_with("DELEGATION_INVALID"), "{unknown}");
    assert_eq!(denied, unknown, "without the scope it is not told apart");
    let foreign = {
        let mut claims = host.claims().clone();
        claims.tenant = "tenant-foreign".to_string();
        claims.delegation_id = Some(DELEGATION.to_string());
        let foreign = VerifiedRequestContext::from_verified_claims(claims, "idem-foreign".into());
        same(
            resolve_delegated_actor(&state, &request, foreign)
                .await
                .expect_err("another tenant's record is absent"),
        )
    };
    assert_eq!(foreign, unknown);
    let revoked = send(
        &state,
        admin(),
        IdentityOp::Delegation(DelegationOp::Revoke {
            request: ObjectRef {
                id: DELEGATION.to_string(),
            },
        }),
    )
    .await;
    assert!(revoked.error.is_none(), "{:?}", revoked.error);
    let lapsed = same(
        resolve_delegated_actor(&state, &request, claiming(&host, DELEGATION))
            .await
            .expect_err("a revoked delegation is unusable"),
    );
    assert_eq!(lapsed, unknown);
    let waited = rights.still_stand().expect_err("the delegation is revoked");
    assert_eq!(
        Response::err(request.id, waited).error,
        Some(unknown),
        "a write that waited meets the revocation with the same refusal"
    );
}

/// The rights of `session` and of a delegation of its own hold together, whatever each names.
// spec: MEDULLA-IDENTITY-R744
#[test]
fn a_delegation_of_its_own_only_takes_rights_away_from_a_session() {
    let actions = [
        "graph:read",
        "graph:write",
        "node:write",
        "analytics:worker",
        "admin:backup",
        "source:read",
        "identity:admin",
        "kg:read",
        "kg:write",
        "kg:admin",
        "marking:secret",
        "agent:component-read",
    ];
    let lists: [&[&str]; 9] = [
        &["*"],
        &["kg:admin"],
        &["kg:read"],
        &["kg:read", "kg:write"],
        &["graph:*", "marking:secret"],
        &["graph:read"],
        &["node:write", "identity:admin"],
        &["security:bootstrap"],
        &[],
    ];
    for session in lists {
        for operations in lists {
            let whole = context(OWNER, session);
            let named: Vec<String> = operations.iter().map(|op| op.to_string()).collect();
            let run = whole
                .narrowed_to_delegation(&named, Some("run-1".into()), Some("agent:a".into()))
                .expect("a session of its own");
            let bounds = context(OWNER, operations);
            let case = format!("{session:?} under {operations:?}");
            for action in actions {
                for mutates in [false, true] {
                    assert_eq!(
                        run.allows_method(action, mutates),
                        whole.allows_method(action, mutates)
                            && bounds.allows_method(action, mutates),
                        "{case}: {action} {mutates}"
                    );
                }
                assert_eq!(
                    run.allows_action(action),
                    whole.allows_action(action) && bounds.allows_action(action),
                    "{case}: {action}"
                );
            }
            // The scope of an administrator is a name until the engine gives the person the
            // capability, and then the session itself holds it.
            let of_an_administrator = whole.clone().judged(|_| true);
            for scope in &run.claims().scopes {
                assert!(
                    of_an_administrator.allows_action(scope),
                    "{case} adds {scope}"
                );
            }
            let markings = |context: &VerifiedRequestContext| {
                medulla_graph_core::rls::markings_of_scopes(&context.claims().scopes)
            };
            assert_eq!(markings(&run), markings(&whole), "{case}");
            assert!(!run.allows_identity_bootstrap(), "{case}");
            assert_eq!(
                (run.principal(), run.agent_id(), run.tenant(), run.roles()),
                (
                    whole.principal(),
                    whole.agent_id(),
                    whole.tenant(),
                    whole.roles()
                )
            );
            assert!(run.narrowed_to_delegation(&named, None, None).is_none());
        }
    }
}

// spec: MEDULLA-IDENTITY-R744
#[tokio::test]
async fn a_session_names_a_delegation_of_its_own_without_the_scope_for_others() {
    use medulla_server_router_arms_request_boundary::dispatch::request_boundary::delegated_actor::resolve_delegated_actor;
    let state = state();
    let owner = medulla_identity_core_types::identity_fixtures::identity::create_administrator_op(
        "owner", OWNER,
    );
    for (context, op) in [(broker(), initialize(PASSWORD)), (admin(), owner)] {
        let response = send(&state, context, op).await;
        assert!(response.error.is_none(), "{:?}", response.error);
    }
    let tenant = record_tenant(
        &medulla_server_api_knob_config::server_context::ServerContext::fixture(),
        &context(OWNER, &[]),
    )
    .expect("verified tenant");
    let record = |id: &str, agent: &str| {
        IdentityOp::Delegation(DelegationOp::Record {
            request: DelegationRecordWrite {
                work_item_id: id.to_string(),
                record: DelegationRecord {
                    tenant: tenant.clone(),
                    principal: OWNER.to_string(),
                    expires_at: medulla_kernel::kernel::dispatch_support::authoritative_now_ms()
                        + 60_000,
                    kind: DelegationKind::AgentRun,
                    run_id: Some("run-1".to_string()),
                    agent: Some(agent.to_string()),
                    operations: [IDENTITY_ADMIN_SCOPE.to_string()].into_iter().collect(),
                    ..DelegationRecord::default()
                },
            },
        })
    };
    let written = send(&state, admin(), record(DELEGATION, "agent:notes")).await;
    assert!(written.error.is_none(), "{:?}", written.error);
    let request = submit(&tenant, DELEGATION);

    let session = context(OWNER, &[IDENTITY_ADMIN_SCOPE, "graph:read"]);
    let run = resolve_delegated_actor(&state, &request, claiming(&session, DELEGATION))
        .await
        .expect("its own delegation");
    let named = run.acting_host().and_then(|host| host.run.clone());
    let named = named.expect("the run is named");
    assert_eq!(
        (named.run_id.as_str(), named.agent.as_deref()),
        ("run-1", Some("agent:notes")),
        "both come from the record"
    );
    assert!(run.allows_method(IDENTITY_ADMIN_SCOPE, true));
    assert!(!run.allows_method("graph:read", false));

    // A session with fewer rights than its delegation gets none of them.
    let reader = context(OWNER, &["graph:read"]);
    let weak = resolve_delegated_actor(&state, &request, claiming(&reader, DELEGATION))
        .await
        .expect("its own delegation");
    assert!(!weak.allows_method(IDENTITY_ADMIN_SCOPE, true));
    assert!(weak.claims().scopes.is_empty());

    // The agent of a recorded run does not change, and a run records no delegation of its own.
    let again = send(&state, admin(), record(DELEGATION, "agent:other")).await;
    assert!(again.error.is_some());
    let own = send(&state, run, record("delegation:run-2", "agent:other")).await;
    assert!(
        own.error.is_some(),
        "a run gives itself no other delegation"
    );
}
