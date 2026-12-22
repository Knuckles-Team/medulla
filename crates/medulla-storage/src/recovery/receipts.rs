//! The read of every durable receipt of one closed store, for the check before an upgrade
//! (MEDULLA-DURABLE-KERNEL-R070.1).

use medulla_storage_recovery::codec::{decode_batch_record, decode_outbox_record};
use medulla_storage_recovery::row_upgrade::problems::Problems;
use medulla_storage_recovery::tables::{BATCHES, OUTBOX};
use medulla_types::msgpack::{validate_single_value, MsgpackLimits};
use redb::{ReadOnlyDatabase, ReadableDatabase, ReadableTable};
use std::path::Path;

/// The limits under which 3.3.5 and every release before it read a receipt back.
const EARLIER_RELEASES: MsgpackLimits = MsgpackLimits::new(64 * 1024 * 1024, 1_000_000, 64);

/// Read every receipt and event record of the closed store at `path` as this build reads them. An
/// error names every record it can not read. The result names the records that 3.3.5 and earlier
/// can not read: such a release refuses to open the store.
pub fn receipts_no_earlier_release_reads(path: &Path) -> Result<Vec<String>, String> {
    let database = ReadOnlyDatabase::open(path).map_err(|error| error.to_string())?;
    let read = database.begin_read().map_err(|error| error.to_string())?;
    let mut problems = Problems::default();
    let mut too_large = Vec::new();
    let mut judge = |name: String, bytes: &[u8], decoded: Result<(), String>| match decoded {
        Err(error) => problems.add(format!("{name} is unreadable: {error}")),
        Ok(()) if validate_single_value(bytes, EARLIER_RELEASES).is_err() => {
            too_large.push(format!("{name} ({} bytes)", bytes.len()));
        }
        Ok(()) => {}
    };
    let batches = read
        .open_table(BATCHES)
        .map_err(|error| error.to_string())?;
    for row in batches.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let decoded = decode_batch_record(value.value()).map(drop);
        judge(format!("receipt {}", key.value().1), value.value(), decoded);
    }
    let outbox = read.open_table(OUTBOX).map_err(|error| error.to_string())?;
    for row in outbox.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let (_, batch, index) = key.value();
        let decoded = decode_outbox_record(value.value()).map(drop);
        judge(
            format!("event {index} of receipt {batch}"),
            value.value(),
            decoded,
        );
    }
    problems.into_result()?;
    Ok(too_large)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R070.1
    #[test]
    fn a_receipt_over_the_earlier_item_limit_is_known() {
        let items = |count: usize| rmp_serde::to_vec(&vec![1_u8; count]).unwrap();
        assert!(validate_single_value(&items(999_999), EARLIER_RELEASES).is_ok());
        assert!(validate_single_value(&items(1_000_000), EARLIER_RELEASES).is_err());
    }
}
