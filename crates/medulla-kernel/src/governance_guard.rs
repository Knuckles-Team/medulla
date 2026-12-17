//! Generic writers may not create, change or remove a governance record
//! (MEDULLA-IDENTITY-R760.8).
//!
//! The kinds are the closed list of
//! [`medulla_mutation_types::governance_record`]: approval receipts, order confirmations,
//! re-authentications, spent marks, approval rules, rule seed markers and playbook runs. A
//! write is judged by what it writes: the row's label fields and the node id, both before
//! the write (so a relabel or a property update of a stored record is caught) and after it.
//! Only a registered System identity writes one, so a person, an agent or a delegated call
//! through any generic method is refused `POLICY_DENIED` naming the kind. A write that
//! leaves a stored record exactly as it is stays allowed, so retries are idempotent.
//!
//! This judges one row-level `Method` against the CURRENT stored rows, beside
//! [`crate::sealed_guard`] and [`crate::authority_guard`], at the commit chokepoint: the
//! routed row methods and every staged row delta (query, RDF, ingest and graph-import writes
//! all commit as row operations) pass it with the verified writer.

use medulla_mutation_types::governance_record::{
    governance_kind_of_id, governance_kind_of_row, governance_refusal,
};

use crate::protocol::Method;
use crate::sealed_guard::{
    created_row, decode_row, node_writes, row_after, NodeWrite, StoredNodeRows,
};

/// Refuse a generic node write that touches a governance record, unless `system` writes it.
pub fn refuse_governance_write(
    method: &Method,
    rows: &dyn StoredNodeRows,
    system: bool,
) -> Result<(), String> {
    if system {
        return Ok(());
    }
    for (write, create_only) in touches(method)? {
        let stored = rows.stored(write.node_id())?;
        judge(&write, create_only, stored.as_deref())?;
    }
    Ok(())
}

/// The base snapshot's rows for the ids a staged delta touches.
struct BaseRows<'a>(std::collections::HashMap<&'a str, &'a [u8]>);

impl StoredNodeRows for BaseRows<'_> {
    fn stored(&self, node_id: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.get(node_id).map(|blob| blob.to_vec()))
    }
}

/// Refuse a staged row delta (the operations between `base` and a staged image) that creates,
/// changes or removes a governance record, unless `system` commits it.
///
/// A query or SPARQL update, an RDF load, an ingest and a graph import do not arrive as
/// routed row methods: they commit as this delta. Judging it judges what is written,
/// whatever syntax produced it.
pub fn refuse_governance_delta(
    base: &crate::graph::GraphSnapshot,
    operations: &[Method],
    system: bool,
) -> Result<(), String> {
    if system {
        return Ok(());
    }
    let touched: std::collections::HashSet<&str> = operations
        .iter()
        .filter_map(|operation| match operation {
            Method::AddNode { node_id, .. } | Method::RemoveNode { node_id } => {
                Some(node_id.as_str())
            }
            _ => None,
        })
        .collect();
    let rows = BaseRows(
        base.nodes
            .iter()
            .filter(|(id, _)| touched.contains(id.as_str()))
            .map(|(id, blob)| (id.as_str(), blob.as_slice()))
            .collect(),
    );
    for operation in operations {
        refuse_governance_write(operation, &rows, false)?;
    }
    Ok(())
}

/// Every node write of `method`, each flagged when it can only create.
fn touches(method: &Method) -> Result<Vec<(NodeWrite<'_>, bool)>, String> {
    if let Method::CreateNodeIfAbsent {
        node_id,
        properties_msgpack,
    } = method
    {
        let write = NodeWrite::Replace(node_id.into(), properties_msgpack.into());
        return Ok(vec![(write, true)]);
    }
    Ok(node_writes(method)?
        .into_iter()
        .map(|write| (write, false))
        .collect())
}

fn judge(write: &NodeWrite<'_>, create_only: bool, stored: Option<&[u8]>) -> Result<(), String> {
    if stored.is_some() && create_only {
        return Ok(());
    }
    if stored.is_none() && matches!(write, NodeWrite::Remove(_)) {
        return Ok(());
    }
    let current = stored.and_then(decode_row);
    let after = match stored {
        Some(stored) => row_after(stored, current.clone(), write),
        None => created_row(write),
    };
    let kind = governance_kind_of_id(write.node_id())
        .or_else(|| current.as_ref().and_then(governance_kind_of_row))
        .or_else(|| after.as_ref().and_then(governance_kind_of_row));
    let Some(kind) = kind else {
        return Ok(());
    };
    if stored.is_some() && current.is_some() && after == current {
        return Ok(());
    }
    Err(governance_refusal(kind, write.node_id()))
}

#[cfg(test)]
mod tests;
