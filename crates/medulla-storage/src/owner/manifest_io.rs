use crate::owner::identity::PhysicalStoreIdentity;
use crate::owner::layout::OwnerLayout;
use crate::physical::manifest::OwnerManifest;
use medulla_storage_recovery::codec::{decode_ledger_record, encode_bounded};
use medulla_storage_recovery::physical::format_mark::{admit_format, declared_format};
use medulla_storage_recovery::tables::OWNER_MANIFEST;
use redb::{ReadTransaction, ReadableTable, WriteTransaction};

const MANIFEST_KEY: &str = "manifest";

pub(crate) fn read_current_manifest(rtx: &ReadTransaction) -> Result<OwnerManifest, String> {
    let table = rtx
        .open_table(OWNER_MANIFEST)
        .map_err(|error| error.to_string())?;
    read_manifest(&table)
}

pub(crate) fn validate_manifest_read(
    rtx: &ReadTransaction,
    expected: &PhysicalStoreIdentity,
    layout: OwnerLayout,
) -> Result<OwnerManifest, String> {
    let table = rtx
        .open_table(OWNER_MANIFEST)
        .map_err(|error| error.to_string())?;
    read_exact_manifest(&table, expected, layout)
}

/// The manifest check of a store's serving reads and of its writes, which also require
/// the persisted manifest to equal the one the store opened with (`cached`).
/// `known` holds the stored bytes of a manifest that already passed both
/// checks: the single manifest row holding exactly those bytes decodes to the
/// same validated manifest, so only a changed row pays the decode and lineage
/// validation again.
pub(crate) fn validate_cached_manifest_read(
    rtx: &ReadTransaction,
    cached: &OwnerManifest,
    known: &std::sync::OnceLock<Vec<u8>>,
) -> Result<(), String> {
    let table = rtx
        .open_table(OWNER_MANIFEST)
        .map_err(|error| error.to_string())?;
    validate_cached_manifest(&table, cached, known)
}

/// [`validate_cached_manifest_read`] inside a write transaction.
pub(crate) fn validate_cached_manifest_write(
    wtx: &WriteTransaction,
    cached: &OwnerManifest,
    known: &std::sync::OnceLock<Vec<u8>>,
) -> Result<(), String> {
    let table = wtx
        .open_table(OWNER_MANIFEST)
        .map_err(|error| error.to_string())?;
    validate_cached_manifest(&table, cached, known)
}

fn validate_cached_manifest<T>(
    table: &T,
    cached: &OwnerManifest,
    known: &std::sync::OnceLock<Vec<u8>>,
) -> Result<(), String>
where
    T: ReadableTable<&'static str, &'static [u8]>,
{
    if let Some(bytes) = known.get() {
        let matches = medulla_storage_recovery::physical::incarnation::read_single_slot(
            table,
            MANIFEST_KEY,
            "mutation store must contain exactly one owner manifest",
            |stored| Ok(stored == bytes.as_slice()),
        )?;
        if matches == Some(true) {
            return Ok(());
        }
    }
    let persisted = read_exact_manifest(table, &cached.physical_identity, cached.layout)?;
    if persisted != *cached {
        return Err("cached owner manifest differs from the persisted authority".to_string());
    }
    if let Some(stored) = table.get(MANIFEST_KEY).map_err(|error| error.to_string())? {
        let _ = known.set(stored.value().to_vec());
    }
    Ok(())
}

pub fn validate_manifest_write(
    wtx: &WriteTransaction,
    expected: &PhysicalStoreIdentity,
    layout: OwnerLayout,
) -> Result<OwnerManifest, String> {
    let table = wtx
        .open_table(OWNER_MANIFEST)
        .map_err(|error| error.to_string())?;
    read_exact_manifest(&table, expected, layout)
}

fn read_exact_manifest<T>(
    table: &T,
    expected: &PhysicalStoreIdentity,
    layout: OwnerLayout,
) -> Result<OwnerManifest, String>
where
    T: ReadableTable<&'static str, &'static [u8]>,
{
    let manifest = read_manifest(table)?;
    if manifest.physical_identity != *expected || manifest.layout != layout {
        return Err("mutation owner manifest does not match requested authority".to_string());
    }
    Ok(manifest)
}

pub(crate) fn read_manifest<T>(table: &T) -> Result<OwnerManifest, String>
where
    T: redb::ReadableTable<&'static str, &'static [u8]>,
{
    let manifest = read_manifest_slot(table)?;
    manifest.validate()?;
    Ok(manifest)
}

/// The manifest row of another store format is refused by its number, before it is decoded.
///
/// Decode the single manifest row WITHOUT validating it against this build's
/// layouts, so a predecessor file can be identified rather than refused as a
/// generic mismatch. Callers that serve the store use [`read_manifest`];
/// decoding grants no serving authority of its own -- the ordinary reader
/// validates the current contract through the lineage registry, and
/// `persisted_layout`'s read-only predecessor refusal inspects a predecessor
/// without validating it as current.
pub(crate) fn read_manifest_slot<T>(table: &T) -> Result<OwnerManifest, String>
where
    T: redb::ReadableTable<&'static str, &'static [u8]>,
{
    medulla_storage_recovery::physical::incarnation::read_single_slot(
        table,
        MANIFEST_KEY,
        "mutation store must contain exactly one owner manifest",
        |row| {
            admit_format(declared_format(row)?)?;
            decode_ledger_record::<OwnerManifest>(row)
        },
    )?
    .ok_or_else(|| "mutation owner manifest is missing".to_string())
}

pub(crate) fn write_new_manifest(
    wtx: &WriteTransaction,
    manifest: &OwnerManifest,
) -> Result<(), String> {
    let mut table = wtx
        .open_table(OWNER_MANIFEST)
        .map_err(|error| error.to_string())?;
    if table
        .iter()
        .map_err(|error| error.to_string())?
        .next()
        .transpose()
        .map_err(|error| error.to_string())?
        .is_some()
    {
        return Err("mutation owner manifest already exists".to_string());
    }
    let bytes = encode_bounded(manifest, "mutation owner manifest")?;
    table
        .insert(MANIFEST_KEY, bytes.as_slice())
        .map_err(|error| error.to_string())?;
    Ok(())
}
