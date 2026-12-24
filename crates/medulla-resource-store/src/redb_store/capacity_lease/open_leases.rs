//! The lease rows of a graph, and which of them are open (MEDULLA-PLACEMENT-R786.13).
//!
//! A new lease expires the overdue ones first, and a freed slot goes to the next in the queue.
//! Both look for open leases, and a finished lease stays as a record. So the open ones are
//! entries of their own beside the replay records, `(graph, "\0open", lease_id)`, written in the
//! transaction that writes the lease. [`LeaseRows::put`] is the one writer of a lease, so neither
//! a crash nor a writer leaves the two apart.
//!
//! `(graph, "\0open", "")` marks the entries as complete. A graph without the mark, from an
//! earlier release, is read once and marked in the same transaction.

use super::*;

const OPEN: &str = "\0open";
/// The first key after every entry.
const OPEN_END: &str = "\0open\0";

/// Whether the lease holds or waits for capacity.
pub fn is_open(lease: &CapacityLease) -> bool {
    matches!(
        lease.state,
        CapacityLeaseState::Queued | CapacityLeaseState::Granted | CapacityLeaseState::Running
    )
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
            .map(|value| decode_durable(&self.crypto.unseal(value.value())?))
            .transpose()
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

    /// The open leases by id. The bound on them is judged where a lease is issued, so a release
    /// and a sweep always work.
    pub fn open_leases(&mut self) -> Result<Vec<CapacityLease>, String> {
        let mut entries = self
            .write
            .graph(self.graph)?
            .open_scoped_table(IDEMPOTENCY)?;
        if entries.get((self.graph, OPEN, ""))?.is_none() {
            for row in self.leases.scope_rows()? {
                let (_, value) = row?;
                let lease: CapacityLease = decode_durable(&self.crypto.unseal(value.value())?)?;
                if is_open(&lease) {
                    let key = (self.graph, OPEN, lease.lease_id.as_str());
                    entries.insert(key, self.crypto.seal(&[]).as_ref())?;
                }
            }
            entries.insert((self.graph, OPEN, ""), self.crypto.seal(&[]).as_ref())?;
        }
        let mut ids = Vec::new();
        for row in entries.range_inclusive((self.graph, OPEN, ""), (self.graph, OPEN_END, ""))? {
            let (key, _) = row.map_err(|error| error.to_string())?;
            let id = key.value().2;
            if !id.is_empty() {
                ids.push(id.to_string());
            }
        }
        drop(entries);
        ids.iter()
            .map(|id| {
                self.get(id)?
                    .ok_or_else(|| format!("the open capacity lease '{id}' has no row"))
            })
            .collect()
    }
}

/// The open leases in a read, or nothing when the graph has no complete entries.
pub fn snapshot(
    read: &medulla_storage::ScopedRead<'_, medulla_storage::GraphShardOwner>,
    graph: &str,
    crypto: DurableCrypto<'_>,
) -> Option<Vec<CapacityLease>> {
    let entries = read.scoped_owner_table(IDEMPOTENCY).ok()?;
    entries.get((graph, OPEN, "")).ok()??;
    let leases = read.scoped_owner_table(LEASES).ok()?;
    let mut open = Vec::new();
    for row in entries
        .range_inclusive((graph, OPEN, ""), (graph, OPEN_END, ""))
        .ok()?
    {
        let (key, _) = row.ok()?;
        let id = key.value().2;
        if !id.is_empty() {
            let value = leases.get((graph, id)).ok()??;
            open.push(decode_durable(&crypto.unseal(value.value()).ok()?).ok()?);
        }
    }
    Some(open)
}
