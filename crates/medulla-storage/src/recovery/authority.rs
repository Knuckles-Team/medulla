use crate::owner::validate_manifest_write;
use crate::physical::binding::decode_binding;
use crate::physical::manifest::OwnerManifest;
use medulla_storage_recovery::codec::encode_bounded;
use medulla_storage_recovery::physical::incarnation::{
    require_persisted_root, StoreIncarnation, STORE_ROOT_KEY,
};
use medulla_storage_recovery::physical::integrity::{authenticate_with, PrivatePayloadIntegrity};
use medulla_storage_recovery::physical::read_only::opened;
use medulla_storage_recovery::tables::{OWNER_MANIFEST, SCOPE_BINDINGS, STORE_ROOT};
use redb::{ReadableDatabase, ReadableTable, WriteTransaction};
use std::ops::Bound;
use std::path::Path;

pub(crate) fn rewrite_store_authority(
    wtx: &WriteTransaction,
    expected_root: &StoreIncarnation,
    expected_manifest: &OwnerManifest,
    adopted: &StoreIncarnation,
    manifest: &OwnerManifest,
) -> Result<(), String> {
    validate_source_authority(wtx, expected_root, expected_manifest)?;
    write_adopted_declarations(wtx, adopted, manifest)?;
    rebind_serving_scopes(wtx, adopted)
}

/// Reanchor a complete private staging image without changing its logical
/// owner declaration. The caller has already authenticated that exact
/// manifest and every source row under `expected_root`.
pub(crate) fn reanchor_staged_store_authority(
    wtx: &WriteTransaction,
    expected_root: &StoreIncarnation,
    expected_manifest: &OwnerManifest,
    adopted: &StoreIncarnation,
) -> Result<(), String> {
    validate_source_authority(wtx, expected_root, expected_manifest)?;
    write_adopted_root(wtx, adopted)?;
    rebind_serving_scopes(wtx, adopted)
}

fn validate_source_authority(
    wtx: &WriteTransaction,
    expected_root: &StoreIncarnation,
    expected_manifest: &OwnerManifest,
) -> Result<(), String> {
    let root = wtx
        .open_table(STORE_ROOT)
        .map_err(|error| error.to_string())?;
    if require_persisted_root(&root)? != *expected_root {
        return Err("recovery root changed before atomic adoption".to_string());
    }
    drop(root);
    let current = validate_manifest_write(
        wtx,
        &expected_manifest.physical_identity,
        expected_manifest.layout,
    )?;
    if current != *expected_manifest {
        return Err("recovery authority changed before atomic adoption".to_string());
    }
    Ok(())
}

fn write_adopted_declarations(
    wtx: &WriteTransaction,
    adopted: &StoreIncarnation,
    manifest: &OwnerManifest,
) -> Result<(), String> {
    write_adopted_root(wtx, adopted)?;
    let bytes = encode_bounded(manifest, "mutation owner manifest")?;
    wtx.open_table(OWNER_MANIFEST)
        .map_err(|error| error.to_string())?
        .insert("manifest", bytes.as_slice())
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn write_adopted_root(wtx: &WriteTransaction, adopted: &StoreIncarnation) -> Result<(), String> {
    let bytes = encode_bounded(adopted, "mutation store root")?;
    wtx.open_table(STORE_ROOT)
        .map_err(|error| error.to_string())?
        .insert(STORE_ROOT_KEY, bytes.as_slice())
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Pin the range's key type. A bare `(Bound<&str>, Bound<&str>)` tuple satisfies both
/// `RangeBounds<str>` and `RangeBounds<&str>`, so redb's `range` cannot infer its key
/// parameter from it; naming the bound here resolves that without changing the range.
fn scope_key_range(lower: Bound<&str>) -> impl std::ops::RangeBounds<&str> + '_ {
    (lower, Bound::Unbounded)
}

fn rebind_serving_scopes(wtx: &WriteTransaction, adopted: &StoreIncarnation) -> Result<(), String> {
    let mut after: Option<String> = None;
    loop {
        let next = {
            let bindings = wtx
                .open_table(SCOPE_BINDINGS)
                .map_err(|error| error.to_string())?;
            // Bound to a local so the `Range` temporary is dropped before `bindings`.
            let row = bindings
                .range(scope_key_range(
                    after.as_deref().map_or(Bound::Unbounded, Bound::Excluded),
                ))
                .map_err(|error| error.to_string())?
                .next()
                .transpose()
                .map_err(|error| error.to_string())?
                .map(|(key, value)| (key.value().to_string(), value.value().to_vec()));
            row
        };
        let Some((key, bytes)) = next else {
            break;
        };
        let mut bindings = wtx
            .open_table(SCOPE_BINDINGS)
            .map_err(|error| error.to_string())?;
        let mut binding = decode_binding(&bytes)?;
        binding.store_identity_digest = adopted.identity_digest();
        let bytes = encode_bounded(&binding, "mutation scope binding")?;
        bindings
            .insert(key.as_str(), bytes.as_slice())
            .map_err(|error| error.to_string())?;
        after = Some(key);
    }
    Ok(())
}

/// Whether the store file at `path` was closed cleanly. A file that was not needs the recovery
/// of a writable open first. It opens the file read-only and writes nothing.
pub fn store_closed_cleanly(path: &Path) -> Result<bool, String> {
    match opened(|| redb::ReadOnlyDatabase::open(path))? {
        Ok(_) => Ok(true),
        Err(redb::DatabaseError::RepairAborted) => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

/// Whether the next open of the store at `path` skips the full recovery scan, because a valid
/// clean-shutdown marker lies beside it. It opens the file read-only and writes nothing.
pub fn store_open_skips_the_scan(path: &Path) -> bool {
    let Ok((incarnation, _)) = StoreIncarnation::derive(path) else {
        return false;
    };
    crate::owner::persisted_layout::read_persisted_manifest(path).is_ok_and(|manifest| {
        crate::physical::clean_marker::is_valid(
            path,
            &incarnation,
            manifest.physical_identity.name().as_str(),
        )
    })
}

/// Whether the file at `path` already carries the root derived from its own
/// path. It opens the file read-only and writes nothing. A copied store that
/// has not been rebound answers `false`; a store at its native path, or one
/// already rebound, answers `true`.
pub fn store_root_is_current(path: &Path) -> Result<bool, String> {
    let (derived, _) = StoreIncarnation::derive(path)?;
    let database = medulla_storage_recovery::physical::read_only::open_database(path)?;
    let rtx = database.begin_read().map_err(|error| error.to_string())?;
    let root = rtx
        .open_table(STORE_ROOT)
        .map_err(|error| error.to_string())?;
    Ok(require_persisted_root(&root)? == derived)
}

/// Rebind a store that has been COPIED to a new path so it can be opened there.
///
/// A store's physical root is derived from its canonical path
/// (`StoreIncarnation::derive`), and the derived value is compared against the
/// one persisted inside the file on every open. That binding is deliberate: it
/// is what stops a byte copy of a store from being served as if it were the
/// original. The consequence is that a copy is UNOPENABLE at its new path until
/// its root is rewritten — which is not a limitation to work around but the
/// invariant working.
///
/// So a caller that legitimately made a copy has to say so, and this is how it
/// says it. Deliberately narrow and deliberately loud:
///
/// * it refuses unless the file currently carries the root of `copied_from`, so
///   it cannot be pointed at a store that is not the copy the caller believes;
/// * it rewrites the root to the one derived from the file's OWN path, so the
///   result is exactly what a natively-created store there would carry, never a
///   caller-supplied value;
/// * it rebinds the serving scopes in the same transaction, so no window exists
///   in which the root and the scopes disagree.
///
/// It is NOT a way to adopt an untrusted image — that is
/// [`crate::adopt_staged_mutation_store`], which additionally validates the
/// image against recorded evidence. Use this only for a copy this process just
/// made from a store it already trusted.
pub fn rebind_copied_store(path: &Path, copied_from: &Path) -> Result<(), String> {
    let (copied_from_root, _) = StoreIncarnation::derive(copied_from)?;
    rebind_copy_of(path, &copied_from_root)
}

/// [`rebind_copied_store`] for a copy of the open store with the root `copied_from_root`.
pub(crate) fn rebind_copy_of(
    path: &Path,
    copied_from_root: &StoreIncarnation,
) -> Result<(), String> {
    let (adopted, _) = StoreIncarnation::derive(path)?;
    if adopted == *copied_from_root {
        // Same canonical path: there is nothing to rebind, and silently
        // succeeding would hide a caller that copied a file onto itself.
        return Err(
            "rebind_copied_store was given one path twice: a copy at the same canonical path \
             is not a copy"
                .to_string(),
        );
    }
    rebind(path, &adopted, |root| {
        if root != copied_from_root {
            return Err(
                "rebind_copied_store target does not carry the root of the store it was \
                 copied from"
                    .to_string(),
            );
        }
        Ok(())
    })
}

/// [`rebind_copied_store`] for a private copy whose original is not on this host any more.
///
/// The caller has proven the bytes of the copy another way: restore compares them with the digest
/// in the manifest of the bundle. A bundle that was moved to another disk carries the root of a
/// file that does not exist here, so there is no original to compare the root with.
pub fn rebind_verified_copy(path: &Path) -> Result<(), String> {
    let (adopted, _) = StoreIncarnation::derive(path)?;
    rebind(path, &adopted, |_| Ok(()))
}

/// Prove a copied store by itself, for a copy whose original can not be read any more
/// (MEDULLA-DURABLE-KERNEL-R862.12).
///
/// The copy must have been closed cleanly. Every page is compared with its checksum, then every
/// row goes through the recovery scan under the root the file carries. The file is only read, so
/// a copy that is refused still refuses the ordinary open and the next check.
pub fn verify_copied_store(
    path: &Path,
    private_integrity: Option<std::sync::Arc<dyn PrivatePayloadIntegrity>>,
) -> Result<(), String> {
    if !store_closed_cleanly(path)? {
        return Err("it was not closed cleanly".to_string());
    }
    super::copy_check::pages_match_their_checksums(path)?;
    let database = medulla_storage_recovery::physical::read_only::open_database(path)?;
    let rtx = database.begin_read().map_err(|error| error.to_string())?;
    let root = require_persisted_root(
        &rtx.open_table(STORE_ROOT)
            .map_err(|error| error.to_string())?,
    )?;
    let authenticate = |sealed: &[u8], digest: &str| {
        authenticate_with(private_integrity.as_deref(), sealed, digest)
    };
    crate::recovery::validate::validate_recovery_content(&root, &rtx, &authenticate).map(|_| ())
}

/// Write the root `adopted` and rebind the serving scopes in one commit, after `admit` accepts
/// the root the file carries.
fn rebind(
    path: &Path,
    adopted: &StoreIncarnation,
    admit: impl FnOnce(&StoreIncarnation) -> Result<(), String>,
) -> Result<(), String> {
    let database =
        medulla_storage_recovery::physical::read_only::opened(|| redb::Database::open(path))?
            .map_err(|error| error.to_string())?;
    let mut wtx = database.begin_write().map_err(|error| error.to_string())?;
    wtx.set_durability(redb::Durability::Immediate)
        .map_err(|error| error.to_string())?;
    {
        let root = wtx
            .open_table(STORE_ROOT)
            .map_err(|error| error.to_string())?;
        admit(&require_persisted_root(&root)?)?;
    }
    write_adopted_root(&wtx, adopted)?;
    rebind_serving_scopes(&wtx, adopted)?;
    wtx.commit().map_err(|error| error.to_string())
}
