//! Canonical authoritative redb shard layout shared by server and embedded modes.

use std::path::{Path, PathBuf};

/// Unindexed filename accepted only by the explicit offline migrator.
pub const RETIRED_SINGLE_SHARD_FILENAME: &str = "graph.redb";
/// Hard resource ceiling shared by startup, restore, and migration.
pub const MAX_SHARD_COUNT: usize = 64;

/// Validate the process-wide shard-count ceiling before allocating files or writers.
pub fn validate_shard_count(count: usize) -> Result<usize, String> {
    if !(1..=MAX_SHARD_COUNT).contains(&count) {
        return Err(format!(
            "redb shard count must be in 1..={MAX_SHARD_COUNT}, got {count}"
        ));
    }
    Ok(count)
}

/// The sole current filename for an authoritative shard.
pub fn shard_filename(index: usize) -> String {
    format!("graph-{index}.redb")
}

/// Discover and validate current indexed shard files without considering the retired
/// unindexed filename. An empty result means a fresh store.
pub fn discover_indexed_shards(dir: &Path) -> Result<Vec<PathBuf>, String> {
    if unfinished_shard_count(dir)?.is_some() {
        return Err(
            "the first start of this store ended before all of its files existed; start the \
             engine once, which completes them"
                .to_string(),
        );
    }
    let indexed = indexed_shards(dir)?;
    for (expected, (actual, _)) in indexed.iter().enumerate() {
        if *actual != expected {
            return Err(format!(
                "non-contiguous redb shard layout: expected graph-{expected}.redb, found graph-{actual}.redb"
            ));
        }
    }
    Ok(indexed.into_iter().map(|(_, path)| path).collect())
}

/// The shard files that a start finds: those of a finished layout, or what a first start left that
/// ended early. No shard of the second kind holds a row yet, and the start goes on with it.
pub fn shards_at_start(dir: &Path) -> Result<Vec<PathBuf>, String> {
    if unfinished_shard_count(dir)?.is_none() {
        return discover_indexed_shards(dir);
    }
    Ok(indexed_shards(dir)?
        .into_iter()
        .map(|(_, path)| path)
        .collect())
}

/// The shard files of `dir` with their numbers, in order.
fn indexed_shards(dir: &Path) -> Result<Vec<(usize, PathBuf)>, String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|error| format!("read redb persist directory failed: {error}"))?;
    let mut indexed = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("read redb directory entry failed: {error}"))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(rest) = name.strip_prefix("graph-") else {
            continue;
        };
        let Some(number) = rest.strip_suffix(".redb") else {
            continue;
        };
        let file_type = entry
            .file_type()
            .map_err(|error| format!("inspect redb shard failed: {error}"))?;
        if !file_type.is_file() {
            return Err(format!("redb shard {name:?} must be a regular file"));
        }
        let index = number.parse::<usize>().map_err(|_| {
            format!("invalid redb shard filename {name:?}; expected graph-<index>.redb")
        })?;
        let canonical = shard_filename(index);
        if name.as_ref() != canonical.as_str() {
            return Err(format!(
                "non-canonical redb shard filename {name:?}; expected {:?}",
                canonical
            ));
        }
        indexed.push((index, entry.path()));
    }

    indexed.sort_by_key(|(index, _)| *index);
    Ok(indexed)
}

/// Inspect the retired K=1 filename. The offline migrator may consume a regular file;
/// every runtime path rejects the returned value.
pub fn retired_single_shard(dir: &Path) -> Result<Option<PathBuf>, String> {
    let path = dir.join(RETIRED_SINGLE_SHARD_FILENAME);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                return Err("retired redb shard must be a regular file".to_string());
            }
            Ok(Some(path))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("inspect retired redb shard failed: {error}")),
    }
}

/// Discover the current layout and reject the retired filename even when current files
/// also exist. This is the only discovery function runtime-adjacent code may call.
pub fn discover_current_shards(dir: &Path) -> Result<Vec<PathBuf>, String> {
    refuse_retired_layout(dir)?;
    discover_indexed_shards(dir)
}

fn refuse_retired_layout(dir: &Path) -> Result<(), String> {
    if retired_single_shard(dir)?.is_some() {
        return Err(
            "retired redb layout detected (graph.redb); run the offline migrate-shards command before startup"
                .to_string(),
        );
    }
    Ok(())
}

/// The file that says how many shards a first start creates (MEDULLA-DURABLE-KERNEL-R006.13). It
/// is there from before the first shard file until every one exists. No shard is written before.
pub const UNFINISHED_LAYOUT: &str = "graph-shards.creating";

fn unfinished_shard_count(dir: &Path) -> Result<Option<usize>, String> {
    let text = match std::fs::read_to_string(dir.join(UNFINISHED_LAYOUT)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("read {UNFINISHED_LAYOUT} failed: {error}")),
    };
    let count = text
        .trim()
        .parse()
        .map_err(|_| format!("{UNFINISHED_LAYOUT} holds no shard count"))?;
    validate_shard_count(count).map(Some)
}

fn begin_shard_layout(dir: &Path, count: usize) -> Result<(), String> {
    use std::io::Write as _;

    let written = dir.join(format!("{UNFINISHED_LAYOUT}.new"));
    std::fs::File::create(&written)
        .and_then(|mut file| {
            file.write_all(count.to_string().as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&written, dir.join(UNFINISHED_LAYOUT)))
        .and_then(|()| medulla_direct_state::durable_directory::sync_directory(dir))
        .map_err(|error| format!("write {UNFINISHED_LAYOUT} failed: {error}"))
}

/// Every shard file of the layout exists. The caller has written no row to one of them yet.
pub fn finish_shard_layout(dir: &Path) -> Result<(), String> {
    match std::fs::remove_file(dir.join(UNFINISHED_LAYOUT)) {
        Ok(()) => medulla_direct_state::durable_directory::sync_directory(dir),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
    .map_err(|error| format!("remove {UNFINISHED_LAYOUT} failed: {error}"))
}

/// Honor an existing current K, or use `requested_k` for a fresh store. A first start that ended
/// early goes on with the count it began with; [`finish_shard_layout`] ends it.
pub fn reconcile_shard_layout(dir: &Path, requested_k: usize) -> Result<usize, String> {
    let requested_k = validate_shard_count(requested_k)?;
    refuse_retired_layout(dir)?;
    if let Some(count) = unfinished_shard_count(dir)? {
        return match indexed_shards(dir)?.last() {
            Some((last, _)) if *last >= count => Err(format!(
                "{UNFINISHED_LAYOUT} names {count} shards and graph-{last}.redb exists"
            )),
            _ => Ok(count),
        };
    }
    let shards = discover_current_shards(dir)?;
    if shards.is_empty() {
        begin_shard_layout(dir, requested_k)?;
        Ok(requested_k)
    } else {
        validate_shard_count(shards.len())?;
        Ok(shards.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R006.13
    #[test]
    fn a_first_start_that_ended_early_goes_on_with_its_shard_count() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        assert_eq!(reconcile_shard_layout(dir, 4), Ok(4));
        std::fs::write(dir.join(shard_filename(2)), b"").unwrap();
        assert!(discover_current_shards(dir)
            .unwrap_err()
            .contains("start the engine once"));
        assert_eq!(shards_at_start(dir).unwrap().len(), 1);
        assert_eq!(reconcile_shard_layout(dir, 8), Ok(4));
        for index in [0, 1, 3] {
            std::fs::write(dir.join(shard_filename(index)), b"").unwrap();
        }
        finish_shard_layout(dir).unwrap();
        assert_eq!(reconcile_shard_layout(dir, 8), Ok(4));
        assert_eq!(discover_current_shards(dir).unwrap().len(), 4);

        // A finished store that lost a file is not completed.
        std::fs::remove_file(dir.join(shard_filename(0))).unwrap();
        assert!(reconcile_shard_layout(dir, 4)
            .unwrap_err()
            .contains("non-contiguous"));
    }

    #[test]
    fn shard_count_is_bounded_and_filename_is_always_indexed() {
        assert!(validate_shard_count(0).is_err());
        assert_eq!(validate_shard_count(1), Ok(1));
        assert_eq!(validate_shard_count(MAX_SHARD_COUNT), Ok(MAX_SHARD_COUNT));
        assert!(validate_shard_count(MAX_SHARD_COUNT + 1).is_err());
        assert_eq!(shard_filename(0), "graph-0.redb");
    }
}
