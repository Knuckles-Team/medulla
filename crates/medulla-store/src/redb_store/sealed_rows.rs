//! The durable generic row applier's view of the row guards: the sealed-record rule (EH-558,
//! [`medulla_row_guards::sealed_guard`]) and the governance-record rule (MEDULLA-IDENTITY-R760.8,
//! [`medulla_row_guards::governance_guard`]), judged against the stored rows inside the write
//! transaction the generic write would commit in.

use super::*;
use medulla_mutation_types::governance_record::RecordWrites;
use medulla_protocol_types::protocol::Method;
use medulla_row_guards::governance_guard::refuse_governance_row;
use medulla_storage::ScopedOwnerTableMut;

type NodeRows<'a> = ScopedOwnerTableMut<'a, (&'static str, &'static str), &'static [u8]>;

/// One graph's node table, unsealed on read.
struct DurableRows<'a, 't> {
    graph: &'a str,
    nodes: &'a NodeRows<'t>,
    crypto: DurableCrypto<'a>,
}

impl medulla_row_guards::sealed_guard::StoredNodeRows for DurableRows<'_, '_> {
    fn stored(&self, node_id: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(value) = self
            .nodes
            .get((self.graph, node_id))
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        self.crypto
            .unseal_node(self.graph, node_id, value.value())
            .map(Some)
            .map_err(|unreadable| unreadable.to_string())
    }
}

/// Refuse a generic row write that would change, remove or forge a stored sealed record row,
/// or, unless `records` admits it, create, change or remove a governance record.
pub fn refuse_generic_row_write(
    graph: &str,
    method: &Method,
    nodes: &NodeRows<'_>,
    crypto: DurableCrypto<'_>,
    records: RecordWrites,
) -> Result<(), String> {
    let rows = DurableRows {
        graph,
        nodes,
        crypto,
    };
    medulla_row_guards::governance_guard::refuse_generic_row_write(method, &rows, records)
}

/// Whether the durable graph holds the end `node_id` of an edge a writer adds or removes. An
/// end that is a governance record is refused unless `records` admits it.
pub fn edge_end_exists(
    graph: &str,
    node_id: &str,
    nodes: &NodeRows<'_>,
    (crypto, records): (DurableCrypto<'_>, RecordWrites),
) -> Result<bool, String> {
    let stored = nodes
        .get((graph, node_id))
        .map_err(|error| error.to_string())?;
    if !records.admitted() {
        let blob = stored
            .as_ref()
            .map(|value| crypto.unseal_node(graph, node_id, value.value()))
            .transpose()
            .map_err(|unreadable| unreadable.to_string())?;
        refuse_governance_row(node_id, blob.as_deref())?;
    }
    Ok(stored.is_some())
}

/// Refuse to replace or remove every row of a graph that holds a governance record, unless
/// `records` admits it.
pub fn refuse_record_clear(
    nodes: &NodeRows<'_>,
    crypto: DurableCrypto<'_>,
    records: RecordWrites,
) -> Result<(), String> {
    if records.admitted() {
        return Ok(());
    }
    for row in nodes.scope_rows().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let (graph, node_id) = key.value();
        let stored = crypto
            .unseal_node(graph, node_id, value.value())
            .map_err(|unreadable| unreadable.to_string())?;
        refuse_governance_row(node_id, Some(&stored))?;
    }
    Ok(())
}
