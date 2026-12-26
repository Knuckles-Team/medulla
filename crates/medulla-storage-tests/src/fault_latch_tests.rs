//! A store whose disk is full or whose file fails: the first error is kept and named.

use medulla_method_contract::storage_faults::{
    storage_fault_in, storage_faults, LATER_FAULT, STORAGE_FAULT_LATCHED,
};
use medulla_storage::kernel::{create_physical, open_physical};
use medulla_storage::owner::identity::PhysicalStoreIdentity;
use medulla_storage::owner::layout::OwnerLayout;
use medulla_storage::physical::clean_marker::marker_path;
use medulla_storage::physical::fault_latch::{LatchedFile, StorageFaultLatch};
use medulla_storage::test_access::{physical_path, physical_store};

use redb::backends::FileBackend;
use redb::{CommitError, StorageBackend, StorageError, TransactionError};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A file whose disk is full once `full` is set. It can still be read.
#[derive(Debug)]
struct FillingDisk {
    file: FileBackend,
    full: Arc<AtomicBool>,
}

impl FillingDisk {
    fn room(&self) -> io::Result<()> {
        if self.full.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        Ok(())
    }
}

impl StorageBackend for FillingDisk {
    fn len(&self) -> io::Result<u64> {
        self.file.len()
    }
    fn read(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        self.file.read(offset, out)
    }
    fn set_len(&self, len: u64) -> io::Result<()> {
        self.room()?;
        self.file.set_len(len)
    }
    fn sync_data(&self) -> io::Result<()> {
        self.room()?;
        self.file.sync_data()
    }
    fn write(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        self.room()?;
        self.file.write(offset, data)
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R884.1
#[test]
fn a_commit_io_error_latches_and_refuses_later_writes() {
    const NAME: &str = "filling-disk.redb";
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(NAME);
    let identity = PhysicalStoreIdentity::new("physical:test:filling-disk").unwrap();
    let created = create_physical(&path, identity, None, OwnerLayout::LedgerOnly).unwrap();
    let (handle, manifest) = (created.handle.clone(), created.manifest().clone());
    let physical_path = physical_path(&created).to_path_buf();
    drop(created);

    let full = Arc::new(AtomicBool::new(false));
    let file = std::fs::File::options()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    let backend = FillingDisk {
        file: FileBackend::new(file).unwrap(),
        full: full.clone(),
    };
    let database = redb::Builder::new().create_with_backend(backend).unwrap();
    let store = physical_store(database, handle, physical_path, manifest, None);
    let reported = || {
        storage_faults()
            .iter()
            .filter(|(name, _)| name == NAME)
            .count()
    };

    store.begin_write().unwrap().commit().unwrap();
    assert_eq!(reported(), 0);

    full.store(true, Ordering::SeqCst);
    let first = store.begin_write().unwrap().commit().unwrap_err();
    assert!(first.starts_with("STORAGE_FAULT_LATCHED: "), "{first}");
    assert!(first.contains(NAME), "{first}");
    let parent = folder.path().to_string_lossy();
    assert!(
        !first.contains(parent.as_ref()),
        "only the file name: {first}"
    );
    assert_eq!(reported(), 1);

    assert!(first.contains("not known"), "the outcome is open: {first}");

    // Room on the disk does not help before the file is opened again.
    full.store(false, Ordering::SeqCst);
    for _ in 0..2 {
        let later = store.begin_write().err().expect("a later write is refused");
        assert!(later.starts_with("STORAGE_FAULT_LATCHED: "), "{later}");
        assert!(
            later.contains(NAME) && !later.contains("not known"),
            "{later}"
        );
    }
    assert_eq!(reported(), 1, "a store is reported once");
}

/// A write that needs a larger file meets the full disk in a step before its commit.
// spec: MEDULLA-DURABLE-KERNEL-R884.1
#[test]
fn an_io_error_before_the_commit_latches_and_names_the_code() {
    const NAME: &str = "no-room-to-grow.redb";
    const ROWS: redb::TableDefinition<u64, &[u8]> = redb::TableDefinition::new("rows");
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(NAME);
    let identity = PhysicalStoreIdentity::new("physical:test:no-room").unwrap();
    let created = create_physical(&path, identity, None, OwnerLayout::LedgerOnly).unwrap();
    let (handle, manifest) = (created.handle.clone(), created.manifest().clone());
    let physical_path = physical_path(&created).to_path_buf();
    drop(created);

    let full = Arc::new(AtomicBool::new(false));
    let latch = Arc::new(StorageFaultLatch::new(path.clone()));
    let opened = LatchedFile::open(&path, false, latch.clone()).unwrap();
    let file = LatchedFile {
        file: FillingDisk {
            file: opened.file,
            full: full.clone(),
        },
        latch: latch.clone(),
    };
    let database = redb::Builder::new().create_with_backend(file).unwrap();
    let store = physical_store(
        database,
        handle,
        physical_path,
        manifest,
        Some(latch.clone()),
    );

    let write = store.begin_write().unwrap();
    full.store(true, Ordering::SeqCst);
    let big = vec![7_u8; 64 * 1024 * 1024];
    let met = {
        let mut rows = write.open_table(ROWS).unwrap();
        let met = rows.insert(1, big.as_slice()).map(|_| ()).unwrap_err();
        met.to_string()
    };
    assert!(
        met.contains("STORAGE_FAULT_LATCHED: ") && met.contains(NAME),
        "{met}"
    );
    assert!(
        latch.check().is_err(),
        "latched before the transaction ends"
    );
    assert!(storage_faults().iter().any(|(name, _)| name == NAME));
    let ended = write.abort().unwrap_err();
    assert!(ended.starts_with("STORAGE_FAULT_LATCHED: "), "{ended}");
    assert_eq!(store.begin_write().err(), Some(ended));

    // A read after it names the code as well, where it begins or where it reads.
    assert_eq!(redb::StorageError::PreviousIo.to_string(), LATER_FAULT);
    let read = store.begin_read().and_then(|read| {
        let rows = read.open_table(ROWS).map_err(|error| error.to_string())?;
        rows.get(1).map(drop).map_err(|error| error.to_string())
    });
    if let Err(told) = read {
        let told = storage_fault_in(&told).unwrap_or(told);
        assert!(told.starts_with("STORAGE_FAULT_LATCHED: "), "{told}");
    }
}

/// An empty file is no store, and an open does not make one of it.
#[test]
fn an_open_refuses_an_empty_file() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("empty.redb");
    let latch = || Arc::new(StorageFaultLatch::new(path.clone()));
    assert!(LatchedFile::open(&path, false, latch()).is_err());
    assert!(!path.exists());
    std::fs::write(&path, b"").unwrap();
    assert!(LatchedFile::open(&path, false, latch()).is_err());
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
}

// spec: MEDULLA-DURABLE-KERNEL-R884.1
#[test]
fn a_marker_that_stays_refuses_one_write_and_does_not_latch() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("marker-stays.redb");
    let identity = || PhysicalStoreIdentity::new("physical:test:marker-stays").unwrap();
    drop(create_physical(&path, identity(), None, OwnerLayout::LedgerOnly).unwrap());

    // A folder in the place of the marker can not be removed as a file.
    let marker = marker_path(&path);
    if marker.exists() {
        std::fs::remove_file(&marker).unwrap();
    }
    std::fs::create_dir(&marker).unwrap();
    let store = open_physical(&path, identity(), None, OwnerLayout::LedgerOnly).unwrap();
    let refusal = store.begin_write().unwrap().commit().unwrap_err();
    assert!(!refusal.contains(STORAGE_FAULT_LATCHED), "{refusal}");

    std::fs::remove_dir(&marker).unwrap();
    store.begin_write().unwrap().commit().unwrap();
    assert!(!storage_faults()
        .iter()
        .any(|(name, _)| name == "marker-stays.redb"));
}

// spec: MEDULLA-DURABLE-KERNEL-R884.1
#[test]
fn another_storage_error_does_not_latch() {
    let latch = StorageFaultLatch::new(PathBuf::from("/data/not-latched.redb"));
    let corrupted = || StorageError::Corrupted("a page".to_string());
    assert!(!latch
        .of_commit(&CommitError::Storage(corrupted()))
        .contains(STORAGE_FAULT_LATCHED));
    assert!(!latch
        .of_begin(&TransactionError::Storage(corrupted()))
        .contains(STORAGE_FAULT_LATCHED));
    assert_eq!(latch.check(), Ok(()));
    let refusal = latch.of_begin(&TransactionError::Storage(StorageError::PreviousIo));
    assert_eq!(latch.check(), Err(refusal));
}
