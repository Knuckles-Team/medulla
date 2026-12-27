//! The served `DecisionLog` `PolicyActivation` op (MEDULLA-ORCH-VOCAB-R806): a review is
//! recorded against the indexed candidates, and an activation names the receipt it rests on.
//! A receipt no review holds, another repository's and another tenant's all refuse before the
//! pointer moves.

use medulla_decision_run_types::decision::statistical::log::DecisionLogOp;
use medulla_decision_run_types::decision::statistical::retrieval::{
    LearningRecorded, LearningWrite,
};
use medulla_h_decide::decide::stat_test_support::{decode, Harness, TENANT};
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_types::policy_document::{PolicyActivated, PolicyBinding, PolicyChange, PolicyReview};
use medulla_types_contract::contract::Digest256;
use serde_json::json;

const OTHER_TENANT: &str = "tenant-other";
/// The graph the served harness registers and the review is recorded in: the registered
/// commons graph constant, not a literal.
const GRAPH: &str = medulla_identity_core_types_relations::tenancy::COMMONS_GRAPH;
const REPO: &str = "org/repo";
const PATH: &str = ".specify/memory/constitution.md";
const SCOPE: &str = "https://example.invalid/class/Repo";

fn sha256_hex(text: &str) -> String {
    Digest256::sha256(text.as_bytes()).to_hex()
}

async fn dispatch_as(h: &Harness, tenant: &str, method: Method) -> Response {
    dispatch_by(h, tenant, "decider", method).await
}

async fn dispatch_by(h: &Harness, tenant: &str, caller: &str, method: Method) -> Response {
    let method = rmp_serde::from_slice(&rmp_serde::to_vec_named(&method).unwrap()).unwrap();
    Box::pin(
        medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
            &h.state,
            Request {
                id: 806,
                graph: GRAPH.into(),
                auth_token: String::new(),
                agent_id: Some(caller.into()),
                method,
                trace_id: None,
            },
            session(
                caller,
                tenant,
                &[
                    "kg:read",
                    "kg:write",
                    "agent:decision-write",
                    "agent:decision-read",
                    // The activation moves a champion pointer (R130).
                    "admin:decision-head",
                ],
            ),
        ),
    )
    .await
}

/// The session of a person, who is its own agent; `decider` is an agent of another principal.
fn session(caller: &str, tenant: &str, scopes: &[&str]) -> VerifiedRequestContext {
    if caller == "decider" {
        return VerifiedRequestContext::verified_for_test_with_scopes_unique(
            caller, tenant, scopes,
        );
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let attempt = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    VerifiedRequestContext::from_verified_claims(
        medulla_identity_core_types::acl::RequestContextClaims {
            principal: caller.to_string(),
            tenant: tenant.to_string(),
            audience: "medulla".to_string(),
            agent_id: caller.to_string(),
            roles: Vec::new(),
            scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
            policy_version: "policy-test".to_string(),
            delegation: Vec::new(),
            node: None,
            priority: None,
            delegation_id: None,
        },
        format!("test:{caller}:{attempt}"),
    )
}

/// Record `review` as `caller`.
async fn record(h: &Harness, caller: &str, review: &PolicyReview) -> Response {
    let op = DecisionLogOp::Learn {
        tenant_id: TENANT.to_string(),
        write: LearningWrite::RecordPolicyReview {
            graph: GRAPH.to_string(),
            review: Box::new(review.clone()),
        },
    };
    dispatch_by(h, TENANT, caller, Method::DecisionLog { op: Box::new(op) }).await
}

/// Index one candidate node of the set `set` into the request graph.
async fn put_candidate(h: &Harness, rule: &str, set: &str) {
    let properties = json!({
        "type": "PolicyCandidate",
        "tenant_id": TENANT,
        "repo": REPO,
        "path": PATH,
        "status": "proposed",
        "rule_id": format!("policy-{rule}"),
        "scope": SCOPE,
        "severity": "block",
        "clause_digest": sha256_hex(rule),
        "candidate_set_digest": set,
        "commit": "c0ffee",
        "blob_digest": "ab".repeat(32),
        "start_line": 3,
        "end_line": 3,
        "grammar_revision": 1,
    });
    let response = dispatch_as(
        h,
        TENANT,
        Method::AddNode {
            node_id: format!("policycandidate:{REPO}:policy-{rule}"),
            properties_msgpack: rmp_serde::to_vec_named(&properties).unwrap(),
        },
    )
    .await;
    assert!(response.error.is_none(), "seed {rule}: {response:?}");
}

fn review(set: &str, seed: &str, expected: Option<&str>, reviewer: &str) -> PolicyReview {
    PolicyReview {
        binding: PolicyBinding {
            repository: REPO.to_string(),
            path: PATH.to_string(),
            commit: "c0ffee".to_string(),
            blob_digest: "ab".repeat(32),
            candidate_set_digest: set.to_string(),
            review_receipt_digest: format!("sha256:{}", sha256_hex(seed)),
            // The generation of no invariants: the digest of the empty text.
            invariant_generation: format!("sha256:{}", sha256_hex("")),
            expected_policy_revision: expected.map(str::to_string),
        },
        author: "alice".to_string(),
        reviewer: reviewer.to_string(),
    }
}

async fn log(h: &Harness, tenant: &str, op: DecisionLogOp) -> Response {
    dispatch_as(h, tenant, Method::DecisionLog { op: Box::new(op) }).await
}

fn activation(tenant: &str, change: PolicyChange, source: &str, receipt: &str) -> DecisionLogOp {
    DecisionLogOp::PolicyActivation {
        tenant_id: tenant.to_string(),
        change,
        source: source.to_string(),
        receipt_digest: receipt.to_string(),
    }
}

// spec: MEDULLA-ORCH-VOCAB-R806
#[tokio::test]
async fn activation_requires_a_matching_receipt() {
    let h = Harness::with_isolation(ServerState::test_isolation_for(
        ["decider", "alice", "bob"].map(str::to_string),
    ))
    .await;
    let set = {
        let mut digests = [sha256_hex("no-secrets"), sha256_hex("no-force-push")];
        digests.sort();
        sha256_hex(&digests.join("\n"))
    };
    put_candidate(&h, "no-secrets", &set).await;
    put_candidate(&h, "no-force-push", &set).await;
    let reviewed = review(&set, "served", None, "bob");
    let receipt = reviewed.binding.review_receipt_digest.clone();

    // No review holds the receipt: the activation refuses and nothing moves.
    let missing: Result<PolicyActivated, String> = decode(
        log(
            &h,
            TENANT,
            activation(TENANT, PolicyChange::Create, REPO, &receipt),
        )
        .await,
    );
    let missing = missing.unwrap_err();
    assert!(missing.starts_with("POLICY_REVIEW_MISSING"), "{missing}");

    // An agent reviews nothing, and nobody reviews in the name of somebody else.
    for caller in ["decider", "alice"] {
        let refused = record(&h, caller, &reviewed).await;
        let text = refused.refusal_text().unwrap_or_default();
        assert!(text.starts_with("ACCESS_DENIED"), "{caller}: {refused:?}");
    }

    // The review is recorded once against the indexed candidates.
    let recorded: LearningRecorded =
        decode(record(&h, "bob", &reviewed).await).expect("the review records");
    assert!(matches!(recorded, LearningRecorded::PolicyReview(_)));

    // Another tenant holds no such receipt; another repository's source does not match it;
    // a create that names a replaced revision, and an update that names none, are refused.
    let foreign: Result<PolicyActivated, String> = decode(
        log(
            &h,
            OTHER_TENANT,
            activation(OTHER_TENANT, PolicyChange::Create, REPO, &receipt),
        )
        .await,
    );
    assert!(foreign.unwrap_err().starts_with("POLICY_REVIEW_MISSING"));
    let wrong_source: Result<PolicyActivated, String> = decode(
        log(
            &h,
            TENANT,
            activation(TENANT, PolicyChange::Create, "org/other", &receipt),
        )
        .await,
    );
    assert!(wrong_source
        .unwrap_err()
        .starts_with("POLICY_REVIEW_MISMATCH"));
    let update_without_revision: Result<PolicyActivated, String> = decode(
        log(
            &h,
            TENANT,
            activation(TENANT, PolicyChange::Update, REPO, &receipt),
        )
        .await,
    );
    assert!(update_without_revision
        .unwrap_err()
        .starts_with("POLICY_REVIEW_MISMATCH"));

    // The matching receipt activates the set.
    let activated: PolicyActivated = decode(
        log(
            &h,
            TENANT,
            activation(TENANT, PolicyChange::Create, REPO, &receipt),
        )
        .await,
    )
    .expect("the reviewed set activates");
    assert_eq!(activated.scope_ref, format!("policy:{REPO}"));
    assert_eq!(
        activated.revision.as_deref(),
        Some(format!("policyset:{set}").as_str())
    );
    assert_eq!(activated.entities.len(), 2);
    assert!(activated.entities.iter().all(|entity| entity
        .entity_id
        .starts_with(&format!("policycandidate:{REPO}:"))));

    // A review by the author alone is not recorded as an approval the gate admits.
    let selfie = review(&set, "self", Some(&format!("policyset:{set}")), "alice");
    let _: LearningRecorded =
        decode(record(&h, "alice", &selfie).await).expect("the review records");
    let refused: Result<PolicyActivated, String> = decode(
        log(
            &h,
            TENANT,
            activation(
                TENANT,
                PolicyChange::Update,
                REPO,
                &selfie.binding.review_receipt_digest,
            ),
        )
        .await,
    );
    assert!(refused.unwrap_err().starts_with("REVIEW_NOT_INDEPENDENT"));

    // Retiring the active set withdraws it, behind a review made against that revision.
    let retiring = review(&set, "retire", Some(&format!("policyset:{set}")), "bob");
    let _: LearningRecorded =
        decode(record(&h, "bob", &retiring).await).expect("the review records");
    let retired: PolicyActivated = decode(
        log(
            &h,
            TENANT,
            activation(
                TENANT,
                PolicyChange::Retire,
                REPO,
                &retiring.binding.review_receipt_digest,
            ),
        )
        .await,
    )
    .expect("the active set retires");
    assert_eq!(retired.revision, None);
}
