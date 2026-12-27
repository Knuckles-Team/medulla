//! The delegations, one row each beside the authorization image (MEDULLA-IDENTITY-R742.4).
//!
//! The image is written whole with every identity write and compared with every decision. A
//! platform records a delegation for each run, so they stand apart: `delegation:<id>` holds the
//! record, `delegation-end:<end>:<id>` stands as long as it counts as live, and
//! `delegations-live` is the number of the live ones. The rows change only in the commit that
//! writes the image of the same op.

use medulla_identity_core_types::identity::delegation::DelegationRecord;
use medulla_identity_core_types_store::store::delegation::{
    delegation_end, ended_delegation, DelegationChange, DELEGATION_KEPT_WHOLE_MS, ENDED_PER_WRITE,
};
use redb::{ReadableTable, Table};

use super::{RbacPersistError, RbacStore, RBAC_TABLE};

pub(super) const NO_DELEGATIONS: RbacPersistError =
    RbacPersistError::IncompleteState("this policy store holds no delegation records");

const LIVE: &str = "delegations-live";
const ENDS: &str = "delegation-end:";

fn redb(error: impl ToString) -> RbacPersistError {
    RbacPersistError::Redb(error.to_string())
}

/// Whether the stored policy `image` holds delegations of its own, as an earlier build wrote it.
pub(super) fn in_image(image: &[u8]) -> bool {
    #[derive(serde::Deserialize)]
    struct Identity {
        delegations: Option<serde::de::IgnoredAny>,
    }
    #[derive(serde::Deserialize)]
    struct Policy {
        identity: Option<Identity>,
    }
    serde_json::from_slice::<Policy>(image).is_ok_and(|policy| {
        let identity = policy.identity;
        identity.is_some_and(|identity| identity.delegations.is_some())
    })
}

fn row_key(id: &str) -> String {
    format!("delegation:{id}")
}

/// Where the live delegation `id` that ends at `end` is found by its end.
fn end_key(end: u64, id: &str) -> String {
    format!("{ENDS}{end:020}:{id}")
}

fn record_in(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
    id: &str,
) -> Result<Option<DelegationRecord>, RbacPersistError> {
    let row = table.get(row_key(id).as_str()).map_err(redb)?;
    Ok(row
        .map(|row| serde_json::from_slice(row.value()))
        .transpose()?)
}

fn live_in(
    table: &impl ReadableTable<&'static str, &'static [u8]>,
) -> Result<usize, RbacPersistError> {
    let row = table.get(LIVE).map_err(redb)?;
    Ok(row
        .map(|row| serde_json::from_slice(row.value()))
        .transpose()?
        .unwrap_or(0))
}

pub(super) fn read(
    store: &RbacStore,
    id: &str,
) -> Result<Option<DelegationRecord>, RbacPersistError> {
    let read = store.scoped_read()?;
    let table = read
        .open_owner_table(RBAC_TABLE)
        .map_err(RbacPersistError::Redb)?;
    record_in(&table, id)
}

pub(super) fn live(store: &RbacStore) -> Result<usize, RbacPersistError> {
    let read = store.scoped_read()?;
    let table = read
        .open_owner_table(RBAC_TABLE)
        .map_err(RbacPersistError::Redb)?;
    live_in(&table)
}

/// Write the changed row, and take at most [`ENDED_PER_WRITE`] delegations out of the live ones
/// whose recorded end is [`DELEGATION_KEPT_WHOLE_MS`] ago.
pub(super) fn write(
    table: &mut Table<'_, &'static str, &'static [u8]>,
    change: &DelegationChange,
) -> Result<(), RbacPersistError> {
    let mut live = live_in(table)?;
    let counts = match record_in(table, &change.id)? {
        // A record that no longer counts stays out, whatever is written to it.
        Some(before) => {
            let key = end_key(delegation_end(&before), &change.id);
            let counted = table.remove(key.as_str()).map_err(redb)?.is_some();
            counted
        }
        None => {
            live += 1;
            true
        }
    };
    let row = serde_json::to_vec(&change.record)?;
    let key = row_key(&change.id);
    table.insert(key.as_str(), row.as_slice()).map_err(redb)?;
    if counts {
        let key = end_key(delegation_end(&change.record), &change.id);
        table.insert(key.as_str(), [].as_slice()).map_err(redb)?;
    }

    let until = end_key(change.now_ms.saturating_sub(DELEGATION_KEPT_WHOLE_MS), "");
    let mut ended = Vec::new();
    for entry in table.range::<&str>(ENDS..until.as_str()).map_err(redb)? {
        if ended.len() == ENDED_PER_WRITE {
            break;
        }
        ended.push(entry.map_err(redb)?.0.value().to_string());
    }
    for key in ended {
        table.remove(key.as_str()).map_err(redb)?;
        live = live.saturating_sub(1);
        let id = key[ENDS.len()..].split_once(':').map_or("", |(_, id)| id);
        if let Some(record) = record_in(table, id)? {
            let row = serde_json::to_vec(&ended_delegation(record))?;
            table
                .insert(row_key(id).as_str(), row.as_slice())
                .map_err(redb)?;
        }
    }
    table
        .insert(LIVE, serde_json::to_vec(&live)?.as_slice())
        .map_err(redb)?;
    Ok(())
}
