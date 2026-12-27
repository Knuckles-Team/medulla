use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::IncarnationId;
use medulla_mutation_types::mutation_scope::LogicalName;
use medulla_mutation_types::mutation_scope::MutationScopeIdentity;
use medulla_mutation_types::mutation_scope::ScopeTenantId;
use medulla_storage::kernel::{
    authenticate_scope_in, bind_serving_scope_in, create_physical, current_owner_manifest,
    open_physical,
};
use medulla_storage::owner::blob_shared::{
    authenticate_blob_shared_service, read_blob_shared, BlobSharedServiceVerifier,
};
use medulla_storage::owner::domain::{KvOwner, StatechartOwner};
use medulla_storage::owner::grant::ScopeGrantVerifier;
use medulla_storage::owner::identity::PhysicalStoreIdentity;
use medulla_storage::owner::layout::OwnerLayout;
use medulla_storage::owner::manifest_io::validate_manifest_write;
use medulla_storage::physical::binding::{bind_scope_in, binding_for_read, ScopeBinding};
use medulla_storage::physical::manifest::OwnerManifestDigest;
use medulla_storage::physical::root::PhysicalStore;
use medulla_storage::recovery::adopt::{
    adopt_recovery, adopt_staged_mutation_store, inspect_staged_mutation_store, open_recovery,
};
use medulla_storage::recovery::evidence::strict_recovery_evidence;
use medulla_storage::recovery::evidence::{backup_strict_recovery_store_of, strict_evidence_of};
use medulla_storage::recovery::validate::{
    validate_live_recovery_store, validate_recovery_store_read_only,
};
use medulla_storage::{test_access::owner_table_access, OwnerTableAccess};
use medulla_storage_recovery::codec::encode_bounded;
use medulla_storage_recovery::physical::incarnation::STORAGE_KERNEL_SCHEMA_VERSION;
use medulla_storage_recovery::physical::read_only::open_read_only;
use medulla_storage_recovery::tables::{OWNER_MANIFEST, SCOPE_BINDINGS, STORE_ROOT, VERSIONS};
use medulla_types::durability_class::{DurabilityClass, DurabilityWritePlan};
use redb::{
    Database, ReadableDatabase, ReadableTable, ReadableTableMetadata, TableDefinition, TableHandle,
};
use std::path::Path;

const TEST_PHYSICAL: &str = "physical:test:ledger-only";

struct TestScopeVerifier {
    tenant: &'static str,
    principal: &'static str,
    layout: OwnerLayout,
}

struct TestBlobSharedVerifier;

impl BlobSharedServiceVerifier for TestBlobSharedVerifier {
    fn verify(
        &self,
        _physical: &PhysicalStoreIdentity,
        principal: &str,
        proof: &[u8],
    ) -> Result<(), String> {
        (principal == "blob-service" && proof == b"verified")
            .then_some(())
            .ok_or_else(|| "test shared blob authority rejected".to_string())
    }
}

impl ScopeGrantVerifier for TestScopeVerifier {
    fn verify(
        &self,
        _physical: &PhysicalStoreIdentity,
        layout: OwnerLayout,
        identity: &MutationScopeIdentity,
        principal: &str,
        proof: &[u8],
    ) -> Result<(), String> {
        if layout != self.layout
            || identity.tenant().as_str() != self.tenant
            || principal != self.principal
            || proof != b"verified"
        {
            return Err("test scope authority rejected".to_string());
        }
        Ok(())
    }
}

fn native_identity(tenant: &str, incarnation: &str) -> MutationScopeIdentity {
    domain_identity(
        tenant,
        DurabilityDomain::BlobStore,
        "blob-catalog",
        incarnation,
    )
}

fn domain_identity(
    tenant: &str,
    domain: DurabilityDomain,
    resource: &str,
    incarnation: &str,
) -> MutationScopeIdentity {
    MutationScopeIdentity::native(
        ScopeTenantId::new(tenant).unwrap(),
        domain,
        LogicalName::new(resource).unwrap(),
        IncarnationId::new(incarnation).unwrap(),
    )
    .unwrap()
}

fn kv_identity(tenant: &str, incarnation: &str) -> MutationScopeIdentity {
    domain_identity(tenant, DurabilityDomain::KvStore, "kv-catalog", incarnation)
}

/// Create a ledger-only owner file and bind one serving scope to it.
fn open_store(path: &Path, identity: &MutationScopeIdentity) -> PhysicalStore {
    let store = create_physical(
        path,
        PhysicalStoreIdentity::new(TEST_PHYSICAL).unwrap(),
        None,
        OwnerLayout::LedgerOnly,
    )
    .unwrap();
    bind_test_scope(&store, identity, 0).unwrap();
    store
}

/// Reopen an existing ledger-only owner file.
fn reopen_store(path: &Path) -> Result<PhysicalStore, String> {
    open_physical(
        path,
        PhysicalStoreIdentity::new(TEST_PHYSICAL).unwrap(),
        None,
        OwnerLayout::LedgerOnly,
    )
}

fn bind_test_scope(
    store: &PhysicalStore,
    identity: &MutationScopeIdentity,
    initial_version: u64,
) -> Result<bool, String> {
    let transaction = store.begin_write()?;
    let inserted = bind_scope_in(&store.handle, &transaction, identity, initial_version)?;
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(inserted)
}

fn owner_authority_digest(store: &PhysicalStore) -> Result<[u8; 32], String> {
    Ok(current_owner_manifest(store)?.authority_digest(store.incarnation()))
}

fn owner_manifest_digest(store: &PhysicalStore) -> Result<OwnerManifestDigest, String> {
    current_owner_manifest(store)?.digest()
}

fn read_binding_error(store: &PhysicalStore, identity: &MutationScopeIdentity) -> String {
    let transaction = match store.begin_read() {
        Ok(transaction) => transaction,
        Err(error) => return error,
    };
    binding_for_read(store, &transaction, identity)
        .expect_err("scoped read must reject a tampered root")
}

#[test]
fn physical_root_reentry_is_idempotent_but_initial_version_mismatch_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.redb");
    let identity = native_identity("tenant-a", "incarnation:blob:1");
    let first = open_store(&path, &identity);
    let digest = first.incarnation().identity_digest();
    drop(first);
    let second = reopen_store(&path).unwrap();
    assert_eq!(digest, second.incarnation().identity_digest());
    // Exact re-entry is idempotent: the binding already exists, so nothing is inserted.
    assert!(!bind_test_scope(&second, &identity, 0).unwrap());
    drop(second);
    let third = reopen_store(&path).unwrap();
    assert!(bind_test_scope(&third, &identity, 1).is_err());
}

#[test]
fn mismatched_rebinding_is_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let identity = native_identity("tenant-a", "incarnation:blob:1");
    let store = open_store(&dir.path().join("native.redb"), &identity);
    let error = bind_test_scope(&store, &identity, 7).unwrap_err();
    assert!(error.contains("rebinding mismatch"));
}

#[test]
fn partial_initialization_rolls_back_as_one_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.redb");
    let identity = native_identity("tenant-a", "incarnation:blob:1");
    let store = create_physical(
        &path,
        PhysicalStoreIdentity::new(TEST_PHYSICAL).unwrap(),
        None,
        OwnerLayout::LedgerOnly,
    )
    .unwrap();
    // A binding that is abandoned instead of committed leaves no partial row.
    let abandoned = store.begin_write().unwrap();
    bind_scope_in(&store.handle, &abandoned, &identity, 0).unwrap();
    abandoned.abort().unwrap();
    validate_live_recovery_store(&store).unwrap();
    assert_eq!(
        validate_live_recovery_store(&store).unwrap().scope_bindings,
        0
    );
    bind_test_scope(&store, &identity, 0).unwrap();
    assert_eq!(
        validate_live_recovery_store(&store).unwrap().scope_bindings,
        1
    );
}

#[test]
fn incompatible_prototype_tables_are_quarantined_without_translation() {
    // NOT `"mutation_batches"`: that bare name is still the live, in-service table
    // name of `medulla`'s own pre-`medulla-mutation-store` per-graph-shard
    // mutation bookkeeping (`src/redb_store.rs`), which legitimately shares a
    // physical file with this crate's own tables (see `RETIRED_PROTOTYPE_TABLES`'s
    // doc comment in `identity.rs`), so it must NOT be treated as a retired
    // prototype of THIS crate. Use a name that is exclusively this crate's own
    // abandoned prototype schema instead.
    for table_name in ["mutation_versions", "mutation_batches_v3"] {
        let retired: redb::TableDefinition<&str, &[u8]> = redb::TableDefinition::new(table_name);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prototype.redb");
        let db = Database::create(&path).unwrap();
        let wtx = db.begin_write().unwrap();
        wtx.open_table(retired).unwrap();
        wtx.commit().unwrap();
        drop(db);
        let error = reopen_store(&path).err().unwrap();
        assert!(error.contains("quarantine before serving"), "{error}");
    }
}

#[test]
fn persisted_root_digest_tampering_is_rejected_on_read() {
    let dir = tempfile::tempdir().unwrap();
    let identity = native_identity("tenant-a", "incarnation:blob:1");
    let store = open_store(&dir.path().join("native.redb"), &identity);
    let mut bytes = encode_bounded(store.incarnation(), "test root").unwrap();
    *bytes.last_mut().unwrap() ^= 0x01;
    let wtx = store.database().unwrap().begin_write().unwrap();
    wtx.open_table(STORE_ROOT)
        .unwrap()
        .insert("root", bytes.as_slice())
        .unwrap();
    wtx.commit().unwrap();
    let refusal = read_binding_error(&store, &identity);
    assert!(refusal.contains("STORE_FORMAT_DAMAGED"), "{refusal}");
    assert!(refusal.contains("the root does not match its digest"));
}

// spec: MEDULLA-DURABLE-KERNEL-R086.9
#[test]
fn a_scoped_read_proves_the_table_authority_once_until_a_raw_write_can_change_it() {
    let dir = tempfile::tempdir().unwrap();
    let identity = native_identity("tenant-a", "incarnation:blob:1");
    let store = open_store(&dir.path().join("native.redb"), &identity);
    let read = |store: &PhysicalStore| {
        let transaction = store.begin_read().unwrap();
        binding_for_read(store, &transaction, &identity).map(|_| ())
    };
    assert!(!store.table_authority_is_proven());
    read(&store).unwrap();
    assert!(store.table_authority_is_proven());
    // A validated write proves the authority itself and cannot change it.
    store.begin_write().unwrap().commit().unwrap();
    assert!(store.table_authority_is_proven());
    read(&store).unwrap();

    // The raw database can change it, so every later read proves it again.
    let raw = store.database().unwrap().begin_write().unwrap();
    assert!(!store.table_authority_is_proven());
    read(&store).unwrap();
    let undeclared: TableDefinition<&str, &str> = TableDefinition::new("undeclared");
    raw.open_table(undeclared).unwrap();
    raw.commit().unwrap();
    assert!(read(&store).unwrap_err().contains("table census differs"));
}

/// A binding that was proved before is judged again as soon as its stored row is another: a damaged
/// one, one of another generation and a removed one are refused, by a read and by a write.
// spec: MEDULLA-DURABLE-KERNEL-R004.11
#[test]
fn a_changed_binding_is_refused_although_it_was_proved_before() {
    let dir = tempfile::tempdir().unwrap();
    let identity = native_identity("tenant-a", "incarnation:blob:1");
    let next = native_identity("tenant-a", "incarnation:blob:2");
    let store = open_store(&dir.path().join("native.redb"), &identity);
    let key = identity.binding_digest().to_hex();
    let read = |identity: &MutationScopeIdentity| {
        let transaction = store.begin_read().unwrap();
        binding_for_read(&store, &transaction, identity)
    };
    let replace = |bytes: Option<&[u8]>| {
        let raw = store.database().unwrap().begin_write().unwrap();
        {
            let mut table = raw.open_table(SCOPE_BINDINGS).unwrap();
            match bytes {
                Some(bytes) => table.insert(key.as_str(), bytes).unwrap(),
                None => table.remove(key.as_str()).unwrap(),
            };
        }
        raw.commit().unwrap();
    };
    read(&identity).unwrap();
    let mut stored: ScopeBinding = {
        let transaction = store.begin_read().unwrap();
        let table = transaction.open_table(SCOPE_BINDINGS).unwrap();
        let row = table.get(key.as_str()).unwrap().unwrap();
        medulla_storage_recovery::codec::decode_ledger_record(row.value()).unwrap()
    };
    let good = encode_bounded(&stored, "test binding").unwrap();
    assert!(read(&next).unwrap_err().contains("identity mismatch"));

    // The incarnation decides whose binding the row is; another one is another store.
    let word = b"incarnation:blob:1";
    let at = good.windows(word.len()).position(|part| part == word);
    let mut damaged = good.clone();
    damaged[at.unwrap() + word.len() - 1] = b'9';
    replace(Some(&damaged));
    read(&identity).unwrap_err();
    replace(Some(&good));
    read(&identity).unwrap();

    stored.identity = next.clone();
    replace(Some(&encode_bounded(&stored, "test binding").unwrap()));
    assert!(read(&identity).unwrap_err().contains("identity mismatch"));
    read(&next).unwrap();
    replace(None);
    assert!(read(&next).unwrap_err().contains("not bound"));
}

#[test]
fn extra_root_rows_are_rejected_by_every_store_entry_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.redb");
    let identity = native_identity("tenant-a", "incarnation:blob:1");
    let store = open_store(&path, &identity);
    let bytes = encode_bounded(store.incarnation(), "test root").unwrap();
    let wtx = store.database().unwrap().begin_write().unwrap();
    wtx.open_table(STORE_ROOT)
        .unwrap()
        .insert("shadow-root", bytes.as_slice())
        .unwrap();
    wtx.commit().unwrap();

    for error in [
        read_binding_error(&store, &identity),
        store
            .begin_write()
            .err()
            .expect("write must reject an extra root"),
        validate_live_recovery_store(&store).unwrap_err(),
    ] {
        assert!(error.contains("exactly one canonical root"), "{error}");
    }
    drop(store);

    let read_only = open_read_only(&path, None).unwrap();
    let error = validate_recovery_store_read_only(&read_only).unwrap_err();
    assert!(error.contains("exactly one canonical root"), "{error}");
    drop(read_only);

    let error = reopen_store(&path)
        .err()
        .expect("reopen must reject an extra root");
    assert!(error.contains("exactly one canonical root"), "{error}");
}

#[test]
fn strict_create_materializes_manifest_without_a_serving_binding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("strict.redb");
    let physical = PhysicalStoreIdentity::new("physical:blob:test").unwrap();
    let store = create_physical(&path, physical.clone(), None, OwnerLayout::Blob).unwrap();

    let rtx = store.database().unwrap().begin_read().unwrap();
    assert_eq!(rtx.open_table(OWNER_MANIFEST).unwrap().len().unwrap(), 1);
    assert_eq!(rtx.open_table(SCOPE_BINDINGS).unwrap().len().unwrap(), 0);
    drop(rtx);
    drop(store);

    assert!(open_physical(&path, physical.clone(), None, OwnerLayout::Kv).is_err());
    assert!(open_physical(
        &path,
        PhysicalStoreIdentity::new("physical:blob:other").unwrap(),
        None,
        OwnerLayout::Blob,
    )
    .is_err());
    open_physical(&path, physical, None, OwnerLayout::Blob).unwrap();
}

#[test]
fn strict_open_rejects_missing_or_extra_owner_manifest_rows() {
    for extra in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("strict.redb");
        let physical = PhysicalStoreIdentity::new("physical:blob:test").unwrap();
        let store = create_physical(&path, physical.clone(), None, OwnerLayout::Blob).unwrap();
        let wtx = store.database().unwrap().begin_write().unwrap();
        let mut manifest = wtx.open_table(OWNER_MANIFEST).unwrap();
        if extra {
            let bytes = manifest.get("manifest").unwrap().unwrap().value().to_vec();
            manifest.insert("shadow", bytes.as_slice()).unwrap();
        } else {
            manifest.remove("manifest").unwrap();
        }
        drop(manifest);
        wtx.commit().unwrap();
        drop(store);

        let error = open_physical(&path, physical, None, OwnerLayout::Blob)
            .err()
            .expect("invalid owner manifest must fail closed");
        assert!(error.contains("manifest"), "{error}");
    }
}

#[test]
fn typed_recovery_reanchors_physical_authority_once() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("source.redb");
    let destination_path = dir.path().join("destination.redb");
    let source_identity = PhysicalStoreIdentity::new("physical:blob:source").unwrap();
    let destination_identity = PhysicalStoreIdentity::new("physical:blob:destination").unwrap();
    let store = create_physical(
        &source_path,
        source_identity.clone(),
        None,
        OwnerLayout::Blob,
    )
    .unwrap();
    drop(store);
    std::fs::copy(&source_path, &destination_path).unwrap();

    let token = open_recovery(&destination_path, source_identity, None, OwnerLayout::Blob).unwrap();
    let adopted = adopt_recovery(token, destination_identity.clone()).unwrap();
    drop(adopted);
    open_physical(
        &destination_path,
        destination_identity,
        None,
        OwnerLayout::Blob,
    )
    .unwrap();
}

#[test]
fn owner_row_crud_is_reserved_for_authenticated_domain_services() {
    for layout in [
        OwnerLayout::Rbac,
        OwnerLayout::Jobs,
        OwnerLayout::Statechart,
        OwnerLayout::TimeSeries,
        OwnerLayout::Kv,
        OwnerLayout::Blob,
        OwnerLayout::SemanticIndex,
    ] {
        for table in medulla_storage::owner::registry::owner_table_names(layout) {
            assert!(matches!(
                owner_table_access(table),
                OwnerTableAccess::DomainService | OwnerTableAccess::SharedService
            ));
        }
    }
}

#[test]
fn adoption_streams_more_than_one_hundred_thousand_scope_bindings() {
    const BINDING_ROWS: u64 = 100_001;

    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("source-many-bindings.redb");
    let destination_path = dir.path().join("destination-many-bindings.redb");
    let source_identity = PhysicalStoreIdentity::new("physical:many-bindings:source").unwrap();
    let destination_identity =
        PhysicalStoreIdentity::new("physical:many-bindings:destination").unwrap();
    let store = create_physical(
        &source_path,
        source_identity.clone(),
        None,
        OwnerLayout::LedgerOnly,
    )
    .unwrap();
    let write = store.database().unwrap().begin_write().unwrap();
    {
        let mut bindings = write.open_table(SCOPE_BINDINGS).unwrap();
        let mut versions = write.open_table(VERSIONS).unwrap();
        for ordinal in 0..BINDING_ROWS {
            let identity = MutationScopeIdentity::native(
                ScopeTenantId::new("tenant-many-bindings").unwrap(),
                DurabilityDomain::BlobStore,
                LogicalName::new(format!("bulk-binding-{ordinal}")).unwrap(),
                IncarnationId::new("incarnation:bulk-binding:test").unwrap(),
            )
            .unwrap();
            let key = identity.binding_digest().to_hex();
            let binding = ScopeBinding {
                schema_version: STORAGE_KERNEL_SCHEMA_VERSION,
                store_identity_digest: store.incarnation().identity_digest(),
                identity,
                initial_version: ordinal,
            };
            let encoded = encode_bounded(&binding, "bulk scope binding").unwrap();
            bindings.insert(key.as_str(), encoded.as_slice()).unwrap();
            versions.insert(key.as_str(), ordinal).unwrap();
        }
    }
    write.commit().unwrap();
    drop(store);
    std::fs::copy(&source_path, &destination_path).unwrap();

    let token = open_recovery(
        &destination_path,
        source_identity,
        None,
        OwnerLayout::LedgerOnly,
    )
    .unwrap();
    let adopted = adopt_recovery(token, destination_identity).unwrap();
    let evidence = strict_recovery_evidence(&adopted).unwrap();
    assert_eq!(
        evidence
            .tables
            .iter()
            .find(|table| table.table_id == SCOPE_BINDINGS.name())
            .unwrap()
            .rows,
        BINDING_ROWS
    );
}

#[test]
fn strict_backup_copies_owner_rows_and_reopens_with_stable_evidence() {
    const KV_ROWS: TableDefinition<(&str, &str), &[u8]> = TableDefinition::new("kv");
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("source-kv.redb");
    let destination_path = dir.path().join("destination-kv.redb");
    let second_destination_path = dir.path().join("destination-kv-epoch-two.redb");
    let source_physical = PhysicalStoreIdentity::new("physical:kv:source").unwrap();
    let destination_physical = PhysicalStoreIdentity::new("physical:kv:destination").unwrap();
    let second_destination_physical =
        PhysicalStoreIdentity::new("physical:kv:destination:epoch-two").unwrap();
    let store = create_physical(&source_path, source_physical, None, OwnerLayout::Kv).unwrap();
    let source_authority = owner_authority_digest(&store).unwrap();
    let write = store.database().unwrap().begin_write().unwrap();
    write
        .open_table(KV_ROWS)
        .unwrap()
        .insert(("namespace-a", "doc-a"), b"value-a".as_slice())
        .unwrap();
    write.commit().unwrap();

    let evidence =
        backup_strict_recovery_store_of(&store, &destination_path, destination_physical.clone())
            .unwrap();
    assert_eq!(evidence.owner_rows, 1);
    // 18 ledger tables + the Kv layout's `kv`.
    assert_eq!(evidence.tables.len(), 19);
    assert_eq!(
        evidence
            .tables
            .iter()
            .find(|table| table.table_id == "kv")
            .unwrap()
            .rows,
        1
    );
    let reopened = open_physical(
        &destination_path,
        destination_physical,
        None,
        OwnerLayout::Kv,
    )
    .unwrap();
    assert_ne!(owner_authority_digest(&reopened).unwrap(), source_authority);
    assert_eq!(reopened.manifest().authority_epoch, 1);
    assert_eq!(strict_evidence_of(&reopened).unwrap(), evidence);
    let second_evidence = backup_strict_recovery_store_of(
        &reopened,
        &second_destination_path,
        second_destination_physical.clone(),
    )
    .unwrap();
    let second_reopened = open_physical(
        &second_destination_path,
        second_destination_physical,
        None,
        OwnerLayout::Kv,
    )
    .unwrap();
    assert_eq!(second_reopened.manifest().authority_epoch, 2);
    assert_eq!(
        strict_evidence_of(&second_reopened).unwrap(),
        second_evidence
    );
    let read = second_reopened.database().unwrap().begin_read().unwrap();
    let table = read.open_table(KV_ROWS).unwrap();
    assert_eq!(
        table
            .get(("namespace-a", "doc-a"))
            .unwrap()
            .unwrap()
            .value(),
        b"value-a"
    );
}

#[test]
fn cached_manifest_epoch_is_revalidated_before_owner_authority_use() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stale-manifest.redb");
    let store = create_physical(
        &path,
        PhysicalStoreIdentity::new("physical:stale-manifest").unwrap(),
        None,
        OwnerLayout::Kv,
    )
    .unwrap();
    let principal = format!("principal:sha256:{}", "a".repeat(64));
    let verifier = TestScopeVerifier {
        tenant: "tenant-a",
        principal:
            "principal:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        layout: OwnerLayout::Kv,
    };
    let identity = kv_identity("tenant-a", "incarnation:stale-manifest");
    let _owner = bind_serving_scope_in(
        &store,
        authenticate_scope_in::<KvOwner>(
            &store,
            &verifier,
            identity.clone(),
            principal.clone(),
            b"verified",
        )
        .unwrap(),
        0,
    )
    .unwrap();

    let write = store.database().unwrap().begin_write().unwrap();
    let mut manifest =
        validate_manifest_write(&write, &store.manifest().physical_identity, OwnerLayout::Kv)
            .unwrap();
    manifest.authority_epoch += 1;
    let encoded = encode_bounded(&manifest, "tampered authority epoch").unwrap();
    write
        .open_table(OWNER_MANIFEST)
        .unwrap()
        .insert("manifest", encoded.as_slice())
        .unwrap();
    write.commit().unwrap();

    assert!(store.begin_write().is_err());
    assert!(owner_authority_digest(&store).is_err());
    assert!(
        authenticate_scope_in::<KvOwner>(&store, &verifier, identity, principal, b"verified")
            .is_err()
    );
}

#[test]
fn shared_blob_read_revalidates_root_and_closed_table_registry() {
    for extra_root in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared-read-tamper.redb");
        let store = create_physical(
            &path,
            PhysicalStoreIdentity::new("physical:shared-read-tamper").unwrap(),
            None,
            OwnerLayout::Blob,
        )
        .unwrap();
        let owner = authenticate_blob_shared_service(
            &store,
            &TestBlobSharedVerifier,
            "blob-service".to_string(),
            b"verified",
        )
        .unwrap();
        let write = store.database().unwrap().begin_write().unwrap();
        if extra_root {
            write
                .open_table(STORE_ROOT)
                .unwrap()
                .insert("shadow", b"tamper".as_slice())
                .unwrap();
        } else {
            let unknown: TableDefinition<&str, &str> =
                TableDefinition::new("unknown_shared_blob_table");
            write.open_table(unknown).unwrap();
        }
        write.commit().unwrap();

        assert!(read_blob_shared(&store, &owner, "blob-service").is_err());
    }
}

#[test]
fn staged_adoption_allows_absent_integrity_only_when_private_rows_are_empty() {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("empty-private-source.redb");
    let staged_path = dir.path().join("empty-private-target.redb");
    let physical = PhysicalStoreIdentity::new("physical:empty-private").unwrap();
    let store = create_physical(
        &source_path,
        physical.clone(),
        None,
        OwnerLayout::LedgerOnly,
    )
    .unwrap();
    let expected_manifest = owner_manifest_digest(&store).unwrap();
    drop(store);
    std::fs::copy(source_path, &staged_path).unwrap();

    let staged =
        inspect_staged_mutation_store(&staged_path, physical, OwnerLayout::LedgerOnly, None)
            .unwrap();
    assert_eq!(staged.owner_manifest_digest(), expected_manifest);
    let adopted = adopt_staged_mutation_store(staged).unwrap();
    assert_eq!(adopted.owner_manifest_digest().unwrap(), expected_manifest);
}

#[test]
fn statechart_staged_inspection_requires_its_one_fixed_serving_scope() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("statechart-staged.redb");
    let physical = PhysicalStoreIdentity::new("physical:statechart:staged").unwrap();
    let store = create_physical(&path, physical.clone(), None, OwnerLayout::Statechart).unwrap();
    drop(store);
    assert!(
        inspect_staged_mutation_store(&path, physical.clone(), OwnerLayout::Statechart, None,)
            .is_err()
    );
    let store = open_physical(&path, physical.clone(), None, OwnerLayout::Statechart).unwrap();

    let principal = format!("principal:sha256:{}", "a".repeat(64));
    let verifier = TestScopeVerifier {
        tenant: "native",
        principal:
            "principal:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        layout: OwnerLayout::Statechart,
    };
    let fixed = domain_identity(
        "native",
        DurabilityDomain::Lifecycle,
        "statechart-instances",
        "incarnation:eg-statechart:statechart-instances:1",
    );
    bind_serving_scope_in(
        &store,
        authenticate_scope_in::<StatechartOwner>(
            &store,
            &verifier,
            fixed,
            principal.clone(),
            b"verified",
        )
        .unwrap(),
        7,
    )
    .unwrap();
    drop(store);
    let token =
        inspect_staged_mutation_store(&path, physical.clone(), OwnerLayout::Statechart, None)
            .unwrap();
    assert_eq!(token.recovery_counts().scope_bindings, 1);
    assert_eq!(token.recovery_counts().versions, 1);
    drop(token);

    let store = open_physical(&path, physical.clone(), None, OwnerLayout::Statechart).unwrap();
    let extra = domain_identity(
        "native",
        DurabilityDomain::Lifecycle,
        "statechart-other",
        "incarnation:eg-statechart:statechart-other:1",
    );
    bind_serving_scope_in(
        &store,
        authenticate_scope_in::<StatechartOwner>(&store, &verifier, extra, principal, b"verified")
            .unwrap(),
        0,
    )
    .unwrap();
    drop(store);
    assert!(
        inspect_staged_mutation_store(&path, physical, OwnerLayout::Statechart, None,).is_err()
    );
}

#[test]
fn staged_adoption_token_rejects_post_inspection_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("changed-after-inspection.redb");
    let physical = PhysicalStoreIdentity::new("physical:changed-after-inspection").unwrap();
    let store = create_physical(&path, physical.clone(), None, OwnerLayout::LedgerOnly).unwrap();
    drop(store);
    let staged =
        inspect_staged_mutation_store(&path, physical, OwnerLayout::LedgerOnly, None).unwrap();
    let database = Database::open(&path).unwrap();
    let write = database.begin_write().unwrap();
    write
        .open_table(STORE_ROOT)
        .unwrap()
        .insert("shadow", b"changed".as_slice())
        .unwrap();
    write.commit().unwrap();
    drop(database);

    assert!(adopt_staged_mutation_store(staged).is_err());
}

/// A store whose declared owner table is gone is not recoverable, however
/// consistent its ledger is. Before the owner census joined recovery
/// validation, a backup that had dropped every owner row validated as good.
#[test]
fn a_missing_owner_table_fails_recovery_validation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing-owner.redb");
    let physical = PhysicalStoreIdentity::new("physical:test:missing-owner").unwrap();
    let store = create_physical(&path, physical.clone(), None, OwnerLayout::Kv).unwrap();
    validate_live_recovery_store(&store).expect("a complete store validates");
    drop(store);

    let database = redb::Database::open(&path).unwrap();
    let write = database.begin_write().unwrap();
    write
        .delete_table(redb::TableDefinition::<(&str, &str), &[u8]>::new("kv"))
        .unwrap();
    write.commit().unwrap();
    drop(database);

    match open_physical(&path, physical, None, OwnerLayout::Kv) {
        Ok(_) => panic!("a store missing a declared owner table must not open"),
        Err(error) => assert!(error.contains("census") || error.contains("kv"), "{error}"),
    }
}

// ---- clean-shutdown marker (MEDULLA-DURABLE-KERNEL-R006.3) -------------------

fn marker_for(path: &Path) -> std::path::PathBuf {
    medulla_storage::physical::clean_marker::marker_path(path)
}

fn create_and_close(path: &Path) {
    let identity = native_identity("tenant", "inc");
    drop(open_store(path, &identity));
}

// spec: MEDULLA-DURABLE-KERNEL-R006.3
#[test]
fn a_gracefully_closed_store_reopens_without_the_recovery_scan() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clean.redb");
    create_and_close(&path);
    assert!(
        marker_for(&path).exists(),
        "graceful close writes the marker"
    );
    let store = reopen_store(&path).unwrap();
    assert!(store.open_report().recovery_scan_skipped);
}

// spec: MEDULLA-DURABLE-KERNEL-R006.3
#[test]
fn a_store_with_no_marker_runs_the_full_scan() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nomarker.redb");
    create_and_close(&path);
    std::fs::remove_file(marker_for(&path)).unwrap();
    let store = reopen_store(&path).unwrap();
    assert!(!store.open_report().recovery_scan_skipped);
}

// spec: MEDULLA-DURABLE-KERNEL-R006.3
#[test]
fn the_first_commit_after_open_removes_the_marker_before_committing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cleared.redb");
    create_and_close(&path);
    let store = reopen_store(&path).unwrap();
    assert!(
        marker_for(&path).exists(),
        "an unwritten open keeps the marker"
    );
    let write = store.begin_write().unwrap();
    assert!(
        marker_for(&path).exists(),
        "beginning a write does not remove the marker"
    );
    write.commit().unwrap();
    assert!(!marker_for(&path).exists(), "the commit removed the marker");
    drop(store);
    assert!(marker_for(&path).exists(), "close after writes re-marks it");
    assert!(
        reopen_store(&path)
            .unwrap()
            .open_report()
            .recovery_scan_skipped
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R006.3
#[test]
fn an_aborted_write_keeps_the_marker_valid() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("aborted.redb");
    create_and_close(&path);
    let store = reopen_store(&path).unwrap();
    store.begin_write().unwrap().abort().unwrap();
    let (incarnation, _) =
        medulla_storage_recovery::physical::incarnation::StoreIncarnation::derive(&path).unwrap();
    let name = PhysicalStoreIdentity::new(TEST_PHYSICAL)
        .unwrap()
        .name()
        .as_str()
        .to_string();
    assert!(
        medulla_storage::physical::clean_marker::is_valid(&path, &incarnation, &name),
        "an aborted write leaves the marker in place and still matching the file"
    );
    drop(store);
    assert!(
        reopen_store(&path)
            .unwrap()
            .open_report()
            .recovery_scan_skipped
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R006.3
#[test]
fn a_marker_copied_to_another_file_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orig.redb");
    create_and_close(&path);
    // A byte copy of the file is a different physical incarnation (device +
    // inode), so it is refused outright, marker or not.
    let copy = dir.path().join("copy.redb");
    std::fs::copy(&path, &copy).unwrap();
    std::fs::copy(marker_for(&path), marker_for(&copy)).unwrap();
    let refused = reopen_store(&copy)
        .err()
        .expect("a byte copy must not open");
    assert!(refused.contains("incarnation"), "{refused}");
    // A marker copied onto another genuine store does not match that file, so
    // its open runs the full scan.
    let other = dir.path().join("other.redb");
    create_and_close(&other);
    std::fs::copy(marker_for(&path), marker_for(&other)).unwrap();
    let store = reopen_store(&other).unwrap();
    assert!(!store.open_report().recovery_scan_skipped);
}

// spec: MEDULLA-DURABLE-KERNEL-R006.3
#[test]
fn a_skipped_scan_still_refuses_a_foreign_fence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fence.redb");
    let identity = native_identity("tenant", "inc");
    let foreign = native_identity("tenant", "other-generation");
    {
        let store = open_store(&path, &identity);
        let write = store.begin_write().unwrap();
        {
            let mut fences = write
                .open_table(medulla_storage_recovery::tables::FENCES)
                .unwrap();
            let forged = medulla_storage_recovery::tables::ScopeFence {
                identity: foreign,
                placement_epoch: 0,
                fencing_token: 0,
            };
            let bytes = encode_bounded(&forged, "mutation fence").unwrap();
            let key = medulla_storage::physical::binding::ledger_scope_key(&identity);
            fences.insert(key.as_str(), bytes.as_slice()).unwrap();
        }
        write.commit().unwrap();
    }
    assert!(
        !marker_for(&path).exists(),
        "a close whose content fails the scan writes no marker"
    );
    // Forge a marker that matches the file, as if the close had vouched for it:
    // the skipped open must still run the identity, binding and fence checks.
    let (incarnation, _) =
        medulla_storage_recovery::physical::incarnation::StoreIncarnation::derive(&path).unwrap();
    let name = PhysicalStoreIdentity::new(TEST_PHYSICAL)
        .unwrap()
        .name()
        .as_str()
        .to_string();
    let forged = medulla_storage::physical::clean_marker::CleanMarker::new(
        &path,
        &incarnation,
        &name,
        true,
        true,
        true,
        None,
    );
    forged.restamp();
    drop(forged);
    assert!(medulla_storage::physical::clean_marker::is_valid(
        &path,
        &incarnation,
        &name
    ));
    let refused = reopen_store(&path)
        .err()
        .expect("a foreign fence must not reopen behind a valid marker");
    assert!(refused.contains("fence"), "{refused}");
}

// spec: MEDULLA-DURABLE-KERNEL-R006.3
#[test]
fn a_torn_or_stale_marker_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("torn.redb");
    create_and_close(&path);
    let text = std::fs::read_to_string(marker_for(&path)).unwrap();
    std::fs::write(marker_for(&path), &text[..text.len() / 2]).unwrap();
    assert!(
        !reopen_store(&path)
            .unwrap()
            .open_report()
            .recovery_scan_skipped
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R006.3
#[test]
fn a_commit_made_outside_the_store_invalidates_the_marker() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outside.redb");
    create_and_close(&path);
    let database = redb::Database::open(&path).unwrap();
    let write = database.begin_write().unwrap();
    write.commit().unwrap();
    drop(database);
    assert!(
        !reopen_store(&path)
            .unwrap()
            .open_report()
            .recovery_scan_skipped
    );
}

const CRASH_ENV: &str = "MEDULLA_CLEAN_MARKER_CRASH_CHILD";

/// Child half of the kill test: runs only when the parent sets the env var,
/// then dies by abort() with no destructor, exactly like kill -9.
#[test]
fn clean_marker_crash_child() {
    let Ok(spec) = std::env::var(CRASH_ENV) else {
        return;
    };
    let (mode, path) = spec.split_once(':').unwrap();
    let store = reopen_store(Path::new(path)).unwrap();
    if mode == "write" {
        store.begin_write().unwrap().commit().unwrap();
    }
    if mode == "close" {
        store.begin_write().unwrap().commit().unwrap();
        medulla_storage::physical::clean_marker::hook_closing_scan(Path::new(path), || {
            std::process::abort()
        });
        drop(store);
        unreachable!("the closing scan ends the process");
    }
    std::process::abort();
}

const CREATION_ENV: &str = "MEDULLA_CREATION_CRASH_CHILD";

/// Child half of the test below: it ends at the named step of the creation.
#[test]
fn creation_crash_child() {
    let Ok(spec) = std::env::var(CREATION_ENV) else {
        return;
    };
    let (last, path) = spec.split_once(':').unwrap();
    let last = last.to_string();
    medulla_storage::physical::creation::hook_steps(Path::new(path), move |step| {
        if format!("{step:?}") == last {
            std::process::abort();
        }
    });
    create_and_close(Path::new(path));
    unreachable!("the creation ends the process");
}

// spec: MEDULLA-DURABLE-KERNEL-R006.13
#[test]
fn a_process_killed_at_any_step_of_a_creation_leaves_no_half_store() {
    use medulla_storage::physical::creation::{unfinished_path, Step};

    for step in [Step::Database, Step::Tables, Step::Committed, Step::Named] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("created.redb");
        crash_child(
            "creation_crash_child",
            CREATION_ENV,
            format!("{step:?}"),
            &path,
        );
        assert_eq!(path.exists(), step == Step::Named, "{step:?}");
        if !path.exists() {
            assert!(unfinished_path(&path).exists(), "{step:?}");
            create_and_close(&path);
        }
        assert!(!unfinished_path(&path).exists(), "{step:?}");
        reopen_store(&path).unwrap_or_else(|error| panic!("{step:?}: {error}"));
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R006.13
#[test]
fn a_database_without_a_root_is_refused_and_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rootless.redb");
    drop(redb::Database::create(&path).unwrap());
    let Err(refusal) = reopen_store(&path) else {
        panic!("a database without a root is no store");
    };
    assert!(refusal.contains("without the root of a store"), "{refusal}");
    let left = redb::Database::open(&path).unwrap();
    let read = redb::ReadableDatabase::begin_read(&left).unwrap();
    assert_eq!(read.list_tables().unwrap().count(), 0);
}

fn run_crash_child(mode: &str, path: &Path) {
    crash_child(
        "clean_marker_crash_child",
        CRASH_ENV,
        mode.to_string(),
        path,
    );
}

fn crash_child(test: &str, variable: &str, mode: String, path: &Path) {
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("physical_tests::{test}")])
        .env(variable, format!("{mode}:{}", path.display()))
        .status()
        .unwrap();
    assert!(!status.success(), "the child must die uncleanly");
}

// spec: MEDULLA-DURABLE-KERNEL-R006.3
#[test]
fn a_process_killed_after_a_write_leaves_no_valid_marker() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("killed.redb");
    create_and_close(&path);
    run_crash_child("write", &path);
    assert!(
        !marker_for(&path).exists(),
        "no marker survives a write then a kill"
    );
    assert!(
        !reopen_store(&path)
            .unwrap()
            .open_report()
            .recovery_scan_skipped
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R006.9
#[test]
fn a_process_killed_in_the_closing_scan_leaves_a_closed_file_without_a_marker() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("killed-scan.redb");
    create_and_close(&path);
    run_crash_child("close", &path);
    assert_eq!(medulla_storage::store_closed_cleanly(&path), Ok(true));
    assert!(!marker_for(&path).exists());
    let store = reopen_store(&path).expect("the next open needs no repair");
    assert!(!store.open_report().recovery_scan_skipped);
}

// spec: MEDULLA-DURABLE-KERNEL-R006.3
#[test]
fn a_process_killed_without_writing_keeps_the_still_true_marker() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("killed-ro.redb");
    create_and_close(&path);
    run_crash_child("read", &path);
    assert!(
        reopen_store(&path)
            .unwrap()
            .open_report()
            .recovery_scan_skipped
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R038.2
#[test]
fn write_admission_refuses_ephemeral_before_open_and_returns_the_sync_plan() {
    use medulla_storage::kernel::StorageKernel;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("durability-admission.redb");
    let identity = kv_identity("tenant-a", "incarnation:durability-admission");
    let physical = PhysicalStoreIdentity::new("physical:durability-admission").unwrap();
    let kernel = StorageKernel::create_owner_bound::<KvOwner>(
        &path,
        physical,
        None,
        &[(identity.clone(), 0)],
    )
    .unwrap();
    let principal =
        "principal:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let verifier = TestScopeVerifier {
        tenant: "tenant-a",
        principal,
        layout: OwnerLayout::Kv,
    };
    let grant = kernel
        .authenticate_scope::<KvOwner>(&verifier, identity, principal.to_string(), b"verified")
        .unwrap();
    let owner = kernel.resolve_bound_scope(grant).unwrap().unwrap();
    let (_kernel, authority) = kernel.into_read_and_mutation_authority().unwrap();

    let refusal =
        match authority.write_capability_with_durability(&owner, DurabilityClass::Ephemeral) {
            Err(error) => error,
            Ok(_capability) => panic!("ephemeral writes must be refused before durable admission"),
        };
    assert!(refusal.contains("ephemeral-class namespace"));

    let (capability, plan) = authority
        .write_capability_with_durability(&owner, DurabilityClass::Sync)
        .unwrap();
    assert_eq!(
        plan,
        DurabilityWritePlan {
            wait_for_own_durable_commit: true,
            max_batch_delay_ms: None,
        }
    );
    drop(capability);

    // Existing callers retain the same synchronous default through the legacy
    // entry point.
    drop(authority.write_capability(&owner).unwrap());
}

// spec: MEDULLA-DURABLE-KERNEL-R006.1
#[test]
fn reopening_a_bound_store_writes_nothing() {
    use medulla_storage::kernel::StorageKernel;
    use medulla_storage::owner::domain::LedgerOnlyOwner;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bound.redb");
    let identity = native_identity("tenant", "inc");
    let physical = PhysicalStoreIdentity::new(TEST_PHYSICAL).unwrap();
    let kernel = StorageKernel::create_owner_bound::<LedgerOnlyOwner>(
        &path,
        physical.clone(),
        None,
        &[(identity.clone(), 0)],
    )
    .unwrap();
    assert!(
        kernel.scope_binding_exists(&identity).unwrap(),
        "bound in the create commit"
    );
    drop(kernel);
    let kernel = StorageKernel::open_owner::<LedgerOnlyOwner>(&path, physical, None).unwrap();
    let header = |p: &Path| std::fs::read(p).unwrap();
    let before = header(&path);
    let verifier = TestScopeVerifier {
        tenant: "tenant",
        principal: "p",
        layout: OwnerLayout::LedgerOnly,
    };
    let grant = kernel
        .authenticate_scope::<LedgerOnlyOwner>(&verifier, identity, "p".to_string(), b"verified")
        .unwrap();
    kernel.bind_serving_scope(grant, 0).unwrap();
    assert_eq!(
        before,
        header(&path),
        "re-binding a bound scope must not touch the file"
    );
}

/// MEDULLA-DURABLE-KERNEL-R006.3: closing a store that is still shared
/// releases its redb handle, so the file reopens with no repair, and every
/// later transaction on the closed handle is refused.
#[test]
fn close_releases_a_shared_store_file_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("closed.redb");
    let store = std::sync::Arc::new(open_store(
        &path,
        &kv_identity("tenant-a", "incarnation:close"),
    ));
    let shared = std::sync::Arc::clone(&store);
    store.close();
    store.close();
    assert_eq!(
        shared.begin_read().err().as_deref(),
        Some(medulla_storage::physical::root::STORE_CLOSED)
    );
    assert!(shared.database().is_err());
    redb::ReadOnlyDatabase::open(&path).expect("a closed store reopens with no repair");
    assert!(reopen_store(&path).is_ok());
    drop(shared);
}

/// A kernel that a process-wide slot keeps alive is named as not closed, and a stop can close it.
// spec: MEDULLA-DURABLE-KERNEL-R006.9
#[test]
fn a_stop_finds_and_closes_every_store_that_is_still_open() {
    let dir = tempfile::tempdir().unwrap();
    let kernel = |name: &str| {
        medulla_storage::StorageKernel::create_owner::<medulla_storage::ClusterHierarchyOwner>(
            &dir.path().join(name),
            PhysicalStoreIdentity::new("physical:test:open-stores").unwrap(),
            None,
        )
        .unwrap()
    };
    let (kept, dropped) = (kernel("kept.redb"), kernel("dropped.redb"));
    drop(dropped);
    let named = |stores: Vec<(std::path::PathBuf, String)>| {
        stores
            .into_iter()
            .map(|(path, _)| path.file_name().unwrap().to_string_lossy().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        named(medulla_storage::unclosed_stores(dir.path())),
        ["kept.redb"]
    );

    let open = medulla_storage::open_stores(dir.path());
    assert_eq!(open.len(), 1);
    open.into_iter().for_each(medulla_storage::OpenStore::close);

    assert!(medulla_storage::unclosed_stores(dir.path()).is_empty());
    assert!(medulla_storage::open_stores(dir.path()).is_empty());
    assert!(marker_for(&dir.path().join("kept.redb")).exists());
    drop(kept);
}
