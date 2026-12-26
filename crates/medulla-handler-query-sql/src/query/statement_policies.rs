//! The query policies of a tenant, bound to a read of its graph (MEDULLA-FEDERATED-QUERY-R706).
//!
//! `Uql`, `Sql`, `Sparql` and `UnifiedQuery`, and every read that runs one of them for a caller
//! (a knowledge stream, a retrieval round, a question in words), take the mask, row filter and
//! shape policies from here or load them the same way. The policies come from the whole graph: a
//! policy the caller does not see still applies to it.

use std::sync::Arc;

use medulla_exec_incremental::exec::PlanCtx;
use medulla_exec_incremental::policy_doors;
use medulla_exec_incremental::policy_mask::{
    MaskMethod, PolicyEvaluation, PolicyEvaluationLog, PolicySet,
};
use medulla_graph_core::graph::GraphCore;
use medulla_server_request_context::carrier::GraphReadAuthority;
use medulla_sql_lang::sql::governed_read::{governed_read, ColumnMask, ReadRules, ReadStatement};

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
        let tenant = policy_tenant(authority, graph_name);
        let set =
            policy_doors::stored_policies(core, &tenant).map_err(|error| error.to_string())?;
        Ok(set.map(|set| Self {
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

    /// `query` as a read that keeps the masks and row filters, and the shape policies its result is
    /// held to (MEDULLA-FEDERATED-QUERY-R706.3, R706.12). A statement in another form than the one the
    /// policies can be written into is refused (MEDULLA-FEDERATED-QUERY-R706.13); `tables` tells a
    /// view, which reads other columns than it names.
    pub fn govern_sql(
        self,
        query: &str,
        tables: &medulla_table_store::tables::TableStore,
    ) -> Result<(ReadStatement, Option<super::sql_read::SqlShapeGate>), String> {
        if !self.set.binds(&self.principal) {
            return Ok((ReadStatement::Text(query.to_owned()), None));
        }
        let refuse = |why: &str| format!("{}: {why}", policy_doors::UNSUPPORTED);
        let mask = |column: &str| {
            let mask = self.set.binding_mask(column, &self.principal)?;
            Some(match mask.method {
                MaskMethod::Null => ColumnMask::Null,
                MaskMethod::Redact => ColumnMask::Redact,
                MaskMethod::Hash => ColumnMask::Hash,
                MaskMethod::Partial => ColumnMask::Partial,
            })
        };
        let filters = self.set.row_filters.iter();
        let rules = ReadRules {
            mask: &mask,
            row_filters: filters.map(|filter| filter.predicate.as_str()).collect(),
        };
        let read = governed_read(query, &rules).map_err(refuse)?;
        // The executor registers a stored name in lower case.
        let is_read = |stored: &str| stored.eq_ignore_ascii_case(&read.table);
        let mut view = tables.get_matview(&read.table)?.is_some();
        view |= tables.list_views()?.iter().any(|(name, _)| is_read(name));
        for table in tables.list_tables()?.iter().filter(|name| is_read(name)) {
            view |= tables.get_matview(table)?.is_some();
        }
        if view {
            return Err(refuse("it reads a view"));
        }
        if self.set.has_shapes() && !read.columns.iter().any(|column| column == "id") {
            return Err(refuse(
                "a shape judges a row by its id, which it does not name",
            ));
        }
        let gate = self
            .set
            .has_shapes()
            .then_some(super::sql_read::SqlShapeGate {
                principal: self.principal,
                policies: self.set,
                log: self.log,
            });
        Ok((ReadStatement::Governed(Box::new(read)), gate))
    }
}

impl super::segment_filter::ReadScope {
    /// Append the records of `log`, whether the read was answered or refused
    /// (MEDULLA-FEDERATED-QUERY-R706.11).
    pub fn audit_policy_log(
        &self,
        req_id: u64,
        log: Option<&Arc<PolicyEvaluationLog>>,
    ) -> Result<(), medulla_method_contract::contract::ServerErrorCode> {
        let records: Vec<PolicyEvaluation> = log.map(|log| log.take()).unwrap_or_default();
        records
            .iter()
            .try_for_each(|record| self.audit_policy_evaluation(req_id, record))
    }
}
