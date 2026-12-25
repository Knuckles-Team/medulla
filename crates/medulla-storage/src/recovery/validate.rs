//! The one recovery-invariant content check for a physical owner file.

use crate::physical::binding::{ledger_scope_key, ScopeBinding};
use crate::physical::root::{reject_prototype_names, PhysicalStore};
use crate::StorageKernel;
use medulla_mutation_types::mutation_scope::MutationOutboxRecord;
use medulla_protocol_types::{
    mutation_batch::MutationBatchRecord, mutation_batch::MutationBatchStatus,
};
use medulla_storage_recovery::codec::{
    decode_batch_record, decode_ledger_record, decode_outbox_record, encode_bounded,
};
use medulla_storage_recovery::payload::recovery_plan_digest;
use medulla_storage_recovery::physical::incarnation::{
    require_persisted_root, StoreIncarnation, STORAGE_KERNEL_SCHEMA_VERSION,
};
use medulla_storage_recovery::physical::integrity::{authenticate_with, PrivatePayloadIntegrity};
use medulla_storage_recovery::physical::read_only::ReadOnlyStore;
use medulla_storage_recovery::tables::{
    LedgerRowScope, MutationClassRow, OperationReplayRow, RecordedOperation, ScopeFence, BATCHES,
    CLASSES, FENCES, MAINTENANCE, OUTBOX, PRIVATE_PAYLOADS, REPLAY_NONCES, REPLAY_OPERATIONS,
    SCOPE_BINDINGS, STORE_ROOT, VERSIONS,
};
use medulla_storage_recovery::visit_scoped_ledger_tables;
use redb::{
    ReadOnlyDatabase, ReadTransaction, ReadableDatabase, ReadableTable, ReadableTableMetadata,
    TableHandle,
};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use medulla_protocol_types_result_contract::storage_wire::RecoveryStoreCounts;

mod batches;

type PrivateAuthenticator<'a> = dyn Fn(&[u8], &str) -> Result<(), String> + Sync + 'a;

/// Validate a LIVE, read-write-capable owner file: proves the physical file has
/// not been substituted since it was opened, then runs the same content checks
/// as [`validate_recovery_store_read_only`].
pub fn validate_recovery_store(kernel: &StorageKernel) -> Result<RecoveryStoreCounts, String> {
    validate_live_recovery_store(kernel.store())
}

pub fn validate_live_recovery_store(store: &PhysicalStore) -> Result<RecoveryStoreCounts, String> {
    store.validate_physical_root()?;
    let rtx = store.begin_read()?;
    // The declared owner census is part of "is this store recoverable": a file
    // whose domain tables are missing is not, however consistent its ledger is.
    crate::owner::validate_declared_owner_tables(&rtx, store.manifest().layout)?;
    let authenticate = |sealed: &[u8], digest: &str| store.authenticate_private(sealed, digest);
    validate_recovery_content(store.incarnation(), &rtx, &authenticate)
}

/// Validate a bundle file opened READ-ONLY (via
/// [`medulla_storage_recovery::physical::read_only::open_read_only`]) without ever opening a write transaction
/// against it -- so validating a backup can never change the bytes a
/// manifest's digests were computed over. Same physical-root check and the
/// same content checks as [`validate_recovery_store`]; the only difference
/// is how the caller reached a readable handle on the file.
pub fn validate_recovery_store_read_only(
    store: &ReadOnlyStore,
) -> Result<RecoveryStoreCounts, String> {
    store.validate_physical_root()?;
    let rtx = store
        .database()
        .begin_read()
        .map_err(|error| error.to_string())?;
    let authenticate = |sealed: &[u8], digest: &str| store.authenticate_private(sealed, digest);
    validate_recovery_content(store.incarnation(), &rtx, &authenticate)
}

/// Validate a backup bundle file by content, under the root it carries.
///
/// A bundle file is a copy: it may live on a different inode than the one its persisted root
/// was stamped with (a bundle copied between directories or hosts is the ordinary case), so
/// [`validate_recovery_store_read_only`]'s physical-root check refuses it by design. What a
/// bundle must prove is that its bytes are self-consistent under the root they carry, which is
/// exactly [`validate_recovery_content`] with that recorded root, as adoption does before it
/// re-anchors the file (MEDULLA-DURABLE-KERNEL-R862.1). The file is opened read-only and is
/// never written, so its bytes still match the manifest's digests afterwards.
pub fn validate_bundle_file_read_only(
    path: &Path,
    private_integrity: Option<Arc<dyn PrivatePayloadIntegrity>>,
) -> Result<RecoveryStoreCounts, String> {
    let database = ReadOnlyDatabase::open(path).map_err(|error| error.to_string())?;
    let rtx = database.begin_read().map_err(|error| error.to_string())?;
    let recorded_root = {
        let table = rtx
            .open_table(STORE_ROOT)
            .map_err(|error| error.to_string())?;
        require_persisted_root(&table)?
    };
    let authenticate = |sealed: &[u8], digest: &str| {
        authenticate_with(private_integrity.as_deref(), sealed, digest)
    };
    validate_recovery_content(&recorded_root, &rtx, &authenticate)
}

/// The one recovery-invariant content check, shared by every caller that can
/// produce `(expected incarnation, read transaction, private-payload
/// authenticator)` -- a live [`MutationStore`], a [`ReadOnlyStore`],
/// or [`crate::adopt_restored_store`]'s pre-rewrite proof that a copied
/// bundle's bytes are self-consistent under the incarnation they were
/// stamped with. Never opens a write transaction and never touches physical
/// identity itself -- callers that need the physical-root check run it
/// separately (see the two wrappers above), and `adopt_restored_store`
/// deliberately skips it, since proving *that* is precisely what makes an
/// adoption necessary.
pub(crate) fn validate_recovery_content(
    expected: &StoreIncarnation,
    rtx: &ReadTransaction,
    authenticate_private: &PrivateAuthenticator<'_>,
) -> Result<RecoveryStoreCounts, String> {
    let root = validate_root(expected, rtx)?;
    let tables = ValidationTables::open(rtx)?;
    let mut counts = RecoveryStoreCounts {
        store_roots: 1,
        ..RecoveryStoreCounts::default()
    };
    validate_bindings(rtx, &root, &mut counts)?;
    validate_versions(rtx, &tables, &root, &mut counts)?;
    let linked = batches::validate(rtx, &root, authenticate_private, &mut counts)?;
    batches::reject_orphans(rtx, &tables, &linked, &mut counts)?;
    validate_fences(rtx, &tables, &root, &mut counts)?;
    validate_replay(rtx, &tables, &root, linked.operations, &mut counts)?;
    validate_every_scoped_row(rtx, &tables, &root)?;
    Ok(counts)
}

/// The identity half of [`validate_recovery_content`]: the persisted root, every
/// scope binding and its version row, and every fence's stamped identity. It is
/// O(scopes), not O(rows), and it runs on EVERY open, including one whose
/// clean-shutdown marker lets it skip the row scan (MEDULLA-DURABLE-KERNEL-R006.3):
/// the marker may skip the row scan, never the identity, binding or fence checks.
pub(crate) fn validate_recovery_identity(
    expected: &StoreIncarnation,
    rtx: &ReadTransaction,
) -> Result<(), String> {
    let root = validate_root(expected, rtx)?;
    let tables = ValidationTables::open(rtx)?;
    let mut counts = RecoveryStoreCounts::default();
    validate_bindings(rtx, &root, &mut counts)?;
    validate_versions(rtx, &tables, &root, &mut counts)?;
    validate_fences(rtx, &tables, &root, &mut counts)?;
    Ok(())
}

/// The two tables recovery validation consults for almost every row, opened
/// once per pass instead of once per row.
struct ValidationTables {
    bindings: ScopeBindings,
    batches: redb::ReadOnlyTable<(&'static str, &'static str), &'static [u8]>,
}

impl ValidationTables {
    pub fn open(rtx: &ReadTransaction) -> Result<Self, String> {
        Ok(Self {
            bindings: ScopeBindings {
                table: rtx
                    .open_table(SCOPE_BINDINGS)
                    .map_err(|error| error.to_string())?,
                last: RefCell::new(None),
            },
            batches: rtx.open_table(BATCHES).map_err(|error| error.to_string())?,
        })
    }
}

fn validate_root(
    expected: &StoreIncarnation,
    rtx: &ReadTransaction,
) -> Result<StoreIncarnation, String> {
    reject_prototype_names(
        rtx.list_tables()
            .map_err(|error| error.to_string())?
            .map(|table| table.name().to_string()),
    )?;
    let table = rtx
        .open_table(STORE_ROOT)
        .map_err(|error| error.to_string())?;
    let root = require_persisted_root(&table)?;
    if &root != expected {
        return Err(
            "mutation store persisted root does not match its physical database".to_string(),
        );
    }
    Ok(root)
}

fn validate_bindings(
    rtx: &ReadTransaction,
    root: &StoreIncarnation,
    counts: &mut RecoveryStoreCounts,
) -> Result<(), String> {
    let table = rtx
        .open_table(SCOPE_BINDINGS)
        .map_err(|error| error.to_string())?;
    let versions = rtx
        .open_table(VERSIONS)
        .map_err(|error| error.to_string())?;
    for row in table.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let binding: ScopeBinding = decode_ledger_record(value.value())?;
        binding.identity.validate_digest()?;
        let expected_key = binding.identity.binding_digest().to_hex();
        if binding.schema_version != STORAGE_KERNEL_SCHEMA_VERSION
            || binding.store_identity_digest != root.identity_digest()
            || key.value() != expected_key
        {
            return Err(
                "mutation scope binding is malformed or attached to another root".to_string(),
            );
        }
        if versions
            .get(key.value())
            .map_err(|error| error.to_string())?
            .is_none()
        {
            return Err("mutation scope binding is missing its version row".to_string());
        }
        increment(&mut counts.scope_bindings, "scope binding count")?;
    }
    Ok(())
}

fn validate_versions(
    rtx: &ReadTransaction,
    tables: &ValidationTables,
    root: &StoreIncarnation,
    counts: &mut RecoveryStoreCounts,
) -> Result<(), String> {
    let table = rtx
        .open_table(VERSIONS)
        .map_err(|error| error.to_string())?;
    for row in table.iter().map_err(|error| error.to_string())? {
        let (key, _) = row.map_err(|error| error.to_string())?;
        tables.bindings.read(root, key.value())?;
        increment(&mut counts.versions, "version count")?;
    }
    Ok(())
}

fn increment_batch_status(
    status: &MutationBatchStatus,
    counts: &mut RecoveryStoreCounts,
) -> Result<(), String> {
    match status {
        MutationBatchStatus::Prepared => increment(&mut counts.prepared, "prepared count"),
        MutationBatchStatus::Committed => increment(&mut counts.committed, "committed count"),
    }
}

/// A maintenance claim row names exactly one committed maintenance batch.
fn validate_maintenance_claims(
    rtx: &ReadTransaction,
    tables: &ValidationTables,
    counts: &mut RecoveryStoreCounts,
) -> Result<(), String> {
    let table = rtx
        .open_table(MAINTENANCE)
        .map_err(|error| error.to_string())?;
    for row in table.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let (identity_key, maintenance_key) = key.value();
        let batch_id = value.value();
        let record = read_batch_in(&tables.batches, identity_key, batch_id)?;
        if record.batch.idempotency_key() != maintenance_key || !record.batch.is_maintenance() {
            return Err(
                "maintenance claim row does not bind exactly one maintenance receipt".to_string(),
            );
        }
        increment(&mut counts.maintenance_claims, "maintenance claim count")?;
    }
    Ok(())
}

fn validate_fences(
    rtx: &ReadTransaction,
    tables: &ValidationTables,
    root: &StoreIncarnation,
    counts: &mut RecoveryStoreCounts,
) -> Result<(), String> {
    let table = rtx.open_table(FENCES).map_err(|error| error.to_string())?;
    for row in table.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let binding = tables.bindings.read(root, key.value())?;
        let fence = decode_ledger_record::<ScopeFence>(value.value())?;
        fence.identity.validate_digest()?;
        if fence.identity != binding.identity {
            return Err("mutation fence row is not stamped with its bound identity".to_string());
        }
        increment(&mut counts.fences, "fence count")?;
    }
    Ok(())
}

/// Replay evidence: a nonce row names the idempotency key it consumed, and that
/// key must resolve to an operation row stamped with the same bound identity. `linked` operation
/// rows were checked with the batch they belong to; when these are all, none is read again.
fn validate_replay(
    rtx: &ReadTransaction,
    tables: &ValidationTables,
    root: &StoreIncarnation,
    linked: u64,
    counts: &mut RecoveryStoreCounts,
) -> Result<(), String> {
    let operations = rtx
        .open_table(REPLAY_OPERATIONS)
        .map_err(|error| error.to_string())?;
    if operations.len().map_err(|error| error.to_string())? == linked {
        counts.replay_operations = linked;
    } else {
        validate_replay_operations(&operations, tables, root, counts)?;
    }
    let nonces = rtx
        .open_table(REPLAY_NONCES)
        .map_err(|error| error.to_string())?;
    validate_replay_nonces(&nonces, &operations, tables, root, counts)
}

fn validate_replay_operations(
    operations: &redb::ReadOnlyTable<(&'static str, &'static str), &'static [u8]>,
    tables: &ValidationTables,
    root: &StoreIncarnation,
    counts: &mut RecoveryStoreCounts,
) -> Result<(), String> {
    for row in operations.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let (scope_key, idempotency_key) = key.value();
        let record: OperationReplayRow = decode_ledger_record(value.value())?;
        validate_replay_operation(tables, root, scope_key, idempotency_key, record)?;
        increment(&mut counts.replay_operations, "replay operation count")?;
    }
    Ok(())
}

fn validate_replay_operation(
    tables: &ValidationTables,
    root: &StoreIncarnation,
    scope_key: &str,
    idempotency_key: &str,
    record: OperationReplayRow,
) -> Result<(), String> {
    let binding = tables.bindings.read(root, scope_key)?;
    check_operation_row(&record, &binding, idempotency_key)?;
    match &record.recorded {
        RecordedOperation::Receipt(receipt) => {
            let linked = read_batch_in(&tables.batches, scope_key, &record.batch_id)?;
            check_typed_receipt(&record, receipt, &linked)
        }
        _ => Ok(()),
    }
}

/// What an operation row must say by itself: its scope, its key and the batch it records.
fn check_operation_row(
    record: &OperationReplayRow,
    binding: &ScopeBinding,
    idempotency_key: &str,
) -> Result<(), String> {
    record.identity.validate_digest()?;
    if record.identity != binding.identity || record.idempotency_key != idempotency_key {
        return Err("mutation replay row is not bound to its exact scope".to_string());
    }
    match (&record.recorded, record.batch_id.is_empty()) {
        (RecordedOperation::Receipt(_), true) => {
            Err("mutation receipt's replay row records no batch".to_string())
        }
        (RecordedOperation::Batch(recorded_batch_id), false)
            if recorded_batch_id != &record.batch_id =>
        {
            Err("mutation replay row names a different recorded batch".to_string())
        }
        _ => Ok(()),
    }
}

/// A typed receipt repeats the result of the committed batch its row names.
fn check_typed_receipt(
    record: &OperationReplayRow,
    receipt: &medulla_mutation_types::mutation::MutationReceipt,
    linked: &MutationBatchRecord,
) -> Result<(), String> {
    if linked.status != MutationBatchStatus::Committed
        || linked.identity != record.identity
        || linked.batch.batch_id != record.batch_id
    {
        return Err("mutation typed replay row is not bound to a committed batch".to_string());
    }
    receipt
        .validate()
        .map_err(|error| format!("mutation typed replay receipt is invalid: {error}"))?;
    let result_bytes = encode_bounded(&receipt.result, "mutation receipt result")?;
    if linked.result_msgpack.as_deref() != Some(result_bytes.as_slice()) {
        return Err("mutation typed replay receipt differs from its committed result".to_string());
    }
    Ok(())
}

fn validate_replay_nonces(
    nonces: &redb::ReadOnlyTable<(&'static str, &'static str), &'static str>,
    operations: &redb::ReadOnlyTable<(&'static str, &'static str), &'static [u8]>,
    tables: &ValidationTables,
    root: &StoreIncarnation,
    counts: &mut RecoveryStoreCounts,
) -> Result<(), String> {
    for row in nonces.iter().map_err(|error| error.to_string())? {
        let (key, value) = row.map_err(|error| error.to_string())?;
        let (scope_key, _) = key.value();
        tables.bindings.read(root, scope_key)?;
        if operations
            .get((scope_key, value.value()))
            .map_err(|error| error.to_string())?
            .is_none()
        {
            return Err("mutation replay nonce points to a missing operation row".to_string());
        }
        increment(&mut counts.replay_nonces, "replay nonce count")?;
    }
    Ok(())
}

/// An outbox row is exactly bound to its parent mutation batch when the parent is
/// committed, receipt/parent agree on identity/batch/ordinal/version/timestamp and
/// (where both sides carry one) committed sequence, and the parent's own outbox slot
/// at `ordinal` holds this receipt's intent. A reserved EH-557 replacement has
/// zero graph operations but still has this exact committed ledger parent; it
/// receives no exception to recovery's parent/ordinal/intent checks.
pub fn outbox_row_is_bound(
    receipt: &MutationOutboxRecord,
    parent: &MutationBatchRecord,
    batch_id: &str,
    ordinal: u32,
) -> bool {
    parent.status == MutationBatchStatus::Committed
        && receipt.identity == parent.identity
        && receipt.batch_id == batch_id
        && receipt.ordinal == ordinal
        && receipt.committed_version == parent.committed_version
        && receipt.created_at_ms == parent.batch.created_at_ms
        && outbox_sequence_matches(parent, receipt)
        && parent.batch.outbox.get(ordinal as usize) == Some(&receipt.intent)
}

/// `ControlPlane`/`Lifecycle` parents intentionally have no typed version; their
/// authoritative sequence is still preserved in the outbox row and is validated by the
/// outbox/index recovery path, so the two are only compared when both are present.
fn outbox_sequence_matches(parent: &MutationBatchRecord, receipt: &MutationOutboxRecord) -> bool {
    match (parent.committed_version.target(), receipt.commit_sequence) {
        (Some(target), Some(sequence)) => target == sequence,
        _ => true,
    }
}

/// Every row of every scoped ledger table must resolve its own scope binding.
///
/// The typed checks above cover the eleven tables that carry a content model.
/// This sweep is driven by the authoritative list, so the six outbox-delivery
/// tables -- declared, unwritten today, and previously unvalidated -- cannot
/// carry a row belonging to no bound scope, whether planted in place or
/// inherited from an adopted foreign image.
fn validate_every_scoped_row(
    rtx: &ReadTransaction,
    tables: &ValidationTables,
    root: &StoreIncarnation,
) -> Result<(), String> {
    macro_rules! sweep {
        ($table:expr) => {{
            validate_scoped_table(rtx, tables, root, $table)?;
        }};
    }
    visit_scoped_ledger_tables!(sweep);
    Ok(())
}

fn validate_scoped_table<K, V>(
    rtx: &ReadTransaction,
    tables: &ValidationTables,
    root: &StoreIncarnation,
    definition: redb::TableDefinition<'static, K, V>,
) -> Result<(), String>
where
    K: redb::Key + 'static,
    for<'a> K::SelfType<'a>: LedgerRowScope,
    V: redb::Value + 'static,
{
    let table = rtx
        .open_table(definition)
        .map_err(|error| error.to_string())?;
    for row in table.iter().map_err(|error| error.to_string())? {
        let (key, _) = row.map_err(|error| error.to_string())?;
        tables.bindings.read(root, key.value().ledger_scope())?;
    }
    Ok(())
}

/// The scope bindings of one validation pass.
///
/// The table is opened once per pass, not once per row. Every ledger table is ordered by
/// scope, so the binding of the row before is nearly always the one a row needs; it is
/// decoded and its digests are computed again only when the scope changes.
struct ScopeBindings {
    table: redb::ReadOnlyTable<&'static str, &'static [u8]>,
    last: RefCell<Option<(String, Rc<ScopeBinding>)>>,
}

impl ScopeBindings {
    fn read(&self, root: &StoreIncarnation, key: &str) -> Result<Rc<ScopeBinding>, String> {
        if let Some((held, binding)) = self.last.borrow().as_ref() {
            if held == key {
                return Ok(Rc::clone(binding));
            }
        }
        let bytes = self
            .table
            .get(key)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "mutation row references an unbound identity".to_string())?;
        let binding: ScopeBinding = decode_ledger_record(bytes.value())?;
        binding.identity.validate_digest()?;
        if binding.schema_version != STORAGE_KERNEL_SCHEMA_VERSION
            || binding.store_identity_digest != root.identity_digest()
            || binding.identity.binding_digest().to_hex() != key
        {
            return Err("mutation row references a malformed scope binding".to_string());
        }
        let binding = Rc::new(binding);
        *self.last.borrow_mut() = Some((key.to_string(), Rc::clone(&binding)));
        Ok(binding)
    }
}

fn read_batch_in(
    table: &redb::ReadOnlyTable<(&'static str, &'static str), &'static [u8]>,
    identity_key: &str,
    batch_id: &str,
) -> Result<MutationBatchRecord, String> {
    let bytes = table
        .get((identity_key, batch_id))
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "mutation row points to a missing receipt".to_string())?;
    let record = decode_batch_record(bytes.value())?;
    if ledger_scope_key(&record.identity) != identity_key || record.batch.batch_id != batch_id {
        return Err("mutation receipt does not match its table key".to_string());
    }
    Ok(record)
}

fn increment(value: &mut u64, label: &str) -> Result<(), String> {
    *value = value
        .checked_add(1)
        .ok_or_else(|| format!("{label} overflow"))?;
    Ok(())
}
