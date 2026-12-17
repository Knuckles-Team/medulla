//! The one place that makes a directory durable or locks one.
//!
//! A rename, create or remove is only crash-safe once the directory that holds the entry has
//! been flushed. Opening a directory is not portable: on Windows `File::open(directory)` fails
//! with `ERROR_ACCESS_DENIED` because a directory handle needs `FILE_FLAG_BACKUP_SEMANTICS`,
//! and `FlushFileBuffers` needs write access to that handle. Every directory flush in the
//! engine goes through [`sync_directory`] so the platform difference lives here only.

use std::fs::File;
use std::io;
use std::path::Path;

#[cfg(windows)]
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

/// Flush a directory's entries to stable storage (the durability step of a rename).
///
/// Unix: `open` the directory and `fsync` it. Windows: open it with backup semantics and write
/// access, then `FlushFileBuffers` it; the file's own data must already have been synced before
/// the rename, as on Unix. Errors are returned as they are, never swallowed.
pub fn sync_directory(path: &Path) -> io::Result<()> {
    open_directory_handle(path)?.sync_all()
}

#[cfg(not(windows))]
fn open_directory_handle(path: &Path) -> io::Result<File> {
    File::open(path)
}

#[cfg(windows)]
fn open_directory_handle(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

/// Take a non-blocking exclusive lock that serialises opens of the store in `directory`; the
/// lock lasts as long as the returned file is alive.
///
/// Unix locks the directory inode itself (no sidecar file). Windows cannot lock a directory
/// handle (`LockFileEx` returns `ERROR_INVALID_PARAMETER`), so it locks the sidecar file
/// `.startup.lock` inside the directory. A lock held elsewhere is
/// `io::ErrorKind::WouldBlock`.
pub fn lock_directory_exclusive(directory: &Path) -> io::Result<File> {
    let handle = lock_target(directory)?;
    handle.try_lock().map_err(|error| match error {
        std::fs::TryLockError::WouldBlock => io::Error::from(io::ErrorKind::WouldBlock),
        std::fs::TryLockError::Error(error) => error,
    })?;
    Ok(handle)
}

#[cfg(not(windows))]
fn lock_target(directory: &Path) -> io::Result<File> {
    File::open(directory)
}

#[cfg(windows)]
fn lock_target(directory: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join(".startup.lock"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syncs_a_directory_after_a_rename() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = dir.path().join("a.tmp");
        std::fs::write(&first, b"x").expect("write");
        File::open(&first)
            .expect("open")
            .sync_all()
            .expect("sync file");
        std::fs::rename(&first, dir.path().join("a")).expect("rename");
        sync_directory(dir.path()).expect("directory sync");
    }

    #[test]
    fn a_missing_directory_is_an_error_not_a_silent_success() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(sync_directory(&dir.path().join("absent")).is_err());
    }

    #[test]
    fn the_directory_lock_excludes_a_second_holder_until_released() {
        let dir = tempfile::tempdir().expect("tempdir");
        let held = lock_directory_exclusive(dir.path()).expect("first lock");
        let second = lock_directory_exclusive(dir.path()).expect_err("second lock is refused");
        assert_eq!(second.kind(), io::ErrorKind::WouldBlock);
        drop(held);
        lock_directory_exclusive(dir.path()).expect("lock after release");
    }
}
