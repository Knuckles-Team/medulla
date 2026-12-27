//! The durable generic row applier's view of the row guards: the sealed-record rule (EH-558,
//! [`medulla_row_guards::sealed_guard`]) and the governance-record rule (MEDULLA-IDENTITY-R760.8,
//! [`medulla_row_guards::governance_guard`]), judged against the stored rows inside the write
//! transaction the generic write would commit in.

use super::*;
use medulla_mutation_types::governance_record::RecordWrites;
use medulla_protocol_types::protocol::Method;
use medulla_row_guards::governance_guard::refuse_governance_row;

/// The stored nodes of one graph as the guard of the rows reads them.
struct Guarded<'a, 'w, 'g>(&'a NodeRows<'w, 'g>);

impl medulla_row_guards::sealed_guard::StoredNodeRows for Guarded<'_, '_, '_> {
    fn stored(&self, node_id: &str) -> Result<Option<Vec<u8>>, String> {
        self.0.get(node_id)
    }
}

/// Refuse a generic row write that would change, remove or forge a stored sealed record row,
/// or, unless `records` admits it, create, change or remove a governance record.
pub fn refuse_generic_row_write(
    method: &Method,
    nodes: &NodeRows<'_, '_>,
    records: RecordWrites,
) -> Result<(), String> {
    medulla_row_guards::governance_guard::refuse_generic_row_write(method, &Guarded(nodes), records)
}

/// Whether the durable graph holds the end `node_id` of an edge a writer adds or removes. An
/// end that is a governance record is refused unless `records` admits it.
pub fn edge_end_exists(
    node_id: &str,
    nodes: &NodeRows<'_, '_>,
    records: RecordWrites,
) -> Result<bool, String> {
    if nodes.is_open_end(node_id) {
        return Ok(true);
    }
    if records.admitted() {
        return nodes.holds(node_id);
    }
    let stored = nodes.get(node_id)?;
    refuse_governance_row(node_id, stored.as_deref())?;
    Ok(stored.is_some())
}

/// Refuse to replace or remove every row of a graph that holds a governance record, unless
/// `records` admits it.
pub fn refuse_record_clear(nodes: &NodeRows<'_, '_>, records: RecordWrites) -> Result<(), String> {
    if records.admitted() {
        return Ok(());
    }
    nodes.each(|node_id, stored| {
        refuse_governance_row(node_id, Some(&stored?))?;
        Ok(true)
    })
}
