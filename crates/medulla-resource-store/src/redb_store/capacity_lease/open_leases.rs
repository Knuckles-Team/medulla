//! The lease rows of a graph, and which of them are open (MEDULLA-PLACEMENT-R786.13).
//!
//! A new lease expires the overdue ones first, and a freed slot goes to the next in the queue.
//! Both look for open leases, and a finished lease stays as a record. So the open ones are
//! entries of their own beside the replay records, `(graph, "\0open", lease_id)`, written in the
//! transaction that writes the lease. [`LeaseRows::put`] is the one writer of a lease, so neither
//! a crash nor a writer leaves the two apart.
//!
//! `(graph, "\0open", "")` holds the state of the entries ([`OpenEntriesState`]). A graph without
//! one, from an earlier release, is read once, and the state is stored in the same transaction.

use super::*;
use medulla_mutation_types::capacity_lease::CAPACITY_LEASE_MACHINE;
use medulla_mutation_types::open_entries::{OpenEntriesEvent, OpenEntriesState};
use medulla_types_contract::transition_refused::MachineState;

const OPEN: &str = "\0open";
/// The first key after every entry.
const OPEN_END: &str = "\0open\0";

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
        Ok(Self {
            write,
            graph,
            crypto,
            leases,
        })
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
        let mut entries = self
            .write
            .graph(self.graph)?
            .open_scoped_table(IDEMPOTENCY)?;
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

    fn open_rows(&mut self) -> Result<Vec<(String, Result<CapacityLease, String>)>, String> {
        let mut entries = self
            .write
            .graph(self.graph)?
            .open_scoped_table(IDEMPOTENCY)?;
        let stored = entries
            .get((self.graph, OPEN, ""))?
            .map(|state| state.value().to_vec());
        let from = stored.map_or(Ok(OpenEntriesState::Missing), |stored| {
            OpenEntriesState::from_stored(&self.crypto.unseal(&stored)?)
        })?;
        if from == OpenEntriesState::Missing {
            for row in self.leases.scope_rows()? {
                let (key, value) = row?;
                let id = key.value().1;
                // Whether a damaged lease is open is not known, so it counts as open.
                if self
                    .decode(id, value.value())
                    .as_ref()
                    .map_or(true, is_open)
                {
                    let key = (self.graph, OPEN, id);
                    entries.insert(key, self.crypto.seal(&[]).as_ref())?;
                }
            }
        }
        let mut ids = Vec::new();
        for row in entries.range_inclusive((self.graph, OPEN, ""), (self.graph, OPEN_END, ""))? {
            let (key, _) = row.map_err(|error| error.to_string())?;
            let id = key.value().2;
            if !id.is_empty() {
                ids.push(id.to_string());
            }
        }
        let rows: Vec<_> = ids
            .into_iter()
            .map(|id| {
                let row = self.get(&id).and_then(|row| {
                    row.ok_or_else(|| format!("the open capacity lease '{id}' has no row"))
                });
                (id, row)
            })
            .collect();
        let damaged = rows.iter().any(|(_, row)| row.is_err());
        let to = from
            .apply(OpenEntriesEvent::ReadRows, damaged)
            .map_err(|refused| refused.to_string())?;
        if to != from {
            let state = self.crypto.seal(to.stored().as_bytes());
            entries.insert((self.graph, OPEN, ""), state.as_ref())?;
        }
        Ok(rows)
    }
}

/// The open leases in a read, or nothing when the graph has leases without entries, from an earlier
/// release. A graph without a lease has none open. A damaged one has no deadline to judge and is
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
