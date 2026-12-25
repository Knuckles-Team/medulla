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

/// The directory, inside the data directory, of what is derived from the graphs beside their
/// stores: images the engine makes again from a graph when they are gone.
pub const REASONING_IMAGES_DIR: &str = "reasoning-projections";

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

/// Make a directory or file private to its owner: Unix mode 0700 (directory) or 0600
/// (file); Windows an ACL that grants only the current user, SYSTEM and Administrators.
pub fn restrict_to_owner(path: &Path, directory: bool) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if directory { 0o700 } else { 0o600 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
    #[cfg(windows)]
    {
        let _ = directory;
        crate::direct_state::windows_fs::restrict_to_owner(path).map_err(io::Error::other)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (path, directory);
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// Refuse an open file (or directory) that other principals can reach: Unix any group or other
/// permission bit; Windows any allow entry for someone but the current user, SYSTEM and
/// Administrators.
pub fn require_private(file: &File, path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = path;
        if file.metadata()?.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        let _ = path;
        crate::direct_state::windows_fs::validate_private_handle(file)
            .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (file, path);
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// Create one directory that only its owner can reach from the first instant (the parent
/// must exist): mode 0700 on Unix; on Windows a directory created with the owner-only
/// security descriptor already set, so it is never open to another principal.
pub fn create_private_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        builder.create(path)
    }
    #[cfg(windows)]
    {
        crate::direct_state::windows_acl::create_private_directory(path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// Create a directory and every missing ancestor, each one private from creation.
pub fn create_private_directory_all(path: &Path) -> io::Result<()> {
    let mut missing = Vec::new();
    let mut cursor = Some(path);
    while let Some(current) = cursor {
        match std::fs::symlink_metadata(current) {
            Ok(_) => break,
            Err(error) if error.kind() == io::ErrorKind::NotFound => missing.push(current),
            Err(error) => return Err(error),
        }
        cursor = current
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
    }
    for directory in missing.into_iter().rev() {
        match create_private_directory(directory) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && directory.is_dir() => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Windows counterpart of the Unix "not writable by group or other" trust check on an open
/// file or directory: refuse when a principal other than the owner, SYSTEM and
/// Administrators holds a right that changes it.
#[cfg(windows)]
pub fn require_not_writable_by_others(file: &File) -> io::Result<()> {
    crate::direct_state::windows_fs::require_not_writable_by_others(file)
        .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error))
}

/// Open a directory on Windows without following a reparse point (a link or a junction).
#[cfg(windows)]
pub fn open_directory_no_reparse(path: &Path) -> io::Result<File> {
    crate::direct_state::windows_fs::open_directory_no_reparse(path)
}

/// Open a file on Windows without following a reparse point. `write_new` creates a new file
/// that only its owner can reach and fails if the name exists; otherwise the file is opened
/// for reading and must be a regular file.
#[cfg(windows)]
pub fn open_file_no_reparse(path: &Path, write_new: bool) -> io::Result<File> {
    crate::direct_state::windows_fs::open_file_no_reparse(path, write_new)
}

/// Whether an open file or directory is the very object that `path` names now, comparing
/// volume serial number and file index; a reparse point at `path` is never followed.
#[cfg(windows)]
pub fn is_same_object(file: &File, path: &Path) -> io::Result<bool> {
    let named = crate::direct_state::windows_fs::open_for_identity(path)?;
    crate::direct_state::windows_fs::same_file(file, &named).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syncs_a_directory_after_a_rename() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = dir.path().join("a.tmp");
        std::fs::write(&first, b"x").expect("write");
        std::fs::OpenOptions::new()
            .write(true)
            .open(&first)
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

    #[test]
    fn a_directory_tree_is_created_private_at_every_level() {
        let dir = tempfile::tempdir().expect("tempdir");
        let deep = dir.path().join("a").join("b").join("c");
        create_private_directory_all(&deep).expect("create the tree");
        create_private_directory_all(&deep).expect("again is fine");
        for level in [dir.path().join("a"), dir.path().join("a").join("b"), deep] {
            #[cfg(windows)]
            let handle = open_directory_no_reparse(&level).expect("open");
            #[cfg(not(windows))]
            let handle = File::open(&level).expect("open");
            require_private(&handle, &level).expect("private at every level");
        }
    }
}
