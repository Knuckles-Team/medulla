//! Served foreign-source leg resolution over the server's catalog (federation).

use super::*;
#[cfg(feature = "redb")]
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_server_ops::api::query_txn::foreign_catalog::OwnedForeignRegistry;
use medulla_server_ops::api::query_txn::ForeignStateExt;

/// The foreign leg of `plan` for the verified caller. A plan that carries a source written out in
/// full is refused here unless the caller may register one (MEDULLA-UNIFIED-DATA-PLANE-R942):
/// before any connection, and before the result cache is asked.
pub async fn served_foreign_leg(
    state: &Arc<RwLock<ServerState>>,
    plan: &medulla_query_types::wire::Plan,
    read_authority: Option<&GraphReadAuthority>,
    execution: Option<&medulla_catalog_types::foreign_read::ForeignReadExecutionRef>,
    executions: &[medulla_catalog_types::foreign_read::ForeignReadExecutionRef],
    same_as: Option<medulla_catalog_source_types::entity_link_proposal::SameAsResolver>,
) -> Result<ForeignLeg, String> {
    let grant = medulla_server_ops::api::query_txn::inline_source::admit_plan(
        read_authority.and_then(GraphReadAuthority::carrier),
        &plan.ops,
    )?;
    let mut leg =
        resolve_foreign_leg(state, plan, read_authority, execution, executions, same_as).await?;
    if let (Some(registry), Some(grant)) = (leg.registry.as_mut(), grant) {
        registry.grant_inline_sources(grant);
    }
    Ok(leg)
}

/// [`ForeignSourceCatalog::resolve_for_plan`] against the server's catalog for a served
/// plan, with the caller's verified carrier taken from its read authority. `Err` is the
/// caller-facing refusal text.
async fn resolve_foreign_leg(
    state: &Arc<RwLock<ServerState>>,
    plan: &medulla_query_types::wire::Plan,
    read_authority: Option<&GraphReadAuthority>,
    execution: Option<&medulla_catalog_types::foreign_read::ForeignReadExecutionRef>,
    executions: &[medulla_catalog_types::foreign_read::ForeignReadExecutionRef],
    same_as: Option<medulla_catalog_source_types::entity_link_proposal::SameAsResolver>,
) -> Result<ForeignLeg, String> {
    let s = state.read().await;
    let caller = read_authority.and_then(GraphReadAuthority::carrier);
    if execution.is_some() && !executions.is_empty() {
        return Err("INVALID_ARGUMENT: conflicting foreign execution forms".into());
    }
    if (execution.is_some() || !executions.is_empty())
        && !medulla_server_ops::api::query_txn::query_support::plan_needs_foreign(&plan.ops)
    {
        return Err(
            "FOREIGN_READ_UNUSED: execution is attached to a plan without a foreign source".into(),
        );
    }
    if !executions.is_empty() {
        let caller = caller.ok_or_else(|| {
            "ACCESS_DENIED: foreign read executions require a verified tenant carrier".to_string()
        })?;
        let store_arc = s.agent_library();
        let store = store_arc.as_deref().ok_or_else(|| {
            "SOURCE_APPROVAL_STORE_UNAVAILABLE: foreign read requires the Agent Library".to_string()
        })?;
        let plan_digest =
            medulla_server_ops::api::query_txn::query_support::canonical_plan_digest(plan)?;
        let mut registry = s.foreign_reads().bind_many_for_query(
            caller,
            executions,
            plan,
            plan_digest,
            medulla_server_ops::api::query_txn::foreign_read::ForeignBindingContext {
                catalog: &s.foreign_sources(),
                store,
                isolation: &s.isolation,
                same_as,
            },
        )?;
        // MEDULLA-CQ-CONN-R090: a source the caller cannot read adds no rows and is
        // named in the coverage block; the readable sources still answer.
        let names =
            medulla_server_ops::api::query_txn::query_support::plan_foreign_names(&plan.ops);
        let coverage = registry
            .exclude_unreadable(&names)
            .into_iter()
            .map(
                |(source, used)| medulla_query_types::wire::UqlSourceCoverage {
                    source,
                    used,
                    reason: (!used).then(unreadable_reason),
                },
            )
            .collect();
        return Ok(ForeignLeg {
            registry: Some(registry),
            coverage,
        });
    }
    if let Some(execution) = execution {
        let caller = caller.ok_or_else(|| {
            "ACCESS_DENIED: a foreign read execution requires a verified tenant carrier".to_string()
        })?;
        let store_arc = s.agent_library();
        let store = store_arc.as_deref().ok_or_else(|| {
            "SOURCE_APPROVAL_STORE_UNAVAILABLE: foreign read requires the Agent Library".to_string()
        })?;
        let plan_digest =
            medulla_server_ops::api::query_txn::query_support::canonical_plan_digest(plan)?;
        return s
            .foreign_reads()
            .bind_for_query(
                caller,
                *execution,
                plan_digest,
                &s.foreign_sources(),
                store,
                &s.isolation,
            )
            .map(|registry| ForeignLeg {
                registry: Some(registry),
                coverage: Vec::new(),
            });
    }
    let catalog = s.foreign_sources();
    let registry = catalog.resolve_for_plan(&plan.ops, caller, &s.isolation)?;
    // MEDULLA-FEDERATED-QUERY-R043: the operator's injected outbound allow
    // (`MEDULLA_FEDERATION_ALLOW`, read once when the state is composed) lives on the
    // catalog. A plan whose foreign ops are all INLINE (operation-bound specs) names no
    // source, so `resolve_for_plan` binds no registry — and an executor without one dials
    // under deny-all, never seeing the injection (MEDULLA-UNIFIED-DATA-PLANE-R038.5.3's
    // served search pushdown regressed to a refused loopback gateway POST). Bind the
    // caller's owner-scoped catalog registry anyway: it resolves nothing the inline plan
    // reads, but its allow rides the leg.
    let registry = match (registry, caller) {
        (Some(registry), _) => Some(registry),
        (None, Some(caller))
            if medulla_server_ops::api::query_txn::query_support::plan_has_foreign_op(
                &plan.ops,
            ) =>
        {
            Some(catalog.registry_for(caller, &s.isolation))
        }
        (None, _) => None,
    };
    Ok(ForeignLeg {
        registry,
        coverage: Vec::new(),
    })
}

/// What the foreign leg of one served plan resolved to: the caller's registry (when the
/// plan names a source) and the per-source coverage of a host-driven read.
#[derive(Default)]
pub struct ForeignLeg {
    pub registry: Option<OwnedForeignRegistry>,
    pub coverage: Vec<medulla_query_types::wire::UqlSourceCoverage>,
}

/// The wire reason of an unreadable source: the source-authority reason `Unconnected`
/// (absent from the caller's owner-scoped catalog), rendered by its own serde form so
/// the coverage block has no second list of reasons.
fn unreadable_reason() -> String {
    match serde_json::to_value(
        medulla_identity_core_types_relations::authority_audit::NotUsedReason::Unconnected,
    ) {
        Ok(serde_json::Value::String(reason)) => reason,
        _ => "unconnected".to_string(),
    }
}

/// A statement that carries the source coverage block lists a source it cannot read
/// (MEDULLA-CQ-CONN-R085.6): on the catalog path, a registered operation-bound source with no
/// connector port to read through adds no rows and is reported `unconnected`, the readable
/// sources and the native rows still answer, and the answer never shows the source as
/// connected but empty. A read that carries no coverage block (`UnifiedQuery`) still refuses
/// `SOURCE_UNREACHABLE` (MEDULLA-FEDERATED-QUERY-R073.3), because only the `Uql` statement
/// calls this. A host-driven read (executions attached) is already covered by
/// [`served_foreign_leg`], so it is left as it is.
pub fn report_unconnected_sources(
    legs: &mut ServedPlanLegs,
    plan: &medulla_query_types::wire::Plan,
    host_driven: bool,
) {
    if host_driven {
        return;
    }
    let Some(registry) = legs.foreign.as_mut() else {
        return;
    };
    let names = medulla_server_ops::api::query_txn::query_support::plan_foreign_names(&plan.ops);
    let unconnected = registry.exclude_portless_mcp(&names);
    if unconnected.is_empty() {
        return;
    }
    legs.foreign_coverage = names
        .into_iter()
        .map(|source| {
            let used = !unconnected.contains(&source);
            medulla_query_types::wire::UqlSourceCoverage {
                source,
                used,
                reason: (!used).then(unreadable_reason),
            }
        })
        .collect();
    // An answer that omits a source it could not read is never served from, or stored in, the
    // result cache: the connector may be connected by the next request.
    #[cfg(feature = "result-cache")]
    {
        legs.watermarks = ForeignWatermarks::Unfresh;
    }
}
