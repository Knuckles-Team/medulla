//! The page check of a copied store (MEDULLA-DURABLE-KERNEL-R862.12).
//!
//! The storage library compares every page with its checksum only while it repairs: a damaged file
//! is taken back to an older commit. A copy that is checked must stay as it is, or a second check
//! would accept what the first one changed. The check therefore runs over [`UntouchedFile`], which
//! keeps every write in memory.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use redb::StorageBackend;

const PAGE: u64 = 4096;
/// The changed pages kept in memory at most. A sound file needs a handful, for its header.
const PAGES_KEPT: usize = 1 << 16;

/// A file that is only read; what is written over it stays in memory.
#[derive(Debug)]
struct UntouchedFile {
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    file: File,
    stored: u64,
    length: u64,
    changed: BTreeMap<u64, Vec<u8>>,
}

impl UntouchedFile {
    fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let stored = file.metadata()?.len();
        let state = State {
            file,
            stored,
            length: stored,
            changed: BTreeMap::new(),
        };
        Ok(Self {
            state: Mutex::new(state),
        })
    }

    fn state(&self) -> io::Result<MutexGuard<'_, State>> {
        self.state
            .lock()
            .map_err(|_| io::Error::other("the copy check was interrupted"))
    }
}

impl State {
    /// The page `at` as it is now: changed, stored, or empty past the end of the file.
    fn page(&mut self, at: u64) -> io::Result<Vec<u8>> {
        if let Some(page) = self.changed.get(&at) {
            return Ok(page.clone());
        }
        let mut page = vec![0; PAGE as usize];
        let start = at * PAGE;
        let held = self.stored.saturating_sub(start).min(PAGE) as usize;
        if held > 0 {
            self.file.seek(SeekFrom::Start(start))?;
            self.file.read_exact(&mut page[..held])?;
        }
        Ok(page)
    }

    fn ends_inside(&self, offset: u64, count: usize) -> io::Result<()> {
        match offset.checked_add(count as u64) {
            Some(end) if end <= self.length => Ok(()),
            _ => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }
}

/// The parts of `count` bytes from `offset`: the page, where the part starts in it and its place
/// in the buffer.
fn parts(offset: u64, count: usize) -> impl Iterator<Item = (u64, usize, std::ops::Range<usize>)> {
    let mut done = 0;
    std::iter::from_fn(move || {
        if done == count {
            return None;
        }
        let at = offset + done as u64;
        let within = (at % PAGE) as usize;
        let length = (PAGE as usize - within).min(count - done);
        let part = (at / PAGE, within, done..done + length);
        done += length;
        Some(part)
    })
}

impl StorageBackend for UntouchedFile {
    fn len(&self) -> io::Result<u64> {
        Ok(self.state()?.length)
    }

    fn read(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        let mut state = self.state()?;
        state.ends_inside(offset, out.len())?;
        for (at, within, range) in parts(offset, out.len()) {
            let page = state.page(at)?;
            let length = range.len();
            out[range].copy_from_slice(&page[within..within + length]);
        }
        Ok(())
    }

    fn set_len(&self, length: u64) -> io::Result<()> {
        let mut state = self.state()?;
        if length < state.length {
            // What lies past the new end reads as empty when the file grows again.
            state.stored = state.stored.min(length);
            let first_gone = length.div_ceil(PAGE);
            state.changed.retain(|at, _| *at < first_gone);
            if let Some(last) = state.changed.get_mut(&(length / PAGE)) {
                last[(length % PAGE) as usize..].fill(0);
            }
        }
        state.length = length;
        Ok(())
    }

    fn sync_data(&self) -> io::Result<()> {
        Ok(())
    }

    fn write(&self, offset: u64, data: &[u8]) -> io::Result<()> {
        let mut state = self.state()?;
        state.ends_inside(offset, data.len())?;
        for (at, within, range) in parts(offset, data.len()) {
            let mut page = state.page(at)?;
            page[within..within + range.len()].copy_from_slice(&data[range]);
            state.changed.insert(at, page);
        }
        if state.changed.len() > PAGES_KEPT {
            return Err(io::Error::other("the copy needs a repair"));
        }
        Ok(())
    }
}

/// Compare every page of the cleanly closed store at `path` with its checksum. The file is only
/// read.
///
/// The library ends some damaged files with a panic instead of an answer; it counts as damage.
/// Only offline operator commands call this, so the message of that panic is left out.
pub(super) fn pages_match_their_checksums(path: &Path) -> Result<(), String> {
    let file = UntouchedFile::open(path).map_err(|error| error.to_string())?;
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let sound = catch_unwind(AssertUnwindSafe(|| {
        let mut database = redb::Database::builder().create_with_backend(file)?;
        database.check_integrity()
    }));
    std::panic::set_hook(hook);
    match sound {
        Ok(Ok(true)) => Ok(()),
        Ok(Err(redb::DatabaseError::Storage(redb::StorageError::Io(error)))) => {
            Err(error.to_string())
        }
        Ok(Ok(false) | Err(_)) | Err(_) => Err("a page does not match its checksum".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use redb::{Database, ReadableDatabase, TableDefinition};

    use super::*;

    const ROWS: TableDefinition<'_, u64, &[u8]> = TableDefinition::new("rows");

    fn store(path: &Path) {
        let database = Database::create(path).unwrap();
        let write = database.begin_write().unwrap();
        {
            let mut rows = write.open_table(ROWS).unwrap();
            for n in 0..500 {
                rows.insert(n, [7_u8; 300].as_slice()).unwrap();
            }
        }
        write.commit().unwrap();
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.12
    #[test]
    fn a_sound_copy_passes_and_a_damaged_one_fails_each_time_and_neither_is_written() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("store.redb");
        store(&path);
        let sound = std::fs::read(&path).unwrap();
        assert_eq!(pages_match_their_checksums(&path), Ok(()));
        assert_eq!(std::fs::read(&path).unwrap(), sound);

        let mut damaged = sound.clone();
        let row = damaged.windows(300).position(|part| part == [7; 300]);
        damaged[row.unwrap() + 100] ^= 1;
        std::fs::write(&path, &damaged).unwrap();
        for _ in 0..2 {
            assert!(pages_match_their_checksums(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), damaged);
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.12
    #[test]
    fn writes_are_read_back_and_never_reach_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("file");
        let content: Vec<u8> = (0..10_000_u32).map(|n| n as u8).collect();
        std::fs::write(&path, &content).unwrap();
        let file = UntouchedFile::open(&path).unwrap();
        let read = |offset: u64, count: usize| {
            let mut out = vec![0; count];
            file.read(offset, &mut out).map(|()| out)
        };
        file.write(4_090, &[9; 12]).unwrap();
        assert_eq!(read(4_088, 2).unwrap(), content[4_088..4_090]);
        assert_eq!(read(4_090, 12).unwrap(), [9; 12]);
        assert_eq!(read(4_102, 5).unwrap(), content[4_102..4_107]);
        assert!(read(9_999, 2).is_err() && file.write(9_999, &[1; 2]).is_err());
        file.set_len(4_095).unwrap();
        file.set_len(20_000).unwrap();
        assert_eq!(read(4_094, 3).unwrap(), [9, 0, 0]);
        assert_eq!(read(9_000, 100).unwrap(), [0; 100]);
        assert_eq!(std::fs::read(&path).unwrap(), content);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R862.12
    #[test]
    fn a_checked_store_still_opens() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("store.redb");
        store(&path);
        pages_match_their_checksums(&path).unwrap();
        let read = redb::ReadOnlyDatabase::open(&path)
            .unwrap()
            .begin_read()
            .unwrap();
        assert!(read.open_table(ROWS).unwrap().get(499).unwrap().is_some());
    }
}
