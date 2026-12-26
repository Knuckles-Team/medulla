//! The fault latch of one open store file (MEDULLA-DURABLE-KERNEL-R884.1).
//!
//! After an I/O error redb refuses every later write to the file until it is opened again. The
//! latch gives that state one code, one log line and one entry in the readiness report. It never
//! clears: only a new start of the engine opens the file with a recovery scan.
//!
//! [`LatchedFile`] sets it at the I/O error itself. A write that needs a larger file fails before
//! its commit, in whichever step asked for the room, and a step hands its error on as text.

use medulla_method_contract::storage_faults::{
    closed_store_refusal, ended_commit_refusal, note_storage_fault, store_file_name,
    STORAGE_FAULT_LATCHED,
};
use redb::backends::FileBackend;
use redb::{CommitError, StorageBackend, StorageError, TransactionError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A database with the latch that its file sets.
pub type OpenedFile = (redb::Database, Arc<StorageFaultLatch>);

/// The file of one store. Every I/O error of it sets the latch and carries the refusal as its
/// text, so a write that ends with it is answered with the code of the latch.
#[derive(Debug)]
pub struct LatchedFile<F> {
    pub file: F,
    pub latch: Arc<StorageFaultLatch>,
}

impl LatchedFile<FileBackend> {
    pub fn open(path: &Path, create: bool, latch: Arc<StorageFaultLatch>) -> Result<Self, String> {
        let io_error = |error: io::Error| StorageError::Io(error).to_string();
        let file = std::fs::File::options()
            .read(true)
            .write(true)
            .create(create)
            .truncate(false)
            .open(path)
            .map_err(io_error)?;
        // redb makes a database of an empty file. An open must not.
        if !create && file.metadata().map_err(io_error)?.len() == 0 {
            return Err(io_error(io::ErrorKind::InvalidData.into()));
        }
        let file = FileBackend::new(file).map_err(|error| error.to_string())?;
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
pub struct StorageFaultLatch {
    path: PathBuf,
    latched: AtomicBool,
}

impl StorageFaultLatch {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            latched: AtomicBool::new(false),
        }
    }

    /// Refuse a write to a store that is latched.
    pub fn check(&self) -> Result<(), String> {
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
    pub fn of_begin(&self, error: &TransactionError) -> String {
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
    pub fn of_commit(&self, error: &CommitError) -> String {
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
