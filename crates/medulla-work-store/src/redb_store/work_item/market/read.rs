//! Tenant-bound Gap reads: one Gap by canonical id, or one bounded keyset page.
//! MVCC snapshot reads over the graph shard's own node table -- never the
//! writer thread, never a MutationBatch.

use medulla_work_types_orchestration::work_market::lifecycle::validate_gap_get;
use medulla_work_types_orchestration::{
    work_market::gap_row_key, work_market::is_tenant_gap, work_market::GapListRequest,
    work_market::GapPage, work_market::GapView,
};

use super::*;

/// `GapGet`: the caller's view of one Gap, `None` when `tenant` has no Gap
/// with this id. Another tenant's Gap lives under another key, so it is never
/// even addressed.
pub fn read_gap(
    shard: &Shard,
    graph: &str,
    tenant: &str,
    gap_id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<GapView>, String> {
    validate_gap_get(tenant, gap_id)?;
    let key = gap_row_key(tenant, gap_id);
    let (_, row) = medulla_work_item_records::redb_store::work_item::read::snapshot_row(
        shard, graph, &key, crypto,
    )?;
    row.filter(|row| is_tenant_gap(row, tenant))
        .map(|row| GapView::from_row(&row))
        .transpose()
}

/// `GapList`: one bounded page of `request.tenant`'s Gaps in row-key order.
pub fn list_gaps(
    shard: &Shard,
    graph: &str,
    request: &GapListRequest,
    crypto: DurableCrypto<'_>,
) -> Result<GapPage, String> {
    request.validate()?;
    let resume_after = request.resume_after()?;
    let page = medulla_work_item_records::redb_store::work_item::read::scan_keyset_page(
        shard,
        graph,
        request,
        resume_after.as_deref(),
        crypto,
    )?;
    Ok(GapPage {
        gaps: page.items,
        next_cursor: page.next_cursor,
    })
}
