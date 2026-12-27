//! The fault latch of one open store file (MEDULLA-DURABLE-KERNEL-R884.1).
//!
//! After an I/O error redb refuses every later write to the file until it is opened again. The
//! latch gives that state one code, one log line and one entry in the readiness report. It never
//! clears: only a new start of the engine opens the file with a recovery scan.
//!
//! [`LatchedFile`] sets it at the I/O error itself. A write that needs a larger file fails before
//! its commit, in whichever step asked for the room, and a step hands its error on as text.

use medulla_types_contract::storage_faults::{
    closed_store_refusal, ended_commit_refusal, note_storage_fault, store_file_name,
    STORAGE_FAULT_LATCHED,
};
use redb::backends::FileBackend;
use redb::{CommitError, StorageBackend, StorageError, TransactionError};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A database with the latch that its file sets, and a second handle of a file that loses its
/// name.
pub(crate) type OpenedFile = (redb::Database, Arc<StorageFaultLatch>, Option<File>);

/// The file of one store. Every I/O error of it sets the latch and carries the refusal as its
/// text, so a write that ends with it is answered with the code of the latch.
#[derive(Debug)]
pub(crate) struct LatchedFile<F> {
    file: F,
    latch: Arc<StorageFaultLatch>,
}

fn io_error(error: io::Error) -> String {
    StorageError::Io(error).to_string()
}

impl LatchedFile<FileBackend> {
    pub(crate) fn open(
        path: &Path,
        create: bool,
        latch: Arc<StorageFaultLatch>,
    ) -> Result<Self, String> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(create)
            .truncate(false)
            .open(path);
        Self::over(file, create, latch)
    }

    /// The file of a store that loses its name once it is open, and a second handle of it. Only
    /// the owner may open a new one (MEDULLA-DURABLE-KERNEL-R959).
    pub(crate) fn open_private(
        path: &Path,
        create: bool,
        latch: Arc<StorageFaultLatch>,
    ) -> Result<(Self, Option<File>), String> {
        let file = if create {
            medulla_direct_state::ephemeral::make_private_file(path)
        } else {
            File::options().read(true).write(true).open(path)
        }
        .map_err(io_error)?;
        let image = file.try_clone().map_err(io_error)?;
        Ok((Self::over(Ok(file), create, latch)?, Some(image)))
    }

    fn over(
        file: io::Result<File>,
        create: bool,
        latch: Arc<StorageFaultLatch>,
    ) -> Result<Self, String> {
        let file = file.map_err(io_error)?;
        // redb makes a database of an empty file. An open must not.
        if !create && file.metadata().map_err(io_error)?.len() == 0 {
            return Err(io_error(io::ErrorKind::InvalidData.into()));
        }
        let file = FileBackend::new(file).map_err(|error| error.to_string())?;
        // What an ended process left in a new file goes, now that no other holds its lock.
        if create {
            file.set_len(0).map_err(io_error)?;
        }
        Ok(Self { file, latch })
    }
}

impl<F> LatchedFile<F> {
    fn latched<T>(&self, result: io::Result<T>) -> io::Result<T> {
        result.map_err(|error| {
            self.latch.record(&error.to_string());
            io::Error::new(error.kind(), refusal(&self.latch.path))
        })
    }
}

impl<F: StorageBackend> StorageBackend for LatchedFile<F> {
    fn len(&self) -> io::Result<u64> {
        self.latched(self.file.len())
    }

    fn read(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        self.latched(self.file.read(offset, out))
    }

    fn set_len(&self, len: u64) -> io::Result<()> {
        self.latched(self.file.set_len(len))
    }

    fn sync_data(&self) -> io::Result<()> {
        self.latched(self.file.sync_data())
    }

    fn write(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        self.latched(self.file.write(offset, data))
    }

    fn close(&self) -> io::Result<()> {
        self.file.close()
    }
}

/// Whether the store file at `path` refuses every write, since an I/O error.
#[derive(Debug)]
pub(crate) struct StorageFaultLatch {
    path: PathBuf,
    latched: AtomicBool,
}

impl StorageFaultLatch {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            latched: AtomicBool::new(false),
        }
    }

    /// Refuse a write to a store that is latched.
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.latched.load(Ordering::Acquire) {
            return Err(refusal(&self.path));
        }
        Ok(())
    }

    /// Latch the store. The first fault of a store is logged and reported.
    fn record(&self, cause: &str) {
        if !self.latched.swap(true, Ordering::AcqRel) {
            note_storage_fault(&self.path);
            tracing::error!(
                code = STORAGE_FAULT_LATCHED,
                store = %self.path.display(),
                cause,
                "storage_fault_latched: the store refuses every write until the engine starts again"
            );
        }
    }

    /// The refusal of a transaction that did not begin: nothing of it was written.
    pub(crate) fn of_begin(&self, error: &TransactionError) -> String {
        match error {
            TransactionError::Storage(cause) if is_io_fault(cause) => {
                self.record(&cause.to_string());
                refusal(&self.path)
            }
            _ => error.to_string(),
        }
    }

    /// The answer to a write whose commit failed. After an I/O error its outcome is open: redb
    /// can fail after it wrote the new header, and then the next start finds the write.
    pub(crate) fn of_commit(&self, error: &CommitError) -> String {
        match error {
            CommitError::Storage(cause) if is_io_fault(cause) => {
                self.record(&cause.to_string());
                ended_commit_refusal(&store_file_name(&self.path))
            }
            _ => error.to_string(),
        }
    }
}

/// Whether redb refuses every later write to the file after `error`.
fn is_io_fault(error: &StorageError) -> bool {
    matches!(error, StorageError::Io(_) | StorageError::PreviousIo)
}

fn refusal(path: &Path) -> String {
    closed_store_refusal(&store_file_name(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::{create_physical, open_physical};
    use crate::owner::identity::PhysicalStoreIdentity;
    use crate::owner::layout::OwnerLayout;
    use crate::physical::clean_marker::marker_path;
    use crate::physical::root::PhysicalStore;
    use medulla_types_contract::storage_faults::{storage_fault_in, storage_faults, LATER_FAULT};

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
        let physical_path = created.physical_path().to_path_buf();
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
        let store = PhysicalStore::from_parts(database, handle, physical_path, None, manifest);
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
        let physical_path = created.physical_path().to_path_buf();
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
        let store = PhysicalStore::from_parts(database, handle, physical_path, None, manifest)
            .with_fault(latch.clone());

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
}
