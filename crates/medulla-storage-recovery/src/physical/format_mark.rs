//! The format number of a store file, read before any of its records
//! (MEDULLA-DURABLE-KERNEL-R070.10).
//!
//! Every release stamps [`STORAGE_KERNEL_SCHEMA_VERSION`] on the root and on the owner manifest of
//! each store file. The two rows say which format wrote the file, so an earlier format is known by
//! its number and never by a row that fails to decode. A file without one of the rows names no format.
//! Rows that can not be read, or that disagree, are damage with a code of its own
//! ([`STORE_FORMAT_DAMAGED`]), and no reader may call such a file old.

use crate::codec::decode_ledger_record;
use crate::physical::incarnation::{root_format, STORAGE_KERNEL_SCHEMA_VERSION};
use crate::physical::read_only::opened;
use crate::tables::{OWNER_MANIFEST, STORE_ROOT};
use redb::{ReadableDatabase, ReadableTable, StorageBackend, TableDefinition};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::Mutex;

/// The code of a store file with a format number below the one of this build.
pub const STORE_FORMAT_TOO_OLD: &str = "STORE_FORMAT_TOO_OLD";
/// The code of a store file with a format number above the one of this build.
pub const STORE_FORMAT_TOO_NEW: &str = "STORE_FORMAT_TOO_NEW";
/// The code of a store file whose format number is damaged.
pub const STORE_FORMAT_DAMAGED: &str = "STORE_FORMAT_DAMAGED";

/// The refusal of a store file whose format number is damaged, with what is wrong with it.
pub(crate) fn damaged_format(reason: &str) -> String {
    format!(
        "{STORE_FORMAT_DAMAGED}: {reason}. The file is damaged and is no store of another \
         release: restore it from a backup"
    )
}

/// Bytes of one page of the private view.
const VIEW_PAGE: u64 = 4096;
/// Page cache of a look at one file.
const VIEW_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// Refuse a format number that is not the one of this build.
pub fn admit_format(version: u16) -> Result<(), String> {
    match version.cmp(&STORAGE_KERNEL_SCHEMA_VERSION) {
        std::cmp::Ordering::Equal => Ok(()),
        std::cmp::Ordering::Less => Err(format!(
            "{STORE_FORMAT_TOO_OLD}: the store has format {version}, which an earlier release \
             wrote, and this release opens format {STORAGE_KERNEL_SCHEMA_VERSION}. It has no \
             upgrade from that format and needs an empty data directory. Nothing was changed: the \
             release that wrote the store still opens it"
        )),
        std::cmp::Ordering::Greater => Err(format!(
            "{STORE_FORMAT_TOO_NEW}: the store has format {version}, which a later release wrote, \
             and this release opens format {STORAGE_KERNEL_SCHEMA_VERSION}. Nothing was changed: \
             open it with the release that wrote it"
        )),
    }
}

/// The format number of the store file at `path`; `None` when the file names none, and
/// [`STORE_FORMAT_DAMAGED`] when its rows can not be read or disagree, or when the file ends early.
///
/// The file is only read. A file that was not closed cleanly needs a recovery before it can be
/// read; with `recover_a_view` that recovery runs in memory, and the file keeps its bytes. It reads
/// the whole file, so a caller that already knows who wrote the file leaves it out.
pub fn stored_format(path: &Path, recover_a_view: bool) -> Result<Option<u16>, String> {
    opened(|| match redb::ReadOnlyDatabase::open(path) {
        Ok(database) => format_in(&database),
        Err(redb::DatabaseError::RepairAborted) if recover_a_view => {
            let view = PrivateView::over(path).ok().and_then(|bytes| {
                redb::Database::builder()
                    .set_cache_size(VIEW_CACHE_BYTES)
                    .create_with_backend(bytes)
                    .ok()
            });
            view.map_or(Ok(None), |view| format_in(&view))
        }
        Err(error)
            if ends_early(&error) && std::fs::metadata(path).is_ok_and(|file| file.len() > 0) =>
        {
            Err(damaged_format("the file ends early"))
        }
        Err(_) => Ok(None),
    })?
}

fn ends_early(error: &redb::DatabaseError) -> bool {
    matches!(
        error,
        redb::DatabaseError::Storage(redb::StorageError::Io(error))
            if error.kind() == io::ErrorKind::UnexpectedEof
    )
}

/// Why a file that is not empty does not open.
pub fn unopened(error: &redb::DatabaseError) -> String {
    match ends_early(error) {
        true => damaged_format("the file ends early"),
        false => error.to_string(),
    }
}

fn format_in(database: &impl ReadableDatabase) -> Result<Option<u16>, String> {
    let rows = || {
        let transaction = database.begin_read().ok()?;
        let first = |table: TableDefinition<'static, &'static str, &'static [u8]>| {
            let table = transaction.open_table(table).ok()?;
            let (_, row) = table.iter().ok()?.next()?.ok()?;
            Some(row.value().to_vec())
        };
        Some((first(STORE_ROOT)?, first(OWNER_MANIFEST)?))
    };
    let Some((root, manifest)) = rows() else {
        return Ok(None);
    };
    let root = root_format(&root)?;
    let manifest = declared_format(&manifest)
        .map_err(|_| damaged_format("the owner manifest can not be read"))?;
    if root == manifest {
        return Ok(Some(root));
    }
    let reason = format!("the root names format {root} and the owner manifest format {manifest}");
    Err(damaged_format(&reason))
}

/// The format number of an encoded root or manifest row, whatever else the row holds.
pub fn declared_format(row: &[u8]) -> Result<u16, String> {
    #[derive(Deserialize)]
    struct Declared {
        schema_version: u16,
    }
    decode_ledger_record::<Declared>(row).map(|declared| declared.schema_version)
}

/// A file as its recovery would leave it: reads come from the file, writes stay in memory.
#[derive(Debug)]
struct PrivateView {
    file: Mutex<std::fs::File>,
    changed: Mutex<Changed>,
}

#[derive(Debug)]
struct Changed {
    /// Length of the view.
    length: u64,
    /// Bytes from here on come from memory, or are zero.
    on_file: u64,
    pages: BTreeMap<u64, Vec<u8>>,
}

fn poisoned<T>(_: T) -> io::Error {
    io::Error::other("a reader of the store file stopped")
}

impl PrivateView {
    fn over(path: &Path) -> io::Result<Self> {
        let file = std::fs::File::open(path)?;
        let length = file.metadata()?.len();
        Ok(Self {
            file: Mutex::new(file),
            changed: Mutex::new(Changed {
                length,
                on_file: length,
                pages: BTreeMap::new(),
            }),
        })
    }

    /// One page as the view shows it.
    fn page(&self, changed: &Changed, page: u64) -> io::Result<Vec<u8>> {
        use io::{Read, Seek};

        if let Some(bytes) = changed.pages.get(&page) {
            return Ok(bytes.clone());
        }
        let start = page * VIEW_PAGE;
        let mut bytes = Vec::new();
        if start < changed.on_file {
            let mut file = self.file.lock().map_err(poisoned)?;
            file.seek(io::SeekFrom::Start(start))?;
            let stored = VIEW_PAGE.min(changed.on_file - start);
            file.by_ref().take(stored).read_to_end(&mut bytes)?;
        }
        bytes.resize(VIEW_PAGE as usize, 0);
        Ok(bytes)
    }

    /// Hand each page that `length` bytes from `offset` touch to `visit`, with the range inside it.
    fn pages(
        offset: u64,
        length: usize,
        mut visit: impl FnMut(u64, std::ops::Range<usize>, std::ops::Range<usize>) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut done = 0;
        while done < length {
            let at = offset + done as u64;
            let within = (at % VIEW_PAGE) as usize;
            let count = (VIEW_PAGE as usize - within).min(length - done);
            visit(at / VIEW_PAGE, within..within + count, done..done + count)?;
            done += count;
        }
        Ok(())
    }
}

impl StorageBackend for PrivateView {
    fn len(&self) -> io::Result<u64> {
        Ok(self.changed.lock().map_err(poisoned)?.length)
    }

    fn read(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        let changed = self.changed.lock().map_err(poisoned)?;
        if offset.saturating_add(out.len() as u64) > changed.length {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Self::pages(offset, out.len(), |page, within, part| {
            out[part].copy_from_slice(&self.page(&changed, page)?[within]);
            Ok(())
        })
    }

    fn set_len(&self, length: u64) -> io::Result<()> {
        let mut changed = self.changed.lock().map_err(poisoned)?;
        if length < changed.length {
            // What is cut off reads as zero if the view grows again.
            changed.on_file = changed.on_file.min(length);
            let last = length / VIEW_PAGE;
            changed.pages.retain(|page, _| *page <= last);
            if let Some(bytes) = changed.pages.get_mut(&last) {
                bytes[(length % VIEW_PAGE) as usize..].fill(0);
            }
        }
        changed.length = length;
        Ok(())
    }

    fn sync_data(&self) -> io::Result<()> {
        Ok(())
    }

    fn write(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        let mut changed = self.changed.lock().map_err(poisoned)?;
        Self::pages(offset, data.len(), |page, within, part| {
            let mut bytes = self.page(&changed, page)?;
            bytes[within].copy_from_slice(&data[part]);
            changed.pages.insert(page, bytes);
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_reads_the_file_and_keeps_its_writes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("bytes");
        let stored: Vec<u8> = (0..10_000_u32).map(|at| at as u8).collect();
        std::fs::write(&path, &stored).unwrap();

        let view = PrivateView::over(&path).unwrap();
        view.write(4090, &[7; 12]).unwrap();
        let mut read = vec![0; stored.len()];
        view.read(0, &mut read).unwrap();
        let mut expected = stored.clone();
        expected[4090..4102].fill(7);
        assert_eq!(read, expected);

        // A view that is cut and grown again shows zeros, as a file does.
        view.set_len(4095).unwrap();
        view.set_len(9000).unwrap();
        let mut read = vec![1; 9000];
        view.read(0, &mut read).unwrap();
        expected.truncate(4095);
        expected.resize(9000, 0);
        assert_eq!(read, expected);
        assert!(view.read(8999, &mut [0; 2]).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), stored);
    }
}
