//! One walk over the batches of a ledger (MEDULLA-DURABLE-KERNEL-R006.11).
//!
//! A batch, its key row, its class, its outbox rows and its sealed plan prove each other. The
//! walk decodes each batch once and checks all of them with it; reading them table by table
//! decoded every batch five times. What no batch leads to is found by count: each of these
//! tables holds exactly the rows the walk met, or a row without a batch is in it.
//!
//! Decoding is the cost, so several threads share it. The rows are handed out in bounded
//! portions: a ledger of any size is checked within the same memory.

use std::sync::{mpsc, Mutex};

use redb::{ReadTransaction, ReadableTable, ReadableTableMetadata};

use super::{
    check_operation_row, check_typed_receipt, decode_batch_record, decode_ledger_record,
    decode_outbox_record, increment, increment_batch_status, outbox_row_is_bound,
    recovery_plan_digest, validate_maintenance_claims, MutationBatchRecord, MutationBatchStatus,
    MutationClassRow, OperationReplayRow, PrivateAuthenticator, RecordedOperation,
    RecoveryStoreCounts, ScopeBinding, StoreIncarnation, ValidationTables, BATCHES, CLASSES,
    MAINTENANCE, OUTBOX, PRIVATE_PAYLOADS, REPLAY_OPERATIONS,
};

/// The most threads one walk uses. Every store of a stop is walked at the same time.
const WALKERS: usize = 4;
/// Rows and bytes of one portion.
const PORTION_ROWS: usize = 256;
const PORTION_BYTES: usize = 1 << 20;

/// No holder of this lock panics.
const WALK_LOCK: &str = "the lock of the ledger walk";

type PairKeyed<V> = redb::ReadOnlyTable<(&'static str, &'static str), V>;

/// One undecoded batch row: its scope, its id and its bytes.
type BatchRow = (String, String, Vec<u8>);

/// The rows of other tables the walk met through their batch.
#[derive(Default)]
pub(super) struct Linked {
    pub(super) operations: u64,
    claims: u64,
}

/// What one thread needs to check a batch.
struct Walker<'a> {
    root: &'a StoreIncarnation,
    authenticate: &'a PrivateAuthenticator<'a>,
    tables: ValidationTables,
    claims: PairKeyed<&'static str>,
    operations: PairKeyed<&'static [u8]>,
    classes: PairKeyed<&'static [u8]>,
    private: PairKeyed<&'static [u8]>,
    outbox: redb::ReadOnlyTable<(&'static str, &'static str, u32), &'static [u8]>,
    counts: RecoveryStoreCounts,
    linked: Linked,
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Check every batch and what belongs to it, and add what was found to `counts`.
pub(super) fn validate(
    rtx: &ReadTransaction,
    root: &StoreIncarnation,
    authenticate: &PrivateAuthenticator<'_>,
    counts: &mut RecoveryStoreCounts,
) -> Result<Linked, String> {
    let batches = rtx.open_table(BATCHES).map_err(text)?;
    let walkers = walkers(batches.len().map_err(text)?);
    let ended = if walkers == 1 {
        let mut walker = Walker::open(rtx, root, authenticate)?;
        portions(&batches, |portion| walker.check(&portion).map(|()| true))?;
        vec![(walker.counts, walker.linked)]
    } else {
        side_by_side(rtx, root, authenticate, &batches, walkers)?
    };
    let mut linked = Linked::default();
    for (found, met) in ended {
        counts.batches += found.batches;
        counts.prepared += found.prepared;
        counts.committed += found.committed;
        counts.outbox += found.outbox;
        counts.encrypted_private_payloads += found.encrypted_private_payloads;
        counts.maintenance += found.maintenance;
        linked.operations += met.operations;
        linked.claims += met.claims;
    }
    Ok(linked)
}

/// A ledger of a few portions is walked by the caller itself.
fn walkers(batches: u64) -> usize {
    if batches <= 2 * PORTION_ROWS as u64 {
        return 1;
    }
    medulla_resource::detect_cpu_budget(WALKERS, None)
}

/// Hand out every batch row in portions, until `take` answers that nobody takes them any more.
fn portions(
    batches: &PairKeyed<&'static [u8]>,
    mut take: impl FnMut(Vec<BatchRow>) -> Result<bool, String>,
) -> Result<(), String> {
    let (mut portion, mut bytes) = (Vec::new(), 0);
    for row in batches.iter().map_err(text)? {
        let (key, value) = row.map_err(text)?;
        let (scope, batch_id) = key.value();
        bytes += value.value().len();
        portion.push((
            scope.to_string(),
            batch_id.to_string(),
            value.value().to_vec(),
        ));
        if portion.len() >= PORTION_ROWS || bytes >= PORTION_BYTES {
            bytes = 0;
            if !take(std::mem::take(&mut portion))? {
                return Ok(());
            }
        }
    }
    take(portion).map(drop)
}

/// The rows that wait for a walker, until one of them refuses.
type Rows = Mutex<Option<mpsc::Receiver<Vec<BatchRow>>>>;

/// The longest that a walker waits for the rows of one portion.
const LONGEST_READ: std::time::Duration = std::time::Duration::from_secs(600);

/// Walk with several threads. The first refusal ends the walk.
fn side_by_side(
    rtx: &ReadTransaction,
    root: &StoreIncarnation,
    authenticate: &PrivateAuthenticator<'_>,
    batches: &PairKeyed<&'static [u8]>,
    walkers: usize,
) -> Result<Vec<(RecoveryStoreCounts, Linked)>, String> {
    let (hand_out, waiting) = mpsc::sync_channel::<Vec<BatchRow>>(walkers);
    let waiting = Mutex::new(Some(waiting));
    let walk = || {
        let checked = Walker::open(rtx, root, authenticate).and_then(|mut walker| {
            while let Some(portion) = next(&waiting)? {
                walker.check(&portion)?;
            }
            Ok((walker.counts, walker.linked))
        });
        if checked.is_err() {
            // Without a receiver the rows are handed out no further, and every walker ends.
            waiting.lock().expect(WALK_LOCK).take();
        }
        checked
    };
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..walkers).map(|_| scope.spawn(walk)).collect();
        let handed = portions(batches, |portion| Ok(hand_out.send(portion).is_ok()));
        drop(hand_out);
        let ended: Result<Vec<_>, String> = threads
            .into_iter()
            .map(|thread| {
                thread
                    .join()
                    .map_err(|_| "a thread of the ledger walk panicked".to_string())?
            })
            .collect();
        handed.and(ended)
    })
}

/// The next rows to check, and `None` when there are no more. A read of the store that does not
/// end within [`LONGEST_READ`] refuses the walk.
fn next(waiting: &Rows) -> Result<Option<Vec<BatchRow>>, String> {
    let waiting = waiting.lock().expect(WALK_LOCK);
    let Some(rows) = waiting.as_ref() else {
        return Ok(None);
    };
    match rows.recv_timeout(LONGEST_READ) {
        Ok(portion) => Ok(Some(portion)),
        Err(mpsc::RecvTimeoutError::Disconnected) => Ok(None),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            Err("the ledger walk stopped: the store gives no further rows".to_string())
        }
    }
}

impl<'a> Walker<'a> {
    fn open(
        rtx: &ReadTransaction,
        root: &'a StoreIncarnation,
        authenticate: &'a PrivateAuthenticator<'a>,
    ) -> Result<Self, String> {
        Ok(Self {
            root,
            authenticate,
            tables: ValidationTables::open(rtx)?,
            claims: rtx.open_table(MAINTENANCE).map_err(text)?,
            operations: rtx.open_table(REPLAY_OPERATIONS).map_err(text)?,
            classes: rtx.open_table(CLASSES).map_err(text)?,
            private: rtx.open_table(PRIVATE_PAYLOADS).map_err(text)?,
            outbox: rtx.open_table(OUTBOX).map_err(text)?,
            counts: RecoveryStoreCounts::default(),
            linked: Linked::default(),
        })
    }

    fn check(&mut self, portion: &[BatchRow]) -> Result<(), String> {
        for (scope, batch_id, bytes) in portion {
            let record = decode_batch_record(bytes)?;
            let binding = self.tables.bindings.read(self.root, scope)?;
            if record.identity != binding.identity || record.batch.batch_id != *batch_id {
                return Err("mutation batch key does not bind its receipt identity".to_string());
            }
            self.check_key_row(scope, &record, &binding)?;
            self.check_class(scope, &record, &binding)?;
            self.check_private(scope, &record)?;
            self.check_outbox(scope, &record)?;
            increment_batch_status(&record.status, &mut self.counts)?;
            increment(&mut self.counts.batches, "batch count")?;
        }
        Ok(())
    }

    /// The key row of a batch lives in exactly one table, chosen by the batch's own envelope: an
    /// operation's key is its replay row, a maintenance write's is its first-wins claim.
    fn check_key_row(
        &mut self,
        scope: &str,
        record: &MutationBatchRecord,
        binding: &ScopeBinding,
    ) -> Result<(), String> {
        let (batch_id, key) = (&record.batch.batch_id, record.batch.idempotency_key());
        let elsewhere = || Err("mutation receipt key row points elsewhere".to_string());
        if record.batch.is_maintenance() {
            let claim = self.claims.get((scope, key)).map_err(text)?;
            let claim = claim.ok_or("maintenance receipt is missing its claim row")?;
            if claim.value() != batch_id {
                return elsewhere();
            }
            self.linked.claims += 1;
            return Ok(());
        }
        let row = self.operations.get((scope, key)).map_err(text)?;
        let row = row.ok_or("mutation receipt is missing its replay operation row")?;
        let row: OperationReplayRow = decode_ledger_record(row.value())?;
        let recorded = row.recorded.batch_id();
        if !row.batch_id.is_empty() && recorded.is_some_and(|recorded| recorded != row.batch_id) {
            return Err("mutation replay row names a different recorded batch".to_string());
        }
        let named = if row.batch_id.is_empty() {
            recorded.ok_or("mutation receipt's replay row records no batch")?
        } else {
            row.batch_id.as_str()
        };
        if named != batch_id {
            return elsewhere();
        }
        check_operation_row(&row, binding, key)?;
        if let RecordedOperation::Receipt(receipt) = &row.recorded {
            check_typed_receipt(&row, receipt, record)?;
        }
        self.linked.operations += 1;
        Ok(())
    }

    /// Every batch carries exactly one class row. A maintenance batch is therefore explicit in
    /// the ledger rather than inferred from missing replay evidence.
    fn check_class(
        &mut self,
        scope: &str,
        record: &MutationBatchRecord,
        binding: &ScopeBinding,
    ) -> Result<(), String> {
        let batch_id = record.batch.batch_id.as_str();
        let row = self.classes.get((scope, batch_id)).map_err(text)?;
        let row = row.ok_or("mutation receipt is missing its class row")?;
        let class: MutationClassRow = decode_ledger_record(row.value())?;
        if class.identity != binding.identity {
            return Err("mutation batch class row is not bound to its receipt".to_string());
        }
        class.identity.validate_digest()?;
        if class.batch_id != batch_id {
            return Err("mutation class row is not bound to its exact batch".to_string());
        }
        if class.class == medulla_storage_recovery::tables::MutationClass::Maintenance {
            // A maintenance write carries no caller operation identity by construction
            // (`record_replay` refuses inside one), so a maintenance batch whose idempotency
            // key also names a recorded operation is a contradictory label, not a valid store.
            let key = (scope, record.batch.idempotency_key());
            if self.operations.get(key).map_err(text)?.is_some() {
                return Err(
                    "maintenance batch carries a recorded operation replay identity".to_string(),
                );
            }
            increment(&mut self.counts.maintenance, "maintenance count")?;
        }
        Ok(())
    }

    /// A prepared batch with a recovery plan has the sealed plan beside it, and no other batch
    /// has one.
    fn check_private(&mut self, scope: &str, record: &MutationBatchRecord) -> Result<(), String> {
        let key = (scope, record.batch.batch_id.as_str());
        let sealed = self.private.get(key).map_err(text)?;
        let plan = (record.status == MutationBatchStatus::Prepared)
            .then(|| recovery_plan_digest(record))
            .flatten();
        match (sealed, plan) {
            (None, None) => Ok(()),
            (Some(sealed), Some(digest)) => {
                (self.authenticate)(sealed.value(), digest)?;
                increment(
                    &mut self.counts.encrypted_private_payloads,
                    "private payload count",
                )
            }
            (Some(_), None) => {
                Err("private recovery plan has no authenticated prepared parent".to_string())
            }
            (None, Some(_)) => {
                Err("prepared transaction parent is missing encrypted recovery state".to_string())
            }
        }
    }

    fn check_outbox(&mut self, scope: &str, record: &MutationBatchRecord) -> Result<(), String> {
        let batch_id = record.batch.batch_id.as_str();
        let rows = (scope, batch_id, 0)..=(scope, batch_id, u32::MAX);
        for row in self.outbox.range(rows).map_err(text)? {
            let (key, value) = row.map_err(text)?;
            let receipt = decode_outbox_record(value.value())?;
            receipt
                .validate()
                .map_err(|error| format!("mutation outbox row is invalid: {error}"))?;
            if !outbox_row_is_bound(&receipt, record, batch_id, key.value().2) {
                return Err("mutation outbox row is not exactly bound to its parent".to_string());
            }
            increment(&mut self.counts.outbox, "outbox count")?;
        }
        Ok(())
    }
}

/// Refuse a class, an outbox row, a sealed plan or a claim that no batch leads to. The walk
/// counted those that a batch led to, each once.
pub(super) fn reject_orphans(
    rtx: &ReadTransaction,
    tables: &ValidationTables,
    linked: &Linked,
    counts: &mut RecoveryStoreCounts,
) -> Result<(), String> {
    let classes = rtx.open_table(CLASSES).map_err(text)?;
    let outbox = rtx.open_table(OUTBOX).map_err(text)?;
    let private = rtx.open_table(PRIVATE_PAYLOADS).map_err(text)?;
    for (rows, met) in [
        (classes.len(), counts.batches),
        (outbox.len(), counts.outbox),
        (private.len(), counts.encrypted_private_payloads),
    ] {
        if rows.map_err(text)? != met {
            return Err("mutation row points to a missing receipt".to_string());
        }
    }
    let claims = rtx.open_table(MAINTENANCE).map_err(text)?;
    let claims = claims.len().map_err(text)?;
    if claims == linked.claims {
        counts.maintenance_claims = claims;
        return Ok(());
    }
    // A claim no batch names: the walk over the claims says which rule it breaks.
    validate_maintenance_claims(rtx, tables, counts)
}
