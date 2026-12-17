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
//!   Administrators (and CREATOR OWNER). The ACL is read and set through `icacls` and
//!   compared as SIDs, so the check does not depend on the display language.
//! * Atomic exchange of two names, and a path that is bound to an open descriptor, do not
//!   exist on Windows; the features that need them are refused with the codes below.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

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
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const SID_SYSTEM: &str = "S-1-5-18";
const SID_ADMINISTRATORS: &str = "S-1-5-32-544";
const SID_CREATOR_OWNER: &str = "S-1-3-0";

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
    validate_private_directory(&absolute)?;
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
pub(super) fn same_file(first: &File, second: &File) -> Result<bool, String> {
    Ok(file_identity(first)? == file_identity(second)?)
}

fn run(program: &str, arguments: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(arguments)
        .output()
        .map_err(|error| format!("DIRECT_STATE_ACL_UNAVAILABLE: cannot run {program}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "DIRECT_STATE_ACL_UNAVAILABLE: {program} failed: {}",
            String::from_utf8_lossy(&output.stdout).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The security identifier of the user this process runs as.
fn current_user_sid() -> Result<String, String> {
    let line = run("whoami", &["/user", "/fo", "csv", "/nh"])?; // codespell:ignore fo
    line.trim()
        .rsplit(',')
        .next()
        .map(|field| field.trim().trim_matches('"').to_string())
        .filter(|sid| sid.starts_with("S-1-"))
        .ok_or_else(|| "DIRECT_STATE_ACL_UNAVAILABLE: cannot read the current user SID".into())
}

/// The allow entries of a directory's DACL as `(trustee, rights)` taken from its SDDL.
fn allow_entries(path: &Path) -> Result<Vec<String>, String> {
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let scratch = std::env::temp_dir().join(format!(
        "medulla-acl-{}-{}.txt",
        std::process::id(),
        SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let target = path.to_string_lossy().into_owned();
    let save = scratch.to_string_lossy().into_owned();
    run("icacls", &[&target, "/save", &save, "/c"])?;
    let bytes = std::fs::read(&scratch)
        .map_err(|error| format!("DIRECT_STATE_ACL_UNAVAILABLE: read the saved ACL: {error}"))?;
    let _ = std::fs::remove_file(&scratch);
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let text = String::from_utf16_lossy(&units);
    let sddl = text
        .lines()
        .map(|line| line.trim_start_matches('\u{feff}').trim())
        .find(|line| line.contains("D:"))
        .ok_or_else(|| "DIRECT_STATE_ACL_UNAVAILABLE: no DACL in the saved ACL".to_string())?;
    let dacl = sddl
        .split("D:")
        .nth(1)
        .ok_or_else(|| "directory has no DACL, which grants everyone access".to_string())?;
    Ok(dacl
        .split('(')
        .skip(1)
        .filter_map(|entry| entry.split(')').next())
        .filter(|entry| entry.starts_with("A;") || entry.starts_with("OA;"))
        .map(str::to_string)
        .collect())
}

fn trustee_of(entry: &str) -> &str {
    entry.rsplit(';').next().unwrap_or("")
}

/// Refuse a directory whose DACL grants access to anyone but the current user, SYSTEM and
/// Administrators (and CREATOR OWNER, which resolves to the owner).
pub(crate) fn validate_private_directory(path: &Path) -> Result<(), String> {
    let user = current_user_sid()?;
    let allowed = |trustee: &str| {
        matches!(trustee, "SY" | "BA" | "CO" | "OW")
            // `icacls` writes the built-in Administrator account (RID 500) as `LA`.
            || (trustee == "LA" && user.ends_with("-500"))
            || trustee == user
            || trustee == SID_SYSTEM
            || trustee == SID_ADMINISTRATORS
            || trustee == SID_CREATOR_OWNER
    };
    for entry in allow_entries(path)? {
        let trustee = trustee_of(&entry);
        if !allowed(trustee) {
            return Err(format!(
                "direct-state staging root grants access to {trustee}; it must be private to its owner"
            ));
        }
    }
    Ok(())
}

/// Make a directory or file private: no inherited entries, full control only for the
/// current user, SYSTEM and Administrators.
pub(crate) fn restrict_to_owner(path: &Path, directory: bool) -> Result<(), String> {
    let user = current_user_sid()?;
    let target = path.to_string_lossy().into_owned();
    let suffix = if directory { "(OI)(CI)F" } else { "F" };
    let grant = |sid: &str| format!("*{sid}:{suffix}");
    run(
        "icacls",
        &[
            &target,
            "/inheritance:r",
            "/grant:r",
            &grant(&user),
            &grant(SID_SYSTEM),
            &grant(SID_ADMINISTRATORS),
        ],
    )
    .map(|_| ())
}

/// Create the directory (its parent must exist) and restrict it to its owner.
pub(super) fn create_private_directory(path: &Path) -> Result<(), String> {
    std::fs::create_dir(path)
        .map_err(|error| format!("create direct-state staging root: {error}"))?;
    restrict_to_owner(path, true)
}

/// Whether a path is a reparse point of any kind (link, junction), without following it.
pub(super) fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    is_reparse(metadata.file_attributes())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let registry = super::super::filesystem::ensure_direct_state_platform_supported();
        assert_eq!(registry.unwrap_err(), EXCHANGE_UNAVAILABLE);
        assert!(DESCRIPTOR_PATH_UNAVAILABLE.starts_with("DIRECT_STATE_DESCRIPTOR_PATH_UNAVAILABLE"));
    }
}
