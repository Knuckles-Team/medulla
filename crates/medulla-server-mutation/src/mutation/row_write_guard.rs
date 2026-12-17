//! The write-time row guards of the commit chokepoint (MEDULLA-IDENTITY-R760.4, R760.5).
//!
//! `commit_prepare` calls [`refuse_row_writes`] once per generic node write method, after the
//! graph-level write check. Two rules run here, both against the CURRENT stored rows:
//! a write may not forge a node that confers authority, and a write must pass the same row
//! rule as a read of the node it changes. A node the caller cannot see answers exactly as an
//! absent node does, so existence does not leak.

use medulla_catalog_source_types::stewardship::ASSIGNMENT_LABEL;
use medulla_isolation::isolation::row_write::WriteShape;
use medulla_isolation::isolation::steward_rows::{stewarded_assets, writes_only_approval_fields};
use medulla_kernel::authority_guard::{refuse_authority_forgery, WriteCaller};
use medulla_kernel::sealed_guard::{written_nodes, StoredNodeRows};
use medulla_protocol_types::protocol::Method;

use super::MutationCtx;

const ASSIGNMENT_PAGE: usize = 100_000;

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
    let privileged = ctx.isolation.is_system(caller) || ctx.isolation.has_admin_capability(caller);
    if privileged {
        return Ok(());
    }
    let core = ctx.core.as_ref();
    let assignments = || {
        core.get_nodes_by_label_page(ASSIGNMENT_LABEL, None, ASSIGNMENT_PAGE)
            .into_iter()
            .map(|(_, blob)| blob)
            .collect::<Vec<_>>()
    };
    let steward_may_change = |node_id: &str, keys: &[&str]| {
        writes_only_approval_fields(keys.iter().copied())
            && stewarded_assets(caller, assignments().iter().map(Vec::as_slice)).contains(node_id)
    };
    for (node_id, fields) in written_nodes(method)? {
        let Some(stored) = core.get_node_properties(&node_id) else {
            continue;
        };
        let names: Vec<&str> = fields.iter().flatten().map(String::as_str).collect();
        let shape = match &fields {
            Some(_) => WriteShape::Fields(&names),
            None => WriteShape::Whole,
        };
        // The supplier captures only the shared core reference, so it is Copy:
        // passing it by value copies it, and the steward rule's capture plus
        // the next iteration still see `assignments`.
        let sees = ctx
            .isolation
            .writer_sees_row(caller, &node_id, &stored, shape, assignments);
        if !sees || !tenant_admits_write(ctx, &stored) {
            // MEDULLA-IDENTITY-R760.3: the maintenance principal's writes outside its own
            // rows are refused ACCESS_DENIED, not as hidden nodes: housekeeping never
            // writes a user row, and the refusal says so.
            if medulla_isolation::isolation::maintenance::is_maintenance(caller) {
                return Err(format!(
                    "ACCESS_DENIED: engine:maintenance may not write the row '{node_id}'"
                ));
            }
            return Err(format!("INVALID_ARGUMENT: node '{node_id}' does not exist"));
        }
    }
    // A create names no owner or tenant but its writer's (MEDULLA-IDENTITY-R760.6).
    medulla_kernel::authority_guard::refuse_forged_stamps(
        method,
        core as &dyn StoredNodeRows,
        caller,
        ctx.tenant_scope,
        privileged,
    )?;
    // Judged after the hidden-node rule, so a node the caller cannot see answers as absent.
    refuse_authority_forgery(
        method,
        core as &dyn StoredNodeRows,
        WriteCaller {
            agent_id: caller,
            privileged,
            steward_may_change: &steward_may_change,
        },
    )?;
    Ok(())
}

/// A row stamped with another tenant is hidden unless the caller's tenant tree reaches it.
fn tenant_admits_write(ctx: &MutationCtx<'_>, stored: &[u8]) -> bool {
    let stamp = medulla_types::msgpack::decode_property_value(stored)
        .ok()
        .and_then(|row| {
            row.get(medulla_types::tenant_identity::NODE_TENANT_PROPERTY)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        });
    let Some(stamp) = stamp else {
        return true;
    };
    if medulla_types::tenant_identity::same_tenant(&stamp, ctx.tenant_scope) {
        return true;
    }
    let reach = medulla_server_api_knob_config::read_scope::tenant_reach(
        &ctx.core.analysis_snapshot(),
        ctx.tenant_scope,
    );
    medulla_server_api_knob_config::read_scope::tenant_admits(&stamp, ctx.tenant_scope, &reach)
}

/// Refuse a staged row delta that creates, changes or removes a governance record unless a
/// System identity commits it (MEDULLA-IDENTITY-R760.8).
///
/// Every write that is not a routed row method (a query or SPARQL update, an RDF load, an
/// ingest, a graph import, a handler-applied node) commits as the row delta between the
/// base and the staged image, so judging the delta judges what is written, whatever syntax
/// produced it. A replicated apply was authorised on the leader and is not judged again; a
/// write with no verified caller is judged as a writer that is not System.
pub(super) fn refuse_staged_governance_writes(
    ctx: &MutationCtx<'_>,
    base: &medulla_graph_core::graph::GraphSnapshot,
    operations: &[Method],
) -> Result<(), String> {
    if super::consensus_apply_is_authorized() {
        return Ok(());
    }
    medulla_kernel::governance_guard::refuse_governance_delta(
        base,
        operations,
        writer_is_system(ctx.isolation, ctx.caller, ctx.anonymous),
    )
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
