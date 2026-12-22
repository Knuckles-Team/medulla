//! The registered offline upgrade of one closed owner file, for the callers that hold a private
//! copy of it: `store-upgrade` and restore (`MEDULLA-DURABLE-KERNEL-R862.1`).
//!
//! A bundle of an earlier version holds files in the layout of that version. Restore brings its
//! own copy of each one to the current layout before it adopts the copy. It runs the same
//! registered upgrades as `store-upgrade apply`, with the same inspection and the same single
//! commit. The files of the bundle are only read.

use std::path::Path;
use std::sync::Arc;

use crate::restore_run::RESTORE_UPGRADE_DIR;
use medulla_direct_state::durable_directory::create_private_directory;
use medulla_storage::{
    classify_owner_store_format, rebind_verified_copy, OfflineUpgradeInspectionOptions,
    OwnerLayout, OwnerStoreFormat, PhysicalStoreIdentity,
};
use medulla_storage_recovery::physical::integrity::{PrivatePayloadIntegrity, StoredRowCipher};

/// Room an inspection's scratch copy may use beyond the store's own size.
const SCRATCH_HEADROOM_BYTES: u64 = 64 * 1024 * 1024;

/// The disk budget of one inspection's scratch copy: the store's size plus a quarter and a fixed
/// headroom.
pub fn scratch_budget(store: &Path) -> Result<u64, String> {
    let size = std::fs::metadata(store)
        .map_err(|error| format!("stat store for its staging budget: {error}"))?
        .len();
    Ok(size
        .saturating_add(size / 4)
        .saturating_add(SCRATCH_HEADROOM_BYTES)
        .min(medulla_direct_state::direct_state::HARD_MAX_DIRECT_STATE_BYTES))
}

/// The configured at-rest cipher as a storage-kernel row cipher, or `None` when the deployment
/// has no at-rest key (MEDULLA-PLACEMENT-R781.4). It is the key the engine opens its stores with.
/// Malformed key metadata is an error. Without a key, a sealed row is refused by name.
pub fn row_cipher() -> Result<Option<Arc<dyn StoredRowCipher>>, String> {
    #[cfg(feature = "security")]
    {
        Ok(medulla_kernel::crypto::ValueCipher::from_env_checked()?
            .map(|cipher| Arc::new(EngineRowCipher(cipher)) as Arc<dyn StoredRowCipher>))
    }
    #[cfg(not(feature = "security"))]
    {
        Ok(None)
    }
}

#[cfg(feature = "security")]
struct EngineRowCipher(medulla_kernel::crypto::ValueCipher);

#[cfg(feature = "security")]
impl StoredRowCipher for EngineRowCipher {
    fn unseal(&self, stored: &[u8]) -> Result<Vec<u8>, String> {
        medulla_store::redb_store::DurableCrypto::new(Some(&self.0)).unseal(stored)
    }

    fn seal(&self, plaintext: &[u8]) -> Vec<u8> {
        medulla_store::redb_store::DurableCrypto::new(Some(&self.0))
            .seal(plaintext)
            .into_owned()
    }
}

/// Bring `copy`, a private copy whose bytes the caller has checked against its bundle, to the
/// layout of this build. Only a file of a declared earlier layout of `layout` is changed. Every
/// other file is left as it is, and its adoption decides about it. `restore_dir` is the directory
/// that is being restored; the scratch copy of the inspection lies in it until this returns.
pub fn upgrade_verified_copy(
    copy: &Path,
    identity: &str,
    layout: OwnerLayout,
    private_integrity: Option<Arc<dyn PrivatePayloadIntegrity>>,
    restore_dir: &Path,
) -> Result<(), String> {
    let Ok(OwnerStoreFormat::UpgradeAvailable(upgrade)) = classify_owner_store_format(copy) else {
        return Ok(());
    };
    if upgrade.predecessor.layout != layout {
        return Ok(());
    }
    rebind_verified_copy(copy)?;
    let parent = std::fs::canonicalize(restore_dir)
        .map_err(|error| error.to_string())?
        .join(RESTORE_UPGRADE_DIR);
    create_private_directory(&parent)
        .map_err(|error| format!("create the private directory of the upgrade: {error}"))?;
    let upgraded =
        OfflineUpgradeInspectionOptions::new(parent.join("scratch"), scratch_budget(copy)?)
            .and_then(|options| {
                let options = match row_cipher()? {
                    Some(cipher) => options.with_row_cipher(cipher),
                    None => options,
                };
                let identity = PhysicalStoreIdentity::new(identity)?;
                upgrade.inspect(copy, identity, private_integrity, options)
            })
            .and_then(|inspected| inspected.apply());
    let removed = std::fs::remove_dir_all(&parent).map_err(|error| error.to_string());
    upgraded.map_err(|error| {
        format!(
            "{} (layout: {}) can not be brought to the layout of this version: {error}",
            copy.file_name().unwrap_or_default().display(),
            upgrade.predecessor.label
        )
    })?;
    removed
}
