//! Outbox records read and checked in a snapshot, before the write transaction opens.
//!
//! An outbox record can hold a whole import record, and decoding it is the dearest step of a
//! claim or an acknowledgement. The store has one writer, so a claim that decodes under the
//! write transaction makes every commit wait. The snapshot only prepares: the write reads the
//! stored bytes again and uses the prepared record when they are the same, else it decodes
//! them there. A snapshot that is missing, old or wrong therefore changes no decision.

use std::borrow::Cow;
use std::collections::HashMap;

use crate::admitted::AdmittedMutation;
use crate::outbox::rows::OutboxPosition;
use crate::tables::OUTBOX;
use medulla_mutation_types::mutation_scope::MutationOutboxRecord;
use medulla_storage::{OwnerDomain, ScopedRead};
use medulla_storage_recovery::codec::decode_outbox_record;

/// Prepared records by batch id and ordinal: the bytes they were decoded from, and the record.
#[derive(Default)]
pub(crate) struct ProvenRows(HashMap<(String, u32), (Vec<u8>, MutationOutboxRecord)>);

impl ProvenRows {
    /// Prepare `positions` from a snapshot. A row that cannot be read or decoded is left out:
    /// the write meets it again and refuses there.
    pub(crate) fn read<'p, D: OwnerDomain>(
        read: &ScopedRead<'_, D>,
        scope: &str,
        positions: impl IntoIterator<Item = &'p OutboxPosition>,
    ) -> Result<Self, String> {
        let table = read.scoped_table(OUTBOX)?;
        let mut rows = HashMap::new();
        for position in positions {
            let key = (position.batch_id.clone(), position.ordinal);
            if rows.contains_key(&key) {
                continue;
            }
            let Some(stored) = table.get((scope, position.batch_id.as_str(), position.ordinal))?
            else {
                continue;
            };
            let bytes = stored.value().to_vec();
            if let Ok(record) = decode_outbox_record(&bytes) {
                rows.insert(key, (bytes, record));
            }
        }
        Ok(Self(rows))
    }

    /// The record stored at `position` as the write transaction sees it, or `None` when no row
    /// is there.
    pub(crate) fn record_in_write<D: OwnerDomain>(
        &self,
        write: &AdmittedMutation<'_, D>,
        scope: &str,
        position: &OutboxPosition,
    ) -> Result<Option<Cow<'_, MutationOutboxRecord>>, String> {
        self.record_at(write, scope, &position.batch_id, position.ordinal)
    }

    /// [`Self::record_in_write`] by the key of the primary row.
    pub(crate) fn record_at<D: OwnerDomain>(
        &self,
        write: &AdmittedMutation<'_, D>,
        scope: &str,
        batch_id: &str,
        ordinal: u32,
    ) -> Result<Option<Cow<'_, MutationOutboxRecord>>, String> {
        let table = write.scoped_table(OUTBOX)?;
        let Some(stored) = table.get((scope, batch_id, ordinal))? else {
            return Ok(None);
        };
        let prepared = self.0.get(&(batch_id.to_string(), ordinal));
        if let Some((bytes, record)) = prepared {
            if bytes.as_slice() == stored.value() {
                return Ok(Some(Cow::Borrowed(record)));
            }
        }
        decode_outbox_record(stored.value()).map(|record| Some(Cow::Owned(record)))
    }
}
