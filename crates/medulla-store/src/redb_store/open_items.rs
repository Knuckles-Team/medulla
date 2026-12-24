//! Which WorkItems of a graph are open, kept beside their transition ledger.
//!
//! An admission counts a tenant's open items and a claim selects among them. Both used to read
//! every node of the graph, so each call paid for every finished item and every unrelated node.
//! The open items are therefore entries of their own in `WORK_ITEM_TRANSITIONS`, under a key no
//! item history uses: `(graph, "\0open\0" + work_item_id, 0)`, with the item's tenant as value.
//! An entry is written and removed in the transaction that writes the item's row, so a crash
//! leaves both or neither.
//!
//! `(graph, "\0open", 0)` marks the entries as complete. A graph without the mark, from an earlier
//! release or replaced as a whole, is read once and marked in the same transaction.

use super::*;
use medulla_storage::ScopedOwnerTableMut;

const COMPLETE: &str = "\0open";
const ENTRY: &str = "\0open\0";
/// The first key after every entry.
const ENTRY_END: &str = "\0open\u{1}";

type Ledger<'t> = ScopedOwnerTableMut<'t, (&'static str, &'static str, u64), &'static [u8]>;
type Nodes<'t> = ScopedOwnerTableMut<'t, (&'static str, &'static str), &'static [u8]>;
type Props = serde_json::Map<String, serde_json::Value>;

/// Whether the row is a WorkItem that is not finished. A status this build does not know is not
/// finished either.
fn is_open(props: &Props) -> bool {
    use medulla_work_types_orchestration::work_item_read::WorkItemStatus;
    property_string(props, "node_type") == "WorkItem"
        && !WorkItemStatus::from_stored(property_string(props, "status"))
            .is_some_and(WorkItemStatus::is_terminal)
}

/// Bring the entry of `node_id` to the row that this transaction writes for it.
pub fn note(
    ledger: &mut Ledger<'_>,
    graph: &str,
    node_id: &str,
    props: &Props,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    let entry = format!("{ENTRY}{node_id}");
    let key = (graph, entry.as_str(), 0);
    let stored = ledger.get(key)?.map(|value| value.value().to_vec());
    if !is_open(props) {
        return stored.map_or(Ok(()), |_| ledger.remove(key));
    }
    let tenant = property_string(props, medulla_types::tenant_identity::NODE_TENANT_PROPERTY);
    if let Some(stored) = stored {
        if decode_durable::<String>(&crypto.unseal(&stored)?)? == tenant {
            return Ok(());
        }
    }
    let value = rmp_serde::to_vec(tenant).map_err(|error| error.to_string())?;
    ledger.insert(key, crypto.seal(&value).as_ref())
}

/// [`note`] for a row a generic writer stores. A row that names no WorkItem only ends an entry.
pub fn note_encoded(
    ledger: &mut Ledger<'_>,
    graph: &str,
    node_id: &str,
    properties_msgpack: &[u8],
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    const LABEL: &[u8] = b"WorkItem";
    let named = properties_msgpack
        .windows(LABEL.len())
        .any(|part| part == LABEL);
    let props = if named {
        decode_durable(properties_msgpack)?
    } else {
        Props::new()
    };
    note(ledger, graph, node_id, &props, crypto)
}

/// Forget the entry of a removed row.
pub fn forget(ledger: &mut Ledger<'_>, graph: &str, node_id: &str) -> Result<(), String> {
    ledger.remove((graph, format!("{ENTRY}{node_id}").as_str(), 0))
}

/// The rows of the graph were replaced as a whole: the next reader reads them once.
pub fn invalidate(ledger: &mut Ledger<'_>, graph: &str) -> Result<(), String> {
    ledger.remove((graph, COMPLETE, 0))
}

/// The open WorkItems of the graph, each with its tenant.
pub fn open_items(
    ledger: &mut Ledger<'_>,
    graph: &str,
    nodes: &Nodes<'_>,
    crypto: DurableCrypto<'_>,
) -> Result<Vec<(String, String)>, String> {
    if ledger.get((graph, COMPLETE, 0))?.is_none() {
        build(ledger, graph, nodes, crypto)?;
    }
    entries(ledger, graph)?
        .into_iter()
        .map(|(id, value)| Ok((id, decode_durable(&crypto.unseal(&value)?)?)))
        .collect()
}

fn entries(ledger: &Ledger<'_>, graph: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    ledger
        .range_inclusive((graph, ENTRY, 0), (graph, ENTRY_END, 0))?
        .map(|row| {
            let (key, value) = row.map_err(|error| error.to_string())?;
            let id = key.value().1.strip_prefix(ENTRY).unwrap_or_default();
            Ok((id.to_string(), value.value().to_vec()))
        })
        .collect()
}

/// Read every row of the graph once and write the entries they call for.
fn build(
    ledger: &mut Ledger<'_>,
    graph: &str,
    nodes: &Nodes<'_>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    if nodes.scope_key() != graph {
        return Err(format!(
            "WorkItem scan for '{graph}' was given a table bound to '{}'",
            nodes.scope_key()
        ));
    }
    for (id, _) in entries(ledger, graph)? {
        forget(ledger, graph, &id)?;
    }
    for row in nodes.scope_rows()? {
        let (key, value) = row?;
        let node_id = key.value().1;
        if is_media_row(node_id) {
            continue;
        }
        let props: Props = decode_durable(&crypto.unseal(value.value())?)?;
        if is_open(&props) {
            note(ledger, graph, node_id, &props, crypto)?;
        }
    }
    let mark = rmp_serde::to_vec(&true).map_err(|error| error.to_string())?;
    ledger.insert((graph, COMPLETE, 0), crypto.seal(&mark).as_ref())
}

/// Whether `node_id` names a served media record. Its payload is sealed by the media runtime, so
/// it is no property map and no scan for WorkItems opens it.
#[cfg(feature = "security")]
pub fn is_media_row(node_id: &str) -> bool {
    node_id.starts_with(medulla_kernel::crypto::SERVED_MODALITY_ROW_PREFIX)
}

/// A build without the media runtime stores no media record.
#[cfg(not(feature = "security"))]
pub fn is_media_row(_node_id: &str) -> bool {
    false
}
