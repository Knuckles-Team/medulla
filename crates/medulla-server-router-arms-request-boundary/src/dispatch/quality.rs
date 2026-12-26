//! `Method::QualityRulePut` (MEDULLA-UNIFIED-DATA-PLANE-R762.3).
//!
//! The handler reads the verified tenant and agent from the request carrier (never from
//! the body), validates and compiles the rule with `put_quality_rule`, and commits the
//! one tenant-private `QualityRule` node as ONE `BatchUpdate` through the ordinary graph
//! gateway (`dispatch_graph_op`), the same path the incident writes take, so the write
//! is ACL-checked, durable, audited and CDC-emitted. A refused rule commits nothing.

use std::sync::Arc;

use medulla_h_jobs_executor_quality::quality_rule::put_quality_rule;
use medulla_kernel::kernel::dispatch_support::{with_marked_row_work, MarkedRowWork};
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::result_contract::ingestion::QualityRulePut as QualityRulePutResult;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_graph::dispatch::graph_pipeline::dispatch_graph_op;
use medulla_server_graph_request_boundary::dispatch::shared::typed_response;
use tokio::sync::RwLock;
use {
    medulla_catalog_source_types::quality::QualityRule,
    medulla_catalog_source_types::quality::QualityRuleReceipt,
};

/// Who asked, and which graph holds the rule.
pub struct QualityTarget<'a> {
    pub graph: &'a str,
    pub req_id: u64,
    pub caller: Option<&'a str>,
    pub verified: &'a VerifiedRequestContext,
}

/// `QualityRulePut`: store one rule in the caller's tenant, approved by the caller.
pub async fn handle_quality_rule_put(
    state: &Arc<RwLock<ServerState>>,
    target: QualityTarget<'_>,
    rule: QualityRule,
) -> Response {
    let result = put(state, &target, &rule).await;
    typed_response::<QualityRulePutResult>(target.req_id, result)
}

async fn put(
    state: &Arc<RwLock<ServerState>>,
    target: &QualityTarget<'_>,
    rule: &QualityRule,
) -> Result<QualityRuleReceipt, String> {
    let tenant = target.verified.tenant();
    if tenant.trim().is_empty() {
        return Err(
            medulla_types_contract::contract::ServerErrorCode::TenantScopeRequired
                .as_str()
                .to_string(),
        );
    }
    let (operations, receipt) = put_quality_rule(rule, tenant, target.verified.agent_id())
        .map_err(|refusal| refusal.to_string())?;
    let operations_msgpack = rmp_serde::to_vec_named(&operations)
        .map_err(|_| "quality rule batch encoding failed".to_string())?;
    // Only this operation approves a rule, in the name of its caller (MEDULLA-TYPED-PACKS-R802.12).
    let response = with_marked_row_work(
        MarkedRowWork::ReviewRecord,
        dispatch_graph_op(
            state,
            target.graph,
            target.req_id,
            target.caller,
            target.verified,
            Method::BatchUpdate { operations_msgpack },
        ),
    )
    .await;
    if let Some(refusal) = response.refusal_text() {
        return Err(refusal);
    }
    Ok(receipt)
}
