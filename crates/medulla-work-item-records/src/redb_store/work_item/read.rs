//! Tenant-bound native WorkItem reads (EH-219): one row by id, or one bounded
//! keyset page. MVCC snapshot reads over the graph shard's own node table --
//! never the writer thread, never a MutationBatch.
//!
//! The projection, the tenant filter and the page rule live in
//! [`medulla_work_types_orchestration::work_item_read`]; this module only walks the stored rows.

use medulla_types::keyset_page::{KeysetListing, KeysetPage, KeysetScan};
use medulla_work_types_orchestration::{
    work_item_read::validate_work_item_get, work_item_read::validate_work_item_transitions,
    work_item_read::CommittedOutcomeRefs, work_item_read::WorkItemListRequest,
    work_item_read::WorkItemOutcomeView, work_item_read::WorkItemPage,
    work_item_read::WorkItemTransitionEntry, work_item_read::WorkItemTransitionPage,
    work_item_read::WorkItemView,
};

use medulla_store::redb_store::open_items;
use medulla_store::redb_store::{
    decode_durable,
    store_types::{NODES, WORK_ITEM_TRANSITIONS},
    DurableCrypto, Shard,
};

type NodeTable = medulla_storage::ScopedOwnerTable<(&'static str, &'static str), &'static [u8]>;
type NodeRow = serde_json::Map<String, serde_json::Value>;

/// One stored node row, decoded.
fn stored_row(
    nodes: &NodeTable,
    graph: &str,
    node_id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<NodeRow>, String> {
    nodes
        .get((graph, node_id))?
        .map(|value| decode_durable(&crypto.unseal(value.value())?))
        .transpose()
}

/// Open `graph`'s node table on an MVCC snapshot and read one decoded row of
/// it. The table is returned so a caller can follow a reference the row holds
/// within the SAME snapshot.
pub fn snapshot_row(
    shard: &Shard,
    graph: &str,
    node_id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<(NodeTable, Option<NodeRow>), String> {
    let handle = shard.graph(graph)?;
    let read = shard.read(&handle)?;
    let nodes = read.scoped_owner_table(NODES)?;
    let row = stored_row(&nodes, graph, node_id, crypto)?;
    Ok((nodes, row))
}

/// One page of `work_item_id`'s transition ledger (MEDULLA-DURABLE-KERNEL-R028.2.1), in ascending
/// `lifecycle_revision` (commit order). `None` when no row with this id is a WorkItem of
/// `tenant`, exactly as [`read_work_item`] answers, so a cross-tenant read learns nothing. The row
/// check and the ledger scan share one read snapshot, and the read writes nothing. `cursor` is the
/// decimal `lifecycle_revision` of the last entry of the previous page.
pub fn list_work_item_transitions(
    shard: &Shard,
    graph: &str,
    tenant: &str,
    work_item_id: &str,
    cursor: Option<&str>,
    limit: u32,
    crypto: DurableCrypto<'_>,
) -> Result<Option<WorkItemTransitionPage>, String> {
    let after = validate_work_item_transitions(tenant, work_item_id, cursor, limit)?;
    let handle = shard.graph(graph)?;
    let read = shard.read(&handle)?;
    let nodes = read.scoped_owner_table(NODES)?;
    let Some(row) = stored_row(&nodes, graph, work_item_id, crypto)? else {
        return Ok(None);
    };
    if WorkItemView::from_tenant_row(work_item_id, &row, tenant)?.is_none() {
        return Ok(None);
    }
    let ledger = read.scoped_owner_table(WORK_ITEM_TRANSITIONS)?;
    let start = after.map_or(Ok(0), |revision| {
        revision
            .checked_add(1)
            .ok_or_else(|| "ListWorkItemTransitions cursor is past the last revision".to_string())
    })?;
    let wanted = usize::try_from(limit).map_err(|error| error.to_string())? + 1;
    let mut entries = Vec::with_capacity(wanted);
    let mut revisions = Vec::with_capacity(wanted);
    for stored in ledger.range_inclusive(
        (graph, work_item_id, start),
        (graph, work_item_id, u64::MAX),
    )? {
        let (key, value) = stored.map_err(|error| error.to_string())?;
        let entry: WorkItemTransitionEntry = decode_durable(&crypto.unseal(value.value())?)?;
        revisions.push(key.value().2);
        entries.push(entry);
        if entries.len() == wanted {
            break;
        }
    }
    let more = entries.len() == wanted;
    if more {
        entries.pop();
        revisions.pop();
    }
    let next_cursor = more.then(|| revisions.last().map(u64::to_string)).flatten();
    Ok(Some(WorkItemTransitionPage {
        entries,
        next_cursor,
    }))
}

/// The caller's view of one WorkItem, `None` when no row with this id is a
/// WorkItem of `tenant`.
pub fn read_work_item(
    shard: &Shard,
    graph: &str,
    tenant: &str,
    work_item_id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<WorkItemView>, String> {
    validate_work_item_get(tenant, work_item_id)?;
    let (_, row) = snapshot_row(shard, graph, work_item_id, crypto)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let Some(mut view) = WorkItemView::from_tenant_row(work_item_id, &row, tenant)? else {
        return Ok(None);
    };
    // The receipt of the current attempt, from its own table.
    let attempt = row
        .get("attempt")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let handle = shard.graph(graph)?;
    let read = shard.read(&handle)?;
    let receipts = read.scoped_owner_table(super::effect::EFFECT_RECEIPTS)?;
    if let Some(bytes) = receipts.get((graph, work_item_id, attempt))? {
        let receipt: medulla_work_types_orchestration::work_item_read::EffectReceipt =
            decode_durable(&crypto.unseal(bytes.value())?)?;
        view.effect_receipt = Some(receipt.receipt_ref);
    }
    Ok(Some(view))
}

/// `GetWorkItemOutcome` (graph-os MEDULLA-3): a WorkItem of `tenant` and the
/// provenance its native terminal commit bound. `None` when the item is not
/// visible to `tenant` or carries no committed outcome bundle.
pub fn read_work_item_outcome(
    shard: &Shard,
    graph: &str,
    tenant: &str,
    work_item_id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<WorkItemOutcomeView>, String> {
    validate_work_item_get(tenant, work_item_id)?;
    let handle = shard.graph(graph)?;
    let read = shard.read(&handle)?;
    let nodes = read.scoped_owner_table(NODES)?;
    let row = stored_row(&nodes, graph, work_item_id, crypto)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let Some(work_item) = WorkItemView::from_tenant_row(work_item_id, &row, tenant)? else {
        return Ok(None);
    };
    let Some(refs) = CommittedOutcomeRefs::from_row(&row) else {
        return Ok(None);
    };
    let outcome = verified_outcome(&nodes, graph, &refs, crypto)?;
    let terminal_event = match (
        row.get(medulla_work_types_orchestration::work_item_read::WORK_ITEM_EVENT_BATCH),
        row.get(medulla_work_types_orchestration::work_item_read::WORK_ITEM_EVENT_DIGEST),
    ) {
        (None, None) => {
            medulla_work_types_orchestration::work_item_read::TerminalEventRead::default()
        }
        (Some(batch), Some(digest)) => {
            let batch = batch
                .as_str()
                .ok_or("invalid terminal event batch binding")?;
            let digest = digest
                .as_str()
                .ok_or("invalid terminal event digest binding")?;
            let receipt = medulla_transaction::read_ledger(&read, batch)?
                .ok_or("committed terminal receipt is missing")?;
            let records = medulla_transaction::read_outbox(&read, batch)?;
            terminal_event::project(
                read.scope(),
                tenant,
                work_item_id,
                batch,
                digest,
                &receipt,
                &records,
            )?
        }
        _ => return Err("incomplete terminal event binding".into()),
    };
    Ok(Some(WorkItemOutcomeView {
        work_item: work_item.disclosed(Default::default()),
        trace_ref: refs.trace_ref,
        tool_call_refs: refs.tool_call_refs,
        outcome_ref: refs.outcome_ref,
        outcome,
        terminal_event,
    }))
}

/// The OutcomeEvaluation receipt's stored properties, refused unless they are
/// byte-for-byte the ones the terminal commit bound (a generic writer can
/// reach a receipt row; it cannot make it match the recorded digest).
fn verified_outcome(
    nodes: &NodeTable,
    graph: &str,
    refs: &CommittedOutcomeRefs,
    crypto: DurableCrypto<'_>,
) -> Result<Option<NodeRow>, String> {
    use sha2::{Digest, Sha256};
    let Some(digest) = refs.outcome_digest.as_deref() else {
        return Ok(None);
    };
    let value = nodes
        .get((graph, refs.outcome_ref.as_str()))?
        .ok_or_else(|| "committed OutcomeEvaluation receipt is missing".to_string())?;
    let bytes = crypto.unseal(value.value())?;
    if hex::encode(Sha256::digest(&bytes)) != digest {
        return Err("OutcomeEvaluation receipt no longer matches its committed digest".into());
    }
    decode_durable(&bytes).map(Some)
}

/// One page of `tenant`'s WorkItems in node-id order, resumed strictly after
/// the request cursor's row.
pub fn list_work_items(
    shard: &Shard,
    graph: &str,
    request: &WorkItemListRequest,
    crypto: DurableCrypto<'_>,
) -> Result<WorkItemPage, String> {
    request.validate()?;
    let resume_after = request.resume_after()?;
    scan_keyset_page(shard, graph, request, resume_after.as_deref(), crypto).map(Into::into)
}

/// One page of a tenant-bound native listing over one snapshot (MEDULLA-DURABLE-KERNEL-R028.10).
///
/// The rows come from the list entries, so the page costs what it shows and not what the graph
/// holds. A row that an entry names and that can not be read is refused by its name.
pub fn scan_keyset_page<L: KeysetListing>(
    shard: &Shard,
    graph: &str,
    listing: &L,
    resume_after: Option<&str>,
    crypto: DurableCrypto<'_>,
) -> Result<KeysetPage<L::Item>, String> {
    let handle = shard.graph(graph)?;
    let read = shard.read(&handle)?;
    let nodes = read.scoped_owner_table(NODES)?;
    let ledger = read.scoped_owner_table(WORK_ITEM_TRANSITIONS)?;
    let mut page = KeysetScan::new(listing);
    let scope = listing.scope();
    let mut ids = open_items::ListedIds::new(&ledger, &nodes, crypto, graph, &scope, resume_after)?;
    while let Some(id) = ids.next_id()? {
        let Some(row) = nodes.get((graph, id.as_str()))? else {
            continue;
        };
        let stored = open_items::read_row(&ledger, graph, &id, row.value(), crypto)?;
        let open_items::StoredRow::Readable(props) = stored else {
            continue;
        };
        if !page.offer(&id, row.value().len(), &props)? {
            break;
        }
    }
    Ok(page.finish())
}

pub mod terminal_event;
