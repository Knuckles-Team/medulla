//! The rows a graph keeps an index of, beside the transition ledger of its WorkItems: its
//! WorkItems, its control leases and its gaps.
//!
//! An admission counts a tenant's open items, a claim selects among them, and a listing pages
//! over the rows of one kind, state or owner. All of them used to read every node of the graph.
//! The index is entries of their own in `WORK_ITEM_TRANSITIONS`, under keys no item history uses:
//!
//! - `(graph, "\0kept\0r\0" + id, 0)`: the starts of the row's other keys, which finds them
//!   again when the row changes or goes.
//! - `(graph, "\0kept\0l\0" + type + tenant + kind + state + id, 0)`: the row by what it is.
//! - `(graph, "\0kept\0o\0" + type + tenant and owner + kind + state + id, 0)`: the row by who
//!   submitted it, if it says so.
//! - `(graph, "\0kept\0e\0" + type + tenant + end of its lease + id, 0)`: a WorkItem that is
//!   held under a lease, by the millisecond the lease ends.
//! - `(graph, "\0kept\0c\0" + type + tenant and conversation + end, inverted + id, 0)`: a
//!   WorkItem of a conversation that ended, so the first key is the last end.
//!
//! Tenant, kind, owner and conversation stand in a key as digests, so an encrypted store shows none of them.
//! The entries are written and removed in the transaction that writes the row, so a crash leaves
//! all or none.
//!
//! `(graph, "\0kept", 0)` holds the state of the entries ([`OpenEntriesState`]). They are part of
//! the graph: a graph without rows is complete, and its first write stores that ([`begin`]). A
//! graph that has rows and no entries is not whole. It gets them while it opens, before it is
//! served: [`survey`] reads one piece of the rows in a snapshot, and [`apply_piece`] writes the
//! entries of the rows it names. Nothing reads a whole graph in a write, and nothing that needs
//! the entries has another way round them.
//!
//! A row that is no property map says nothing about these rows and is passed over. A damaged row
//! that is one of them is an entry of its own, `(graph, "\0kept\0d\0" + type + id, 0)`: what
//! counts or lists rows of its type is refused until the row is mended or removed. A damaged row
//! that nothing marks is passed over and logged as undecided.

use super::*;
use medulla_mutation_types::open_entries::{OpenEntriesEvent, OpenEntriesState};
use medulla_storage::{ScopedOwnerTable, ScopedOwnerTableMut};
use medulla_types::keyset_page::ListScope;
use medulla_types_contract::transition_refused::MachineState;
use medulla_work_types_orchestration::{
    control_lease::CONTROL_LEASE_NODE_TYPE,
    work_item_read::{submitter_of_row, WorkItemStatus},
    work_market::GAP_NODE_TYPE,
};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

const STATE: &str = "\0kept";
/// The first key after every entry.
const END: &str = "\0kept\u{1}";
const RECORD: &str = "\0kept\0r\0";
const LISTED: &str = "\0kept\0l\0";
const OWNED: &str = "\0kept\0o\0";
const LEASED: &str = "\0kept\0e\0";
const ENDED: &str = "\0kept\0c\0";
const DAMAGED: &str = "\0kept\0d\0";
/// The last row that the pieces read so far have covered.
const REACHED: &str = "\0kept\0b";
/// How many node rows one piece reads.
pub const PIECE_ROWS: usize = 4_096;
const WORK_ITEM: usize = 0;

/// The rows of the index, each with the property that says its kind.
const KEPT_TYPES: [(&str, &str); 3] = [
    ("WorkItem", "kind"),
    (CONTROL_LEASE_NODE_TYPE, "kind"),
    (GAP_NODE_TYPE, "source"),
];

/// The ledger as a write and as a snapshot sees it.
pub trait KeptEntries {
    fn value(&self, key: (&str, &str, u64)) -> Result<Option<Vec<u8>>, String>;
    /// The first key of `graph` from `from` on that lies before `end`.
    fn first(&self, graph: &str, from: &str, end: &str) -> Result<Option<String>, String>;
    /// Whether the item has a transition history, which only a WorkItem row gets.
    fn has_history(&self, graph: &str, node_id: &str) -> Result<bool, String>;
}

/// The node rows as a write and as a snapshot sees them.
pub trait Nodes {
    /// The content of a row, `None` inside when it can not be read.
    fn row(&self, node_id: &str) -> Result<Option<Option<Vec<u8>>>, String>;
    fn next(&self, from: &str, most: usize) -> Result<Vec<(String, NodeContent)>, String>;

    fn any(&self) -> Result<bool, String> {
        Ok(!self.next("", 1)?.is_empty())
    }
}

macro_rules! kept_entries {
    ($table:ty) => {
        impl KeptEntries for $table {
            fn value(&self, key: (&str, &str, u64)) -> Result<Option<Vec<u8>>, String> {
                Ok(self.get(key)?.map(|value| value.value().to_vec()))
            }

            fn first(&self, graph: &str, from: &str, end: &str) -> Result<Option<String>, String> {
                self.range_inclusive((graph, from, 0), (graph, end, 0))?
                    .next()
                    .map(|row| match row {
                        Ok((key, _)) => Ok(key.value().1.to_string()),
                        Err(error) => Err(error.to_string()),
                    })
                    .transpose()
            }

            fn has_history(&self, graph: &str, node_id: &str) -> Result<bool, String> {
                let (first, last) = ((graph, node_id, 0), (graph, node_id, u64::MAX));
                Ok(self.range_inclusive(first, last)?.next().is_some())
            }
        }
    };
}

macro_rules! node_rows {
    ($rows:ty) => {
        impl Nodes for $rows {
            fn row(&self, node_id: &str) -> Result<Option<Option<Vec<u8>>>, String> {
                let from = self.next(node_id, 1)?.pop();
                let row = from.filter(|(id, _)| id == node_id);
                Ok(row.map(|(_, content)| content.ok()))
            }

            fn next(&self, from: &str, most: usize) -> Result<Vec<(String, NodeContent)>, String> {
                <$rows>::next(self, from, most)
            }
        }
    };
}
node_rows!(NodeRows<'_, '_>);
node_rows!(StoredRows);
kept_entries!(Ledger<'_>);
kept_entries!(ScopedOwnerTable<(&'static str, &'static str, u64), &'static [u8]>);

type Ledger<'t> = ScopedOwnerTableMut<'t, (&'static str, &'static str, u64), &'static [u8]>;
type Props = serde_json::Map<String, serde_json::Value>;

/// The starts of the keys that name a row, without its id: none for a row of another type.
fn groups_of(props: &Props) -> Vec<String> {
    let node_type = property_string(props, "node_type");
    let Some(row_type) = KEPT_TYPES.iter().position(|(name, _)| *name == node_type) else {
        return Vec::new();
    };
    let tenant = property_string(props, medulla_types::tenant_identity::NODE_TENANT_PROPERTY);
    let kind = digest(&[property_string(props, KEPT_TYPES[row_type].1)]);
    let state = state_word(property_string(props, "status"));
    let submitter = submitter_of_row(props);
    let owner = submitter
        .as_ref()
        .map(|submitter| submitter.principal.as_str());
    std::iter::once(prefix(row_type, tenant, None))
        .chain(owner.map(|owner| prefix(row_type, tenant, Some(owner))))
        .map(|start| format!("{start}{kind}\0{state}\0"))
        .chain(lease_end(row_type, props).map(|end| leased(tenant, end)))
        .chain(ended(row_type, tenant, props))
        .collect()
}

/// When the lease of a WorkItem ends, while it is held under one.
fn lease_end(row_type: usize, props: &Props) -> Option<u64> {
    let held = row_type == WORK_ITEM
        && WorkItemStatus::from_stored(property_string(props, "status"))
            .is_some_and(WorkItemStatus::holds_lease);
    held.then(|| medulla_work_types_orchestration::work_item_read::lease_end_ms(props))?
}

/// The group of a WorkItem of a conversation that ended.
fn ended(row_type: usize, tenant: &str, props: &Props) -> Option<String> {
    let of = medulla_work_types_orchestration::work_item_read::ended_in_conversation(props);
    let (conversation, end) = of.filter(|_| row_type == WORK_ITEM)?;
    let newest_first = u64::MAX - end;
    Some(format!(
        "{}{newest_first:016x}\0",
        conversation_start(tenant, conversation)
    ))
}

fn conversation_start(tenant: &str, conversation: &str) -> String {
    format!("{ENDED}{WORK_ITEM}\0{}\0", digest(&[tenant, conversation]))
}

/// The group of the WorkItems of a tenant whose lease ends at `end`. The digits have one length,
/// so the keys stand in the order of the time.
fn leased(tenant: &str, end: u64) -> String {
    format!("{LEASED}{WORK_ITEM}\0{}\0{end:016x}\0", digest(&[tenant]))
}

fn digest(parts: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    hex::encode(&hasher.finalize()[..16])
}

/// A state as it stands in a key. A stored text that can be no state's name is `?`.
fn state_word(state: &str) -> &str {
    let named = !state.is_empty() && state.bytes().all(|b| b == b'_' || b.is_ascii_lowercase());
    if named {
        state
    } else {
        "?"
    }
}

/// The keys of the rows of one type and tenant start with this, or of one submitter in it.
fn prefix(row_type: usize, tenant: &str, owner: Option<&str>) -> String {
    match owner {
        None => format!("{LISTED}{row_type}\0{}\0", digest(&[tenant])),
        Some(owner) => format!("{OWNED}{row_type}\0{}\0", digest(&[tenant, owner])),
    }
}

/// Whether a WorkItem in the state `word` is not finished. A state this build does not know is
/// not finished either.
fn is_open_word(word: &str) -> bool {
    !WorkItemStatus::from_stored(word).is_some_and(WorkItemStatus::is_terminal)
}

/// How the id of a WorkItem starts when the engine chooses it.
pub const ITEM_ID_PREFIX: &str = "work-item:";

/// What a stored row says about the rows of the index.
pub enum StoredRow {
    Readable(Props),
    /// A value that is no property map. It has no label, so it is none of them.
    Foreign,
    /// Neither its label can be read nor does anything else say what it is.
    Undecided,
    /// It can not be read, and it is a row of this one of the [`KEPT_TYPES`].
    Damaged(usize),
}

/// Judge a stored row whose value opened as `opened`, or did not open.
///
/// A damaged row is a WorkItem when it has a transition history or when the engine chose its id
/// for one. It is a row of any type of the index when its bytes still carry the label.
fn judge(
    ledger: &impl KeptEntries,
    graph: &str,
    node_id: &str,
    opened: Option<&[u8]>,
) -> Result<StoredRow, String> {
    if let Some(props) = opened.and_then(|row| decode_durable(row).ok()) {
        return Ok(StoredRow::Readable(props));
    }
    let row = opened.unwrap_or_default();
    let foreign = row.first().is_some_and(|marker| !is_map(*marker));
    if !foreign {
        if let Some(row_type) = KEPT_TYPES.iter().position(|(name, _)| carries(row, name)) {
            return Ok(StoredRow::Damaged(row_type));
        }
    }
    if node_id.starts_with(ITEM_ID_PREFIX) || ledger.has_history(graph, node_id)? {
        return Ok(StoredRow::Damaged(WORK_ITEM));
    }
    Ok(if foreign {
        StoredRow::Foreign
    } else {
        StoredRow::Undecided
    })
}

/// Whether the bytes hold `"node_type": name` as MessagePack writes it.
fn carries(row: &[u8], name: &str) -> bool {
    let mut label = b"\xa9node_type".to_vec();
    // Every name of the index is a short text: its marker holds its length.
    label.push(0xa0 | name.len() as u8);
    label.extend_from_slice(name.as_bytes());
    row.windows(label.len()).any(|part| part == label)
}

/// Read a stored row, `None` for a content that can not be read, and refuse a damaged one of the index by its name: left out, it would count
/// as finished.
pub fn read_row(
    ledger: &impl KeptEntries,
    graph: &str,
    node_id: &str,
    stored: Option<&[u8]>,
) -> Result<StoredRow, String> {
    match judge(ledger, graph, node_id, stored)? {
        StoredRow::Damaged(row_type) => {
            Err(refuse_damaged(graph, node_id, row_type, stored.is_some()))
        }
        row => Ok(row),
    }
}

fn refuse_damaged(graph: &str, node_id: &str, row_type: usize, opens: bool) -> String {
    let what = if row_type == WORK_ITEM {
        "work item"
    } else {
        KEPT_TYPES[row_type].0
    };
    // The generic removal opens the row first, so it can not end one that does not open.
    let way_out = if opens {
        "RemoveNode with its id ends the item"
    } else {
        "it does not open with the key of this store, so an administrator restores the last \
         backup with `medulla-server restore`"
    };
    // Whoever asks may be of another tenant than the row, so only the log names it.
    tracing::error!(graph, id = node_id, "a stored {what} can not be read");
    format!(
        "{}: the stored row of a {what} in graph '{graph}' can not be read, and whether it is \
         open is not known; the log of the server names it; {way_out}",
        medulla_types_contract::contract::ServerErrorCode::StoredRowUnreadable.as_str()
    )
}

/// Whether a MessagePack value that starts with `marker` is a map.
fn is_map(marker: u8) -> bool {
    matches!(marker, 0x80..=0x8f | 0xde | 0xdf)
}

/// The groups the entries name `node_id` in.
fn recorded(ledger: &impl KeptEntries, graph: &str, node_id: &str) -> Result<Vec<String>, String> {
    let stored = ledger.value((graph, &format!("{RECORD}{node_id}"), 0))?;
    stored.map_or(Ok(Vec::new()), |stored| decode_durable(&stored))
}

/// Bring the entries of `node_id` to the row that this transaction writes for it.
pub fn note(
    ledger: &mut Ledger<'_>,
    graph: &str,
    node_id: &str,
    props: &Props,
) -> Result<(), String> {
    set_groups(ledger, graph, node_id, &groups_of(props))
}

fn set_groups(
    ledger: &mut Ledger<'_>,
    graph: &str,
    node_id: &str,
    now: &[String],
) -> Result<(), String> {
    let before = recorded(ledger, graph, node_id)?;
    if before == now {
        return Ok(());
    }
    for group in &before {
        ledger.remove((graph, format!("{group}{node_id}").as_str(), 0))?;
    }
    let record = format!("{RECORD}{node_id}");
    if now.is_empty() {
        ledger.remove((graph, record.as_str(), 0))?;
    } else {
        for group in now {
            ledger.insert((graph, format!("{group}{node_id}").as_str(), 0), &[][..])?;
        }
        let value = rmp_serde::to_vec(now).map_err(|error| error.to_string())?;
        ledger.insert((graph, record.as_str(), 0), value.as_slice())?;
    }
    let damaged = |groups: &[String]| groups.iter().any(|group| group.starts_with(DAMAGED));
    if damaged(&before) != damaged(now) && !is_unfinished(state(ledger, graph)?) {
        judged(ledger, graph)?;
    }
    Ok(())
}

/// Whether the entries do not name every row yet.
fn is_unfinished(state: OpenEntriesState) -> bool {
    matches!(
        state,
        OpenEntriesState::Missing | OpenEntriesState::Building
    )
}

/// Every row was judged: the entries are complete, or blocked while one of them is damaged.
fn judged(ledger: &mut Ledger<'_>, graph: &str) -> Result<(), String> {
    let damaged = ledger.first(graph, DAMAGED, &after(DAMAGED))?.is_some();
    fire(ledger, graph, OpenEntriesEvent::ReadRows, damaged)
}

fn fire(
    ledger: &mut Ledger<'_>,
    graph: &str,
    event: OpenEntriesEvent,
    damaged: bool,
) -> Result<(), String> {
    let to = state(ledger, graph)?
        .apply(event, damaged)
        .map_err(|refused| refused.to_string())?;
    ledger.insert((graph, STATE, 0), to.stored().as_bytes())
}

/// [`note`] for a row a generic writer stores. A row that names no type of the index only ends
/// an entry.
///
/// Without sign-in a writer may store any value, also under the id of a WorkItem. Such a row is
/// damaged, and its entry says so: the next reader refuses it by its name.
pub fn note_encoded(
    ledger: &mut Ledger<'_>,
    graph: &str,
    node_id: &str,
    properties_msgpack: &[u8],
) -> Result<(), String> {
    let holds = |text: &str| {
        let text = text.as_bytes();
        properties_msgpack
            .windows(text.len())
            .any(|part| part == text)
    };
    let named = holds("node_type") && KEPT_TYPES.iter().any(|(name, _)| holds(name));
    let map = properties_msgpack
        .first()
        .is_some_and(|marker| is_map(*marker));
    if !named && map && !node_id.starts_with(ITEM_ID_PREFIX) {
        return forget(ledger, graph, node_id);
    }
    note_judged(ledger, graph, node_id, Some(properties_msgpack))
}

fn note_judged(
    ledger: &mut Ledger<'_>,
    graph: &str,
    node_id: &str,
    opened: Option<&[u8]>,
) -> Result<(), String> {
    let groups = match judge(ledger, graph, node_id, opened)? {
        StoredRow::Readable(props) => groups_of(&props),
        StoredRow::Foreign => Vec::new(),
        StoredRow::Undecided => {
            tracing::warn!(
                graph,
                node_id,
                "undecided: a damaged row that nothing marks"
            );
            Vec::new()
        }
        StoredRow::Damaged(row_type) => {
            tracing::error!(graph, node_id, "{}", KEPT_TYPES[row_type].0);
            vec![damaged_of(row_type)]
        }
    };
    set_groups(ledger, graph, node_id, &groups)
}

/// The group of the damaged rows of one type.
fn damaged_of(row_type: usize) -> String {
    format!("{DAMAGED}{row_type}\0")
}

/// Forget the entries of a removed row.
pub fn forget(ledger: &mut Ledger<'_>, graph: &str, node_id: &str) -> Result<(), String> {
    set_groups(ledger, graph, node_id, &[])
}

fn state(ledger: &impl KeptEntries, graph: &str) -> Result<OpenEntriesState, String> {
    let stored = ledger.value((graph, STATE, 0))?;
    stored.map_or(Ok(OpenEntriesState::Missing), |stored| {
        OpenEntriesState::from_stored(&stored)
    })
}

/// Called before the first row of a write: a graph that has no row yet is complete.
pub fn begin(ledger: &mut Ledger<'_>, graph: &str, nodes: &NodeRows<'_, '_>) -> Result<(), String> {
    if ledger.value((graph, STATE, 0))?.is_none() && !nodes.any()? {
        return fire(ledger, graph, OpenEntriesEvent::Empty, false);
    }
    Ok(())
}

/// The rows of the graph were all removed, so its entries go too and are complete.
pub fn emptied(ledger: &mut Ledger<'_>, graph: &str) -> Result<(), String> {
    remove_entries(ledger, graph, usize::MAX)?;
    fire(ledger, graph, OpenEntriesEvent::Empty, false)
}

/// Remove up to `most` entries and their state. Answers whether none is left.
fn remove_entries(ledger: &mut Ledger<'_>, graph: &str, most: usize) -> Result<bool, String> {
    let mut removed = 0;
    while let Some(key) = ledger.first(graph, STATE, END)? {
        if removed == most {
            return Ok(false);
        }
        ledger.remove((graph, key.as_str(), 0))?;
        removed += 1;
    }
    Ok(true)
}

/// Refuse when the entries of one type can not answer: while they are being written, and while a
/// row of the type is damaged.
fn require_type(
    ledger: &impl KeptEntries,
    graph: &str,
    nodes: &impl Nodes,
    row_type: usize,
) -> Result<(), String> {
    let stands = state(ledger, graph)?;
    if stands == OpenEntriesState::Complete || (is_unfinished(stands) && !nodes.any()?) {
        return Ok(());
    }
    if is_unfinished(stands) {
        return Err(still_building(graph));
    }
    let group = damaged_of(row_type);
    let Some(key) = ledger.first(graph, &group, &after(&group))? else {
        return Ok(());
    };
    let id = key.strip_prefix(&group).unwrap_or_default();
    let opens = nodes.row(id)?.flatten().is_some();
    Err(refuse_damaged(graph, id, row_type, opens))
}

/// The refusal of a graph whose entries are being written. A served graph has them, so a request
/// is refused at the graph's gate before it comes here.
pub fn still_building(graph: &str) -> String {
    format!(
        "{}: graph '{graph}' is still opening, its list entries are being written; retry",
        medulla_types_contract::contract::ServerErrorCode::PartialMaterialization.as_str()
    )
}

/// The rows that one piece of a graph's opening has to judge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Piece {
    /// Where the piece starts; a piece that another one has overtaken changes nothing.
    pub from: String,
    pub rows: Vec<String>,
    /// The last row read, or `None` when no row follows.
    pub reached: Option<String>,
}

/// Read the next piece of a graph whose entries do not name every row, in a snapshot. `None` for a
/// graph that needs nothing. For a blocked graph the piece is what can be read again by now.
pub fn survey(
    ledger: &ScopedOwnerTable<(&'static str, &'static str, u64), &'static [u8]>,
    nodes: &StoredRows,
    graph: &str,
    most: usize,
) -> Result<Option<Piece>, String> {
    let judge_stored = |id: &str, row: Option<&[u8]>| judge(ledger, graph, id, row);
    match state(ledger, graph)? {
        OpenEntriesState::Complete => return Ok(None),
        OpenEntriesState::Missing if !nodes.any()? => return Ok(None),
        // The first piece removes what was left of earlier entries.
        OpenEntriesState::Missing => {
            return Ok(Some(Piece {
                from: String::new(),
                rows: Vec::new(),
                reached: Some(String::new()),
            }))
        }
        OpenEntriesState::Blocked => {
            let mut rows = Vec::new();
            for group in groups(ledger, graph, DAMAGED, 1, &after(DAMAGED))? {
                let mut from = group.clone();
                while let Some(key) = ledger.first(graph, &from, &after(&group))? {
                    let id = key.strip_prefix(&group).unwrap_or_default();
                    let row = nodes.row(id)?;
                    let judged = row
                        .map(|row| judge_stored(id, row.as_deref()))
                        .transpose()?;
                    if !matches!(judged, Some(StoredRow::Damaged(_))) {
                        rows.push(id.to_string());
                    }
                    from = format!("{key}\0");
                }
            }
            return Ok((!rows.is_empty()).then_some(Piece {
                from: String::new(),
                rows,
                reached: None,
            }));
        }
        OpenEntriesState::Building => {}
    }
    let reached = ledger.value((graph, REACHED, 0))?.unwrap_or_default();
    let from = String::from_utf8(reached).map_err(|error| error.to_string())?;
    let mut piece = Piece {
        from: from.clone(),
        rows: Vec::new(),
        reached: None,
    };
    // One more says whether a row follows; the start is a row that was read already.
    let mut page = nodes.next(&from, most + 2)?;
    page.retain(|(id, _)| from.is_empty() || *id != from);
    if page.len() > most {
        page.truncate(most);
        piece.reached = page.last().map(|(id, _)| id.clone());
    }
    for (id, content) in page {
        if is_media_row(&id) {
            continue;
        }
        let content = content.ok();
        let named = match judge_stored(&id, content.as_deref())? {
            StoredRow::Readable(props) => !groups_of(&props).is_empty(),
            StoredRow::Damaged(_) => true,
            StoredRow::Undecided => {
                tracing::warn!(graph, id, "undecided: a damaged row that nothing marks");
                false
            }
            StoredRow::Foreign => false,
        };
        if named {
            piece.rows.push(id);
        }
    }
    Ok(Some(piece))
}

/// Write the entries of the rows a piece names, as the rows stand now: a writer may have changed
/// them since the snapshot, and every writer notes its own rows.
pub fn apply_piece(
    ledger: &mut Ledger<'_>,
    graph: &str,
    nodes: &NodeRows<'_, '_>,
    piece: &Piece,
) -> Result<(), String> {
    let stands = state(ledger, graph)?;
    if stands == OpenEntriesState::Missing {
        // Whatever the entries of earlier rows say, they go.
        if remove_entries(ledger, graph, PIECE_ROWS)? {
            fire(ledger, graph, OpenEntriesEvent::ReadPiece, false)?;
        }
        return Ok(());
    }
    let building = stands == OpenEntriesState::Building;
    let reached = ledger.value((graph, REACHED, 0))?.unwrap_or_default();
    if building && reached != piece.from.as_bytes() {
        return Ok(());
    }
    for id in &piece.rows {
        match nodes.row(id)? {
            Some(row) => note_judged(ledger, graph, id, row.as_deref())?,
            None => forget(ledger, graph, id)?,
        }
    }
    match &piece.reached {
        _ if !building => Ok(()),
        Some(reached) => {
            fire(ledger, graph, OpenEntriesEvent::ReadPiece, false)?;
            ledger.insert((graph, REACHED, 0), reached.as_bytes())
        }
        None => {
            ledger.remove((graph, REACHED, 0))?;
            judged(ledger, graph)
        }
    }
}

/// The ids of the open WorkItems of the graph, in the order of the ids, of one tenant or of all.
pub fn open_items(
    ledger: &Ledger<'_>,
    graph: &str,
    nodes: &NodeRows<'_, '_>,
    tenant: Option<&str>,
) -> Result<Vec<String>, String> {
    require_type(ledger, graph, nodes, WORK_ITEM)?;
    let (start, parts) = match tenant {
        Some(tenant) => (prefix(WORK_ITEM, tenant, None), 2),
        None => (format!("{LISTED}{WORK_ITEM}\0"), 3),
    };
    let mut open = Vec::new();
    for group in groups(ledger, graph, &start, parts, &after(&start))? {
        if !is_open_word(state_of_group(&group)) {
            continue;
        }
        for row in ledger.range_inclusive((graph, &group, 0), (graph, &after(&group), 0))? {
            let (key, _) = row.map_err(|error| error.to_string())?;
            open.extend(
                key.value()
                    .1
                    .strip_prefix(group.as_str())
                    .map(str::to_string),
            );
        }
    }
    open.sort_unstable();
    Ok(open)
}

/// The first key after all that start with `group`, which ends with `\0`.
fn after(group: &str) -> String {
    format!("{}\u{1}", &group[..group.len() - 1])
}

/// The state of a group, its last part.
fn state_of_group(group: &str) -> &str {
    group
        .trim_end_matches('\0')
        .rsplit('\0')
        .next()
        .unwrap_or("")
}

/// The groups under `start` and before `end` that hold a row: what a key says in the next `parts` parts, found
/// with one seek for each of them.
fn groups(
    ledger: &impl KeptEntries,
    graph: &str,
    start: &str,
    parts: usize,
    end: &str,
) -> Result<Vec<String>, String> {
    let (mut found, mut from) = (Vec::new(), start.to_string());
    while let Some(key) = ledger.first(graph, &from, end)? {
        let rest = key.strip_prefix(start).unwrap_or_default();
        let Some((last, _)) = rest.match_indices('\0').nth(parts - 1) else {
            return Err(format!(
                "the list entries of graph '{graph}' hold an unknown key"
            ));
        };
        let group = format!("{start}{}", &rest[..=last]);
        from = after(&group);
        found.push(group);
    }
    Ok(found)
}

/// The ids a listing asks for, in the order of the ids over all kinds and states, each found with
/// one seek.
pub struct ListedIds<'l, L> {
    ledger: &'l L,
    graph: &'l str,
    groups: Vec<String>,
    /// What follows the start of every group in its next key, if it has one: the id, or the
    /// time of the end and the id.
    heads: BinaryHeap<Reverse<(String, usize)>>,
}

impl<'l, L: KeptEntries> ListedIds<'l, L> {
    /// The ids of `scope` that follow `resume_after`.
    pub fn new(
        ledger: &'l L,
        nodes: &impl Nodes,
        graph: &'l str,
        scope: &ListScope<'_>,
        resume_after: Option<&str>,
    ) -> Result<Self, String> {
        let row_type = KEPT_TYPES
            .iter()
            .position(|(name, _)| *name == scope.node_type)
            .ok_or_else(|| format!("no list entries are kept of '{}'", scope.node_type))?;
        require_type(ledger, graph, nodes, row_type)?;
        let conversation = scope
            .conversation
            .map(|id| conversation_start(scope.tenant, id));
        let groups = match scope.lease_ended_before_ms {
            // One group, whose keys go on with the time of the end.
            _ if conversation.is_some() => conversation.into_iter().collect(),
            // A lease that ended is taken up soon, so few of them stand at a time. The reader
            // of the rows judges kind, state and owner.
            Some(before) => {
                let start = format!("{LEASED}{row_type}\0{}\0", digest(&[scope.tenant]));
                groups(ledger, graph, &start, 1, &leased(scope.tenant, before))?
            }
            None => {
                let mut start = prefix(row_type, scope.tenant, scope.owner);
                let mut parts = 2;
                if let Some(kind) = scope.kind {
                    start.push_str(&digest(&[kind]));
                    start.push('\0');
                    parts = 1;
                }
                let mut groups = groups(ledger, graph, &start, parts, &after(&start))?;
                let words = &scope.state_words;
                groups.retain(|group| {
                    words.is_empty() || words.iter().any(|word| word == state_of_group(group))
                });
                groups
            }
        };
        let mut ids = Self {
            ledger,
            graph,
            groups,
            heads: BinaryHeap::new(),
        };
        for group in 0..ids.groups.len() {
            ids.seek(group, resume_after)?;
        }
        Ok(ids)
    }

    /// Put the first id of `group` after `last` among the heads.
    fn seek(&mut self, group: usize, last: Option<&str>) -> Result<(), String> {
        let start = &self.groups[group];
        let from = last.map_or_else(|| start.clone(), |last| format!("{start}{last}\0"));
        if let Some(key) = self.ledger.first(self.graph, &from, &after(start))? {
            let id = key.strip_prefix(start.as_str()).unwrap_or_default();
            self.heads.push(Reverse((id.to_string(), group)));
        }
        Ok(())
    }

    /// The next id with its place in the order, from which a later page goes on.
    pub fn next_id(&mut self) -> Result<Option<(String, String)>, String> {
        let Some(Reverse((position, group))) = self.heads.pop() else {
            return Ok(None);
        };
        self.seek(group, Some(&position))?;
        let id = position.rsplit('\0').next().unwrap_or_default().to_string();
        Ok(Some((position, id)))
    }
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
