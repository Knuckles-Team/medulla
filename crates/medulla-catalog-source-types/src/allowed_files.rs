//! The one check of files a foreign source may read (MEDULLA-UNIFIED-DATA-PLANE-R015.2.2.3).
//!
//! Every setting `foreign.<kind>.allowed_roots` names the folders whose files a source of that
//! kind may read; an empty list refuses every file. Registration and every read use the same
//! two functions: [`resolve`] judges the resolved path, so neither `..` nor a link leaves a
//! folder, and [`open`] judges the opened file, so a name exchanged after the check is refused.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The folders an attached SQLite file may lie under.
pub const FOREIGN_SQLITE_ALLOWED_ROOTS: &str = "foreign.sqlite.allowed_roots";
/// The folders an attached DuckDB file may lie under.
pub const FOREIGN_DUCKDB_ALLOWED_ROOTS: &str = "foreign.duckdb.allowed_roots";
/// The folders the data files of a Hive metastore table may lie under.
pub const FOREIGN_METASTORE_ALLOWED_ROOTS: &str = "foreign.metastore.allowed_roots";

/// The folders the certificate authority file of a SQL source may lie under.
pub const FOREIGN_SQL_ALLOWED_ROOTS: &str = "foreign.sql.allowed_roots";

/// Every setting that holds a list of folders.
pub const ROOT_LIST_KEYS: [&str; 4] = [
    FOREIGN_SQLITE_ALLOWED_ROOTS,
    FOREIGN_DUCKDB_ALLOWED_ROOTS,
    FOREIGN_METASTORE_ALLOWED_ROOTS,
    FOREIGN_SQL_ALLOWED_ROOTS,
];

static INSTALLED: [OnceLock<Vec<PathBuf>>; ROOT_LIST_KEYS.len()] =
    [const { OnceLock::new() }; ROOT_LIST_KEYS.len()];

fn slot(key: &str) -> Option<&'static OnceLock<Vec<PathBuf>>> {
    let index = ROOT_LIST_KEYS.iter().position(|known| *known == key)?;
    INSTALLED.get(index)
}

/// Hand down the startup-loaded folders of `key`; the first install wins.
pub fn install(key: &str, roots: Vec<PathBuf>) {
    if let Some(slot) = slot(key) {
        let _ = slot.set(roots);
    }
}

/// The folders of `key`; empty until installed and for an unknown key, so every file is refused.
pub fn roots(key: &str) -> &'static [PathBuf] {
    slot(key).and_then(OnceLock::get).map_or(&[], Vec::as_slice)
}

/// Why a file may not be read. The text never names the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileRefusal {
    /// There is no such file.
    Missing,
    /// The file is outside every allowed folder, or its name was exchanged during the check.
    Outside,
}

impl FileRefusal {
    /// The refusal as a sentence that names the setting `key`.
    pub fn text(self, key: &str) -> String {
        match self {
            Self::Missing => "source file path is not an existing file".to_string(),
            Self::Outside => format!("source file is outside {key}"),
        }
    }
}

/// A file opened for reading that lay under an allowed folder when it was opened.
#[derive(Debug)]
pub struct AllowedFile {
    /// The opened file.
    pub file: File,
    /// Its resolved path.
    pub path: PathBuf,
}

impl AllowedFile {
    /// Whether the resolved path still names the opened file. A library that opens the path by
    /// itself asks this afterwards.
    pub fn is_still_named(&self) -> bool {
        std::fs::canonicalize(&self.path).is_ok_and(|now| now == self.path)
            && same_file(&self.file, &self.path)
    }
}

/// The resolved form of `path` when it lies under one of `roots`. Only a path that would lie
/// under a root is ever answered as missing, so a refusal does not tell which files exist
/// elsewhere.
pub fn resolve(path: &Path, roots: &[PathBuf]) -> Result<PathBuf, FileRefusal> {
    match std::fs::canonicalize(path) {
        Ok(resolved) if is_under(&resolved, roots) => Ok(resolved),
        Ok(_) => Err(FileRefusal::Outside),
        Err(_) => Err(missing_under(path, roots)),
    }
}

fn is_under(resolved: &Path, roots: &[PathBuf]) -> bool {
    roots
        .iter()
        .any(|root| std::fs::canonicalize(root).is_ok_and(|root| resolved.starts_with(root)))
}

/// The refusal of a path that does not resolve: missing when the nearest folder above it that
/// exists lies under a root. A link without a target can point anywhere, so it is outside.
fn missing_under(path: &Path, roots: &[PathBuf]) -> FileRefusal {
    for above in path.ancestors() {
        if let Ok(resolved) = std::fs::canonicalize(above) {
            return if is_under(&resolved, roots) {
                FileRefusal::Missing
            } else {
                FileRefusal::Outside
            };
        }
        if std::fs::symlink_metadata(above).is_ok_and(|named| named.is_symlink()) {
            return FileRefusal::Outside;
        }
    }
    FileRefusal::Outside
}

/// How often [`open`] starts again when the name changed under it. A live SQLite writer deletes
/// and creates its `-wal` file, so one exchange is normal; a name that never settles is refused.
const OPEN_ATTEMPTS: usize = 16;

/// Open the regular file at `path` when it lies under one of `roots`.
pub fn open(path: &Path, roots: &[PathBuf]) -> Result<AllowedFile, FileRefusal> {
    for _ in 0..OPEN_ATTEMPTS {
        let resolved = resolve(path, roots)?;
        if !resolved.is_file() {
            return Err(FileRefusal::Missing);
        }
        let opened = AllowedFile {
            file: File::open(&resolved).map_err(|_| FileRefusal::Missing)?,
            path: resolved,
        };
        if opened.is_still_named() {
            return Ok(opened);
        }
    }
    Err(FileRefusal::Outside)
}

#[cfg(unix)]
fn same_file(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (file.metadata(), std::fs::symlink_metadata(path)) {
        (Ok(opened), Ok(named)) => (opened.dev(), opened.ino()) == (named.dev(), named.ino()),
        _ => false,
    }
}

/// Without a file identity in the standard library the resolved path alone decides.
#[cfg(not(unix))]
fn same_file(_: &File, path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("medulla-allowed-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::create_dir_all(dir.join("out")).unwrap();
        std::fs::write(dir.join("in/a"), b"a").unwrap();
        std::fs::write(dir.join("out/b"), b"b").unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R015.2.2.3
    #[test]
    fn only_a_file_under_an_allowed_folder_opens() {
        let dir = folder("open");
        let roots = [dir.join("in")];
        assert_eq!(
            open(&dir.join("in/a"), &roots).unwrap().path,
            dir.join("in/a")
        );
        for (path, refusal) in [
            ("out/b", FileRefusal::Outside),
            ("in/../out/b", FileRefusal::Outside),
            ("in/none", FileRefusal::Missing),
            ("in/none/below", FileRefusal::Missing),
            ("out/none", FileRefusal::Outside),
            ("in/../out/none", FileRefusal::Outside),
            ("none/none", FileRefusal::Outside),
            ("in/%61", FileRefusal::Missing),
            ("in", FileRefusal::Missing),
        ] {
            assert_eq!(
                open(&dir.join(path), &roots).unwrap_err(),
                refusal,
                "{path}"
            );
        }
        assert_eq!(
            open(&dir.join("in/a"), &[]).unwrap_err(),
            FileRefusal::Outside
        );
        let text = FileRefusal::Outside.text(FOREIGN_SQLITE_ALLOWED_ROOTS);
        assert_eq!(text, "source file is outside foreign.sqlite.allowed_roots");
        std::fs::remove_dir_all(dir).unwrap();
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R015.2.2.3
    #[cfg(unix)]
    #[test]
    fn a_link_out_and_an_exchanged_name_are_refused() {
        use std::os::unix::fs::symlink;
        let dir = folder("links");
        let roots = [dir.join("in")];
        symlink(dir.join("out/b"), dir.join("in/link")).unwrap();
        symlink(dir.join("out"), dir.join("in/folder")).unwrap();
        symlink(dir.join("out/none"), dir.join("in/dangling")).unwrap();
        for path in [
            "in/link",
            "in/folder/b",
            "in/folder/none",
            "in/dangling",
            "in/dangling/below",
        ] {
            assert_eq!(
                open(&dir.join(path), &roots).unwrap_err(),
                FileRefusal::Outside
            );
        }
        // The name is exchanged after the file was opened: by a link, then by another file.
        let opened = open(&dir.join("in/a"), &roots).unwrap();
        assert!(opened.is_still_named());
        std::fs::remove_file(dir.join("in/a")).unwrap();
        symlink(dir.join("out/b"), dir.join("in/a")).unwrap();
        assert!(!opened.is_still_named());
        std::fs::remove_file(dir.join("in/a")).unwrap();
        std::fs::write(dir.join("in/a"), b"another").unwrap();
        assert!(!opened.is_still_named());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
