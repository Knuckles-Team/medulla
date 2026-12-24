//! The mark of a store whose layout was upgraded and whose content was not brought up to date
//! yet (MEDULLA-DURABLE-KERNEL-R070.7).
//!
//! An earlier release wrote ontology addresses that a later one renamed. Only the upgrade of a
//! graph shard can bring them in, so the upgrade leaves this mark and the rewrite removes it at
//! its end. A start that finds no mark has nothing to look for and opens no graph.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const FILE: &str = "retired-terms.pending";

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

/// Leave the mark, durable before the upgrade that needs it commits.
pub fn mark(data_dir: &Path) -> std::io::Result<()> {
    if is_marked(data_dir) {
        return Ok(());
    }
    std::fs::File::create(file(data_dir))?.sync_all()?;
    sync(data_dir)
}

/// Whether the content of the store in `data_dir` still has to be brought up to date.
pub fn is_marked(data_dir: &Path) -> bool {
    file(data_dir).exists()
}

/// Take the mark away once every graph holds current addresses.
pub fn clear(data_dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(file(data_dir)) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => sync(data_dir),
    }
}

#[cfg(unix)]
fn sync(data_dir: &Path) -> std::io::Result<()> {
    std::fs::File::open(data_dir)?.sync_all()
}

/// Other platforms do not open a directory as a file; the mark itself is synced.
#[cfg(not(unix))]
fn sync(_data_dir: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R070.7
    #[test]
    fn the_mark_stays_until_it_is_cleared() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_marked(dir.path()));
        for _ in 0..2 {
            mark(dir.path()).unwrap();
            assert!(is_marked(dir.path()));
        }
        for _ in 0..2 {
            clear(dir.path()).unwrap();
            assert!(!is_marked(dir.path()));
        }
    }
}
