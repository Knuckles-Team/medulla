//! Enforce the deploy's per-principal control-lease kind allowlist
//! ([`ControlLeaseKindPolicy`], operator ruling 2026-09-24) on both native
//! lease writes, in their handler, before they reach the WorkItem kernel.
//! Dispatch has already checked the caller's `lease:write` scope and bound
//! the body tenant to the verified carrier; this only narrows.
//!
//! The policy comes from `MEDULLA_CONTROL_LEASE_KIND_POLICY_JSON`,
//! read once. Unset means no principal is restricted. A malformed value
//! refuses every control-lease write in this process (fail closed) rather
//! than dropping the restriction.
//!
//! An issue names its kind. A transition does not, so the stored lease is
//! read; its kind is immutable after issue, so the read cannot race a change
//! of kind; under raft it runs after the placement-leader check, so the read
//! is the leader's. A lease that is not visible refuses before dispatch: a
//! concurrent issue must not supply an unapproved kind after this lookup.

#[cfg(feature = "redb")]
use medulla_persistence::AsRedb;
use std::sync::OnceLock;

use medulla_work_types_orchestration::control_lease::ControlLeaseKindPolicy;

use super::HandleContext;
use medulla_isolation::isolation::IsolationLayer;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_auth::access::served_admission::admit_served_method;
use medulla_server_auth::access::served_admission::ServedMethodAdmission;

const POLICY_ENV: &str = "MEDULLA_CONTROL_LEASE_KIND_POLICY_JSON";

fn load_policy(raw: Option<String>) -> Result<ControlLeaseKindPolicy, String> {
    raw.map_or_else(
        || Ok(ControlLeaseKindPolicy::default()),
        |raw| ControlLeaseKindPolicy::from_json(&raw),
    )
}

fn policy() -> &'static Result<ControlLeaseKindPolicy, String> {
    static POLICY: OnceLock<Result<ControlLeaseKindPolicy, String>> = OnceLock::new();
    POLICY.get_or_init(|| load_policy(std::env::var(POLICY_ENV).ok()))
}

/// The lease a write targets: its kind when the request names it, else the
/// tenant and id to look it up by.
enum LeaseTarget<'a> {
    Kind(&'a str),
    Stored { tenant: &'a str, lease_id: &'a str },
}

fn lease_target(method: &Method) -> Option<LeaseTarget<'_>> {
    match method {
        Method::IssueHostStartGrant { .. } => Some(LeaseTarget::Kind(
            medulla_work_types_orchestration::host_start::HOST_START_KIND,
        )),
        Method::ApproveSourceQuery { .. } => Some(LeaseTarget::Kind(
            medulla_work_types_orchestration::source_query_approval::SOURCE_QUERY_APPROVAL_KIND,
        )),
        Method::IssueControlLease { request } => Some(LeaseTarget::Kind(&request.kind)),
        Method::TransitionControlLease { request } => Some(LeaseTarget::Stored {
            tenant: &request.tenant,
            lease_id: &request.lease_id,
        }),
        _ => None,
    }
}

async fn stored_kind(
    ctx: &HandleContext<'_>,
    tenant: &str,
    lease_id: &str,
) -> Result<Option<String>, String> {
    let backend = ctx
        .persistence
        .as_ref()
        .and_then(|backend| backend.as_redb())
        .ok_or_else(|| "control lease writes require the redb persistence backend".to_string())?;
    let graph = medulla_kernel::persist::sanitize(ctx.graph_name);
    Ok(backend
        .read_control_lease(&graph, tenant, lease_id)
        .await?
        .map(|lease| lease.kind))
}

async fn check(
    ctx: &HandleContext<'_>,
    policy: &ControlLeaseKindPolicy,
    target: LeaseTarget<'_>,
) -> Result<Option<ServedMethodAdmission>, String> {
    let kind = match target {
        LeaseTarget::Kind(kind) => Some(kind.to_owned()),
        LeaseTarget::Stored { tenant, lease_id } => stored_kind(ctx, tenant, lease_id).await?,
    };
    check_resolved_kind(
        &ctx.isolation,
        ctx.verified_context,
        policy,
        kind.as_deref(),
    )
}

fn check_resolved_kind(
    isolation: &IsolationLayer,
    verified: &medulla_server_api_knob_config::authority_context::VerifiedRequestContext,
    policy: &ControlLeaseKindPolicy,
    kind: Option<&str>,
) -> Result<Option<ServedMethodAdmission>, String> {
    // Never dispatch after an absent lookup: an issue could race that read and
    // create a kind for which this caller has not been authorized.
    let kind = kind.ok_or("ACCESS_DENIED: control lease target unavailable before transition")?;
    let admission = require_pending_work_authority(isolation, kind, verified)?;
    policy.require(verified.agent_id(), kind)?;
    Ok(admission)
}

/// A pending-call lease also mutates a WorkItem; lease-write alone is
/// insufficient. This seam's path does not reach `dispatch_inner`, so the
/// write admits through the one chain (MEDULLA-IDENTITY-R764.3): the chain's
/// typed refusal is the only decision, the chain records the refusal exactly
/// as the protocol path does, and the handler holds the admission token the
/// chain minted across the commit. A non-pending-call kind admits no token.
fn require_pending_work_authority(
    isolation: &IsolationLayer,
    kind: &str,
    verified: &medulla_server_api_knob_config::authority_context::VerifiedRequestContext,
) -> Result<Option<ServedMethodAdmission>, String> {
    if kind == medulla_work_types_orchestration::control_lease::PENDING_CALL_KIND {
        let admission =
            admit_served_method(isolation, verified, "work:write", true).map_err(|_| {
                "ACCESS_DENIED: pending-call storage requires work:write authority".to_string()
            })?;
        return Ok(Some(admission));
    }
    Ok(None)
}

/// The paired storage primitive has no served authority composition yet.
fn refuse_paired_plan(req_id: u64, method: &Method) -> Option<Response> {
    let paired = match method {
        Method::IssueControlLease { request } => request
            .pending_call_registration
            .as_ref()
            .is_some_and(|pending| pending.plan.is_some()),
        Method::TransitionControlLease { request } => request
            .pending_call_consumption
            .as_ref()
            .is_some_and(|pending| pending.plan.is_some()),
        _ => false,
    };
    paired.then(|| {
        Response::err(
            req_id,
            "METHOD_NOT_YET_SERVED: ControlLease.pending_call.plan has no served authority \
             composition",
        )
    })
}

/// `Err(refusal)` when the verified principal may not write this lease;
/// `Ok(admission)` carries the one chain's token for a pending-call kind
/// (MEDULLA-IDENTITY-R764.3), which the handler holds across the commit.
pub(super) async fn refuse_unpermitted_lease_kind(
    ctx: &HandleContext<'_>,
    method: &Method,
) -> Result<Option<ServedMethodAdmission>, Response> {
    if matches!(method, Method::IssueHostStartGrant { .. }) {
        if let Err(denied) = require_host_start_issuer(ctx.verified_context) {
            return Err(denied_response(ctx.req_id, denied));
        }
    }
    if let Some(refusal) = refuse_paired_plan(ctx.req_id, method) {
        return Err(refusal);
    }
    let Some(target) = lease_target(method) else {
        return Ok(None);
    };
    let outcome = match policy() {
        Ok(policy) => check(ctx, policy, target).await,
        Err(error) => Err(format!("ACCESS_DENIED: {error}")),
    };
    match outcome {
        Ok(admission) => Ok(admission),
        Err(denied) => Err(denied_response(ctx.req_id, denied)),
    }
}

// A generic aggregate, wildcard, or lease-writing grant cannot mint issuer records.
fn require_host_start_issuer(
    verified: &medulla_server_api_knob_config::authority_context::VerifiedRequestContext,
) -> Result<(), String> {
    if !verified
        .claims()
        .scopes
        .iter()
        .any(|scope| scope == medulla_work_types_orchestration::host_start::HOST_START_ISSUE_SCOPE)
    {
        return Err("ACCESS_DENIED: host-start issuance requires exact host:issue-start".into());
    }
    Ok(())
}

fn denied_response(req_id: u64, denied: String) -> Response {
    medulla_kernel::metrics::process().access_denied();
    Response::err(req_id, denied)
}

#[cfg(test)]
mod tests {
    use super::load_policy;

    #[test]
    fn host_issuer_requires_dedicated_scope_not_generic_or_wildcard_authority() {
        use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
        for scope in ["lease:write", "kg:write", "kg:admin", "host:*", "*"] {
            let verified = VerifiedRequestContext::verified_for_test_with_scopes(
                "issuer",
                "tenant-a",
                &[scope],
            );
            assert!(super::require_host_start_issuer(&verified).is_err());
        }
        let verified = VerifiedRequestContext::verified_for_test_with_scopes(
            "issuer",
            "tenant-a",
            &["host:issue-start"],
        );
        assert!(super::require_host_start_issuer(&verified).is_ok());
    }

    #[test]
    fn an_unset_policy_restricts_nobody_and_a_malformed_one_fails_closed() {
        let unset = load_policy(None).expect("unset is the empty policy");
        assert!(!unset.restricts("service:graph-os"));
        assert!(load_policy(Some("{not json".to_string())).is_err());
        let set = load_policy(Some(
            r#"{"service:graph-os": ["finance.order-proposal"]}"#.into(),
        ))
        .expect("well-formed");
        assert!(set.permits("service:graph-os", "finance.order-proposal"));
        assert!(!set.permits("service:graph-os", "rbac.elevation"));
    }

    // spec: MEDULLA-DURABLE-KERNEL-R039.3
    #[test]
    fn lease_write_alone_cannot_change_pending_work_item_state() {
        use medulla_isolation::isolation::IsolationLayer;
        use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
        use medulla_work_types_orchestration::control_lease::PENDING_CALL_KIND;
        let isolation = IsolationLayer::new();
        let lease_only = VerifiedRequestContext::verified_for_test_with_scopes(
            "worker-a",
            "tenant-a",
            &["lease:write"],
        );
        assert!(
            super::require_pending_work_authority(&isolation, PENDING_CALL_KIND, &lease_only)
                .is_err()
        );
        assert!(
            super::require_pending_work_authority(&isolation, "browser.control", &lease_only)
                .is_ok()
        );
        let both = VerifiedRequestContext::verified_for_test_with_scopes(
            "worker-a",
            "tenant-a",
            &["lease:write", "work:write"],
        );
        assert!(
            super::require_pending_work_authority(&isolation, PENDING_CALL_KIND, &both).is_ok()
        );
    }

    // spec: MEDULLA-IDENTITY-R764.3
    #[test]
    fn the_pending_call_seam_refuses_through_the_one_chain() {
        use medulla_isolation::isolation::IsolationLayer;
        use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
        use medulla_work_types_orchestration::control_lease::PENDING_CALL_KIND;
        let isolation = IsolationLayer::new();
        // A caller holding no authority at all: the shape a surface's refusal
        // test drives the chain with.
        let scopeless =
            VerifiedRequestContext::verified_for_test_with_scopes("worker-a", "tenant-a", &[]);

        // The pending-call lease write refuses through the one chain with the
        // seam's wire text.
        let error =
            super::require_pending_work_authority(&isolation, PENDING_CALL_KIND, &scopeless)
                .expect_err("a caller holding no work:write authority is refused");
        assert_eq!(
            error,
            "ACCESS_DENIED: pending-call storage requires work:write authority"
        );

        // The chain's typed reason for the same caller and method is the
        // protocol path's ledger-step text, verbatim.
        let refusal = medulla_server_auth::access::served_admission::admit_served_method(
            &isolation,
            &scopeless,
            "work:write",
            true,
        )
        .unwrap_err();
        assert_eq!(
            refusal.message("work:write"),
            "ACCESS_DENIED: verified request context lacks required scope 'work:write'"
        );

        // A holder of the scope is admitted: the seam's executor holds the
        // admission token the chain minted across the commit.
        let holder = VerifiedRequestContext::verified_for_test_with_scopes(
            "worker-a",
            "tenant-a",
            &["work:write"],
        );
        let admission =
            super::require_pending_work_authority(&isolation, PENDING_CALL_KIND, &holder)
                .expect("the chain admits the scope holder")
                .expect("the pending-call kind mints the chain's token");
        assert_eq!(admission.action(), "work:write");
        assert!(admission.mutates());
        // A non-pending-call kind admits no token: the chain is not consulted.
        assert!(
            super::require_pending_work_authority(&isolation, "browser.control", &scopeless)
                .expect("a non-pending-call kind is not refused by this seam")
                .is_none()
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R039.3
    #[test]
    fn absent_lookup_returns_a_terminal_refusal_before_any_later_registration() {
        use medulla_isolation::isolation::IsolationLayer;
        use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
        use medulla_work_types_orchestration::control_lease::{
            ControlLeaseKindPolicy, PENDING_CALL_KIND,
        };
        let isolation = IsolationLayer::new();
        let verified = VerifiedRequestContext::verified_for_test_with_scopes(
            "worker-a",
            "tenant-a",
            &["lease:write", "work:write"],
        );
        let policy = ControlLeaseKindPolicy::default();
        let absent = super::check_resolved_kind(&isolation, &verified, &policy, None);
        let stop_dispatch = absent.err().map(|denied| super::denied_response(1, denied));
        // This is the handler's terminal-response boundary, not a concurrent
        // storage test: a later lookup cannot replace the already made refusal.
        assert!(stop_dispatch.is_some());
        assert!(super::check_resolved_kind(
            &isolation,
            &verified,
            &policy,
            Some(PENDING_CALL_KIND)
        )
        .is_ok());
        assert!(stop_dispatch.is_some());
    }
    // spec: MEDULLA-DURABLE-KERNEL-R039.4, MEDULLA-DURABLE-KERNEL-R039.4.1
    #[test]
    fn paired_storage_is_unavailable_on_both_served_writes() {
        use medulla_protocol_types::protocol::Method;
        use serde_json::json;
        let plan = json!({"lease_id":"plan-a", "expected_revision":1,
            "expected_kind":"configured.plan", "expected_grant":{}});
        let work = json!({"work_item_id":"work-a", "expected_revision":1,
            "expected_metadata":{}});
        for paired in [false, true] {
            let mut registration = json!({"work_item":work,
                "expected_lease":{"worker_ref":"worker-a","lease_epoch":1,"fencing_token":1}});
            let mut consumption = json!({"work_item":work,"expected_grant":{}});
            if paired {
                registration["plan"] = plan.clone();
                consumption["plan"] = plan.clone();
            }
            let issue = Method::IssueControlLease {
                request: serde_json::from_value(json!({
                    "tenant":"tenant-a","lease_id":"pending-a","kind":"work_item.pending_call",
                    "grant":{},"issued_at_ms":1000,"expires_at_ms":2000,"hard_expires_at_ms":2000,
                    "idempotency_key":"issue-a","pending_call_registration":registration
                }))
                .unwrap(),
            };
            let consume = Method::TransitionControlLease {
                request: serde_json::from_value(json!({
                    "tenant":"tenant-a","lease_id":"pending-a","expected_revision":1,
                    "to":"consumed","idempotency_key":"consume-a",
                    "pending_call_consumption":consumption
                }))
                .unwrap(),
            };
            for method in [issue, consume] {
                let refusal = super::refuse_paired_plan(7, &method);
                assert_eq!(refusal.is_some(), paired);
                if let Some(response) = refusal {
                    assert_eq!(response.id, 7);
                    assert!(response
                        .refusal_text()
                        .unwrap()
                        .starts_with("METHOD_NOT_YET_SERVED:"));
                }
            }
        }
    }
}
