//! Paged listing of one consumer's retained dead-letter evidence.
//!
//! Pruning deletes a DELIVERED row once it falls behind the resolved prefix
//! (`claim::prune_resolved`), but a dead-lettered row is retained forever as
//! retry evidence (X10-R4). This is the operator's only way to see that
//! evidence without opening the delivery table directly.

use crate::outbox::rows::{decode_row, validate_consumer, OutboxDelivery, OutboxPosition};
use crate::outbox::{claim, index, stream};
use crate::tables::OUTBOX_DELIVERIES;
use medulla_storage::{ledger_scope_key, OwnerDomain, ScopedRead};

/// Index rows read in one step on the way to a full page.
const INDEX_STEP_ROWS: usize = 256;

/// One page of a consumer's dead-lettered rows, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxDeadLetterPage {
    pub rows: Vec<OutboxDelivery>,
    /// Whether more dead-letter rows follow this page. Pass this page's last
    /// row's position as the next call's `after` to continue.
    pub truncated: bool,
}

/// List `consumer`'s dead-lettered rows in commit order, resuming after
/// `after`: a full page of `limit` rows, or the last one.
pub(crate) fn dead_letters<D: OwnerDomain>(
    read: &ScopedRead<'_, D>,
    consumer: &str,
    after: Option<&OutboxPosition>,
    limit: u32,
) -> Result<OutboxDeadLetterPage, String> {
    validate_consumer(consumer)?;
    if limit == 0 {
        return Err("outbox dead-letter listing requires a non-zero limit".to_string());
    }
    let identity = read.scope();
    let scope = ledger_scope_key(identity);
    let Some(topic) = stream::subscribed_topic_in_read(read, &scope, consumer)? else {
        return Ok(OutboxDeadLetterPage {
            rows: Vec::new(),
            truncated: false,
        });
    };
    let acked_through =
        claim::read_claim_cursor_in_read(read, &scope, consumer, identity)?.acked_through;
    let table = read.scoped_table(OUTBOX_DELIVERIES)?;
    let mut rows = Vec::new();
    let mut page = index::scan_in_read(read, &scope, &topic, after, INDEX_STEP_ROWS)?;
    loop {
        let rest = page
            .truncated
            .then(|| page.entries.last().cloned())
            .flatten();
        for entry in page.entries {
            index::validate_position_in_read(read, &scope, &topic, identity, &entry.position)
                .map_err(|error| format!("CORRUPT_OUTBOX_INDEX: {error}"))?;
            let delivery = table
                .get((
                    scope.as_str(),
                    consumer,
                    entry.position.batch_id.as_str(),
                    entry.position.ordinal,
                ))?
                .map(|value| decode_row::<OutboxDelivery>(value.value()))
                .transpose()?;
            let Some(delivery) = delivery else {
                continue;
            };
            claim::validate_existing_delivery(
                &delivery,
                identity,
                consumer,
                &entry.position,
                acked_through.as_ref(),
            )?;
            if !delivery.dead_lettered() {
                continue;
            }
            if rows.len() as u32 >= limit {
                return Ok(OutboxDeadLetterPage {
                    rows,
                    truncated: true,
                });
            }
            rows.push(delivery);
        }
        // A stretch of the index without a dead letter ends nothing: the reading goes on.
        let Some(last) = rest else {
            return Ok(OutboxDeadLetterPage {
                rows,
                truncated: false,
            });
        };
        page = index::scan_in_read(read, &scope, &topic, Some(&last.position), INDEX_STEP_ROWS)?;
    }
}
