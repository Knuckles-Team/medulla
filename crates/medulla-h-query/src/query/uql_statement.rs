//! `Method::Uql` (UQL-07/08/09, EH-434 — the one query-text surface): a full UQL
//! statement — typed `$name` params bound as values, `EXPLAIN`/`PROFILE`, `LET …
//! FROM/JOIN` programs, `RETURN` score channels and `WITH PROOF`/`WITH KNOWLEDGE` row
//! annotations — run over the SAME RLS-filtered off-lock snapshot and served index
//! bindings as `UnifiedQuery` (`run_unified_off_lock_with`). Read-only.
//!
//! Result cache: an executed statement's answer is cached exactly like a `UnifiedQuery`
//! answer — keyed on the text, the bound params and the verified legs under the caller's
//! RLS context; a plain pipeline with a bounded dependency set in the dependency-scoped
//! namespace. A `PROFILE` answer carries wall times and is never cached, nor is a
//! statement whose legs read the decision log (it moves without the graph version).

use super::context_search::resolve_policy;
use super::*;
use medulla_agent_types::agent_component::DecisionPolicyRef;
use medulla_decision_statistical_types::decision::DecisionPolicy;
use medulla_query_types::indexless_cost::{CostReport, IndexlessBudget};
use {
    medulla_decision_program_types::decision::indexless_retrieval::ceiling_premises,
    medulla_decision_program_types::decision::indexless_retrieval::clamp_budget,
    medulla_decision_program_types::decision::indexless_retrieval::tenant_ceiling,
    medulla_decision_program_types::decision::indexless_retrieval::unit_costs,
    medulla_decision_program_types::decision::indexless_retrieval::BudgetMeter,
};

/// Parse and run one UQL statement.
#[cfg(feature = "query")]
pub(crate) async fn handle_uql(
    ctx: &QueryHandlerCtx<'_>,
    text: String,
    params: UqlParams,
    prepare: bool,
    foreign_executions: medulla_types_contract::contract::BoundedVec<
        medulla_catalog_types::foreign_read::ForeignReadExecutionRef,
        16,
    >,
    budget: Option<IndexlessBudget>,
) -> Result<Response, Method> {
    let req_id = ctx.req_id;
    // MEDULLA-FEDERATED-QUERY-R708.3: `CALL STORED name(args)` is the stored-query call.
    if let Some(parsed) = medulla_uql::parse_call_stored(&text) {
        if prepare || !foreign_executions.is_empty() {
            return Ok(Response::err(
                req_id,
                "INVALID_ARGUMENT: CALL STORED carries neither prepare nor a foreign-read execution",
            ));
        }
        return Ok(match parsed {
            Ok(call) => {
                Box::pin(super::stored_query::handle_call_stored_statement(ctx, call)).await
            }
            Err(error) => Response::err(req_id, format!("{}: {}", error.code, error.render(&text))),
        });
    }
    // MEDULLA-ORCH-VOCAB-R010.1: a named harness metric statement.
    if !prepare && foreign_executions.is_empty() {
        if let Some(query) =
            medulla_mutation_types_harness_metrics::harness_metrics::harness_query(&text)
        {
            return Ok(
                medulla_h_query_read::query::harness_metrics::handle_harness_metric(
                    ctx, query, &params,
                ),
            );
        }
    }
    if prepare && !foreign_executions.is_empty() {
        return Ok(Response::err(
            req_id,
            "INVALID_ARGUMENT: prepare cannot carry a foreign-read execution",
        ));
    }
    // Compute both pins once from the exact request and bound plan.  The
    // foreign-read lifecycle accepts only these server-owned values; callers
    // never need to reproduce Rust's named-MessagePack serialization.
    let query_digest =
        match medulla_h_query_read_explain_handlers::query::planning::foreign_uql_query_digest(
            &text, &params,
        ) {
            Ok(digest) => digest,
            Err(error) => return Ok(Response::err(req_id, error)),
        };
    if let Err(error) = check_foreign_executions(foreign_executions.as_slice(), &query_digest) {
        return Ok(Response::err(req_id, error));
    }
    let (mut stmt, mut binding) = match bind_served_statement(req_id, &text, &params, ctx.now_secs)
    {
        Ok(bound) => bound,
        Err(response) => return Ok(response),
    };
    // MEDULLA-FEDERATED-QUERY-R078.3: the verified caller's tenant and clearance
    // predicates enter the plan after binding and before execution — the plan
    // that reaches `run_statement` carries the closed predicate set at every
    // scan leaf, and a scope that cannot bind is refused before any leg binds
    // or read runs (an unverified scope is refused by R078.4).
    // MEDULLA-FEDERATED-QUERY-R078.4: a caller without a verified tenant is refused
    // here, before any leg binds or read runs; rows are never post-filtered instead.
    if let Err(error) = served_plan_scope(ctx)
        .map_err(|detail| format!("PLAN_SCOPE_INVALID: {detail}"))
        .and_then(|scope| {
            inject_served_scope(&mut stmt, &mut binding, &scope).map_err(|error| match error {
                medulla_table_scope::plan_scope::PlanScopeError::Unverified => error.to_string(),
                other => format!("PLAN_SCOPE_INVALID: {other}"),
            })
        })
    {
        return Ok(Response::err(req_id, error));
    }
    let stmt_for_run = if prepare {
        let mut prepared = stmt.clone();
        prepared.mode = medulla_uql::Mode::Explain;
        prepared
    } else {
        stmt
    };
    #[cfg(feature = "federation")]
    let plan_digest =
        match medulla_server_ops::api::query_txn::query_support::canonical_plan_digest(&binding) {
            Ok(digest) => digest,
            Err(error) => return Ok(Response::err(req_id, error)),
        };
    let legs = match ctx
        .served_legs_with_foreign_executions(&binding, None, foreign_executions.as_slice())
        .await
    {
        Ok(legs) => legs,
        Err(resp) => return Ok(resp),
    };
    // MEDULLA-CQ-CONN-R085.6: a registered source the engine has no connector to read is
    // listed unconnected in the coverage block, not read.
    #[cfg(feature = "federation")]
    let legs = {
        let mut legs = legs;
        report_unconnected_sources(&mut legs, &binding, !foreign_executions.is_empty());
        legs
    };
    // MEDULLA-CQ-CONN-R090: the per-source coverage of the host-driven read.
    #[cfg(feature = "federation")]
    let source_coverage = legs.foreign_coverage.clone();
    #[cfg(not(feature = "federation"))]
    let source_coverage: Vec<medulla_query_types::wire::UqlSourceCoverage> = Vec::new();
    // MEDULLA-FEDERATED-QUERY-R706.7: the caller tenant's masking policies, read
    // from the tenant graph itself (an unfiltered snapshot: a policy the caller
    // cannot see must still apply to them). A malformed record refuses the query.
    // The tenant is the verified carrier's scope — the spelling every verified
    // writer stamps on the node it creates (MEDULLA-FEDERATED-QUERY-R078.3), so
    // the loader's owner check matches — with the graph name as the carrier-less
    // fallback, the same resolution the plan scope uses.
    let policy_tenant = ctx
        .read_authority
        .and_then(medulla_server_api_knob_config::carrier::GraphReadAuthority::carrier)
        .map_or_else(
            || ctx.graph_name.to_owned(),
            |carrier| carrier.tenant_scope().to_owned(),
        );
    let policies = match medulla_exec_incremental::policy_mask::load_policy_set(
        &policy_tenant,
        &ctx.core.analysis_snapshot(),
    ) {
        Ok(set) => set,
        Err(error) => return Ok(Response::err(req_id, error.to_string())),
    };
    let policy_digest = medulla_exec_incremental::policy_mask::policy_digest(&policies);
    let principal = ctx.caller.to_string();
    let tenant = ctx.graph_name.to_string();
    // MEDULLA-DECISION-ENGINE-R144.8: a caller budget is clamped to the tenant ceiling
    // before the statement runs; the statement is metered against the applied budget.
    let metering = match budget {
        None => None,
        Some(asked) => match resolve_policy(ctx, &tenant, &DecisionPolicyRef::Default).await {
            Ok(policy) => Some(UqlMetering::new(asked, &policy)),
            Err(message) => return Ok(Response::err(req_id, message)),
        },
    };
    #[cfg(not(feature = "result-cache"))]
    let _ = &policy_digest;
    #[cfg(feature = "result-cache")]
    let key = match uql_cache_key(ctx, &text, &params, &stmt_for_run, &legs, &policy_digest) {
        // MEDULLA-FEDERATED-QUERY-R706.11: a request under shape policies is evaluated, so
        // its record is owed; a cached answer would owe none.
        // A metered statement is never served from or stored in the cache: its answer
        // carries the cost of this request's own budget (MEDULLA-DECISION-ENGINE-R144.8).
        Ok(key) => key.filter(|_| !policies.has_shapes() && metering.is_none()),
        Err(error) => return Ok(Response::err(req_id, error)),
    };
    let (snap, version) = sql_read_snapshot(
        ctx.core,
        #[cfg(feature = "security")]
        ctx.caller,
        #[cfg(feature = "security")]
        ctx.rls,
        #[cfg(feature = "security")]
        ctx.read_authority,
    );
    // MEDULLA-FEDERATED-QUERY-R078.7: the commit instant of that snapshot revision, from
    // the graph's version commit record; "at or before the snapshot" is measured against it.
    let committed_at_ms = ctx.core.committed_at_ms(version);
    // MEDULLA-FEDERATED-QUERY-R088.3: the header names the one snapshot the rows
    // (and their `WITH KNOWLEDGE` summaries) were read from. The epistemic layer
    // is resolved over that same snapshot, so its revision is the snapshot
    // revision; 0 when the build has no epistemic layer.
    let knowledge_revision = if cfg!(feature = "epistemic") {
        version
    } else {
        0
    };
    let scope = ReadScope::resolve(ctx.state, ctx.read_authority, ctx.graph_name).await;
    // MEDULLA-IDENTITY-R610.5: no read goes unaudited, a cached answer included.
    // A hit is still narrowed to the caller (which queues the reservation) and
    // its outcome is queued before the cached rows are returned.
    #[cfg(feature = "result-cache")]
    if let Some(response) =
        cached_served_response::<query_results::Uql>(req_id, ctx.core, ctx.graph_name, &key)
    {
        if let Err(refused) = scope.narrow(
            req_id,
            ctx.core.version(),
            snap,
            &medulla_server_api_knob_config::read_scope::bound_variables(&binding),
        ) {
            return Ok(refused);
        }
        return Ok(match scope.close(response.error.is_none()) {
            Ok(()) => response,
            Err(code) => Response::err(req_id, code.as_str()),
        });
    }
    #[cfg(feature = "result-cache")]
    let started = std::time::Instant::now();
    // MEDULLA-FEDERATED-QUERY-R706.11: the shape-policy evaluation of this request, if any.
    let evaluations =
        std::sync::Arc::new(medulla_exec_incremental::policy_mask::PolicyEvaluationLog::default());
    let evaluation_sink = std::sync::Arc::clone(&evaluations);
    let result = run_unified_off_lock_with(
        ctx.state,
        req_id,
        ctx.core,
        UnifiedRead {
            snap,
            plan: binding,
            legs,
            retrieval: None,
        },
        &scope,
        move |_plan, plan_ctx| {
            let bound = plan_ctx
                .clone()
                .with_policies(&policies)
                .with_principal(&principal)
                .with_policy_audit(&*evaluation_sink)
                .with_tenant(&tenant)
                .with_interactive(true)
                .with_snapshot_revision(version)
                .with_snapshot_commit_ms(committed_at_ms);
            let mut result = medulla_plan_uql::uql::serve::run_statement(&stmt_for_run, &bound)?;
            if let medulla_query_types::wire::UqlResult::Rows {
                snapshot_revision,
                knowledge_revision: reported_knowledge_revision,
                ..
            }
            | medulla_query_types::wire::UqlResult::Profile {
                snapshot_revision,
                knowledge_revision: reported_knowledge_revision,
                ..
            } = &mut result
            {
                *snapshot_revision = version;
                *reported_knowledge_revision = knowledge_revision;
            }
            if let medulla_query_types::wire::UqlResult::Rows {
                source_coverage: reported_coverage,
                historical_risk,
                ..
            } = &mut result
            {
                *reported_coverage = source_coverage;
                // MEDULLA-FEDERATED-QUERY-R032.100: the risk is read from this snapshot.
                for risk in historical_risk.iter_mut() {
                    risk.graph_revision = version;
                }
            }
            if let Some(metering) = &metering {
                metering.charge(&mut result, version)?;
            }
            #[cfg(feature = "federation")]
            if let medulla_query_types::wire::UqlResult::Explain {
                plan_digest: reported_plan_digest,
                query_digest: reported_query_digest,
                plan_id_count,
                ..
            } = &mut result
            {
                // MEDULLA-FEDERATED-QUERY-R720.4: the whole program was bound and digested
                // once, so every stage of it runs under this one plan id.
                *plan_id_count = distinct_plan_ids(&[plan_digest]);
                *reported_plan_digest = Some(plan_digest);
                *reported_query_digest = Some(query_digest);
            }
            Ok(result)
        },
    )
    .await;
    let response = served_response::<query_results::Uql>(
        req_id,
        result,
        "UQL",
        #[cfg(feature = "result-cache")]
        ctx.core,
        #[cfg(feature = "result-cache")]
        key.map(|(hash, dep)| CacheSlot {
            hash,
            dep,
            version,
            tenant: ctx.graph_name.to_string(),
            started,
        }),
    );
    // MEDULLA-FEDERATED-QUERY-R706.11: one record per evaluation, answered or refused.
    for evaluation in evaluations.take() {
        if let Err(code) = scope.audit_policy_evaluation(req_id, &evaluation) {
            return Ok(Response::err(req_id, code.as_str()));
        }
    }
    // MEDULLA-IDENTITY-R023.5: the read ran, so its audit outcome is owed.
    Ok(match scope.close(response.error.is_none()) {
        Ok(()) => response,
        Err(code) => Response::err(req_id, code.as_str()),
    })
}

/// MEDULLA-DECISION-ENGINE-R144.8: the budget one `Uql` statement runs under. The applied
/// budget is the caller budget clamped field-wise to the tenant ceiling, the same
/// `clamp_budget` `IndexlessRetrieve` uses; a statement that returns more rows than the applied
/// `max_rows`, or whose cost exceeds `max_cost_units`, refuses `INDEXLESS_BUDGET_EXHAUSTED`.
/// The statement is one visit and each returned row costs `indexless.scan_cost` units.
struct UqlMetering {
    applied: IndexlessBudget,
    ceiling: IndexlessBudget,
    scan_cost: u64,
}

impl UqlMetering {
    fn new(asked: IndexlessBudget, policy: &DecisionPolicy) -> Self {
        let ceiling = tenant_ceiling(policy);
        Self {
            applied: clamp_budget(Some(asked), ceiling),
            ceiling,
            scan_cost: unit_costs(policy).scan,
        }
    }

    /// Admit the rows of `result` under the applied budget. An executed `Rows` answer carries
    /// the cost report; a `PROFILE` answer is metered the same way but has no report slot, and
    /// an `EXPLAIN` executes nothing.
    fn charge(
        &self,
        result: &mut medulla_query_types::wire::UqlResult,
        revision: u64,
    ) -> Result<(), String> {
        use medulla_query_types::wire::UqlResult;
        let returned = match result {
            UqlResult::Rows { rows, .. } | UqlResult::Profile { rows, .. } => rows.len() as u64,
            _ => return Ok(()),
        };
        let mut meter = BudgetMeter::new(self.applied);
        let report = |meter: &BudgetMeter| CostReport {
            premises: ceiling_premises(self.ceiling),
            ..meter.report(revision)
        };
        if let Err(code) = meter.charge(
            "uql:rows",
            returned,
            1,
            returned.saturating_mul(self.scan_cost),
        ) {
            return Err(format!(
                "{}: operation uql:rows: the statement returned {returned} rows; cost {}",
                code.as_str(),
                serde_json::to_string(&report(&meter)).unwrap_or_default()
            ));
        }
        if let UqlResult::Rows { cost, .. } = result {
            *cost = Some(Box::new(report(&meter)));
        }
        Ok(())
    }
}

/// MEDULLA-FEDERATED-QUERY-R078.3: the caller scope a served statement's plan
/// must carry into execution. The tenant is the verified carrier's tenant scope, the one
/// canonical tenant identity; the graph name is a storage address and never carries
/// authorization. The clearance labels are the verified carrier's scopes. `verified`
/// reflects whether a verified carrier actually exists (refusing an unverified scope is
/// R078.4's, and without a carrier the graph name only fills the unverified placeholder).
#[cfg(feature = "query")]
fn served_plan_scope(
    ctx: &QueryHandlerCtx<'_>,
) -> Result<medulla_table_scope::plan_scope::PlanScope, String> {
    let carrier = ctx
        .read_authority
        .and_then(medulla_server_api_knob_config::carrier::GraphReadAuthority::carrier);
    let clearance_labels = carrier
        .map(|carrier| carrier.scopes().to_vec())
        .unwrap_or_default();
    let tenant = carrier.map_or_else(
        || ctx.graph_name.to_owned(),
        |carrier| carrier.tenant_scope().to_owned(),
    );
    // The graph is attached before the reach resolves, so the plan scope carries the same
    // tenant-tree reach a list and a point read use.
    if let Some(authority) = ctx.read_authority {
        authority.attach_source(ctx.core);
    }
    let reach = ctx
        .read_authority
        .map(medulla_server_api_knob_config::carrier::GraphReadAuthority::tenant_reach_scopes)
        .unwrap_or_default();
    medulla_table_scope::plan_scope::PlanScope::new(tenant, clearance_labels, carrier.is_some())
        .map(|scope| scope.with_reach(reach))
        .map_err(|error| error.to_string())
}

/// MEDULLA-FEDERATED-QUERY-R078.3: inject the closed scope predicate set into
/// the bound plan and the statement's pipeline body, so the plan that reaches
/// `run_statement` carries the predicate at every scan leaf. A `Dag` body's
/// linear binding carries the scope; its per-node execution is owned by the
/// DAG rows.
#[cfg(feature = "query")]
fn inject_served_scope(
    stmt: &mut medulla_uql::Statement,
    binding: &mut medulla_query_types::wire::Plan,
    scope: &medulla_table_scope::plan_scope::PlanScope,
) -> Result<(), medulla_table_scope::plan_scope::PlanScopeError> {
    use medulla_table_scope::plan_scope::inject_scope;
    inject_scope(binding, scope)?;
    if let medulla_uql::Body::Pipeline(plan) = &mut stmt.body {
        inject_scope(plan, scope)?;
    }
    Ok(())
}

/// Whether the statement's answer depends on the engine clock: a `DECAY` stage weighs a row by
/// its age at the time of the read (MEDULLA-CQ-XSRC-R009.3), so one graph version answers
/// differently at two times and a cached answer would be stale.
#[cfg(all(feature = "query", feature = "result-cache"))]
fn reads_the_engine_clock(stmt: &medulla_uql::Statement) -> bool {
    use medulla_query_types::wire::Op;
    use medulla_uql::Body;
    match &stmt.body {
        Body::Pipeline(plan) => plan.ops.iter().any(|op| matches!(op, Op::Decay { .. })),
        Body::Dag(nodes) => nodes.iter().any(|node| matches!(node.op, Op::Decay { .. })),
    }
}

/// The statement's cache key and dependency set; `None` when its answer is not
/// cacheable (`PROFILE`, a time-dependent stage, or legs outside the graph version).
#[cfg(all(feature = "query", feature = "result-cache"))]
fn uql_cache_key(
    ctx: &QueryHandlerCtx<'_>,
    text: &str,
    params: &std::collections::BTreeMap<String, medulla_query_types::wire::UqlParam>,
    stmt: &medulla_uql::Statement,
    legs: &ServedPlanLegs,
    policy_digest: &str,
) -> Result<Option<(u128, Option<medulla_query_cache::dep_scope::DepSet>)>, String> {
    use medulla_uql::{Body, Mode};
    if stmt.mode == Mode::Profile || !legs.cache_admissible() || reads_the_engine_clock(stmt) {
        return Ok(None);
    }
    let payload = msgpack_bytes(&(text, params, policy_digest))?;
    let hash = served_cache_hash(ctx, "uql", payload, legs);
    let dep = match (&stmt.body, stmt.mode, stmt.annotations.any()) {
        (Body::Pipeline(plan), Mode::Run, false) => {
            served_dependency_set(plan, ctx.core.dep_probe().embedding_generation())
        }
        _ => None,
    };
    Ok(Some((hash, dep)))
}

/// Served `Method::Uql`: typed params bind as values, EXPLAIN returns the report, and a
/// parse error carries its stable code.
#[cfg(all(test, feature = "query", feature = "redb", feature = "security"))]
mod served_tests {
    use super::UqlMetering;
    use crate::query::current_auth_test_support::prelude::*;
    use medulla_decision_statistical_types::decision::DecisionPolicy;
    use medulla_query_types::wire::{UqlParam, UqlResult};
    use {
        medulla_decision_program_types::decision::indexless_retrieval::tenant_ceiling,
        medulla_decision_program_types::decision::indexless_retrieval::unit_costs,
    };

    const SECRET: &str = "uql-served-test-secret";

    fn state() -> Arc<RwLock<ServerState>> {
        persisted_state(SECRET, current_isolation())
    }

    fn req(id: u64, method: Method) -> Request {
        current_request(SECRET, id, "__commons__", method)
    }

    async fn add_doc(state: &Arc<RwLock<ServerState>>, id: u64, node: &str, year: i64) {
        let props = serde_json::json!({
            "type": "Doc",
            "node_type": "Doc",
            "year": year,
        });
        let bytes = rmp_serde::to_vec_named(&props).unwrap();
        let method = Method::AddNode {
            node_id: node.into(),
            properties_msgpack: bytes,
        };
        let r = dispatch_on_heap(state, req(id, method)).await;
        assert!(r.error.is_none(), "AddNode failed: {:?}", r.error);
    }

    async fn add_cites_edge(state: &Arc<RwLock<ServerState>>, id: u64, source: &str, target: &str) {
        let method = Method::AddEdge {
            source_id: source.into(),
            target_id: target.into(),
            properties_msgpack: rmp_serde::to_vec_named(
                &serde_json::json!({ "relationship": "CITES" }),
            )
            .unwrap(),
        };
        let r = dispatch_on_heap(state, req(id, method)).await;
        assert!(r.error.is_none(), "AddEdge failed: {:?}", r.error);
    }

    async fn uql(
        state: &Arc<RwLock<ServerState>>,
        id: u64,
        text: &str,
        params: &[(&str, UqlParam)],
    ) -> Response {
        let params = params
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let method = Method::Uql {
            text: text.into(),
            params,
            prepare: false,
            foreign_executions: Default::default(),
            budget: None,
        };
        dispatch_on_heap(state, req(id, method)).await
    }

    fn body(resp: &Response) -> UqlResult {
        match &resp.result {
            Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice(bytes).unwrap(),
            other => panic!("expected Raw result, got {other:?} / {:?}", resp.error),
        }
    }

    #[tokio::test]
    async fn params_bind_explain_reports_and_errors_carry_codes() {
        let state = state();
        add_doc(&state, 1, "d1", 2020).await;
        add_doc(&state, 2, "d2", 2024).await;
        let run = uql(
            &state,
            3,
            "MATCH (:Doc) WHERE year >= $min",
            &[("min", UqlParam::Num(2021.0))],
        )
        .await;
        let UqlResult::Rows { rows, .. } = body(&run) else {
            panic!("rows expected")
        };
        assert_eq!(
            rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["d2"]
        );

        let explain = uql(&state, 4, "EXPLAIN MATCH (:Doc) |> LIMIT 1", &[]).await;
        assert!(matches!(body(&explain), UqlResult::Explain { .. }));

        let unbound = uql(&state, 5, "MATCH (:Doc) |> LIMIT $k", &[]).await;
        let error = unbound.error.expect("an unbound parameter is an error");
        assert_eq!(error, "UQL_UNBOUND_PARAMETER");
        assert!(unbound
            .error_detail
            .as_deref()
            .is_some_and(|detail| detail.contains("UQL_UNBOUND_PARAMETER")));
    }

    async fn uql_budgeted(
        state: &Arc<RwLock<ServerState>>,
        id: u64,
        text: &str,
        budget: Option<medulla_query_types::indexless_cost::IndexlessBudget>,
    ) -> Response {
        let method = Method::Uql {
            text: text.into(),
            params: Default::default(),
            prepare: false,
            foreign_executions: Default::default(),
            budget,
        };
        dispatch_on_heap(state, req(id, method)).await
    }

    fn asked(
        max_rows: u64,
        max_visits: u64,
        max_cost_units: u64,
    ) -> medulla_query_types::indexless_cost::IndexlessBudget {
        medulla_query_types::indexless_cost::IndexlessBudget {
            max_rows,
            max_visits,
            max_cost_units,
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R144.8
    /// Verifies MEDULLA-DECISION-ENGINE-R144.8: a `Uql` budget is clamped field-wise to the
    /// tenant ceiling, the answer reports the applied budget and the spend, an unbudgeted
    /// statement is unmetered, and a statement past the applied rows refuses by code.
    #[tokio::test]
    async fn uql_budget_is_clamped_reported_and_enforced() {
        let state = state();
        for (index, node) in ["d1", "d2", "d3"].into_iter().enumerate() {
            add_doc(&state, 1 + index as u64, node, 2020 + index as i64).await;
        }
        let ceiling = tenant_ceiling(&DecisionPolicy::engine_default());

        // Unbudgeted: no report, same rows as before.
        let plain = uql_budgeted(&state, 10, "MATCH (:Doc)", None).await;
        let UqlResult::Rows { rows, cost, .. } = body(&plain) else {
            panic!("rows expected")
        };
        assert_eq!(rows.len(), 3);
        assert!(cost.is_none(), "an unbudgeted statement reports no cost");

        // Over the ceiling in rows and cost, under it in visits: the ceiling wins field-wise.
        let over = asked(u64::MAX, 5, u64::MAX);
        let metered = uql_budgeted(&state, 11, "MATCH (:Doc)", Some(over)).await;
        let UqlResult::Rows { rows, cost, .. } = body(&metered) else {
            panic!("rows expected")
        };
        assert_eq!(rows.len(), 3);
        let cost = cost.expect("a budgeted statement reports its cost");
        assert_eq!(cost.applied_budget.max_rows, ceiling.max_rows);
        assert_eq!(cost.applied_budget.max_visits, 5);
        assert_eq!(cost.applied_budget.max_cost_units, ceiling.max_cost_units);
        assert_eq!((cost.rows_visited, cost.visits), (3, 1));
        assert_eq!(cost.remaining.max_rows, ceiling.max_rows - 3);
        assert_eq!(
            cost.premises,
            ["max_rows", "max_visits", "max_cost_units"]
                .iter()
                .zip([ceiling.max_rows, ceiling.max_visits, ceiling.max_cost_units])
                .map(|(name, value)| format!("knob:indexless.{name}={value}"))
                .collect::<Vec<_>>()
        );

        // Past the applied rows: refused by the registered code, nothing is clamped.
        let refused = uql_budgeted(&state, 12, "MATCH (:Doc)", Some(asked(2, 10, 10))).await;
        assert_eq!(refused.error.as_deref(), Some("INDEXLESS_BUDGET_EXHAUSTED"));
        assert!(refused.result.is_none());
    }

    // spec: MEDULLA-DECISION-ENGINE-R144.8
    /// Verifies MEDULLA-DECISION-ENGINE-R144.8: the metering charge is the one statement visit
    /// plus the scan cost of each returned row, and a refused charge attaches no report.
    #[test]
    fn uql_metering_charges_one_visit_and_scan_cost_per_row() {
        use medulla_query_types::wire::UqlResult;
        let policy = DecisionPolicy::engine_default();
        let rows = |count: usize| UqlResult::Rows {
            columns: vec![],
            rows: (0..count)
                .map(|index| medulla_query_types::wire::UqlRow {
                    id: format!("n{index}"),
                    score: None,
                    channels: vec![],
                    knowledge: None,
                    proof: None,
                    provenance: Default::default(),
                })
                .collect(),
            warnings: vec![],
            snapshot_revision: 0,
            knowledge_revision: 0,
            source_coverage: vec![],
            historical_risk: vec![],
            cost: None,
        };

        let metering = UqlMetering::new(asked(10, 1, 40), &policy);
        let mut result = rows(4);
        metering.charge(&mut result, 7).expect("four rows fit");
        let UqlResult::Rows {
            cost: Some(cost), ..
        } = result
        else {
            panic!("a cost report")
        };
        assert_eq!(cost.authorization_revision, 7);
        assert_eq!(cost.cost_used, 4 * unit_costs(&policy).scan);
        assert_eq!(cost.operation_ids.as_slice(), ["uql:rows".to_string()]);

        let mut too_many = rows(11);
        let error = metering
            .charge(&mut too_many, 7)
            .expect_err("eleven rows do not fit");
        assert!(
            error.starts_with("INDEXLESS_BUDGET_EXHAUSTED: operation uql:rows"),
            "{error}"
        );
        let UqlResult::Rows { cost, .. } = too_many else {
            panic!("rows")
        };
        assert!(cost.is_none(), "a refused statement attaches no report");
    }

    #[cfg(feature = "federation")]
    #[tokio::test]
    async fn explain_returns_server_owned_foreign_query_pins() {
        let state = state();
        let text = "EXPLAIN MATCH (:Doc) |> LIMIT 1";
        let response = uql(&state, 6, text, &[]).await;
        let UqlResult::Explain {
            plan_digest: Some(plan_digest),
            query_digest: Some(query_digest),
            ..
        } = body(&response)
        else {
            panic!("EXPLAIN must carry server-owned foreign-read pins: {response:?}");
        };

        let params = std::collections::BTreeMap::new();
        let statement = medulla_uql::parse_statement(text, &params).expect("parse explain");
        let mut binding = medulla_plan_uql::uql::serve::binding_plan(&statement);
        // MEDULLA-FEDERATED-QUERY-R078.3: the pin covers the plan the served
        // path executes — the caller scope injected after binding. The served
        // scope's tenant is the carrier's verified tenant scope — the opaque
        // carrier-tenant form of the "tenant-shared" tenant the fixture signs
        // — not the graph name; the labels are the verified scopes ["*"].
        let scope = medulla_table_scope::plan_scope::PlanScope::new(
            medulla_types::tenant_identity::tenant_scope_of("tenant-shared"),
            vec!["*".into()],
            true,
        )
        .expect("test scope");
        medulla_table_scope::plan_scope::inject_scope(&mut binding, &scope).expect("scope injects");
        assert_eq!(
            query_digest,
            medulla_h_query_read_explain_handlers::query::planning::foreign_uql_query_digest(
                text, &params
            )
            .expect("query digest")
        );
        assert_eq!(
            plan_digest,
            medulla_server_ops::api::query_txn::query_support::canonical_plan_digest(&binding)
                .expect("plan digest")
        );
    }

    #[cfg(feature = "federation")]
    #[tokio::test]
    async fn prepare_returns_pins_for_the_exact_executable_text() {
        let state = state();
        let text = "MATCH (:Doc) |> LIMIT 1";
        let response = dispatch_on_heap(
            &state,
            req(
                7,
                Method::Uql {
                    text: text.into(),
                    params: Default::default(),
                    prepare: true,
                    foreign_executions: Default::default(),
                    budget: None,
                },
            ),
        )
        .await;
        let UqlResult::Explain {
            plan_digest: Some(plan_digest),
            query_digest: Some(query_digest),
            ..
        } = body(&response)
        else {
            panic!("prepare must return server-owned foreign-read pins: {response:?}");
        };
        let params = std::collections::BTreeMap::new();
        let statement = medulla_uql::parse_statement(text, &params).expect("parse query");
        let mut binding = medulla_plan_uql::uql::serve::binding_plan(&statement);
        // MEDULLA-FEDERATED-QUERY-R078.3: the pin covers the plan the served
        // path executes — the caller scope injected after binding. The served
        // scope's tenant is the carrier's verified tenant scope — the opaque
        // carrier-tenant form of the "tenant-shared" tenant the fixture signs
        // — not the graph name; the labels are the verified scopes ["*"].
        let scope = medulla_table_scope::plan_scope::PlanScope::new(
            medulla_types::tenant_identity::tenant_scope_of("tenant-shared"),
            vec!["*".into()],
            true,
        )
        .expect("test scope");
        medulla_table_scope::plan_scope::inject_scope(&mut binding, &scope).expect("scope injects");
        assert_eq!(
            query_digest,
            medulla_h_query_read_explain_handlers::query::planning::foreign_uql_query_digest(
                text, &params
            )
            .expect("query digest")
        );
        assert_eq!(
            plan_digest,
            medulla_server_ops::api::query_txn::query_support::canonical_plan_digest(&binding)
                .expect("plan digest")
        );
    }
    // MEDULLA-FEDERATED-QUERY-R067 served acceptance; native qualification remains pending.
    #[tokio::test]
    async fn score_channels_survive_the_served_uql_path() {
        let state = state();
        add_doc(&state, 10, "d1", 2020).await;
        add_doc(&state, 11, "d2", 2021).await;
        add_doc(&state, 12, "d3", 2022).await;
        add_cites_edge(&state, 13, "d1", "d2").await;
        add_cites_edge(&state, 14, "d2", "d3").await;

        let response = uql(
            &state,
            15,
            "MATCH (:Doc) |> RERANK NODE_DISTANCE FROM 'd1' |> RERANK MENTIONS \
             |> RETURN node_distance, mentions",
            &[],
        )
        .await;
        let UqlResult::Rows { columns, rows, .. } = body(&response) else {
            panic!("served UQL rows expected")
        };

        assert_eq!(columns, vec!["node_distance", "mentions"]);
        let d2 = rows.iter().find(|row| row.id == "d2").expect("d2 row");
        assert_eq!(d2.channels.len(), columns.len());
        assert!(d2.channels.iter().all(Option::is_some), "{d2:?}");
        assert_eq!(d2.channels[1], Some(1.0));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R028
    #[tokio::test]
    async fn with_knowledge_is_served_without_changing_row_identity() {
        let state = state();
        add_doc(&state, 10, "d1", 2020).await;
        add_doc(&state, 11, "d2", 2024).await;

        let plain = uql(&state, 12, "MATCH (:Doc) |> LIMIT 2", &[]).await;
        let annotated = uql(
            &state,
            13,
            "MATCH (:Doc) |> LIMIT 2 WITH KNOWLEDGE (year)",
            &[],
        )
        .await;
        let UqlResult::Rows {
            rows: plain_rows, ..
        } = body(&plain)
        else {
            panic!("plain UQL rows expected")
        };
        let UqlResult::Rows {
            rows: annotated_rows,
            ..
        } = body(&annotated)
        else {
            panic!("annotated UQL rows expected")
        };

        assert_eq!(
            annotated_rows
                .iter()
                .map(|row| (&row.id, row.score))
                .collect::<Vec<_>>(),
            plain_rows
                .iter()
                .map(|row| (&row.id, row.score))
                .collect::<Vec<_>>()
        );
        for row in &annotated_rows {
            let knowledge = row.knowledge.as_ref().expect("knowledge annotation");
            assert_eq!(knowledge.kind, "Doc");
            assert_eq!(
                knowledge.projection.as_ref().and_then(|p| p.get("year")),
                Some(&serde_json::json!(if row.id == "d1" { 2020 } else { 2024 }))
            );
        }
    }
}

/// MEDULLA-FEDERATED-QUERY-R720.4: how many distinct plan ids a served program ran under.
#[cfg(feature = "federation")]
fn distinct_plan_ids(ids: &[medulla_types_contract::contract::Digest256]) -> u32 {
    let distinct: std::collections::BTreeSet<_> = ids.iter().copied().collect();
    u32::try_from(distinct.len()).unwrap_or(u32::MAX)
}

/// MEDULLA-FEDERATED-QUERY-R722.11: every foreign execution a `Uql` request names carries
/// the server-computed query digest, and no two share an `execution_id`.
fn check_foreign_executions(
    executions: &[medulla_catalog_types::foreign_read::ForeignReadExecutionRef],
    query_digest: &medulla_types_contract::contract::Digest256,
) -> Result<(), String> {
    if executions
        .iter()
        .any(|execution| execution.query_digest != *query_digest)
    {
        return Err(format!(
            "{}: query digest differs",
            medulla_types_contract::contract::ServerErrorCode::ForeignReadQueryMismatch
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    if executions
        .iter()
        .any(|execution| !seen.insert(execution.execution_id))
    {
        return Err(format!(
            "{}: two executions carry the same execution_id",
            medulla_types_contract::contract::ServerErrorCode::ForeignReadExecutionDuplicate
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_catalog_types::foreign_read::ForeignReadExecutionRef;
    use medulla_types_contract::contract::Digest256;

    fn execution(execution_id: u64, digest: Digest256) -> ForeignReadExecutionRef {
        ForeignReadExecutionRef {
            execution_id,
            query_digest: digest,
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R722.11
    #[test]
    fn foreign_executions_check_every_digest_and_refuse_duplicates() {
        let digest = Digest256::from_bytes([7; 32]);
        let other = Digest256::from_bytes([8; 32]);
        assert!(check_foreign_executions(&[], &digest).is_ok());
        assert!(
            check_foreign_executions(&[execution(1, digest), execution(2, digest)], &digest)
                .is_ok()
        );
        let mismatch =
            check_foreign_executions(&[execution(1, digest), execution(2, other)], &digest)
                .unwrap_err();
        assert!(
            mismatch.starts_with("FOREIGN_READ_QUERY_MISMATCH"),
            "{mismatch}"
        );
        let duplicate =
            check_foreign_executions(&[execution(1, digest), execution(1, digest)], &digest)
                .unwrap_err();
        assert!(
            duplicate.starts_with("FOREIGN_READ_EXECUTION_DUPLICATE"),
            "{duplicate}"
        );
    }
}
