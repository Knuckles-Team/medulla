use crate::codec::decode_ledger_record;
use crate::physical::format_mark::{admit_format, damaged_format, declared_format};
use medulla_mutation_types::mutation_scope::IncarnationId;
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

/// Schema version of the physical storage-kernel root declaration, which is
/// also the durable ledger format identity: it is folded into
/// [`StoreIncarnation`]'s identity digest and stamped on every scope binding,
/// so a file written under an earlier format fails to open rather than being
/// reinterpreted.
///
/// * v1 -- ledger rows were keyed by the scope *identity* digest while scope
///   bindings and versions were keyed by the *binding* digest, so no committed
///   row could ever resolve its own binding.
/// * v2 -- one ledger scope key (`ledger_scope_key`, the binding
///   digest) keys every ledger table, and every ledger row carries the exact
///   [`medulla_types::MutationScopeIdentity`] it was written under. The census also
///   gained the two replay tables and `mutation_classes`; a census change on
///   its own already fails closed at `validate_table_census`, so it needs no
///   further version bump. Greenfield format, no migration.
/// * v3 -- a batch receipt names the digest of its outbox events, and its identity covers what the
///   caller sent. A store of v2 is refused by this number before any of its records is read
///   (MEDULLA-DURABLE-KERNEL-R070.10). Later releases carry this format over.
pub const STORAGE_KERNEL_SCHEMA_VERSION: u16 = 3;
pub const STORE_ROOT_KEY: &str = "root";
const STORE_DIGEST_DOMAIN: &[u8] = b"eg/mutation-store-root/v1\0";
const PHYSICAL_ROOT_DOMAIN: &[u8] = b"eg/mutation-store-physical-root/v1\0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StoreIdentityDigest([u8; 32]);

impl StoreIdentityDigest {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Immutable physical identity of one common mutation-store database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StoreIncarnation {
    schema_version: u16,
    root_id: IncarnationId,
    identity_digest: StoreIdentityDigest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoreIncarnationWire {
    schema_version: u16,
    root_id: IncarnationId,
    identity_digest: StoreIdentityDigest,
}

impl StoreIncarnation {
    pub fn derive(path: &Path) -> Result<(Self, PathBuf), String> {
        let canonical = std::fs::canonicalize(path).map_err(|error| error.to_string())?;
        let root_id = physical_root_id(&canonical)?;
        let identity_digest = store_digest(STORAGE_KERNEL_SCHEMA_VERSION, &root_id);
        Ok((
            Self {
                schema_version: STORAGE_KERNEL_SCHEMA_VERSION,
                root_id,
                identity_digest,
            },
            canonical,
        ))
    }

    /// Whether this store is still the file at `canonical`, the path [`Self::derive`] answered
    /// with. The whole check is one look: the path is opened without following a link in any of
    /// its parts, so if it opens it still is the canonical path of what it names, and that file
    /// is compared by device and inode. `true` is what [`Self::derive`] would find again; `false`
    /// proves nothing, and the caller derives.
    #[cfg(target_os = "linux")]
    pub fn is_still_at(&self, canonical: &Path) -> bool {
        use rustix::fs::{openat2, Mode, OFlags, ResolveFlags, CWD};
        let named = openat2(
            CWD,
            canonical,
            OFlags::PATH | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::NO_SYMLINKS,
        );
        let Ok(named) = named.map(std::fs::File::from) else {
            return false;
        };
        let root_id = named
            .metadata()
            .map_err(|error| error.to_string())
            .and_then(|metadata| file_root_id(&metadata));
        root_id.is_ok_and(|root_id| root_id == self.root_id)
    }

    /// This platform has no such look, so nothing is proved.
    #[cfg(not(target_os = "linux"))]
    pub fn is_still_at(&self, _canonical: &Path) -> bool {
        false
    }

    pub fn identity_digest(&self) -> StoreIdentityDigest {
        self.identity_digest
    }

    pub fn validate_digest(&self) -> Result<(), String> {
        // The digest covers the number, so a damaged number is no other format.
        if self.identity_digest != store_digest(self.schema_version, &self.root_id) {
            return Err(damaged_format("the root does not match its digest"));
        }
        admit_format(self.schema_version)
    }

    fn from_wire(wire: StoreIncarnationWire) -> Result<Self, String> {
        let incarnation = Self {
            schema_version: wire.schema_version,
            root_id: wire.root_id,
            identity_digest: wire.identity_digest,
        };
        incarnation.validate_digest()?;
        Ok(incarnation)
    }
}

impl<'de> Deserialize<'de> for StoreIncarnation {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = StoreIncarnationWire::deserialize(deserializer)?;
        Self::from_wire(wire).map_err(serde::de::Error::custom)
    }
}

/// The format number of an encoded store root, whatever format it names. The digest of the root
/// covers the number, so a damaged number is refused as damage. A later format may give the root
/// another form; then only its number is read.
pub(crate) fn root_format(bytes: &[u8]) -> Result<u16, String> {
    let unreadable = |_| damaged_format("the root can not be read");
    let declared = declared_format(bytes).map_err(unreadable)?;
    match decode_ledger_record::<StoreIncarnationWire>(bytes) {
        Ok(root) if store_digest(declared, &root.root_id) != root.identity_digest => {
            Err(damaged_format("the root does not match its digest"))
        }
        Err(error) if declared <= STORAGE_KERNEL_SCHEMA_VERSION => Err(unreadable(error)),
        _ => Ok(declared),
    }
}

fn decode_incarnation(bytes: &[u8]) -> Result<StoreIncarnation, String> {
    admit_format(root_format(bytes)?)?;
    let wire: StoreIncarnationWire = decode_ledger_record(bytes)?;
    StoreIncarnation::from_wire(wire)
}

pub fn persisted_root<T>(table: &T) -> Result<Option<StoreIncarnation>, String>
where
    T: redb::ReadableTable<&'static str, &'static [u8]>,
{
    read_single_slot(
        table,
        STORE_ROOT_KEY,
        "mutation store must contain exactly one canonical root",
        decode_incarnation,
    )
}

/// Decode the only row of a single-slot table, or `None` when it is empty. Any
/// other key or a second row is refused with `ambiguous`.
pub fn read_single_slot<T, R>(
    table: &T,
    slot: &str,
    ambiguous: &str,
    decode: impl FnOnce(&[u8]) -> Result<R, String>,
) -> Result<Option<R>, String>
where
    T: redb::ReadableTable<&'static str, &'static [u8]>,
{
    let mut rows = table.iter().map_err(|error| error.to_string())?;
    let Some(first) = rows.next() else {
        return Ok(None);
    };
    let (key, value) = first.map_err(|error| error.to_string())?;
    let has_extra_row = rows
        .next()
        .transpose()
        .map_err(|error| error.to_string())?
        .is_some();
    if key.value() != slot || has_extra_row {
        return Err(ambiguous.to_string());
    }
    decode(value.value()).map(Some)
}

pub fn require_persisted_root<T>(table: &T) -> Result<StoreIncarnation, String>
where
    T: redb::ReadableTable<&'static str, &'static [u8]>,
{
    persisted_root(table)?.ok_or_else(|| "mutation store root is missing".to_string())
}

/// Fixture helper: give the one root of a store file the format number `format`, sealed as the
/// release of that format seals it.
#[doc(hidden)]
pub fn stamp_root_format(write: &redb::WriteTransaction, format: u16) -> Result<(), String> {
    let mut table = write
        .open_table(crate::tables::STORE_ROOT)
        .map_err(|error| error.to_string())?;
    let mut root = require_persisted_root(&table)?;
    root.schema_version = format;
    root.identity_digest = store_digest(format, &root.root_id);
    let row = crate::codec::encode_bounded(&root, "fixture root")?;
    table
        .insert(STORE_ROOT_KEY, row.as_slice())
        .map(drop)
        .map_err(|error| error.to_string())
}

fn store_digest(schema_version: u16, root_id: &IncarnationId) -> StoreIdentityDigest {
    let mut hasher = Sha256::new();
    hasher.update(STORE_DIGEST_DOMAIN);
    hasher.update(schema_version.to_be_bytes());
    let bytes = root_id.as_str().as_bytes();
    let length = u32::try_from(bytes.len()).expect("validated store root identity fits LP32");
    hasher.update(length.to_be_bytes());
    hasher.update(bytes);
    StoreIdentityDigest(hasher.finalize().into())
}

// NOTE: deliberately does NOT hash `path`. A store's physical identity is the
// device+inode it lives on, not the path string used to reach it: a store
// legitimately moves between a private staging path and its published
// location (a backup bundle) or gets copied to a fresh path (a restore),
// without becoming a different store. Binding identity to a location made
// "the same bytes at a different path" indistinguishable from "a substituted
// file" -- and only the second is the attack this control exists to stop
// (SEC-FINDING-V1-INCARNATION-BREAKS-RESTORE-20260903). `(dev, ino)` alone
// still detects a live store file being swapped out from under an open
// handle at its OWN unchanged path, which is the control's actual job.
#[cfg(unix)]
fn physical_root_id(path: &Path) -> Result<IncarnationId, String> {
    file_root_id(&std::fs::metadata(path).map_err(|error| error.to_string())?)
}

#[cfg(unix)]
fn file_root_id(metadata: &std::fs::Metadata) -> Result<IncarnationId, String> {
    if !metadata.is_file() {
        return Err("mutation store physical root is not a regular file".to_string());
    }
    let mut hasher = Sha256::new();
    hasher.update(PHYSICAL_ROOT_DOMAIN);
    hasher.update(metadata.dev().to_be_bytes());
    hasher.update(metadata.ino().to_be_bytes());
    IncarnationId::new(format!("physical:sha256:{}", lower_hex(hasher.finalize())))
}

/// The same identity on Windows: the volume serial number and the file index of the file.
#[cfg(windows)]
fn physical_root_id(path: &Path) -> Result<IncarnationId, String> {
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    if !file
        .metadata()
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err("mutation store physical root is not a regular file".to_string());
    }
    let information = winapi_util::file::information(&file).map_err(|error| error.to_string())?;
    let mut hasher = Sha256::new();
    hasher.update(PHYSICAL_ROOT_DOMAIN);
    hasher.update(information.volume_serial_number().to_be_bytes());
    hasher.update(information.file_index().to_be_bytes());
    IncarnationId::new(format!("physical:sha256:{}", lower_hex(hasher.finalize())))
}

#[cfg(not(any(unix, windows)))]
fn physical_root_id(_path: &Path) -> Result<IncarnationId, String> {
    Err("physical mutation-store identity is unsupported on this platform".to_string())
}

fn lower_hex(bytes: impl AsRef<[u8]>) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let bytes = bytes.as_ref();
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(DIGITS[(byte >> 4) as usize] as char);
        encoded.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    encoded
}
