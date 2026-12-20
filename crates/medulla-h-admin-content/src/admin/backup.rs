//! Backup/restore path validation and staging helpers for the admin handler.

use sha2::{Digest, Sha256};

const BACKUP_ROOT_ENV: &str = "MEDULLA_BACKUP_ROOT";

#[cfg(feature = "redb")]
fn backup_root() -> Result<std::path::PathBuf, String> {
    let configured = std::env::var_os(BACKUP_ROOT_ENV)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            format!("ENGINE_UNAVAILABLE: backup RPC is disabled; configure {BACKUP_ROOT_ENV}")
        })?;
    let configured = std::path::PathBuf::from(configured);
    let metadata = std::fs::symlink_metadata(&configured)
        .map_err(|_| "ENGINE_UNAVAILABLE: configured backup root is unavailable".to_string())?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(
            "ENGINE_UNAVAILABLE: configured backup root must be a real directory".to_string(),
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(
                "ENGINE_UNAVAILABLE: configured backup root must have private permissions"
                    .to_string(),
            );
        }
    }
    configured
        .canonicalize()
        .map_err(|_| "ENGINE_UNAVAILABLE: configured backup root is unavailable".to_string())
}

/// Validate a backup bundle name: a bounded logical name, never a path.
#[cfg(feature = "redb")]
pub fn backup_bundle_name(value: &str) -> Result<&str, String> {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return Err("INVALID_ARGUMENT: backup bundle name is required".to_string());
    };
    if value.len() > 128
        || !first.is_ascii_alphanumeric()
        || !chars.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
    {
        return Err(
            "INVALID_ARGUMENT: backup bundle name must be a bounded logical name".to_string(),
        );
    }
    Ok(value)
}

/// Resolve and stage a fresh backup destination under the configured private backup root.
#[cfg(feature = "redb")]
pub fn resolve_backup_destination(
    value: &str,
    request_id: u64,
) -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    let root = backup_root()?;
    let name = backup_bundle_name(value)?;
    let destination = root.join(name);
    if destination.exists() || std::fs::symlink_metadata(&destination).is_ok() {
        return Err("INVALID_ARGUMENT: backup destination already exists".to_string());
    }
    let token = opaque_ref(&format!("backup-stage:{request_id}:{name}"));
    let stage = root.join(format!(
        ".backup-stage-{}",
        token.trim_start_matches("sha256:")
    ));
    if let Ok(metadata) = std::fs::symlink_metadata(&stage) {
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err("INTERNAL: backup staging target is unsafe".to_string());
        }
        std::fs::remove_dir_all(&stage)
            .map_err(|_| "INTERNAL: backup staging cleanup failed".to_string())?;
    }
    medulla_direct_state::durable_directory::create_private_directory(&stage)
        .map_err(|_| "INTERNAL: create private backup stage failed".to_string())?;
    Ok((destination, stage))
}

/// Resolve an existing backup bundle under the configured backup root for a restore.
#[cfg(feature = "redb")]
pub fn resolve_backup_source(value: &str) -> Result<std::path::PathBuf, String> {
    let root = backup_root()?;
    let name = backup_bundle_name(value)?;
    let candidate = root.join(name);
    let metadata = std::fs::symlink_metadata(&candidate)
        .map_err(|_| "INVALID_ARGUMENT: backup source does not exist".to_string())?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err("INVALID_ARGUMENT: backup source must be a real directory".to_string());
    }
    let source = candidate
        .canonicalize()
        .map_err(|_| "INVALID_ARGUMENT: backup source is unavailable".to_string())?;
    if source.parent() != Some(root.as_path()) {
        return Err("INVALID_ARGUMENT: backup source escaped the configured root".to_string());
    }
    Ok(source)
}

/// Remove a backup staging directory after a failed or finished backup.
#[cfg(feature = "redb")]
pub fn cleanup_backup_stage(stage: &std::path::Path) {
    if matches!(
        std::fs::symlink_metadata(stage),
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink()
    ) {
        let _ = std::fs::remove_dir_all(stage);
    }
}

/// Remove a restore retry staging directory.
#[cfg(feature = "redb")]
pub fn cleanup_restore_retry_stage(stage: &std::path::Path) -> Result<(), String> {
    match std::fs::symlink_metadata(stage) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err("INTERNAL: staged restore target is not an engine-owned directory".to_string())
        }
        Ok(metadata) if metadata.is_dir() => std::fs::remove_dir_all(stage).map_err(|error| {
            format!(
                "INTERNAL: Restore retry cleanup failed; error_ref={}",
                opaque_ref(&error.to_string())
            )
        }),
        Ok(_) => {
            Err("INTERNAL: staged restore target is not an engine-owned directory".to_string())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "INTERNAL: Restore retry inspection failed; error_ref={}",
            opaque_ref(&error.to_string())
        )),
    }
}

/// Create a directory readable by its owner only: mode 0700 on Unix, an owner-only access
/// list set at creation on Windows.
#[cfg(feature = "redb")]
pub fn create_private_directory(path: &std::path::Path) -> Result<(), String> {
    medulla_direct_state::durable_directory::create_private_directory(path)
        .map_err(|_| "INTERNAL: create private engine directory failed".to_string())
}

/// Wall-clock Unix seconds for the backup/restore RPC. Lives in the handler
/// (application code), never in the library backup/restore_bundle functions.
pub fn now_secs() -> u64 {
    medulla_kernel::kernel::dispatch_support::authoritative_now_secs()
}

/// An opaque, stable reference derived from `value`, safe to place in paths.
pub fn opaque_ref(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    let mut encoded = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(encoded, "{byte:02x}");
    }
    format!("sha256:{encoded}")
}

#[cfg(all(test, windows, feature = "redb"))]
mod windows_tests {
    use super::*;

    #[test]
    fn a_stage_directory_is_private_whatever_its_parent_grants() {
        let parent =
            std::env::temp_dir().join(format!("medulla-backup-test-{}", std::process::id()));
        medulla_direct_state::durable_directory::create_private_directory(&parent).expect("parent");
        let grant = std::process::Command::new("icacls")
            .args([
                parent.to_string_lossy().as_ref(),
                "/grant",
                "*S-1-1-0:(OI)(CI)F",
            ])
            .output()
            .expect("icacls");
        assert!(grant.status.success());
        let stage = parent.join(".backup-stage-test");
        create_private_directory(&stage).expect("stage");
        let handle = medulla_direct_state::durable_directory::open_directory_no_reparse(&stage)
            .expect("open");
        medulla_direct_state::durable_directory::require_private(&handle, &stage)
            .expect("the stage is private, not inherited from the open parent");
        drop(handle);
        let _ = std::fs::remove_dir_all(&parent);
    }
}
