//! A DuckDB database file as a read-only foreign source (MEDULLA-UNIFIED-DATA-PLANE-R020.2.2).
//!
//! The file is opened read-only through the `duckdb` crate, so a source read never writes it.
//! It can reach only its own content: [`open`] is the one place that opens a file, and it turns
//! off access to other files and the network and the loading of extensions, then locks the
//! configuration. The caller (`warehouse_reader`) has already checked the path against
//! `foreign.duckdb.allowed_roots`. Identifiers are quoted and every filter value is bound as a
//! parameter, never spliced into the statement.

use std::collections::BTreeMap;

use duckdb::types::Value as DuckValue;
use duckdb::{AccessMode, Config, Connection};
use medulla_catalog_source_types::allowed_files::AllowedFile;
use medulla_federation_engine::federation_opt::{
    ColumnPredicate, Comparison, ForeignRow, ForeignRows,
};

/// A typed failure of one DuckDB read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DuckdbReadError {
    /// The file or table could not be opened or read.
    Unavailable(String),
    /// A requested column is absent from the table.
    SchemaDrift(String),
}

fn quote(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

/// The refusal names the class of DuckDB's error (`IO Error`, `Permission Error`) and nothing
/// else of it: the full text can hold paths and values.
fn unavailable(error: impl std::fmt::Display) -> DuckdbReadError {
    let text = error.to_string();
    let class = text
        .split_once(':')
        .map(|(class, _)| class)
        .filter(|class| {
            class.ends_with(" Error")
                && class.len() <= 40
                && class.chars().all(|c| c.is_ascii_alphabetic() || c == ' ')
        })
        .unwrap_or("Error");
    DuckdbReadError::Unavailable(format!("duckdb could not read the source: {class}"))
}

/// The settings of every read. Without a temporary directory DuckDB writes no copy of the rows to
/// the disk: a read that does not fit into its memory is refused (MEDULLA-DURABLE-KERNEL-R959).
fn settings() -> duckdb::Result<Config> {
    Config::default()
        .access_mode(AccessMode::ReadOnly)?
        // DuckDB refuses to change this one once external access is off.
        .with("temp_directory", "")?
        .enable_external_access(false)?
        .enable_autoload_extension(false)
}

/// Open the DuckDB file read-only and closed in itself. The settings are part of the open call,
/// so no statement runs before they hold, and the locked configuration keeps them. DuckDB opens
/// the path by itself, so the path must still name the checked file afterwards.
fn open(file: &AllowedFile) -> Result<Connection, DuckdbReadError> {
    let config = settings()
        .and_then(|config| config.with("lock_configuration", "true"))
        .map_err(unavailable)?;
    let conn = Connection::open_with_flags(&file.path, config).map_err(unavailable)?;
    if file.is_still_named() {
        Ok(conn)
    } else {
        Err(unavailable("the source file was exchanged"))
    }
}

/// Split `schema.table` (or a bare `table`) into its schema and table names.
fn split_table(table: &str) -> (Option<&str>, &str) {
    match table.rsplit_once('.') {
        Some((schema, name)) => (Some(schema), name),
        None => (None, table),
    }
}

/// The types read as themselves; any other column type is read as its text rendering.
fn is_scalar(data_type: &str) -> bool {
    matches!(
        data_type,
        "BOOLEAN"
            | "TINYINT"
            | "SMALLINT"
            | "INTEGER"
            | "BIGINT"
            | "UTINYINT"
            | "USMALLINT"
            | "UINTEGER"
            | "UBIGINT"
            | "FLOAT"
            | "DOUBLE"
            | "VARCHAR"
    )
}

fn is_numeric(data_type: &str) -> bool {
    is_scalar(data_type) && data_type != "VARCHAR" && data_type != "BOOLEAN"
}

fn operator(comparison: Comparison) -> &'static str {
    match comparison {
        Comparison::Eq => "=",
        Comparison::Ne => "<>",
        Comparison::Lt => "<",
        Comparison::Le => "<=",
        Comparison::Gt => ">",
        Comparison::Ge => ">=",
    }
}

fn json_value(value: DuckValue) -> Result<serde_json::Value, DuckdbReadError> {
    Ok(match value {
        DuckValue::Null => serde_json::Value::Null,
        DuckValue::Boolean(v) => serde_json::Value::from(v),
        DuckValue::TinyInt(v) => serde_json::Value::from(v),
        DuckValue::SmallInt(v) => serde_json::Value::from(v),
        DuckValue::Int(v) => serde_json::Value::from(v),
        DuckValue::BigInt(v) => serde_json::Value::from(v),
        DuckValue::UTinyInt(v) => serde_json::Value::from(v),
        DuckValue::USmallInt(v) => serde_json::Value::from(v),
        DuckValue::UInt(v) => serde_json::Value::from(v),
        DuckValue::UBigInt(v) => serde_json::Value::from(v),
        DuckValue::Float(v) => serde_json::Number::from_f64(f64::from(v))
            .map_or(serde_json::Value::Null, serde_json::Value::Number),
        DuckValue::Double(v) => serde_json::Number::from_f64(v)
            .map_or(serde_json::Value::Null, serde_json::Value::Number),
        DuckValue::Text(v) => serde_json::Value::String(v),
        other => {
            return Err(DuckdbReadError::Unavailable(format!(
                "duckdb returned a value of an unsupported type: {}",
                other.data_type()
            )))
        }
    })
}

fn row_id(value: &serde_json::Value, ordinal: usize) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => ordinal.to_string(),
        other => other.to_string(),
    }
}

/// Read `columns` of `table` in the DuckDB `file`, keyed by the `id_column` value
/// (the row ordinal when `id_column` is empty). `filters` are pushed into the statement for
/// columns whose type holds the value; the caller's residual filter still decides rows.
pub fn fetch(
    file: &AllowedFile,
    table: &str,
    columns: &[String],
    id_column: &str,
    filters: &[ColumnPredicate],
) -> Result<ForeignRows, DuckdbReadError> {
    let conn = open(file)?;
    let (schema, name) = split_table(table);

    // The table's declared columns and types.
    let mut declared: BTreeMap<String, String> = BTreeMap::new();
    {
        let (sql, args): (&str, Vec<&str>) = match schema {
            Some(schema) => (
                "SELECT column_name, data_type FROM information_schema.columns \
                 WHERE table_name = ? AND table_schema = ?",
                vec![name, schema],
            ),
            None => (
                "SELECT column_name, data_type FROM information_schema.columns \
                 WHERE table_name = ?",
                vec![name],
            ),
        };
        let mut stmt = conn.prepare(sql).map_err(unavailable)?;
        let rows = stmt
            .query_map(duckdb::params_from_iter(args), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(unavailable)?;
        for row in rows {
            let (column, data_type) = row.map_err(unavailable)?;
            declared.insert(column, data_type);
        }
    }
    if declared.is_empty() {
        return Err(DuckdbReadError::Unavailable(format!(
            "duckdb table '{table}' does not exist"
        )));
    }
    for column in columns {
        if !declared.contains_key(column) {
            return Err(DuckdbReadError::SchemaDrift(format!(
                "duckdb table '{table}' has no column '{column}'"
            )));
        }
    }

    let select = columns
        .iter()
        .map(|column| {
            if declared.get(column).is_some_and(|t| is_scalar(t)) {
                quote(column)
            } else {
                format!("CAST({} AS VARCHAR) AS {}", quote(column), quote(column))
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let from = match schema {
        Some(schema) => format!("{}.{}", quote(schema), quote(name)),
        None => quote(name),
    };
    let mut sql = format!("SELECT {select} FROM {from}");
    let mut params: Vec<DuckValue> = Vec::new();
    let mut clauses = Vec::new();
    for filter in filters {
        let Some(data_type) = declared.get(&filter.column) else {
            continue;
        };
        let value = match &filter.value {
            serde_json::Value::String(s) if data_type == "VARCHAR" => DuckValue::Text(s.clone()),
            serde_json::Value::Number(n) if is_numeric(data_type) => match n.as_i64() {
                Some(i) => DuckValue::BigInt(i),
                None => DuckValue::Double(n.as_f64().unwrap_or(f64::NAN)),
            },
            _ => continue,
        };
        clauses.push(format!(
            "{} {} ?",
            quote(&filter.column),
            operator(filter.comparison)
        ));
        params.push(value);
    }
    if !clauses.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&clauses.join(" AND "));
    }

    let mut stmt = conn.prepare(&sql).map_err(unavailable)?;
    let mut result = stmt
        .query(duckdb::params_from_iter(params.iter()))
        .map_err(unavailable)?;
    let mut rows = Vec::new();
    while let Some(row) = result.next().map_err(unavailable)? {
        let mut values = BTreeMap::new();
        for (index, column) in columns.iter().enumerate() {
            let value: DuckValue = row.get(index).map_err(unavailable)?;
            values.insert(column.clone(), json_value(value)?);
        }
        let id = if id_column.is_empty() {
            rows.len().to_string()
        } else {
            row_id(
                values.get(id_column).unwrap_or(&serde_json::Value::Null),
                rows.len(),
            )
        };
        rows.push(ForeignRow {
            id,
            score: None,
            columns: values,
        });
    }
    Ok(ForeignRows::from_rows(rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_catalog_source_types::allowed_files;

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R020.2.2
    #[test]
    fn an_opened_file_reaches_only_its_own_content() {
        let dir = std::env::temp_dir().join(format!("medulla-duckdb-own-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (own, second) = (dir.join("own.duckdb"), dir.join("second.duckdb"));
        for file in [&own, &second] {
            Connection::open(file)
                .unwrap()
                .execute_batch("CREATE TABLE t AS SELECT 7 AS a")
                .unwrap();
        }
        let file = allowed_files::open(&own, std::slice::from_ref(&dir)).unwrap();
        let conn = open(&file).unwrap();
        let read = || conn.query_row("SELECT a FROM t", [], |row| row.get::<_, i32>(0));
        assert_eq!(read().unwrap(), 7);
        for statement in [
            format!("ATTACH '{}' AS other (READ_ONLY)", second.display()),
            "INSTALL sqlite".to_string(),
            "LOAD sqlite".to_string(),
            "SET enable_external_access = true".to_string(),
            "SET autoload_known_extensions = true".to_string(),
            "SET autoinstall_known_extensions = true".to_string(),
            "SET lock_configuration = false".to_string(),
            format!("SET temp_directory = '{}'", dir.display()),
        ] {
            assert!(conn.execute_batch(&statement).is_err(), "{statement}");
        }
        assert_eq!(read().unwrap(), 7);
        drop(conn);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The same statement with the same memory succeeds when it may write to the disk, so it is
    /// one that needs the disk.
    // spec: MEDULLA-DURABLE-KERNEL-R959
    #[test]
    fn a_read_above_its_memory_is_refused_and_writes_no_file() {
        let folder =
            std::env::temp_dir().join(format!("medulla-duckdb-mem-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (path, disk) = (folder.join("own.duckdb"), folder.join("disk"));
        Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE t AS SELECT hash(range) AS a FROM range(4000000)")
            .unwrap();
        let read = |config: Config| {
            let config = config
                .max_memory("24MB")
                .and_then(|config| config.threads(1));
            Connection::open_with_flags(&path, config.unwrap())
                .unwrap()
                .query_row(
                    "SELECT count(*) FROM (SELECT a, row_number() OVER (ORDER BY a) AS n FROM t)",
                    [],
                    |row| row.get::<_, i64>(0),
                )
        };
        let with_disk = Config::default()
            .access_mode(AccessMode::ReadOnly)
            .and_then(|config| config.with("temp_directory", disk.to_str().unwrap()));
        assert_eq!(read(with_disk.unwrap()).unwrap(), 4_000_000);

        let refused = read(settings().unwrap()).unwrap_err();
        assert!(refused.to_string().contains("Out of Memory"), "{refused}");
        let names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|entry| *entry != disk)
            .collect();
        assert_eq!(names, [path]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R020.2.2
    #[test]
    fn a_refusal_names_the_error_class_and_no_path_or_value() {
        let refused = |text: &str| match unavailable(text) {
            DuckdbReadError::Unavailable(message) => message,
            DuckdbReadError::SchemaDrift(message) => panic!("{message}"),
        };
        assert_eq!(
            refused("Permission Error: Cannot access file \"/data/x.txt\""),
            "duckdb could not read the source: Permission Error"
        );
        assert_eq!(
            refused("/data/x.txt: a text without a class"),
            "duckdb could not read the source: Error"
        );
    }
}
