//! A live SQLite file as a foreign source (MEDULLA-UNIFIED-DATA-PLANE-R015.2.2.3).
//!
//! `ForeignSourceSpec::SqliteFile { path, table, columns }` reads one table of a SQLite
//! file in place, through the lock-free WAL snapshot reader of `medulla-sqlite-format`
//! (R015.2.2.1): the file is opened read-only and never written, so a concurrent writer
//! never sees this reader. The row id is the SQLite rowid; the exposed columns come from
//! the spec (every declared column when it lists none). Registration and every read check the
//! file and its `-wal` file against `foreign.sqlite.allowed_roots` with the same function.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use medulla_attached_source_types::allowed_files::{
    self, FileRefusal, FOREIGN_SQLITE_ALLOWED_ROOTS,
};
use medulla_exec_incremental::rowset::RowSet;
use medulla_sqlite_format::{Reader, Value};

use crate::federation::ForeignSource;
use crate::federation_opt::{ForeignRow, ForeignRows};

/// The `foreign.sqlite.busy_timeout_ms` default, used until the server installs its knob.
pub const DEFAULT_BUSY_TIMEOUT_MS: u64 = 1_000;

static BUSY_TIMEOUT_MS: AtomicU64 = AtomicU64::new(DEFAULT_BUSY_TIMEOUT_MS);

/// Install the startup-loaded `foreign.sqlite.busy_timeout_ms` knob. This crate is below
/// the server config, so the server hands the value down once at startup.
pub fn set_busy_timeout_ms(ms: u64) {
    BUSY_TIMEOUT_MS.store(ms, Ordering::Relaxed);
}

fn busy_timeout() -> Duration {
    Duration::from_millis(BUSY_TIMEOUT_MS.load(Ordering::Relaxed))
}

fn json_value(value: &Value) -> serde_json::Value {
    match value {
        Value::Null => serde_json::Value::Null,
        Value::Integer(i) => serde_json::Value::from(*i),
        Value::Real(f) => serde_json::Number::from_f64(*f)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        Value::Text(s) => serde_json::Value::String(s.clone()),
        Value::Blob(b) => serde_json::Value::String(hex::encode(b)),
    }
}

/// Typed refusal: a SQLite file, or its `-wal` file, outside `foreign.sqlite.allowed_roots`.
pub const SQLITE_FILE_DENIED: &str = "SQLITE_FILE_DENIED";

fn denied(refusal: FileRefusal) -> String {
    let text = refusal.text(FOREIGN_SQLITE_ALLOWED_ROOTS);
    format!("{SQLITE_FILE_DENIED}: {text}")
}

/// Open the SQLite file at `path` through its `-wal` file for one read. Both must lie under
/// `roots`, and the check holds for the opened files at every retry. A missing `-wal` file is
/// an empty one. The `-shm` file is never read.
pub fn open_reader(
    path: &Path,
    roots: &[PathBuf],
    busy_timeout: Duration,
) -> Result<Reader, String> {
    let main = allowed_files::resolve(path, roots).map_err(denied)?;
    let mut wal = main.clone().into_os_string();
    wal.push("-wal");
    let wal = PathBuf::from(wal);
    if allowed_files::resolve(&wal, roots) == Err(FileRefusal::Outside) {
        return Err(denied(FileRefusal::Outside));
    }
    let open = |file: &Path| {
        allowed_files::open(file, roots)
            .map(|allowed| allowed.file)
            .map_err(|refusal| match refusal {
                FileRefusal::Missing => std::io::ErrorKind::NotFound.into(),
                FileRefusal::Outside => std::io::Error::other(denied(refusal)),
            })
    };
    Reader::open_with_wal_via(&main, &wal, &open, busy_timeout).map_err(|e| e.to_string())
}

/// Read `table` of the SQLite file at `path` as foreign rows keyed by rowid. `columns`
/// names the exposed columns (empty exposes every declared column); a name the table does
/// not declare is an error, never a silent absence.
pub fn fetch(
    path: &str,
    roots: &[PathBuf],
    table: &str,
    columns: &[String],
) -> Result<ForeignRows, String> {
    let reader = open_reader(Path::new(path), roots, busy_timeout()).map_err(|e| {
        if e.starts_with(SQLITE_FILE_DENIED) {
            e
        } else {
            format!("federation: sqlite source '{table}': {e}")
        }
    })?;
    let declared: Vec<String> = reader
        .table_columns(table)
        .map_err(|e| format!("federation: sqlite source '{table}': {e}"))?
        .into_iter()
        .map(|c| c.name)
        .collect();
    let exposed: Vec<&String> = if columns.is_empty() {
        declared.iter().collect()
    } else {
        columns.iter().collect()
    };
    let mut slots = Vec::with_capacity(exposed.len());
    for name in exposed {
        let slot = declared.iter().position(|d| d == name).ok_or_else(|| {
            format!("federation: sqlite source '{table}' declares no column '{name}'")
        })?;
        slots.push((name.clone(), slot));
    }
    let rows = reader
        .scan_table_with_rowids(table)
        .map_err(|e| format!("federation: sqlite source '{table}': {e}"))?;
    Ok(ForeignRows::from_rows(rows.into_iter().map(
        |(rowid, row)| {
            ForeignRow {
                id: rowid.to_string(),
                score: None,
                columns: slots
                    .iter()
                    .map(|(name, slot)| {
                        (
                            name.clone(),
                            row.get(*slot).map_or(serde_json::Value::Null, json_value),
                        )
                    })
                    .collect::<BTreeMap<_, _>>(),
            }
        },
    )))
}

/// The [`ForeignSource`] of a `SqliteFile` spec.
pub struct SqliteFileSource<'a> {
    /// Path of the database file.
    pub path: &'a str,
    /// The table to read.
    pub table: &'a str,
    /// The exposed columns.
    pub columns: &'a [String],
}

impl ForeignSource for SqliteFileSource<'_> {
    fn fetch(&self) -> Result<RowSet, String> {
        self.fetch_columns().map(ForeignRows::into_rowset)
    }

    fn fetch_columns(&self) -> Result<ForeignRows, String> {
        let roots = allowed_files::roots(FOREIGN_SQLITE_ALLOWED_ROOTS);
        fetch(self.path, roots, self.table, self.columns)
    }
}
