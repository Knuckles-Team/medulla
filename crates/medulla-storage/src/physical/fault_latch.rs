//! The fault latch of one open store file (MEDULLA-DURABLE-KERNEL-R884.1).
//!
//! After an I/O error redb refuses every later write to the file until it is opened again. The
//! latch gives that state one code, one log line and one entry in the readiness report. It never
//! clears: only a new start of the engine opens the file with a recovery scan.

use medulla_storage_recovery::physical::storage_faults::{
    note_storage_fault, store_file_name, STORAGE_FAULT_LATCHED,
};
use redb::{CommitError, StorageError, TransactionError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the store file at `path` refuses every write, since an I/O error.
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

    /// The refusal of a write transaction that did not begin: nothing of it was written.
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
                format!(
                    "{STORAGE_FAULT_LATCHED}: an I/O error ended the commit to the store '{}': it is \
                     not known whether this write is kept until the engine starts again; read \
                     before you send it again. Every later write is refused",
                    store_file_name(&self.path)
                )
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
    format!(
        "{STORAGE_FAULT_LATCHED}: the store '{}' refuses every write since an I/O error; repair \
         the storage, then start the engine again",
        store_file_name(path)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::{create_physical, open_physical};
    use crate::owner::identity::PhysicalStoreIdentity;
    use crate::owner::layout::OwnerLayout;
    use crate::physical::clean_marker::marker_path;
    use crate::physical::root::PhysicalStore;
    use medulla_storage_recovery::physical::storage_faults::storage_faults;
    use redb::backends::FileBackend;
    use redb::StorageBackend;
    use std::io;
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
