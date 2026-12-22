//! The write-time row guards of the commit chokepoint (MEDULLA-IDENTITY-R760.4, R760.5).
//!
//! `commit_prepare` calls [`refuse_row_writes`] once per generic node write method, after the
//! graph-level write check. Two rules run here, both against the CURRENT stored rows:
//! a write may not forge a node that confers authority, and a write must pass the same row
//! rule as a read of the node it changes. A node the caller cannot see answers exactly as an
//! absent node does, so existence does not leak.

use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_mutation_types::governance_record::RecordWrites;
use medulla_protocol_types::protocol::Method;
use medulla_server_api_knob_config::caller_rows::{
    AccessKeys, CallerRows, RowWriter, StatementCaller,
};

use super::MutationCtx;

/// Refuse a generic node write that forges authority or changes a node the caller cannot see.
pub(super) fn refuse_row_writes(ctx: &MutationCtx<'_>, method: &Method) -> Result<(), String> {
    // MEDULLA-IDENTITY-R760.8: a governance record is written by a System identity only. The
    // admin capability does not stand for it, so this runs before the privileged shortcut,
    // and a write with no verified caller is not a System write: it fails closed.
    let system = writer_is_system(ctx.isolation, ctx.caller, ctx.anonymous);
    medulla_kernel::governance_guard::refuse_governance_write(method, ctx.core.as_ref(), system)?;
    medulla_kernel::governance_guard::refuse_governance_clear(method, ctx.core.as_ref(), system)?;
    let Some(caller) = ctx.caller else {
        return Ok(());
    };
    RowWriter {
        isolation: ctx.isolation,
        agent: caller,
        tenant: ctx.tenant_scope,
    }
    .refuse(ctx.core.as_ref(), method)
}

/// `method` as its caller may write it: an end of an edge the caller cannot read is replaced by
/// a missing one (MEDULLA-IDENTITY-R760.9). An end with the reserved id of a governance record
/// is refused by that id first (R760.8), stored or not. The engine itself and a replicated apply the leader
/// has judged write `method` as it is.
pub fn with_readable_ends(
    isolation: &medulla_isolation::isolation::IsolationLayer,
    caller: Option<&str>,
    tenant: &str,
    anonymous: bool,
    core: &GraphCore,
    method: Method,
) -> Result<Method, String> {
    match caller {
        Some(agent)
            if !super::consensus_apply_is_authorized()
                && !writer_is_system(isolation, caller, anonymous) =>
        {
            medulla_kernel::governance_guard::refuse_reserved_ends(&method)?;
            RowWriter {
                isolation,
                agent,
                tenant,
            }
            .with_readable_ends(core, method)
        }
        _ => Ok(method),
    }
}

/// Whether `method` is a write statement: text in a query language that reads before it writes.
fn is_write_statement(method: &Method) -> bool {
    matches!(method, Method::ApplyMutation { .. })
        || super::is_query_gateway_method(method)
        || super::is_rdf_gateway_method(method)
}

/// Whether the statement removes the whole content of its graph.
fn clears_the_graph(method: &Method) -> bool {
    match method {
        Method::DropNamedGraph => true,
        #[cfg(feature = "rdf")]
        Method::ApplyMutation { query, .. } => medulla_rdf::update::parse_update(query)
            .is_ok_and(|update| medulla_rdf::update::clears_graph(&update, None)),
        _ => false,
    }
}

/// The rows `method` runs on when it is a write statement: the ones its verified caller may
/// read (MEDULLA-IDENTITY-R760.9). Any other method, the engine itself and a replicated apply
/// the leader has judged run on the complete staged image.
pub(super) fn statement_rows<'a>(
    ctx: &MutationCtx<'a>,
    method: &Method,
    staged: Arc<GraphCore>,
) -> Result<CallerRows<'a>, String> {
    let system = !is_write_statement(method)
        || super::consensus_apply_is_authorized()
        || writer_is_system(ctx.isolation, ctx.caller, ctx.anonymous);
    let caller = if system {
        StatementCaller::System
    } else {
        StatementCaller::of(ctx.read_authority, ctx.graph_name, ctx.owner)?
    };
    // RDF has no word for the access keys of a row.
    let keys =
        if matches!(method, Method::ApplyMutation { .. }) || super::is_rdf_gateway_method(method) {
            AccessKeys::Held
        } else {
            AccessKeys::Judged
        };
    let graph = Arc::clone(&staged);
    let rows = CallerRows::open(caller, keys, &graph, staged)?;
    if matches!(method, Method::CypherQuery { .. }) {
        rows.refuse_unseen_rows();
    }
    if clears_the_graph(method) {
        rows.admit_clear()?;
    }
    Ok(rows)
}

/// Refuse a staged row delta that creates, changes or removes a governance record unless a
/// System identity commits it (MEDULLA-IDENTITY-R760.8).
///
/// Every write that is not a routed row method (a query or SPARQL update, an RDF load, an
/// ingest, a graph import, a handler-applied node) commits as the row delta between the
/// base and the staged image, so judging the delta judges what is written, whatever syntax
/// produced it. A replica judges an entry by what the leader admitted; a write with no
/// verified caller is judged as a writer that is not System.
pub(super) fn refuse_staged_governance_writes(
    ctx: &MutationCtx<'_>,
    base: &medulla_graph_core::graph::GraphSnapshot,
    operations: &[Method],
) -> Result<(), String> {
    medulla_kernel::governance_guard::refuse_governance_delta(
        base,
        operations,
        record_writes(ctx).admitted(),
    )
}

/// Who owns the nodes a statement creates: its caller, unless that is a System writer
/// (MEDULLA-IDENTITY-R760.6).
pub(super) fn staged_owner(
    ctx: &MutationCtx<'_>,
) -> medulla_server_api_knob_config::mutation_batch::node_stamp::OwnerStamp {
    use medulla_server_api_knob_config::mutation_batch::node_stamp::OwnerStamp;
    if writer_is_system(ctx.isolation, ctx.caller, ctx.anonymous) {
        OwnerStamp::Never
    } else {
        OwnerStamp::WithTenant
    }
}

/// Whether the commit of `ctx` may write governance records (MEDULLA-IDENTITY-R760.8): its
/// writer is the System identity, or the leader admitted the entry a replica applies.
pub(super) fn record_writes(ctx: &MutationCtx<'_>) -> RecordWrites {
    if super::consensus_apply_is_authorized() {
        medulla_kernel::kernel::dispatch_support::record_writes()
    } else {
        RecordWrites::of_system(writer_is_system(ctx.isolation, ctx.caller, ctx.anonymous))
    }
}

/// Whether the writer is the process itself: a registered System identity, or the one owner
/// of an explicit anonymous local store (the server-set origin, never a caller-supplied key).
/// A write with no verified caller is neither, so it is judged as any other writer is.
///
/// The one place every governance judgement asks this question.
pub fn writer_is_system(
    isolation: &medulla_isolation::isolation::IsolationLayer,
    caller: Option<&str>,
    anonymous: bool,
) -> bool {
    anonymous || caller.is_some_and(|caller| isolation.is_system(caller))
}
