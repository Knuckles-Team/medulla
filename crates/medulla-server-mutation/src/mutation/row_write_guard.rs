//! The write-time row guards of the commit chokepoint (MEDULLA-IDENTITY-R760.4, R760.5).
//!
//! `commit_prepare` calls [`refuse_row_writes`] once per generic node write method, after the
//! graph-level write check. Two rules run here, both against the CURRENT stored rows:
//! a write may not forge a node that confers authority, and a write must pass the same row
//! rule as a read of the node it changes. A node the caller cannot see answers exactly as an
//! absent node does, so existence does not leak.

use std::sync::Arc;

use medulla_capabilities::rows::{method_rows, RowsOf};
use medulla_graph_core::graph::GraphCore;
use medulla_kernel::kernel::dispatch_support::MarkedRowWork;
use medulla_mutation_types::governance_record::{RecordWrites, StateWrites};
use medulla_protocol_types::protocol::{Method, MethodWriteFamily};
use medulla_query_types::wire::BatchOperation;
use medulla_row_guards::state_guard::refuse_moved_state;
use medulla_server_api_knob_config::caller_rows::{
    AccessKeys, CallerRows, EngineRows, RowWriter, StatementCaller,
};
use medulla_server_api_knob_config::carrier::GraphReadAuthority;

use super::MutationCtx;

/// Refuse a generic node write that forges authority, changes a node the caller cannot see or
/// moves the state of a record past its machine. The last one holds for `System` and without
/// sign-in too, and it is judged last, so it tells nothing of a row the caller cannot see.
pub(super) fn refuse_row_writes(ctx: &MutationCtx<'_>, method: &Method) -> Result<(), String> {
    refuse_foreign_row_writes(ctx, method)?;
    let rows = medulla_row_guards::sealed_guard::RowsOfWrites::read(ctx.core.as_ref(), [method])?;
    refuse_states_moved_by(ctx.core.as_ref(), &rows, [method], request_writes(ctx))
}

/// What the request of `ctx` says about the records it writes: the operation that remembers names
/// the author of a memory (MEDULLA-DECISION-ENGINE-R651.14).
fn request_writes(ctx: &MutationCtx<'_>) -> RecordWrites {
    let records = medulla_kernel::kernel::dispatch_support::record_writes();
    records.with_authors(records.authors() || names_authors(ctx))
}

/// Whether the operation of `ctx` is the one that names the author of a memory.
fn names_authors(ctx: &MutationCtx<'_>) -> bool {
    ctx.status_writer == medulla_types::edit_machine::StatusWriter::MemoryUsage
}

/// Refuse a write of `methods` that names the author of a memory, moves the state of a record past its machine, or stores a row
/// filter that cannot work in `core`, whoever sends it. Every way to the rows of a graph asks this,
/// after the rules on who may write. `rows` are the stored rows of `core`.
pub fn refuse_moved_states<'a>(
    core: &GraphCore,
    rows: &dyn medulla_row_guards::sealed_guard::StoredNodeRows,
    methods: impl IntoIterator<Item = &'a Method>,
) -> Result<(), String> {
    let records = medulla_kernel::kernel::dispatch_support::record_writes();
    refuse_states_moved_by(core, rows, methods, records)
}

fn refuse_states_moved_by<'a>(
    core: &GraphCore,
    rows: &dyn medulla_row_guards::sealed_guard::StoredNodeRows,
    methods: impl IntoIterator<Item = &'a Method>,
    records: RecordWrites,
) -> Result<(), String> {
    let filters = refuse_moved_state(methods, rows, records)?;
    #[cfg(feature = "query")]
    super::stored_filter::refuse_unusable_filters(core, &filters)?;
    #[cfg(not(feature = "query"))]
    let _ = (core, filters);
    Ok(())
}

fn refuse_foreign_row_writes(ctx: &MutationCtx<'_>, method: &Method) -> Result<(), String> {
    // MEDULLA-IDENTITY-R760.8: a governance record is written by a System identity only. The
    // admin capability does not stand for it, so this runs before the privileged shortcut,
    // and a write with no verified caller is not a System write: it fails closed.
    let system = writer_is_system(ctx.isolation, ctx.caller);
    medulla_server_api_knob_config::media_rows::refuse_named_media_rows(method)?;
    medulla_row_guards::governance_guard::refuse_governance_write(
        method,
        ctx.core.as_ref(),
        system,
    )?;
    medulla_row_guards::governance_guard::refuse_governance_clear(
        method,
        ctx.core.as_ref(),
        system,
    )?;
    let Some(caller) = ctx.caller else {
        return Ok(());
    };
    let writer = RowWriter {
        isolation: ctx.isolation,
        agent: caller,
        principal: ctx.principal,
        tenant: ctx.tenant_scope,
        scopes: scopes_of(ctx.read_authority),
        in_agent_run: in_agent_run(ctx.read_authority),
        reader: reader_of(ctx.read_authority),
    };
    if !system && matches!(method, Method::ClearGraph) {
        writer.admit_clear(ctx.core, ctx.graph_name, ctx.owner)?;
    }
    let (core, kept) = (ctx.core.as_ref(), kept_rows(ctx));
    // MEDULLA-IDENTITY-R023.18: the gateway has admitted the typed records of a verified carrier,
    // and the serving graph takes the method as it is. Without a carrier only the compile admits.
    if ctx
        .read_authority
        .is_some_and(|authority| authority.carrier().is_some())
    {
        writer.refuse_keeping(core, method, kept)
    } else {
        writer.refuse_before_admission(core, method, kept)
    }
}

/// The rows of the engine the operation of `ctx` says it keeps: the usage counter for
/// `MemoryRemember`, the records of the tenant for an operation that keeps them for several
/// writers.
fn kept_rows(ctx: &MutationCtx<'_>) -> EngineRows {
    use medulla_types::edit_machine::StatusWriter;
    match ctx.status_writer {
        StatusWriter::MemoryUsage => EngineRows::UsageCounter,
        StatusWriter::TenantRecords | StatusWriter::EditMachine => EngineRows::TenantRecords,
        StatusWriter::FinanceRecords => EngineRows::FinanceRecords,
        StatusWriter::PackRecords => EngineRows::PackRecords,
        StatusWriter::Caller | StatusWriter::Replicated => EngineRows::Nothing,
    }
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
    read_authority: Option<&GraphReadAuthority>,
    method: Method,
) -> Result<Method, String> {
    if super::consensus_apply_is_authorized() {
        return Ok(method);
    }
    let system = writer_is_system(isolation, caller);
    let writer = caller
        .filter(|_| !(anonymous && system))
        .map(|agent| RowWriter {
            isolation,
            agent,
            principal: None,
            tenant,
            scopes: scopes_of(read_authority),
            in_agent_run: in_agent_run(read_authority),
            reader: reader_of(read_authority),
        });
    // A row a write replaces keeps its markings, whoever writes it.
    let method =
        medulla_server_api_knob_config::caller_rows::keep_markings(core, writer.as_ref(), method);
    let Some(writer) = writer else {
        return Ok(method);
    };
    if !system {
        medulla_row_guards::governance_guard::refuse_reserved_ends(&method)?;
    }
    writer.with_readable_ends(core, method)
}

/// Whether `method` runs on a copy without the rows its caller may not read. That copy costs the
/// whole graph, so it is only for a method that itself reads the whole graph or a query over it:
/// a statement, an import, a sweep, a derivation, a summary over other rows. A method that names
/// its rows has them judged one by one, and a claim passes over the rows of others.
fn runs_on_a_copy(method: &Method) -> Result<bool, String> {
    let named_or_claimed = matches!(
        method,
        Method::ClaimNext { .. }
            | Method::Batch { .. }
            | Method::EvictBelow { .. }
            | Method::Maintain { .. }
            | Method::AddSceneObject { .. }
            | Method::Reparent { .. }
            | Method::StartTrajectory { .. }
            | Method::AppendStep { .. }
    );
    Ok(!named_or_claimed && method_rows(method)? == RowsOf::NotKnownBeforehand)
}

/// The labels `method` claims a row of, and whether it claims one row only.
fn claimed_labels(method: &Method) -> (Vec<&str>, bool) {
    match method {
        Method::ClaimNext { label, .. } => (vec![label], true),
        Method::Batch { operations } => (
            operations
                .iter()
                .filter_map(|operation| match operation {
                    BatchOperation::ClaimNext { label, .. } => Some(label.as_str()),
                    _ => None,
                })
                .collect(),
            false,
        ),
        _ => (Vec::new(), true),
    }
}

/// The verified scopes of a request; none without a verified authority.
fn scopes_of(read_authority: Option<&GraphReadAuthority>) -> &[String] {
    read_authority
        .and_then(GraphReadAuthority::carrier)
        .map_or(&[], |carrier| carrier.scopes())
}

/// Whether the request belongs to a run of an agent.
fn in_agent_run(read_authority: Option<&GraphReadAuthority>) -> bool {
    read_authority
        .and_then(GraphReadAuthority::carrier)
        .is_some_and(|carrier| carrier.acting_run().is_some())
}

/// Who writes, for the rows kept for one agent.
fn reader_of(read_authority: Option<&GraphReadAuthority>) -> &medulla_graph_core::rls::Reader {
    read_authority.map_or(
        &medulla_graph_core::rls::UNKNOWN_READER,
        GraphReadAuthority::reader,
    )
}

/// The verified writer of `ctx`, or `None` for a write without a caller and for a replicated
/// apply the leader has judged. The rules themselves let `System` pass, except for the markings
/// of a row.
fn judged_writer<'a>(ctx: &MutationCtx<'a>) -> Option<RowWriter<'a>> {
    if is_local_owner(ctx) || super::consensus_apply_is_authorized() {
        return None;
    }
    ctx.caller.map(|agent| RowWriter {
        isolation: ctx.isolation,
        agent,
        principal: ctx.principal,
        tenant: ctx.tenant_scope,
        scopes: scopes_of(ctx.read_authority),
        in_agent_run: in_agent_run(ctx.read_authority),
        reader: reader_of(ctx.read_authority),
    })
}

/// Whether the caller of `ctx` may read the stored row `id`; an absent row hides nothing.
pub fn reads_row(ctx: &MutationCtx<'_>, id: &str) -> bool {
    judged_writer(ctx).is_none_or(|writer| writer.reads_row(ctx.core, id))
}

/// Refuse a staged row delta that changes or removes a row its caller may not read
/// (MEDULLA-IDENTITY-R760.5). The rows are read from the live graph, which stands at the version
/// the image was staged from; the image itself may hold only a part.
pub(super) fn refuse_staged_row_writes(
    ctx: &MutationCtx<'_>,
    method: &Method,
    operations: &[Method],
) -> Result<(), String> {
    refuse_foreign_staged_rows(ctx, method, operations)?;
    if super::consensus_apply_is_authorized() || restores_an_image(ctx, method) {
        return Ok(());
    }
    let rows = ctx.core.as_ref();
    refuse_states_moved_by(rows, rows, operations, request_writes(ctx))
}

fn refuse_foreign_staged_rows(
    ctx: &MutationCtx<'_>,
    method: &Method,
    operations: &[Method],
) -> Result<(), String> {
    if !super::consensus_apply_is_authorized() && !may_change_media_rows(method) {
        medulla_server_api_knob_config::media_rows::refuse_changed_media_rows(
            ctx.core, operations,
        )?;
    }
    let Some(mut writer) = judged_writer(ctx) else {
        return Ok(());
    };
    // Judged as the method it is, before it ran.
    writer.in_agent_run &= !medulla_server_api_knob_config::caller_rows::ages_memories(method);
    // The copy settled its own difference, and it knows whether the whole graph was cleared.
    if runs_on_a_copy(method)? {
        return Ok(());
    }
    let kept = if method.write_family() == Some(MethodWriteFamily::Broker) {
        EngineRows::QueueRows
    } else if keeps_stored_queries(method) || method_rows(method)? == RowsOf::EngineRecords {
        EngineRows::Records
    } else {
        kept_rows(ctx)
    };
    if matches!(method, Method::SyncMemorySnapshotStore { .. }) {
        let judged: Vec<Method> = operations
            .iter()
            .filter(|operation| !writes_a_document_row(ctx.core, operation))
            .cloned()
            .collect();
        return writer.refuse_changed_rows(ctx.core, &judged, kept);
    }
    if keeps_stored_queries(method) {
        return judged_as_what_it_keeps(method, || {
            writer.refuse_changed_rows(ctx.core, operations, kept)
        });
    }
    writer.refuse_changed_rows(ctx.core, operations, kept)
}

/// Run `judge`, in which a method that writes the engine's records of stored queries may write
/// them; for any other method nothing changes.
pub(super) fn judged_as_what_it_keeps<T>(method: &Method, judge: impl FnOnce() -> T) -> T {
    use medulla_kernel::kernel::dispatch_support::{judged_as_marked_row_work, MarkedRowWork};
    if keeps_stored_queries(method) {
        judged_as_marked_row_work(MarkedRowWork::StoredQuery, judge)
    } else {
        judge()
    }
}

/// Whether `method` writes the engine's records of stored queries and nothing else
/// (MEDULLA-IDENTITY-R760.47). A stored query itself only reads.
fn keeps_stored_queries(method: &Method) -> bool {
    matches!(
        method,
        Method::StoredQueryPut { .. }
            | Method::StoredQueryCall { .. }
            | Method::StoredQueryRetire { .. }
    )
}

/// Whether `operation` of the plan of a memory document writes a row of that document: a new one,
/// or one that belongs to the owner the plan gives to every row. The commit has judged the right to
/// the document itself, and a member of its team does not read the acknowledgments and candidates
/// (MEDULLA-DURABLE-KERNEL-R085.12). A row somebody else keeps under such an id is judged as ever.
fn writes_a_document_row(core: &GraphCore, operation: &Method) -> bool {
    let Method::AddNode {
        node_id,
        properties_msgpack,
    } = operation
    else {
        return false;
    };
    #[cfg(feature = "security")]
    {
        let owner = |row: &[u8]| medulla_graph_core::rls::row_visibility(row).owner;
        match core.get_node_properties_checked(node_id) {
            Ok(None) => true,
            Ok(Some(stored)) => {
                let stored = owner(&stored);
                stored.is_some() && stored == owner(properties_msgpack)
            }
            Err(_) => false,
        }
    }
    #[cfg(not(feature = "security"))]
    {
        let _ = (core, node_id, properties_msgpack);
        true
    }
}

/// Whether `method` is the media runtime itself, or removes the whole content of its graph
/// (MEDULLA-IDENTITY-R760.10).
fn may_change_media_rows(method: &Method) -> bool {
    #[cfg(feature = "modality-serving")]
    if matches!(method, Method::ServedModality { .. }) {
        return true;
    }
    matches!(method, Method::ClearGraph) || clears_the_graph(method)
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

/// The rows `method` runs on: for a method that runs on a copy the ones its verified caller may
/// read (MEDULLA-IDENTITY-R760.9), for any other the complete staged image, from which a claim
/// does not pick a row of others. The engine itself and a replicated apply the leader has judged
/// run on the complete image.
pub(super) fn statement_rows<'a>(
    ctx: &MutationCtx<'a>,
    method: &Method,
    staged: Arc<GraphCore>,
) -> Result<CallerRows<'a>, String> {
    if let Some(writer) = judged_writer(ctx) {
        let (labels, first) = claimed_labels(method);
        for label in labels {
            staged.withhold_from_claims(writer.unclaimable(&staged, label, first));
        }
    }
    let engine = !runs_on_a_copy(method)?
        || super::consensus_apply_is_authorized()
        || (writer_is_system(ctx.isolation, ctx.caller)
            && (ctx.anonymous || ctx.read_authority.is_none()));
    let caller = if engine {
        StatementCaller::System
    } else {
        StatementCaller::of(ctx.read_authority, ctx.core, ctx.graph_name, ctx.owner)?
    };
    // RDF has no word for the access keys of a row.
    let keys =
        if matches!(method, Method::ApplyMutation { .. }) || super::is_rdf_gateway_method(method) {
            AccessKeys::Held
        } else {
            AccessKeys::Judged
        };
    let graph = Arc::clone(&staged);
    let rows =
        CallerRows::open_with_results(caller, keys, &graph, staged, results_of(ctx, method))?;
    if clears_the_graph(method) {
        rows.admit_clear()?;
    }
    Ok(rows)
}

/// The reader whose kept results a stored-query call answers from and replaces.
pub(super) fn results_of(ctx: &MutationCtx<'_>, method: &Method) -> Option<String> {
    #[cfg(all(feature = "query", feature = "security"))]
    if matches!(method, Method::StoredQueryCall { .. }) {
        return ctx.read_authority.map(GraphReadAuthority::result_reader);
    }
    let _ = (ctx, method);
    None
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
    medulla_row_guards::governance_guard::refuse_governance_delta(
        base,
        operations,
        record_writes(ctx).admitted(),
    )
}

/// Who owns the nodes a statement creates: its caller, unless that is a System writer
/// (MEDULLA-IDENTITY-R760.6). The queues and streams of a graph belong to all who may write to
/// it: a counter that names its first writer, or a message that names its sender, would shut out
/// everybody else (MEDULLA-IDENTITY-R760.17), and so do the records an operation says it keeps.
///
/// What a caller writes itself always names it, also a row that carries a tenant
/// (MEDULLA-IDENTITY-R760.18). The gateway has stamped every method that states its rows, so such
/// a row arrives here without an owner only from an operation of the engine that built it.
pub(super) fn staged_owner(
    ctx: &MutationCtx<'_>,
    method: &Method,
) -> medulla_server_api_knob_config::mutation_batch::node_stamp::OwnerStamp {
    use medulla_kernel::kernel::dispatch_support::marked_row_work;
    use medulla_server_api_knob_config::mutation_batch::node_stamp::OwnerStamp;
    use medulla_types::edit_machine::StatusWriter;
    if marked_row_work() == Some(MarkedRowWork::ConnectorCatalog) {
        return OwnerStamp::Shared;
    }
    let keeps_records = matches!(
        ctx.status_writer,
        StatusWriter::TenantRecords
            | StatusWriter::PackRecords
            | StatusWriter::FinanceRecords
            | StatusWriter::EditMachine
    ) || marked_row_work() == Some(MarkedRowWork::ParticipantRecord);
    if writer_is_system(ctx.isolation, ctx.caller)
        || method.write_family() == Some(MethodWriteFamily::Broker)
        || keeps_records
    {
        return OwnerStamp::Never;
    }
    // An image an administrator restores may hold records of the engine.
    let restores = restores_an_image(ctx, method);
    let of_the_engine = ctx.status_writer != StatusWriter::Caller
        || restores
        || matches!(
            method_rows(method),
            Ok(RowsOf::EngineRecords | RowsOf::Known(_))
        );
    if of_the_engine {
        OwnerStamp::WithTenant
    } else {
        OwnerStamp::Always
    }
}

/// Whether `method` brings back an image of a graph for `System` or an administrator. The rows of
/// the image keep their owners; anybody else owns every row it brings in.
pub(super) fn restores_an_image(ctx: &MutationCtx<'_>, method: &Method) -> bool {
    matches!(
        method,
        Method::FromMsgpack { .. } | Method::ApplyLedger { .. } | Method::Reconcile { .. }
    ) && (writer_is_system(ctx.isolation, ctx.caller)
        || ctx
            .caller
            .is_some_and(|caller| ctx.isolation.has_admin_capability(caller)))
}

/// Whether the new rows of `method` keep an owner that is not the writer: the rows of a restored
/// image, and the rows of a memory document. No caller can send the plan of a memory document, and
/// its commit has compared the owner of every row with the stored head, so a member of the team of
/// the document saves in the name of its owner (MEDULLA-DURABLE-KERNEL-R085.12).
pub(super) fn keeps_named_owners(ctx: &MutationCtx<'_>, method: &Method) -> bool {
    matches!(method, Method::SyncMemorySnapshotStore { .. }) || restores_an_image(ctx, method)
}

/// Whether the commit of `ctx` may write governance records (MEDULLA-IDENTITY-R760.8): its
/// writer is the System identity, or the leader admitted the entry a replica applies.
pub(super) fn record_writes(ctx: &MutationCtx<'_>) -> RecordWrites {
    if super::consensus_apply_is_authorized() {
        medulla_kernel::kernel::dispatch_support::record_writes()
    } else {
        let request = request_writes(ctx);
        RecordWrites::of_system(writer_is_system(ctx.isolation, ctx.caller))
            .with_states(request.states())
            .with_authors(request.authors())
    }
}

/// What the commit of `methods` may write: [`record_writes`], and the states of the image that
/// `System` or an administrator brings back, when the image is all the commit brings.
pub(super) fn commit_writes(ctx: &MutationCtx<'_>, methods: &[Method]) -> RecordWrites {
    let records = record_writes(ctx);
    if matches!(methods, [method] if restores_an_image(ctx, method)) {
        records.with_states(StateWrites::AsStored)
    } else {
        records
    }
}

/// Whether the caller of `ctx` is the owner of an instance without sign-in. A program that such an
/// instance knows by a name of its own is judged by that name, and so is a run of an agent.
fn is_local_owner(ctx: &MutationCtx<'_>) -> bool {
    ctx.anonymous
        && writer_is_system(ctx.isolation, ctx.caller)
        && !in_agent_run(ctx.read_authority)
}

/// Whether the writer is a registered System identity. The owner of an instance without sign-in
/// is registered as one when it starts. A write with no verified caller is none, so it is judged
/// as any other writer is.
///
/// The one place every governance judgement asks this question.
pub fn writer_is_system(
    isolation: &medulla_isolation::isolation::IsolationLayer,
    caller: Option<&str>,
) -> bool {
    caller.is_some_and(|caller| isolation.is_system(caller))
}
