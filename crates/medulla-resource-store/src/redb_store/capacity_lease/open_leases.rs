//! The lease rows of a graph, and which of them are open (MEDULLA-PLACEMENT-R786.13).
//!
//! A new lease expires the overdue ones first, and a freed slot goes to the next in the queue.
//! Both look for open leases, and a finished lease stays as a record. So the open ones are
//! entries of their own beside the replay records, `(graph, "\0open", lease_id)`, written in the
//! transaction that writes the lease. [`LeaseRows::put`] is the one writer of a lease, so neither
//! a crash nor a writer leaves the two apart.
//!
//! `(graph, "\0open", "")` holds the state of the entries ([`OpenEntriesState`]). A graph without a
//! lease is complete. One with leases and no state gets its entries while it opens, before it is
//! served, one piece at a time ([`survey`], [`apply_piece`]); until then nothing answers from them.

use super::*;
use medulla_method_contract::transition_refused::MachineState;
use medulla_mutation_types::capacity_lease::CAPACITY_LEASE_MACHINE;
use medulla_mutation_types::open_entries::{OpenEntriesEvent, OpenEntriesState};
use medulla_store::redb_store::open_items::{still_building, Piece, PIECE_ROWS};

const OPEN: &str = "\0open";
/// The first key after every entry.
const OPEN_END: &str = "\0open\0";
/// The last lease that the pieces read so far have covered. It lies after [`OPEN_END`].
const REACHED: &str = "\0openat";

/// An open lease by its id: the row it has, or why that cannot be read.
type OpenRow = (String, Result<CapacityLease, String>);

type Entries<'w> =
    ScopedOwnerTableMut<'w, (&'static str, &'static str, &'static str), &'static [u8]>;

/// The state a stored value names, or `Missing`.
fn state_of(stored: Option<&[u8]>, crypto: DurableCrypto<'_>) -> Result<OpenEntriesState, String> {
    stored.map_or(Ok(OpenEntriesState::Missing), |stored| {
        OpenEntriesState::from_stored(&crypto.unseal(stored)?)
    })
}

/// The leases that these entries name.
fn open_ids(
    entries: redb::Range<'_, (&'static str, &'static str, &'static str), &'static [u8]>,
) -> Result<Vec<String>, String> {
    let mut ids = Vec::new();
    for row in entries {
        let (key, _) = row.map_err(|error| error.to_string())?;
        let id = key.value().2;
        if !id.is_empty() {
            ids.push(id.to_string());
        }
    }
    Ok(ids)
}

fn is_unfinished(state: OpenEntriesState) -> bool {
    matches!(
        state,
        OpenEntriesState::Missing | OpenEntriesState::Building
    )
}

/// Whether the lease holds or waits for capacity: its machine has an edge that leaves its state.
pub fn is_open(lease: &CapacityLease) -> bool {
    !CAPACITY_LEASE_MACHINE.is_terminal(lease.state)
}

/// The leases of one graph inside one write.
pub struct LeaseRows<'w, 's> {
    write: &'w ShardWrite<'s>,
    graph: &'w str,
    crypto: DurableCrypto<'w>,
    leases: CapacityRows<'w>,
}

impl<'w, 's> LeaseRows<'w, 's> {
    pub fn open(
        write: &'w ShardWrite<'s>,
        graph: &'w str,
        crypto: DurableCrypto<'w>,
    ) -> Result<Self, String> {
        let leases = write.graph(graph)?.open_scoped_table(LEASES)?;
        let rows = Self {
            write,
            graph,
            crypto,
            leases,
        };
        // Before the first lease of the graph, the entries are complete.
        let mut entries = rows.entries()?;
        if rows.state(&entries)? == OpenEntriesState::Missing && !rows.has_lease()? {
            rows.fire(&mut entries, OpenEntriesEvent::Empty, false)?;
        }
        drop(entries);
        Ok(rows)
    }

    fn entries(&self) -> Result<Entries<'w>, String> {
        self.write.graph(self.graph)?.open_scoped_table(IDEMPOTENCY)
    }

    fn has_lease(&self) -> Result<bool, String> {
        Ok(self.leases.scope_rows()?.next().is_some())
    }

    fn state(&self, entries: &Entries<'_>) -> Result<OpenEntriesState, String> {
        let stored = entries.get((self.graph, OPEN, ""))?;
        state_of(stored.as_ref().map(|state| state.value()), self.crypto)
    }

    fn fire(
        &self,
        entries: &mut Entries<'_>,
        event: OpenEntriesEvent,
        damaged: bool,
    ) -> Result<(), String> {
        let from = self.state(entries)?;
        let to = from
            .apply(event, damaged)
            .map_err(|refused| refused.to_string())?;
        if to == from {
            return Ok(());
        }
        let state = self.crypto.seal(to.stored().as_bytes());
        entries.insert((self.graph, OPEN, ""), state.as_ref())
    }

    pub fn get(&self, lease_id: &str) -> Result<Option<CapacityLease>, String> {
        self.leases
            .get((self.graph, lease_id))?
            .map(|value| self.decode(lease_id, value.value()))
            .transpose()
    }

    /// Whether the lease has an open entry and a row that can not be read.
    pub fn is_damaged(&mut self, lease_id: &str) -> Result<bool, String> {
        let open = self.open_rows()?;
        Ok(open.iter().any(|(id, row)| id == lease_id && row.is_err()))
    }

    /// A stored lease, or a refusal that names the damaged row.
    fn decode(&self, lease_id: &str, stored: &[u8]) -> Result<CapacityLease, String> {
        let bytes = self.crypto.unseal(stored);
        bytes.and_then(|bytes| decode_durable(&bytes)).map_err(|_| {
            format!(
                "{}: the stored row of capacity lease '{lease_id}' in graph '{}' can not be read, \
                 so the capacity it holds is not known; an administrator ends the lease with \
                 RevokeCapacity, and its place becomes free only when the last damaged lease of \
                 the graph has ended",
                ServerErrorCode::StoredRowUnreadable.as_str(),
                self.graph
            )
        })
    }

    /// The row alone. Only [`Self::put`] and a test that plays an earlier release write it.
    pub(super) fn put_row(&mut self, lease: &CapacityLease) -> Result<(), String> {
        let bytes = rmp_serde::to_vec_named(lease).map_err(|error| error.to_string())?;
        let key = (self.graph, lease.lease_id.as_str());
        self.leases.insert(key, self.crypto.seal(&bytes).as_ref())
    }

    /// Store the lease and bring its entry to its state.
    pub fn put(&mut self, lease: &CapacityLease) -> Result<(), String> {
        self.put_row(lease)?;
        let id = lease.lease_id.as_str();
        let mut entries = self.entries()?;
        let key = (self.graph, OPEN, id);
        let known = entries.get(key)?.is_some();
        match (is_open(lease), known) {
            (true, false) => entries.insert(key, self.crypto.seal(&[]).as_ref()),
            (false, true) => entries.remove(key),
            _ => Ok(()),
        }
    }

    /// The open leases by id, for the issue of a lease. A damaged one is refused by its name.
    pub fn open_leases(&mut self) -> Result<Vec<CapacityLease>, String> {
        self.open_rows()?.into_iter().map(|(_, row)| row).collect()
    }

    /// The open leases that can be read, for a release, an expiry and a grant from the queue. They
    /// go on for every other lease; a damaged one keeps its entry and its capacity, and is logged.
    pub fn readable_open_leases(&mut self) -> Result<Vec<CapacityLease>, String> {
        let mut readable = Vec::new();
        for (lease_id, row) in self.open_rows()? {
            match row {
                Ok(lease) => readable.push(lease),
                Err(error) => tracing::warn!(lease_id, %error, "a capacity lease is damaged"),
            }
        }
        Ok(readable)
    }

    /// The rows of the entries. The state of the entries follows them.
    fn open_rows(&mut self) -> Result<Vec<OpenRow>, String> {
        let entries = self.entries()?;
        if is_unfinished(self.state(&entries)?) {
            return Err(still_building(self.graph));
        }
        drop(entries);
        self.read_open_rows()
    }

    /// Every open lease has an entry: the entries are complete, or blocked by a damaged lease.
    fn judge(&mut self) -> Result<(), String> {
        self.read_open_rows().map(drop)
    }

    fn read_open_rows(&mut self) -> Result<Vec<OpenRow>, String> {
        let mut entries = self.entries()?;
        let kept = entries.range_inclusive((self.graph, OPEN, ""), (self.graph, OPEN_END, ""))?;
        let rows: Vec<_> = open_ids(kept)?
            .into_iter()
            .map(|id| {
                let row = self.get(&id).and_then(|row| {
                    row.ok_or_else(|| format!("the open capacity lease '{id}' has no row"))
                });
                (id, row)
            })
            .collect();
        let damaged = rows.iter().any(|(_, row)| row.is_err());
        self.fire(&mut entries, OpenEntriesEvent::ReadRows, damaged)?;
        Ok(rows)
    }
}

/// Read the next piece of the leases of a graph whose entries are not all written, in a snapshot.
/// `None` for a graph that needs nothing.
pub fn survey(
    read: &medulla_storage::ScopedRead<'_, medulla_storage::GraphShardOwner>,
    graph: &str,
    most: usize,
    crypto: DurableCrypto<'_>,
) -> Result<Option<Piece>, String> {
    let entries = read.scoped_owner_table(IDEMPOTENCY)?;
    let leases = read.scoped_owner_table(LEASES)?;
    let stored = entries.get((graph, OPEN, ""))?;
    let state = state_of(stored.as_ref().map(|state| state.value()), crypto)?;
    if !is_unfinished(state) || leases.scope_rows()?.next().is_none() {
        return Ok(None);
    }
    let mut piece = Piece::default();
    if state == OpenEntriesState::Missing {
        piece.reached = Some(String::new());
        return Ok(Some(piece));
    }
    if let Some(reached) = entries.get((graph, REACHED, ""))? {
        piece.from =
            String::from_utf8(reached.value().to_vec()).map_err(|error| error.to_string())?;
    }
    let (mut read, mut last) = (0, String::new());
    for row in leases.scope_rows_from((graph, piece.from.as_str()))? {
        let (key, value) = row?;
        let id = key.value().1;
        if !piece.from.is_empty() && id == piece.from {
            continue;
        }
        if read == most {
            piece.reached = Some(last);
            break;
        }
        read += 1;
        last = id.to_string();
        let bytes = crypto.unseal(value.value());
        let lease = bytes.and_then(|bytes| decode_durable::<CapacityLease>(&bytes));
        // Whether a damaged lease is open is not known, so it counts as open.
        if lease.as_ref().map_or(true, is_open) {
            piece.rows.push(id.to_string());
        }
    }
    Ok(Some(piece))
}

/// Write the entries of the leases a piece names, as the rows stand now.
pub fn apply_piece(
    write: &ShardWrite<'_>,
    graph: &str,
    piece: &Piece,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    let rows = LeaseRows::open(write, graph, crypto)?;
    let mut entries = rows.entries()?;
    let state = rows.state(&entries)?;
    if !is_unfinished(state) {
        return Ok(());
    }
    if state == OpenEntriesState::Missing {
        // Entries without a state say nothing.
        let old = open_ids(entries.range_inclusive((graph, OPEN, ""), (graph, OPEN_END, ""))?)?;
        for id in old.iter().take(PIECE_ROWS) {
            entries.remove((graph, OPEN, id.as_str()))?;
        }
        if old.len() <= PIECE_ROWS {
            rows.fire(&mut entries, OpenEntriesEvent::ReadPiece, false)?;
        }
        return Ok(());
    }
    let reached = entries.get((graph, REACHED, ""))?;
    let reached = reached.map_or(Vec::new(), |reached| reached.value().to_vec());
    if reached != piece.from.as_bytes() {
        return Ok(());
    }
    for id in &piece.rows {
        // A lease that a writer has ended since the snapshot is not open.
        if rows
            .get(id)
            .map_or(true, |lease| lease.as_ref().is_some_and(is_open))
        {
            entries.insert((graph, OPEN, id.as_str()), crypto.seal(&[]).as_ref())?;
        }
    }
    let Some(reached) = &piece.reached else {
        entries.remove((graph, REACHED, ""))?;
        drop(entries);
        // The state follows from the open leases, all of which have an entry by now.
        let mut rows = rows;
        return rows.judge();
    };
    entries.insert((graph, REACHED, ""), reached.as_bytes())?;
    rows.fire(&mut entries, OpenEntriesEvent::ReadPiece, false)
}

/// The open leases in a read, or nothing while the graph has leases and not all of their
/// entries. A graph without a lease has none open. A damaged one has no deadline to judge and is
/// left out; the issue of a lease names it.
pub fn snapshot(
    read: &medulla_storage::ScopedRead<'_, medulla_storage::GraphShardOwner>,
    graph: &str,
    crypto: DurableCrypto<'_>,
) -> Option<Vec<CapacityLease>> {
    let entries = read.scoped_owner_table(IDEMPOTENCY).ok()?;
    let leases = read.scoped_owner_table(LEASES).ok()?;
    if entries.get((graph, OPEN, "")).ok()?.is_none() {
        return leases.scope_rows().ok()?.next().is_none().then(Vec::new);
    }
    let mut open = Vec::new();
    for row in entries
        .range_inclusive((graph, OPEN, ""), (graph, OPEN_END, ""))
        .ok()?
    {
        let (key, _) = row.ok()?;
        let id = key.value().2;
        if !id.is_empty() {
            let value = leases.get((graph, id)).ok()??;
            open.extend(
                crypto
                    .unseal(value.value())
                    .and_then(|bytes| decode_durable(&bytes)),
            );
        }
    }
    Some(open)
}
