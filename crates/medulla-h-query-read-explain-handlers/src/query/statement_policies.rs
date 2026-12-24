//! The query policies of a tenant, bound to a read of its graph (MEDULLA-FEDERATED-QUERY-R706).
//!
//! `Uql`, `Sql`, `Sparql` and `UnifiedQuery`, and every read that runs one of them for a caller
//! (a knowledge stream, a retrieval round, a question in words), take the mask, row filter and
//! shape policies from here or load them the same way. The policies come from the whole graph: a
//! policy the caller does not see still applies to it.

use std::sync::Arc;

use medulla_exec_incremental::exec::PlanCtx;
use medulla_exec_incremental::policy_mask::{
    load_policy_set, PolicyEvaluation, PolicyEvaluationLog, PolicySet, QUERY_POLICY_LABEL,
};
use medulla_graph_core::graph::GraphCore;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;

/// The policies one read is held to, whom they judge, and the records of their evaluation.
pub struct StatementPolicies {
    set: PolicySet,
    principal: String,
    log: Arc<PolicyEvaluationLog>,
}

/// The tenant whose policies hold for a read: the scope of the verified carrier, which every
/// verified writer stamps on the node it creates, else the name of the graph.
pub fn policy_tenant(authority: Option<&GraphReadAuthority>, graph_name: &str) -> String {
    authority.and_then(GraphReadAuthority::carrier).map_or_else(
        || graph_name.to_owned(),
        |carrier| carrier.tenant_scope().to_owned(),
    )
}

impl StatementPolicies {
    /// The policies of the tenant in `core`, the complete graph; `None` when it holds none. A
    /// malformed record refuses the read.
    pub fn of(
        core: &GraphCore,
        authority: Option<&GraphReadAuthority>,
        graph_name: &str,
        principal: &str,
    ) -> Result<Option<Self>, String> {
        // Reading the set decodes every row, so a graph without a policy is told by its index.
        if core.get_nodes_by_label(QUERY_POLICY_LABEL, 1).is_empty() {
            return Ok(None);
        }
        let tenant = policy_tenant(authority, graph_name);
        let set = load_policy_set(&tenant, &core.analysis_snapshot())
            .map_err(|error| error.to_string())?;
        Ok(Some(Self {
            set,
            principal: principal.to_owned(),
            log: Arc::default(),
        }))
    }

    /// Run `read` with the policies bound to `ctx`.
    pub fn bound<T>(&self, ctx: &PlanCtx<'_>, read: impl FnOnce(&PlanCtx<'_>) -> T) -> T {
        read(
            &ctx.clone()
                .with_policies(&self.set)
                .with_principal(&self.principal)
                .with_policy_audit(&*self.log),
        )
    }

    /// Where the evaluations are recorded, one per shape policy run
    /// (MEDULLA-FEDERATED-QUERY-R706.11).
    pub fn log(&self) -> Arc<PolicyEvaluationLog> {
        Arc::clone(&self.log)
    }

    /// `query` with the masks and row filters in it, and the shape policies its result is held
    /// to (MEDULLA-FEDERATED-QUERY-R706.3, R706.12).
    pub fn govern_sql(
        self,
        query: &str,
    ) -> Result<(String, Option<super::sql_read::SqlShapeGate>), String> {
        let (query, _applied) = medulla_exec_incremental::policy_mask::sql_read_rewrite(
            query,
            &self.set,
            &medulla_exec_incremental::policy_mask::PrincipalRef::from(self.principal.as_str()),
        )?;
        let gate = self
            .set
            .has_shapes()
            .then_some(super::sql_read::SqlShapeGate {
                principal: self.principal,
                policies: self.set,
                log: self.log,
            });
        Ok((query, gate))
    }
}

impl super::segment_filter::ReadScope {
    /// Append the records of `log`, whether the read was answered or refused
    /// (MEDULLA-FEDERATED-QUERY-R706.11).
    pub fn audit_policy_log(
        &self,
        req_id: u64,
        log: Option<&Arc<PolicyEvaluationLog>>,
    ) -> Result<(), medulla_types_contract::contract::ServerErrorCode> {
        let records: Vec<PolicyEvaluation> = log.map(|log| log.take()).unwrap_or_default();
        records
            .iter()
            .try_for_each(|record| self.audit_policy_evaluation(req_id, record))
    }
}
