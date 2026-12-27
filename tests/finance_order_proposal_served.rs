//! MEDULLA-FINANCE-PRIMITIVES-R015.1.1 to R015.1.3 and R010.2: the served order
//! proposal door (`FinanceOrderStage`, `FinanceOrderPromote`) and the limit
//! verification (`FinanceOrderLimitCheck`) through the real signed `dispatch`
//! surface. Digests are computed here with the same domain-separated helper the
//! engine seals with; refusals are asserted by their wire code and by an unchanged
//! node count.
#![cfg(all(
    feature = "server",
    feature = "security",
    feature = "finance",
    feature = "decide",
    feature = "shacl"
))]

use crate::common;
use crate::test_support;

use std::collections::BTreeMap;

use medulla_finance_market::market::digest;
use medulla_finance_types::finance_order::{
    EvidenceRef, FinanceOrder, GateReceipt, OrderLimitCheckResult, OrderPromoteRequest,
    OrderPromoteResult, OrderProposalSnapshot, OrderStageResult, TradingPolicy,
    ORDER_PAYLOAD_SCHEMA_ID, ORDER_PAYLOAD_SCHEMA_REVISION,
};
use medulla_finance_types::wire_finance::{
    FinanceRecord, FinanceRecordKind, FINANCE_V1_SCHEMA_VERSION,
};
use medulla_identity_core_types::acl::RequestContextClaims;
use medulla_persistence_catalog_ledgers::decision_record::tests as decision_fixture;
use medulla_persistence_catalog_ledgers::decision_record::DecisionRecordExt;
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::{GraphType, Response, ResultPayload};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const SECRET: &str = "medulla-fin-order-proposal-secret";
const TENANT: &str = "integration-test-tenant";
const GRAPH: &str = "fin-order";
const POLICY_ID: &str = "pol1";
const EVIDENCE: &str = "finance:TradingPolicy:pol1";

fn turtle(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Designated by the policy, and never the sender of a request.
const ABSENT_APPROVER: &str = "alice";

fn risk_limits() -> Value {
    json!([
        {"id": "qty", "metric": "position_size", "bound": 1000, "scope": "AAPL"},
        {"id": "notional", "metric": "position_size", "bound": 500000, "scope": "AAPL:notional"}
    ])
}

fn leverage_limits(approvers: &[&str]) -> Value {
    json!([{"instrument_id": "AAPL", "approvers": approvers, "cfd_unavailable_us_retail": true}])
}

fn policy_of(approvers: &[&str]) -> TradingPolicy {
    TradingPolicy {
        tenant_id: TENANT.to_string(),
        revision: 3,
        leverage_limits: leverage_limits(approvers),
        risk_limits: risk_limits(),
        designated_approvers: approvers.iter().map(ToString::to_string).collect(),
    }
}

fn policy_digest_of(approvers: &[&str]) -> String {
    digest::of_json("finance.trading_policy.v1", &policy_of(approvers))
}

fn policy_digest() -> String {
    policy_digest_of(&[common::TEST_AGENT, ABSENT_APPROVER])
}

/// The DecisionRecord committed under the test tenant that every staged snapshot binds.
#[derive(Clone)]
struct Decision {
    id: String,
    revision: u64,
    digest: String,
}

fn snapshot(
    decision: &Decision,
    revision: u64,
    predecessor: Option<&str>,
    order: &FinanceOrder,
) -> OrderProposalSnapshot {
    let bytes = serde_json::to_vec(order).unwrap();
    OrderProposalSnapshot {
        tenant_id: TENANT.to_string(),
        proposal_id: "prop1".to_string(),
        revision,
        predecessor_digest: predecessor.map(str::to_string),
        decision_id: decision.id.clone(),
        decision_revision: decision.revision,
        decision_digest: decision.digest.clone(),
        payload_schema_id: ORDER_PAYLOAD_SCHEMA_ID.to_string(),
        payload_schema_revision: ORDER_PAYLOAD_SCHEMA_REVISION.to_string(),
        payload_sha256: format!("sha256:{}", hex::encode(Sha256::digest(&bytes))),
        canonical_payload_bytes: bytes,
        policy_id: POLICY_ID.to_string(),
        policy_revision: 3,
        policy_digest: policy_digest(),
        evidence_refs: vec![EvidenceRef {
            owner_requirement_id: "MEDULLA-DECISION-ENGINE-R019".to_string(),
            record_id: EVIDENCE.to_string(),
            revision: 1,
            digest: "sha256:ev".to_string(),
        }],
    }
}

fn order(quantity: i64, notional: i64) -> FinanceOrder {
    FinanceOrder {
        instrument_id: "AAPL".to_string(),
        signed_quantity: quantity,
        notional,
    }
}

fn seal(snapshot: &OrderProposalSnapshot) -> String {
    digest::of_json("finance.order_proposal_snapshot.v1", snapshot)
}

/// Commit a real DecisionRecord under the test tenant through the agent library's commit path,
/// so a promote rechecks a decision that exists, at its revision and digest.
async fn commit_decision(state: &test_support::SharedState) -> Decision {
    let store = state.write().await.ensure_agent_library().unwrap();
    decision_fixture::seed_library(&store, TENANT);
    let record = decision_fixture::decided(&store, TENANT).record;
    let catalog_digest = record.inputs.catalog_digest.clone();
    let committed = store
        .commit_decision_record(
            decision_fixture::commit_context(&store, TENANT, "order-decision", 1),
            &record,
            &catalog_digest,
            (None, &|_: &str| true),
        )
        .expect("the decision record commits under the test tenant");
    Decision {
        id: record.record_id.clone(),
        revision: committed.result.component.entry_revision,
        digest: record.record_digest.clone(),
    }
}

struct Served {
    state: test_support::SharedState,
    next_id: u64,
    decision: Decision,
}

impl Served {
    async fn new() -> Self {
        let mut served = Self::without_policy().await;
        served
            .put_policy(&[common::TEST_AGENT, ABSENT_APPROVER])
            .await;
        served
    }

    async fn without_policy() -> Self {
        common::configure_authority();
        let state = test_support::durable_state(SECRET, common::current_isolation());
        let decision = commit_decision(&state).await;
        let mut served = Self {
            state,
            next_id: 1,
            decision,
        };
        let created = served
            .call(Method::CreateGraph {
                graph_name: GRAPH.to_string(),
                graph_type: GraphType::Global,
            })
            .await;
        assert!(created.error.is_none(), "{:?}", created.error_detail);
        served
    }

    async fn call(&mut self, method: Method) -> Response {
        self.next_id += 1;
        test_support::dispatch(
            &self.state,
            test_support::request(SECRET, self.next_id, GRAPH, method),
        )
        .await
    }

    async fn put_policy(&mut self, approvers: &[&str]) {
        let fields: BTreeMap<String, String> = [
            ("tradingPolicyRevision", turtle("3")),
            (
                "tradingPolicyLeverageLimits",
                turtle(&leverage_limits(approvers).to_string()),
            ),
            (
                "tradingPolicyRiskLimits",
                turtle(&risk_limits().to_string()),
            ),
            (
                "tradingPolicyApprovers",
                turtle(&json!(approvers).to_string()),
            ),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect();
        let response = self
            .call(Method::FinanceRecordPut {
                kind: FinanceRecordKind::TradingPolicy,
                schema_version: FINANCE_V1_SCHEMA_VERSION.to_string(),
                record: FinanceRecord {
                    record_id: POLICY_ID.to_string(),
                    tenant: TENANT.to_string(),
                    fields,
                },
                expected_head: None,
            })
            .await;
        assert!(response.error.is_none(), "{:?}", response.error_detail);
    }

    async fn stage(
        &mut self,
        snapshot: OrderProposalSnapshot,
        head_revision: Option<u64>,
        head_digest: Option<&str>,
    ) -> Response {
        self.call(Method::FinanceOrderStage {
            snapshot: Box::new(snapshot),
            expected_head_revision: head_revision,
            expected_head_digest: head_digest.map(str::to_string),
        })
        .await
    }

    /// [`Self::promote`] in the session `context` states.
    async fn promote_as(
        &mut self,
        context: RequestContextClaims,
        request: OrderPromoteRequest,
    ) -> Response {
        self.next_id += 1;
        let method = Method::FinanceOrderPromote {
            request: Box::new(request),
        };
        test_support::dispatch(
            &self.state,
            common::signed_request_with_context(SECRET, self.next_id, GRAPH, context, method),
        )
        .await
    }

    async fn promote(&mut self, request: OrderPromoteRequest) -> Response {
        self.call(Method::FinanceOrderPromote {
            request: Box::new(request),
        })
        .await
    }

    async fn nodes(&mut self) -> String {
        format!("{:?}", self.call(Method::NodeCount).await.result)
    }

    async fn orders(&mut self) -> String {
        let response = self
            .call(Method::GetNodesByLabel {
                label: "Order".into(),
                after: None,
                limit: 100,
            })
            .await;
        assert!(response.error.is_none(), "{:?}", response.error_detail);
        format!("{:?}", response.result)
    }

    async fn refused(&mut self, response: Response, code: &str, before: &str) {
        let detail = response.error_detail.clone().unwrap_or_default();
        // The served refusal carries its registered code in `error` and its prose in
        // `error_detail`; the code is not repeated inside the detail.
        assert!(
            response.error.as_deref() == Some(code) || detail.contains(code),
            "expected {code}, got {:?}: {detail}",
            response.error
        );
        assert_eq!(self.nodes().await, before, "{code} must write nothing");
    }
}

fn body<T: serde::de::DeserializeOwned>(response: &Response) -> T {
    let value = match response.result.as_ref() {
        Some(ResultPayload::Json(value)) => value.clone(),
        Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice(bytes).expect("msgpack result"),
        other => panic!(
            "expected a body, got {other:?} / {:?}",
            response.error_detail
        ),
    };
    serde_json::from_value(value).expect("typed body")
}

fn manifest_digest(ids: &[&str]) -> String {
    let ids: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
    digest::of_json("finance.gate_manifest.v1", &ids)
}

fn promote_request(
    revision: u64,
    snapshot_digest: &str,
    expected: Option<u64>,
) -> OrderPromoteRequest {
    OrderPromoteRequest {
        tenant_id: TENANT.to_string(),
        proposal_id: "prop1".to_string(),
        candidate_revision: revision,
        snapshot_digest: snapshot_digest.to_string(),
        expected_promoted_revision: expected,
        required_gate_manifest_digest: manifest_digest(&["risk", "compliance"]),
        manifest_gate_ids: vec!["risk".to_string(), "compliance".to_string()],
        gate_receipts: ["risk", "compliance"]
            .iter()
            .map(|gate| GateReceipt {
                gate_id: gate.to_string(),
                gate_revision: 1,
                candidate_digest: snapshot_digest.to_string(),
                pass_fail: true,
                evidence_digest: format!("sha256:{gate}"),
            })
            .collect(),
        approver: Some(common::TEST_AGENT.to_string()),
        veto_reason: None,
    }
}

// spec: MEDULLA-FINANCE-PRIMITIVES-R015.1.1
#[tokio::test]
async fn stage_revision_chain_and_refusals() {
    let mut served = Served::new().await;
    let first = snapshot(&served.decision, 1, None, &order(100, 20_000));
    let staged = served.stage(first.clone(), None, None).await;
    assert!(staged.error.is_none(), "{:?}", staged.error_detail);
    let result: OrderStageResult = body(&staged);
    assert_eq!(result.state, "staged");
    assert_eq!((result.revision, result.predecessor_digest), (1, None));
    assert_eq!(result.snapshot_digest, seal(&first));
    let read = served
        .call(Method::GetNodeProperties {
            node_id: "finance:OrderProposalSnapshot:prop1:1".to_string(),
        })
        .await;
    assert!(read.error.is_none() && !format!("{:?}", read.result).contains("Null"));

    let second = snapshot(
        &served.decision,
        2,
        Some(&seal(&first)),
        &order(120, 24_000),
    );
    let staged = served
        .stage(second.clone(), Some(1), Some(&seal(&first)))
        .await;
    assert!(staged.error.is_none(), "{:?}", staged.error_detail);
    assert_eq!(
        body::<OrderStageResult>(&staged).predecessor_digest,
        Some(seal(&first))
    );

    let count = served.nodes().await;
    let retry = served
        .stage(second.clone(), Some(1), Some(&seal(&first)))
        .await;
    assert!(retry.error.is_none(), "{:?}", retry.error_detail);
    assert_eq!(
        served.nodes().await,
        count,
        "an equal retry writes nothing new"
    );

    let other_bytes = snapshot(
        &served.decision,
        2,
        Some(&seal(&first)),
        &order(121, 24_100),
    );
    let response = served
        .stage(other_bytes, Some(1), Some(&seal(&first)))
        .await;
    served
        .refused(response, "PROPOSAL_REVISION_CONFLICT", &count)
        .await;
    let third = snapshot(
        &served.decision,
        3,
        Some(&seal(&second)),
        &order(130, 26_000),
    );
    let response = served
        .stage(third.clone(), Some(1), Some(&seal(&first)))
        .await;
    served
        .refused(response, "PROPOSAL_HEAD_STALE", &count)
        .await;
    let mut tampered = third.clone();
    tampered.payload_sha256 = "sha256:00".to_string();
    let response = served.stage(tampered, Some(2), Some(&seal(&second))).await;
    served
        .refused(response, "PROPOSAL_HASH_MISMATCH", &count)
        .await;
    let mut noncanonical = third.clone();
    noncanonical.canonical_payload_bytes =
        b"{ \"instrument_id\":\"AAPL\", \"signed_quantity\":130, \"notional\":26000 }".to_vec();
    noncanonical.payload_sha256 = format!(
        "sha256:{}",
        hex::encode(Sha256::digest(&noncanonical.canonical_payload_bytes))
    );
    let response = served
        .stage(noncanonical, Some(2), Some(&seal(&second)))
        .await;
    served
        .refused(response, "PROPOSAL_HASH_MISMATCH", &count)
        .await;
    let mut no_evidence = third.clone();
    no_evidence.evidence_refs[0].record_id = "finance:Nothing:x".to_string();
    let response = served
        .stage(no_evidence, Some(2), Some(&seal(&second)))
        .await;
    served
        .refused(response, "PROPOSAL_EVIDENCE_MISSING", &count)
        .await;
    let mut foreign = third;
    foreign.tenant_id = "another-tenant".to_string();
    let response = served.stage(foreign, Some(2), Some(&seal(&second))).await;
    served.refused(response, "ACCESS_DENIED", &count).await;
}

// spec: MEDULLA-FINANCE-PRIMITIVES-R010.2
#[tokio::test]
async fn breaching_order_abstains_and_stage_writes_nothing() {
    let mut served = Served::new().await;
    let breaching = snapshot(&served.decision, 1, None, &order(-1500, 900_000));
    let checked = served
        .call(Method::FinanceOrderLimitCheck {
            proposal: Box::new(breaching.clone()),
        })
        .await;
    let verdict: OrderLimitCheckResult = body(&checked);
    assert_eq!(verdict.outcome, "Abstained");
    let rules: Vec<(&str, i64, i64)> = verdict
        .reasons
        .iter()
        .map(|r| (r.rule_id.as_str(), r.observed, r.bound))
        .collect();
    assert_eq!(rules, [("qty", 1500, 1000), ("notional", 900_000, 500_000)]);
    let before = served.nodes().await;
    let response = served.stage(breaching, None, None).await;
    served
        .refused(response, "ORDER_LIMIT_BREACH", &before)
        .await;
    let probe = snapshot(&served.decision, 1, None, &order(10, 2_000));
    let passing = served
        .call(Method::FinanceOrderLimitCheck {
            proposal: Box::new(probe),
        })
        .await;
    assert_eq!(body::<OrderLimitCheckResult>(&passing).outcome, "Passed");
}

// spec: MEDULLA-FINANCE-PRIMITIVES-R015.1.2
#[tokio::test]
async fn promote_refuses_each_case_without_writes() {
    let mut served = Served::new().await;
    let first = snapshot(&served.decision, 1, None, &order(100, 20_000));
    let digest_1 = seal(&first);
    assert!(served.stage(first, None, None).await.error.is_none());
    let before = served.nodes().await;

    let mut vetoed = promote_request(1, &digest_1, None);
    vetoed.veto_reason = Some("hook veto".to_string());
    let response = served.promote(vetoed).await;
    served
        .refused(response, "ORDER_PROMOTION_VETOED", &before)
        .await;
    let response = served
        .promote(promote_request(1, "sha256:other", None))
        .await;
    served
        .refused(response, "PROMOTE_EVIDENCE_MISMATCH", &before)
        .await;
    let response = served.promote(promote_request(1, &digest_1, Some(4))).await;
    served
        .refused(response, "PROMOTE_HEAD_STALE", &before)
        .await;
    let mut no_manifest = promote_request(1, &digest_1, None);
    no_manifest.manifest_gate_ids.clear();
    let response = served.promote(no_manifest).await;
    served
        .refused(response, "PROMOTE_GATE_UNAVAILABLE", &before)
        .await;
    let mut missing_receipt = promote_request(1, &digest_1, None);
    missing_receipt.gate_receipts.pop();
    let response = served.promote(missing_receipt).await;
    served
        .refused(response, "PROMOTE_GATE_UNAVAILABLE", &before)
        .await;
    let mut incomplete = promote_request(1, &digest_1, None);
    incomplete.gate_receipts[0].candidate_digest = "sha256:elsewhere".to_string();
    let response = served.promote(incomplete).await;
    served
        .refused(response, "PROMOTE_RECEIPT_INCOMPLETE", &before)
        .await;
    let mut failing = promote_request(1, &digest_1, None);
    failing.gate_receipts[1].pass_fail = false;
    let response = served.promote(failing).await;
    served
        .refused(response, "PROMOTE_GATE_FAILED", &before)
        .await;
    // The policy designates this one, too, but somebody else sends the request.
    let mut borrowed = promote_request(1, &digest_1, None);
    borrowed.approver = Some(ABSENT_APPROVER.to_string());
    let response = served.promote(borrowed).await;
    served
        .refused(response, "ORDER_PROMOTION_VETOED", &before)
        .await;
    let mut stranger = promote_request(1, &digest_1, None);
    stranger.approver = Some("mallory".to_string());
    let response = served.promote(stranger).await;
    served
        .refused(response, "ORDER_PROMOTION_VETOED", &before)
        .await;

    let promoted = served.promote(promote_request(1, &digest_1, None)).await;
    assert!(promoted.error.is_none(), "{:?}", promoted.error_detail);
    let result: OrderPromoteResult = body(&promoted);
    assert_eq!(result.receipt.snapshot_digest, digest_1);
    assert_eq!(result.receipt.policy_digest, policy_digest());
    let after = served.nodes().await;
    let response = served.promote(promote_request(1, &digest_1, None)).await;
    served.refused(response, "PROMOTE_HEAD_STALE", &after).await;
}

// spec: MEDULLA-FINANCE-PRIMITIVES-R015.1.2, MEDULLA-IDENTITY-R760.36, MEDULLA-IDENTITY-R760.39
#[tokio::test]
async fn an_order_is_released_by_a_designated_person_who_holds_the_right() {
    const RIGHT: &str = "finance:approve-live-order";
    let mut served = Served::without_policy().await;
    let mut first = snapshot(&served.decision, 1, None, &order(100, 20_000));
    first.policy_digest = policy_digest_of(&[ABSENT_APPROVER]);
    let digest_1 = seal(&first);
    served.put_policy(&[ABSENT_APPROVER]).await;
    let staged = served.stage(first, None, None).await;
    assert!(staged.error.is_none(), "{:?}", staged.error_detail);
    let before = served.nodes().await;
    let ask = || promote_request(1, &digest_1, None);
    let with = |scopes: &[&str]| {
        let scopes = scopes.iter().map(|scope| scope.to_string()).collect();
        common::context_with_scopes(common::TEST_AGENT, scopes)
    };

    // The right alone releases nothing: the policy designates somebody else.
    let response = served.promote_as(with(&[RIGHT]), ask()).await;
    served
        .refused(response, "ORDER_PROMOTION_VETOED", &before)
        .await;

    let mut served = Served::new().await;
    let first = snapshot(&served.decision, 1, None, &order(100, 20_000));
    let digest_1 = seal(&first);
    assert!(served.stage(first, None, None).await.error.is_none());
    let before = served.nodes().await;
    let ask = || promote_request(1, &digest_1, None);
    // The designation alone releases nothing, whatever else the person may do.
    let ordinary = with(&["kg:read", "kg:write", "kg:admin"]);
    let response = served.promote_as(ordinary, ask()).await;
    served.refused(response, RIGHT, &before).await;
    // A run on behalf of the designated person is not that person.
    let mut run = with(&["*"]);
    run.delegation = vec![common::TEST_AGENT.to_string(), "agent:run".to_string()];
    let response = served.promote_as(run, ask()).await;
    assert!(response.error.is_some());
    assert_eq!(served.nodes().await, before);
    // Both together release it.
    let response = served.promote_as(with(&[RIGHT]), ask()).await;
    assert!(response.error.is_none(), "{:?}", response.error_detail);
}

// spec: MEDULLA-FINANCE-PRIMITIVES-R015.1.2
#[tokio::test]
async fn an_order_without_a_stored_policy_is_not_released() {
    let mut served = Served::without_policy().await;
    let first = snapshot(&served.decision, 1, None, &order(100, 20_000));
    let digest_1 = seal(&first);
    let before = served.nodes().await;
    // Without a policy no revision is staged, so none is there to release.
    let response = served.stage(first, None, None).await;
    served
        .refused(response, "TRADING_POLICY_MISSING", &before)
        .await;
    let response = served.promote(promote_request(1, &digest_1, None)).await;
    assert!(response.error.is_some());
    assert_eq!(served.nodes().await, before);
}

// spec: MEDULLA-FINANCE-PRIMITIVES-R015.1.3
#[tokio::test]
async fn admission_receipt_is_atomic_and_effect_free() {
    let mut served = Served::new().await;
    let first = snapshot(&served.decision, 1, None, &order(100, 20_000));
    let digest_1 = seal(&first);
    assert!(served.stage(first, None, None).await.error.is_none());
    let before = served.orders().await;
    let promoted = served.promote(promote_request(1, &digest_1, None)).await;
    assert!(promoted.error.is_none(), "{:?}", promoted.error_detail);
    let result: OrderPromoteResult = body(&promoted);
    assert_eq!(result.receipt_id, "finance:OrderAdmissionReceipt:prop1:1");
    for node in [
        "finance:OrderAdmissionReceipt:prop1:1",
        "finance:OrderPromotion:prop1",
    ] {
        let read = served
            .call(Method::GetNodeProperties {
                node_id: node.to_string(),
            })
            .await;
        assert!(
            read.error.is_none() && !format!("{:?}", read.result).contains("Null"),
            "{node}"
        );
    }
    assert_eq!(
        served.orders().await,
        before,
        "admission creates no order record"
    );
    // A sealed receipt is read-only: re-creating it with other content is refused.
    let overwrite = served
        .call(Method::AddNode {
            node_id: "finance:OrderAdmissionReceipt:prop1:1".to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&json!({
                "type": "OrderAdmissionReceipt", "receiptDigest": "sha256:forged"
            }))
            .unwrap(),
        })
        .await;
    assert!(overwrite.error.is_some());
}

// spec: MEDULLA-FINANCE-PRIMITIVES-R015.1.4
#[tokio::test]
async fn promoted_receipt_reads_back_and_an_unpromoted_proposal_is_not_found() {
    let mut served = Served::new().await;
    let first = snapshot(&served.decision, 1, None, &order(100, 20_000));
    let digest_1 = seal(&first);
    assert!(served.stage(first, None, None).await.error.is_none());
    let read_request = |proposal_id: &str| Method::FinanceOrderReceiptGet {
        request: Box::new(
            medulla_finance_types::finance_order::OrderReceiptGetRequest {
                proposal_id: proposal_id.to_string(),
            },
        ),
    };
    let before_promotion = served.call(read_request("prop1")).await;
    assert!(
        before_promotion.error.as_deref() == Some("ORDER_RECEIPT_NOT_FOUND"),
        "{:?}",
        before_promotion.error_detail
    );
    let promoted = served.promote(promote_request(1, &digest_1, None)).await;
    assert!(promoted.error.is_none(), "{:?}", promoted.error_detail);
    let written: OrderPromoteResult = body(&promoted);
    let read = served.call(read_request("prop1")).await;
    assert!(read.error.is_none(), "{:?}", read.error_detail);
    let answered: OrderPromoteResult = body(&read);
    assert_eq!(answered, written);
    let unknown = served.call(read_request("nope")).await;
    assert_eq!(unknown.error.as_deref(), Some("ORDER_RECEIPT_NOT_FOUND"));
}
