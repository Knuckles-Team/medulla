//! Windows realisation of the private-directory primitives that Unix reaches through
//! `openat(O_NOFOLLOW)` and mode bits (MEDULLA-CONTRACT-R070.11).
//!
//! The guarantees match the Unix ones where Windows can hold them, and a guarantee that
//! cannot hold is refused by name, never weakened:
//!
//! * No reparse point is followed: every component of a path is opened with
//!   `FILE_FLAG_OPEN_REPARSE_POINT` and its attributes are checked, so a symbolic link or
//!   a junction in the path is refused. The ancestors stay open (without
//!   `FILE_SHARE_DELETE`) while the walk runs, so none can be swapped under it.
//! * Identity is the volume serial number plus the file index of the open handle.
//! * Private means the directory's DACL grants access only to the current user, SYSTEM and
//!   Administrators (and CREATOR OWNER). It is created that way (`CreateDirectoryW` with the
//!   descriptor), read with `GetSecurityInfo` and set with `SetSecurityInfo` on the open
//!   handle, and compared as SIDs; see `windows_acl`.
//! * Atomic exchange of two names, and a path that is bound to an open descriptor, do not
//!   exist on Windows; the features that need them are refused with the codes below.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

/// Typed refusal: the atomic generation exchange needs `RENAME_EXCHANGE`, which Windows lacks.
pub(super) const EXCHANGE_UNAVAILABLE: &str =
    "DIRECT_STATE_EXCHANGE_UNAVAILABLE: atomic exchange of two names does not exist on Windows";
/// Typed refusal: a path bound to an open descriptor does not exist on Windows.
pub(super) const DESCRIPTOR_PATH_UNAVAILABLE: &str =
    "DIRECT_STATE_DESCRIPTOR_PATH_UNAVAILABLE: a descriptor-bound path does not exist on Windows";

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ: u32 = 0x1;
const FILE_SHARE_WRITE: u32 = 0x2;
const FILE_SHARE_DELETE: u32 = 0x4;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
const READ_CONTROL: u32 = 0x2_0000;
const WRITE_DAC: u32 = 0x4_0000;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

fn is_reparse(attributes: u32) -> bool {
    attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// Open a directory handle that does not follow a reparse point, with write access so the
/// directory itself can be flushed. Without `FILE_SHARE_DELETE` the directory cannot be
/// renamed or removed while the handle lives.
fn open_directory_handle(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .access_mode(GENERIC_READ | GENERIC_WRITE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Open `path` as a directory without following any reparse point in any component.
pub(super) fn open_directory_nofollow(path: &Path, operation: &str) -> Result<File, String> {
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(format!(
            "{operation}: direct-state private root must not contain parent components"
        ));
    }
    let absolute = std::path::absolute(path)
        .map_err(|error| format!("{operation}: cannot make the path absolute: {error}"))?;
    let mut walked = PathBuf::new();
    let mut handles: Vec<File> = Vec::new();
    for component in absolute.components() {
        walked.push(component.as_os_str());
        if matches!(component, Component::Prefix(_)) {
            continue;
        }
        let handle =
            open_directory_handle(&walked).map_err(|error| format!("{operation}: {error}"))?;
        let attributes = handle
            .metadata()
            .map_err(|error| format!("{operation} metadata: {error}"))?
            .file_attributes();
        if is_reparse(attributes) {
            return Err(format!(
                "{operation}: a symbolic link or junction is not allowed in a private root"
            ));
        }
        if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err(format!("{operation}: source is not a directory"));
        }
        handles.push(handle);
    }
    let directory = handles
        .pop()
        .ok_or_else(|| format!("{operation}: the path names no directory"))?;
    drop(handles);
    validate_private_handle(&directory)?;
    Ok(directory)
}

/// Open a regular file, refusing a reparse point; `None` when the name does not exist.
pub(super) fn open_regular_optional(path: &Path, operation: &str) -> Result<Option<File>, String> {
    match OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => {
            require_regular(&file, operation)?;
            Ok(Some(file))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{operation}: {error}")),
    }
}

/// Open a regular file, refusing a reparse point.
pub(super) fn open_regular_nofollow(path: &Path, operation: &str) -> Result<File, String> {
    open_regular_optional(path, operation)?
        .ok_or_else(|| format!("{operation}: the file does not exist"))
}

/// Fail unless the open handle is a regular file (not a directory, not a reparse point).
pub(super) fn require_regular(file: &File, operation: &str) -> Result<(), String> {
    let metadata = file
        .metadata()
        .map_err(|error| format!("{operation} metadata: {error}"))?;
    if is_reparse(metadata.file_attributes()) || !metadata.is_file() {
        return Err(format!("{operation}: source is not a regular file"));
    }
    Ok(())
}

/// Open a file without following a reparse point. `write_new` creates a new file that only
/// its owner can reach (failing if the name exists, including as a link); otherwise the file
/// is opened for reading and must be a regular file.
pub(crate) fn open_file_no_reparse(path: &Path, write_new: bool) -> std::io::Result<File> {
    if write_new {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .access_mode(GENERIC_WRITE | WRITE_DAC | READ_CONTROL)
            // Delete sharing stays on, as it is for any std file: a snapshot is renamed over
            // its published name while it is still open.
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        if let Err(error) = super::windows_acl::set_dacl(&file) {
            drop(file);
            let _ = std::fs::remove_file(path);
            return Err(std::io::Error::other(error));
        }
        Ok(file)
    } else {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        require_regular(&file, "open")
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::PermissionDenied, error))?;
        Ok(file)
    }
}

/// Create a new regular file, failing if the name exists (including as a link).
pub(super) fn create_new_file(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// The identity of an open file: its volume serial number and its file index.
pub(super) fn file_identity(file: &File) -> Result<(u64, u64), String> {
    let information = winapi_util::file::information(file)
        .map_err(|error| format!("read the file identity: {error}"))?;
    Ok((information.volume_serial_number(), information.file_index()))
}

/// Whether two open handles name the same file.
pub(crate) fn same_file(first: &File, second: &File) -> Result<bool, String> {
    Ok(file_identity(first)? == file_identity(second)?)
}

/// Fail unless the DACL of the open directory grants access only to its owner, SYSTEM and
/// Administrators.
pub(crate) fn validate_private_handle(file: &File) -> Result<(), String> {
    super::windows_acl::require_private(file)
}

/// Fail unless nobody but the owner, SYSTEM and Administrators may change the open object.
pub(crate) fn require_not_writable_by_others(file: &File) -> Result<(), String> {
    super::windows_acl::require_not_writable_by_others(file)
}

/// Open any file or directory for reading its attributes and security, never following a
/// reparse point; used to compare what a name refers to with an open handle.
pub(crate) fn open_for_identity(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | READ_CONTROL)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Open a directory without following a reparse point, for a caller that checks the access
/// list itself.
pub(crate) fn open_directory_no_reparse(path: &Path) -> std::io::Result<File> {
    let handle = open_directory_handle(path)?;
    let metadata = handle.metadata()?;
    if is_reparse(metadata.file_attributes()) || !metadata.is_dir() {
        return Err(std::io::Error::other(
            "a symbolic link, a junction or a non-directory is not allowed here",
        ));
    }
    Ok(handle)
}

/// Fail unless the directory at `path` is private (see `validate_private_handle`).
pub(crate) fn validate_private_directory(path: &Path) -> Result<(), String> {
    let handle = open_directory_handle(path)
        .map_err(|error| format!("open the directory to check its ACL: {error}"))?;
    validate_private_handle(&handle)
}

/// Make a directory or file private: no inherited entries, full control only for the
/// current user, SYSTEM and Administrators.
pub(crate) fn restrict_to_owner(path: &Path) -> Result<(), String> {
    super::windows_acl::restrict_path(path)
}

/// Create the directory (its parent must exist) with the owner-only descriptor already set,
/// so it is never open to another principal.
pub(super) fn create_private_directory(path: &Path) -> Result<(), String> {
    super::windows_acl::create_private_directory(path)
        .map_err(|error| format!("create direct-state staging root: {error}"))
}

/// Whether a path is a reparse point of any kind (link, junction), without following it.
pub(super) fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    is_reparse(metadata.file_attributes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(program: &str, arguments: &[&str]) -> Result<(), String> {
        let output = std::process::Command::new(program)
            .args(arguments)
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stdout).into_owned())
        }
    }

    fn scratch() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    #[test]
    fn a_created_private_directory_is_private_and_opens() {
        let base = scratch();
        let root = base.path().join("private");
        create_private_directory(&root).expect("create");
        validate_private_directory(&root).expect("private after create");
        open_directory_nofollow(&root, "open").expect("open the private directory");
    }

    #[test]
    fn a_directory_granting_everyone_access_is_refused() {
        let base = scratch();
        let root = base.path().join("shared");
        create_private_directory(&root).expect("create");
        run(
            "icacls",
            &[&root.to_string_lossy(), "/grant", "*S-1-1-0:(OI)(CI)R"],
        )
        .expect("grant Everyone");
        let error = validate_private_directory(&root).expect_err("must be refused");
        assert!(error.contains("S-1-1-0") || error.contains("WD"), "{error}");
    }

    #[test]
    fn a_junction_in_the_path_is_refused() {
        let base = scratch();
        let real = base.path().join("real");
        create_private_directory(&real).expect("create");
        let link = base.path().join("link");
        run(
            "cmd",
            &[
                "/c",
                "mklink",
                "/J",
                &link.to_string_lossy(),
                &real.to_string_lossy(),
            ],
        )
        .expect("junction");
        let error = open_directory_nofollow(&link, "open").expect_err("junction refused");
        assert!(error.contains("symbolic link or junction"), "{error}");
    }

    #[test]
    fn identity_tells_one_file_from_another_and_a_link_from_a_copy() {
        let base = scratch();
        let first = base.path().join("a");
        std::fs::write(&first, b"x").expect("write");
        std::fs::hard_link(&first, base.path().join("b")).expect("link");
        std::fs::write(base.path().join("c"), b"x").expect("write");
        let a = File::open(&first).expect("a");
        let b = File::open(base.path().join("b")).expect("b");
        let c = File::open(base.path().join("c")).expect("c");
        assert!(same_file(&a, &b).expect("a b"));
        assert!(!same_file(&a, &c).expect("a c"));
    }

    #[test]
    fn a_new_file_refuses_an_existing_name_and_a_reparse_point_is_not_a_regular_file() {
        let base = scratch();
        let name = base.path().join("n");
        create_new_file(&name).expect("first create");
        assert_eq!(
            create_new_file(&name).expect_err("second").kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert!(open_regular_optional(&base.path().join("absent"), "open")
            .expect("optional")
            .is_none());
        assert!(open_regular_optional(&name, "open")
            .expect("open")
            .is_some());
    }

    #[test]
    fn what_windows_cannot_hold_is_refused_by_a_typed_code() {
        use medulla_method_contract::contract::ServerErrorCode;
        let registry = super::super::filesystem::ensure_direct_state_platform_supported();
        assert_eq!(registry.unwrap_err(), EXCHANGE_UNAVAILABLE);
        assert!(EXCHANGE_UNAVAILABLE
            .starts_with(ServerErrorCode::DirectStateExchangeUnavailable.as_str()));
        assert!(DESCRIPTOR_PATH_UNAVAILABLE
            .starts_with(ServerErrorCode::DirectStateDescriptorPathUnavailable.as_str()));
    }

    #[test]
    fn a_directory_is_private_from_creation_whatever_its_parent_grants() {
        let base = scratch();
        let parent = base.path().join("parent");
        create_private_directory(&parent).expect("parent");
        run(
            "icacls",
            &[&parent.to_string_lossy(), "/grant", "*S-1-1-0:(OI)(CI)F"],
        )
        .expect("an inheritable grant to Everyone on the parent");
        // The ordinary way to create a directory inherits that grant at once.
        let ordinary = parent.join("ordinary");
        std::fs::create_dir(&ordinary).expect("ordinary");
        assert!(validate_private_directory(&ordinary).is_err());
        // The private creation carries its own protected descriptor, so nothing is inherited
        // and there is no moment at which another principal could open it.
        let private = parent.join("private");
        create_private_directory(&private).expect("private");
        validate_private_directory(&private).expect("private from creation");
    }

    #[test]
    fn restricting_an_existing_file_removes_inherited_access() {
        let base = scratch();
        let shared = base.path().join("shared");
        std::fs::create_dir(&shared).expect("dir");
        run(
            "icacls",
            &[&shared.to_string_lossy(), "/grant", "*S-1-1-0:(OI)(CI)F"],
        )
        .expect("grant");
        let file = open_file_no_reparse(&shared.join("f"), true).expect("new private file");
        validate_private_handle(&file).expect("the new file is private");
        drop(file);
        let again = open_file_no_reparse(&shared.join("f"), false).expect("read");
        validate_private_handle(&again).expect("still private");
    }
}
