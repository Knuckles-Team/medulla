//! Bounded msgpack codec for every durable row the storage kernel validates.
//!
//! These helpers are serialization only. They carry no authority: a caller
//! still needs a kernel-issued read or write capability to reach a transaction.

use medulla_mutation_types::mutation_scope::MutationOutboxRecord;
use medulla_protocol_types::mutation_batch::MutationBatchRecord;
use serde::Serialize;
use std::io::Write;

pub const MAX_MUTATION_RECORD_BYTES: usize = 64 * 1024 * 1024;
/// The one limit of a ledger row, for its writer and its reader (MEDULLA-DURABLE-KERNEL-R895).
const RECORD_LIMITS: medulla_types::msgpack::MsgpackLimits =
    medulla_types::msgpack::MsgpackLimits::stored_row(MAX_MUTATION_RECORD_BYTES);
const MAX_MUTATION_COLLECTION_ROWS: usize = 100_000;
const MAX_MUTATION_COLLECTION_BYTES: usize = 512 * 1024 * 1024;

/// Decode one bounded durable row.
pub fn decode_ledger_record<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    medulla_types::msgpack::decode_bounded(bytes, RECORD_LIMITS).map_err(|_| unreadable_row(bytes))
}

/// Why a stored row can not be read: it is over the limits, or it is no such record.
fn unreadable_row(bytes: &[u8]) -> String {
    let sound = |limits| medulla_types::msgpack::validate_single_value(bytes, limits).is_ok();
    let without_limits = medulla_types::msgpack::MsgpackLimits::new(
        usize::MAX,
        usize::MAX,
        medulla_types::msgpack::DEFAULT_MAX_DEPTH,
    );
    if !sound(RECORD_LIMITS) && sound(without_limits) {
        return "stored mutation record exceeds resource limits".to_string();
    }
    "stored mutation record is invalid".to_string()
}

/// Decode and validate one persisted batch receipt.
pub fn decode_batch_record(bytes: &[u8]) -> Result<MutationBatchRecord, String> {
    let record: MutationBatchRecord = decode_ledger_record(bytes)?;
    record.validate()?;
    Ok(record)
}

/// Decode and validate one persisted outbox row.
pub fn decode_outbox_record(bytes: &[u8]) -> Result<MutationOutboxRecord, String> {
    let record: MutationOutboxRecord = decode_ledger_record(bytes)?;
    record.validate()?;
    Ok(record)
}

/// Encode one durable row under the limits that [`decode_ledger_record`] reads it with.
///
/// A row over them refuses here, inside the open transaction, so nothing of the write is stored.
pub fn encode_bounded<T: Serialize>(value: &T, label: &str) -> Result<Vec<u8>, String> {
    let mut counter = ByteBudget::default();
    rmp_serde::encode::write_named(&mut counter, value).map_err(|_| over_limit())?;
    let bytes = rmp_serde::to_vec_named(value).map_err(|error| error.to_string())?;
    if bytes.len() != counter.written {
        return Err(format!(
            "{label} serialization length changed after preflight"
        ));
    }
    medulla_types::msgpack::validate_single_value(&bytes, RECORD_LIMITS)
        .map_err(|_| over_limit())?;
    Ok(bytes)
}

fn over_limit() -> String {
    medulla_types::msgpack::stored_row_too_large(MAX_MUTATION_RECORD_BYTES)
}

/// Bounded accumulator for a decoded collection of durable rows.
#[derive(Default)]
pub struct CollectionBudget {
    rows: usize,
    bytes: usize,
}

impl CollectionBudget {
    pub fn account(&mut self, added: usize) -> Result<(), String> {
        self.rows = self
            .rows
            .checked_add(1)
            .filter(|count| *count <= MAX_MUTATION_COLLECTION_ROWS)
            .ok_or_else(|| "mutation record collection exceeds resource limits".to_string())?;
        self.bytes = self
            .bytes
            .checked_add(added)
            .filter(|count| *count <= MAX_MUTATION_COLLECTION_BYTES)
            .ok_or_else(|| "mutation record collection exceeds resource limits".to_string())?;
        Ok(())
    }
}

#[derive(Default)]
struct ByteBudget {
    written: usize,
}

impl Write for ByteBudget {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.written = self
            .written
            .checked_add(bytes.len())
            .filter(|count| *count <= MAX_MUTATION_RECORD_BYTES)
            .ok_or_else(|| std::io::Error::other("mutation serialization budget exceeded"))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested(levels: usize) -> serde_json::Value {
        (0..levels).fold(serde_json::Value::Null, |inner, _| {
            serde_json::Value::Array(vec![inner])
        })
    }

    /// MEDULLA-DURABLE-KERNEL-R895: what the writer accepts, the reader accepts.
    #[test]
    fn a_row_that_is_written_can_be_read() {
        let millions = vec![1_u8; 6_000_000];
        let bytes = encode_bounded(&millions, "test row").unwrap();
        assert_eq!(decode_ledger_record::<Vec<u8>>(&bytes).unwrap(), millions);

        let deep = nested(RECORD_LIMITS.max_depth);
        let bytes = encode_bounded(&deep, "test row").unwrap();
        assert_eq!(
            decode_ledger_record::<serde_json::Value>(&bytes).unwrap(),
            deep
        );
    }

    /// MEDULLA-DURABLE-KERNEL-R895: a row over a limit refuses before it is stored.
    #[test]
    fn a_row_over_a_limit_is_not_written() {
        let long = vec![1_u8; MAX_MUTATION_RECORD_BYTES];
        let deep = nested(RECORD_LIMITS.max_depth + 1);
        for refused in [
            encode_bounded(&long, "test row"),
            encode_bounded(&deep, "test row"),
        ] {
            assert!(refused
                .unwrap_err()
                .starts_with("ENGINE_RESOURCE_EXHAUSTED: "));
        }
    }
}
