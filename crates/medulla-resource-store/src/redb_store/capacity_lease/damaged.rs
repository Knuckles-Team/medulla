//! `RevokeCapacity` of a lease whose stored row can not be read (MEDULLA-PLACEMENT-R786.13).
//!
//! The answer to the `AcquireCapacity` that issued the lease is a record of its own, kept under
//! the tenant of the lease. It proves the tenant and gives the lease as it was issued. How much
//! the lease held at the end follows from its cell: what the cell counts as leased, less what the
//! leases that can be read hold.

use std::collections::BTreeMap;

use super::*;

/// End the damaged lease. `None` when the tenant of the request has no answer that names it, as
/// for a lease of another tenant.
pub fn revoke(
    write: &ShardWrite<'_>,
    graph: &str,
    request: &CapacityRevokeRequest,
    crypto: DurableCrypto<'_>,
    log: &mut TransitionLog,
) -> Result<Option<CapacityMutationResult>, String> {
    let Some(mut lease) = as_issued(write, graph, request, crypto)? else {
        return Ok(None);
    };
    let admin = CapacityLeaseFacts {
        caller_holds_admin: true,
        ..CapacityLeaseFacts::default()
    };
    let now_ms = request.now_ms;
    fire_logged(&mut lease, CapacityLeaseEvent::Revoke, &admin, now_ms, log)?;
    let mut leases = LeaseRows::open(write, graph, crypto)?;
    leases.put(&lease)?;
    let message = match leases.open_leases() {
        Ok(open) => {
            free_unheld(write, graph, &open, now_ms, &mut leases, crypto, log)?;
            "the stored row was damaged; the lease was rebuilt from the answer that issued it"
        }
        // What this lease held can not be told from what the other damaged ones hold.
        Err(_) => {
            "the stored row was damaged; the place it held becomes free only when the last \
             damaged lease of the graph has ended"
        }
    };
    Ok(Some(CapacityMutationResult {
        schema_version: NativeControlSchemaVersion::V1,
        decision: CapacityDecision::Revoked,
        leases: vec![lease],
        message: Some(message.to_string()),
    }))
}

/// The lease as the answer to its request gave it.
fn as_issued(
    write: &ShardWrite<'_>,
    graph: &str,
    request: &CapacityRevokeRequest,
    crypto: DurableCrypto<'_>,
) -> Result<Option<CapacityLease>, String> {
    let tenant = request.tenant_ref.as_str();
    let answers = write.graph(graph)?.open_scoped_table(IDEMPOTENCY)?;
    let after = format!("{tenant}\0");
    for row in answers.range_inclusive((graph, tenant, ""), (graph, after.as_str(), ""))? {
        let (_, value) = row.map_err(|error| error.to_string())?;
        let lease = issued_by(value.value(), tenant, &request.lease_id, crypto);
        if lease.is_some() {
            return Ok(lease);
        }
    }
    Ok(None)
}

/// [`as_issued`] for a read of the graph.
pub fn as_issued_read(
    answers: &ScopedOwnerTable<(&'static str, &'static str, &'static str), &'static [u8]>,
    graph: &str,
    tenant: &str,
    lease_id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<CapacityLease>, String> {
    let after = format!("{tenant}\0");
    for row in answers.range_inclusive((graph, tenant, ""), (graph, after.as_str(), ""))? {
        let (_, value) = row.map_err(|error| error.to_string())?;
        let lease = issued_by(value.value(), tenant, lease_id, crypto);
        if lease.is_some() {
            return Ok(lease);
        }
    }
    Ok(None)
}

/// The lease, when this stored answer issued it to the tenant.
fn issued_by(
    stored: &[u8],
    tenant: &str,
    lease_id: &str,
    crypto: DurableCrypto<'_>,
) -> Option<CapacityLease> {
    // An answer that can not be read proves nothing; another one may.
    let answer = crypto
        .unseal(stored)
        .and_then(|bytes| decode_durable::<DurableReplay>(&bytes))
        .ok()
        .filter(|replay| replay.operation == "acquire")
        .and_then(|replay| replay.decode_result::<CapacityAcquireResult>().ok());
    let issued = answer.into_iter().flat_map(|answer| answer.leases);
    issued
        .filter(|lease| lease.lease_id == lease_id && lease.tenant_ref == tenant)
        .last()
}

/// Bring every cell to what its open leases hold, and offer what became free to its queue.
fn free_unheld(
    write: &ShardWrite<'_>,
    graph: &str,
    open: &[CapacityLease],
    now_ms: u64,
    leases: &mut LeaseRows<'_, '_>,
    crypto: DurableCrypto<'_>,
    log: &mut TransitionLog,
) -> Result<(), String> {
    let mut held: BTreeMap<&str, u64> = BTreeMap::new();
    for lease in open.iter().filter(|lease| lease.state.holds_capacity()) {
        let sum = held.entry(&lease.cell_id).or_default();
        *sum = sum.saturating_add(lease.amount);
    }
    let rows = write.graph(graph)?;
    let cells = rows.open_scoped_table(CELLS)?;
    let mut usage = rows.open_scoped_table(USAGE)?;
    let mut unheld = Vec::new();
    for row in usage.scope_rows()? {
        let (key, value) = row?;
        let cell_id = key.value().1;
        let mut counted = usage_row(value.value(), crypto, graph, cell_id)?;
        let holds = held.get(cell_id).copied().unwrap_or(0);
        if counted.leased_amount > holds {
            counted.leased_amount = holds;
            unheld.push((cell_id.to_string(), counted));
        }
    }
    for (cell_id, counted) in &unheld {
        let sealed = encode(counted)?;
        usage.insert((graph, cell_id.as_str()), crypto.seal(&sealed).as_ref())?;
        let site = GrantSite {
            graph,
            cell_id,
            now_ms,
        };
        grant_next_cell(&cells, leases, &mut usage, site, crypto, log)?;
    }
    Ok(())
}
