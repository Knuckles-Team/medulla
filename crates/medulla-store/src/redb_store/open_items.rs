//! Which WorkItems of a graph are open, kept beside their transition ledger.
//!
//! An admission counts a tenant's open items and a claim selects among them. Both used to read
//! every node of the graph, so each call paid for every finished item and every unrelated node.
//! The open items are therefore entries of their own in `WORK_ITEM_TRANSITIONS`, under a key no
//! item history uses: `(graph, "\0open\0" + work_item_id, 0)`, with the item's tenant as value.
//! An entry is written and removed in the transaction that writes the item's row, so a crash
//! leaves both or neither.
//!
//! `(graph, "\0open", 0)` holds the state of the entries ([`OpenEntriesState`]). A graph without
//! one, from an earlier release or replaced as a whole, is read once, and the state is stored in
//! the same transaction.
//!
//! That reading meets every row of the graph, and a row that is no property map says nothing about
//! WorkItems. It is passed over. A damaged row that is a WorkItem is neither passed over nor
//! guessed: the call is refused with the item's name ([`read_row`]). A damaged row that nothing
//! marks as a WorkItem is passed over and logged as undecided.

use super::*;
use medulla_mutation_types::open_entries::{OpenEntriesEvent, OpenEntriesState};
use medulla_storage::ScopedOwnerTableMut;
use medulla_types_contract::transition_refused::MachineState;

const STATE: &str = "\0open";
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

/// How the id of a WorkItem starts when the engine chooses it.
pub const ITEM_ID_PREFIX: &str = "work-item:";

/// What a stored row says about WorkItems.
pub enum StoredRow {
    Readable(Props),
    /// A value that is no property map. It has no label, so it is no WorkItem.
    Foreign,
    /// Neither its label can be read nor does anything else say that it is a WorkItem.
    Undecided,
}

/// Read a stored row, and refuse a damaged one that is a WorkItem by its name: left out, it would
/// count as finished.
///
/// A damaged row is a WorkItem when it has a transition history, which only a WorkItem row gets,
/// when the engine chose its id for one, or when its bytes still carry the label.
pub fn read_row(
    ledger: &Ledger<'_>,
    graph: &str,
    node_id: &str,
    stored: &[u8],
    crypto: DurableCrypto<'_>,
) -> Result<StoredRow, String> {
    /// `"node_type": "WorkItem"` as MessagePack writes it.
    const LABELLED: &[u8] = b"\xa9node_type\xa8WorkItem";
    let opened = crypto.unseal(stored).ok();
    if let Some(props) = opened.as_deref().and_then(|row| decode_durable(row).ok()) {
        return Ok(StoredRow::Readable(props));
    }
    let row = opened.as_deref().unwrap_or_default();
    let foreign = row.first().is_some_and(|marker| !is_map(*marker));
    let labelled = !foreign && row.windows(LABELLED.len()).any(|part| part == LABELLED);
    let mut history = ledger.range_inclusive((graph, node_id, 0), (graph, node_id, u64::MAX))?;
    if labelled || node_id.starts_with(ITEM_ID_PREFIX) || history.next().is_some() {
        // The generic removal opens the row first, so it can not end one that does not open.
        let way_out = if opened.is_some() {
            "RemoveNode with this id ends the item"
        } else {
            "it does not open with the key of this store, so an administrator restores the last \
             backup with `medulla-server restore`"
        };
        return Err(format!(
            "{}: the stored row of work item '{node_id}' in graph '{graph}' can not be read, and \
             whether it is open is not known; {way_out}",
            medulla_types_contract::contract::ServerErrorCode::StoredRowUnreadable.as_str()
        ));
    }
    Ok(if foreign {
        StoredRow::Foreign
    } else {
        StoredRow::Undecided
    })
}

/// Whether a MessagePack value that starts with `marker` is a map.
fn is_map(marker: u8) -> bool {
    matches!(marker, 0x80..=0x8f | 0xde | 0xdf)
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
///
/// Without sign-in a writer may store any value, also under the id of a WorkItem. Such a row is
/// damaged as [`read_row`] judges it, so the entries say nothing until the rows are read again:
/// the next reader refuses it by its name.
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
    let map = properties_msgpack
        .first()
        .is_some_and(|marker| is_map(*marker));
    if !named && (!map || node_id.starts_with(ITEM_ID_PREFIX)) {
        let plain = DurableCrypto::none();
        if read_row(ledger, graph, node_id, properties_msgpack, plain).is_err() {
            return invalidate(ledger, graph);
        }
    }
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

fn state(
    ledger: &Ledger<'_>,
    graph: &str,
    crypto: DurableCrypto<'_>,
) -> Result<OpenEntriesState, String> {
    let stored = ledger
        .get((graph, STATE, 0))?
        .map(|state| state.value().to_vec());
    stored.map_or(Ok(OpenEntriesState::Missing), |stored| {
        OpenEntriesState::from_stored(&crypto.unseal(&stored)?)
    })
}

/// The event `ReplaceRows`: the next reader reads the rows once. It leads to `Missing` from every
/// state, so the stored one is not opened, and a graph without a state is `Missing`.
pub fn invalidate(ledger: &mut Ledger<'_>, graph: &str) -> Result<(), String> {
    ledger.remove((graph, STATE, 0))
}

/// The open WorkItems of the graph, each with its tenant.
pub fn open_items(
    ledger: &mut Ledger<'_>,
    graph: &str,
    nodes: &Nodes<'_>,
    crypto: DurableCrypto<'_>,
) -> Result<Vec<(String, String)>, String> {
    let from = state(ledger, graph, crypto)?;
    if from == OpenEntriesState::Missing {
        let read = build(ledger, graph, nodes, crypto);
        let to = from
            .apply(OpenEntriesEvent::ReadRows, read.is_err())
            .map_err(|refused| refused.to_string())?;
        // Blocked is never stored here: the refusal ends the transaction of the caller, and the
        // graph stays as it was.
        read?;
        ledger.insert(
            (graph, STATE, 0),
            crypto.seal(to.stored().as_bytes()).as_ref(),
        )?;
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

/// Read every row of the graph once and write the entries they call for. An error is a damaged
/// WorkItem or a store that can not be read; either way the entries say nothing.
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
    let (mut foreign, mut undecided) = (Vec::new(), Vec::new());
    for row in nodes.scope_rows()? {
        let (key, value) = row?;
        let node_id = key.value().1;
        if is_media_row(node_id) {
            continue;
        }
        match read_row(ledger, graph, node_id, value.value(), crypto)? {
            StoredRow::Readable(props) if is_open(&props) => {
                note(ledger, graph, node_id, &props, crypto)?;
            }
            StoredRow::Readable(_) => {}
            StoredRow::Foreign => foreign.push(node_id.to_string()),
            StoredRow::Undecided => undecided.push(node_id.to_string()),
        }
    }
    if let Some(first) = foreign.first() {
        let rows = foreign.len();
        tracing::warn!(
            graph,
            rows,
            first,
            "passed over: rows that are no property map"
        );
    }
    if let Some(first) = undecided.first() {
        let rows = undecided.len();
        tracing::warn!(
            graph,
            rows,
            first,
            "undecided: damaged rows that nothing marks as a WorkItem do not count as open"
        );
    }
    Ok(())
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
