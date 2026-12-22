//! The names of the SQL owner store: its files under the persistence directory, and the row keys
//! of its trigger, sequence and statement tables. Pure functions over strings.

/// The key of one reaction: scope, write chain, event and trigger. A second
/// reaction under the same key is a duplicate.
pub fn trigger_reaction_key(
    scope: &str,
    statement_id: u64,
    event_id: &str,
    trigger: &str,
) -> String {
    format!("\0react\0{scope}\0{statement_id:020}\0{event_id}\0{trigger}")
}

/// The key of the per-scope counter that allocates write-chain ids.
pub fn trigger_statement_counter_key(scope: &str) -> String {
    format!("\0statement\0{scope}")
}

/// The physical identity every SQL table-store file is opened under.
pub const SQL_PHYSICAL_STORE: &str = "eg-query:sql-user-tables";

/// Directory, under the persistence directory, that holds every served SQL catalog file.
pub const SQL_CATALOG_DIR: &str = "sql-catalog";

/// Whether `name`, relative to the persistence directory, names a served SQL catalog file:
/// `sql-catalog/<owner digest>[.<kind>].redb`. It admits no other path component.
pub fn is_sql_catalog_file(name: &str) -> bool {
    let Some(stem) = name
        .strip_prefix(SQL_CATALOG_DIR)
        .and_then(|rest| rest.strip_prefix('/'))
        .and_then(|file| file.strip_suffix(".redb"))
    else {
        return false;
    };
    let (digest, kind) = stem.split_once('.').unwrap_or((stem, "tables"));
    digest.len() == 64
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && !kind.is_empty()
        && kind.bytes().all(|byte| byte.is_ascii_lowercase())
}

/// The sequence a `SERIAL` column of `table` allocates through
/// (MEDULLA-ENGINE-PARITY-R013.2).
pub fn serial_sequence_name(table: &str, column: &str) -> String {
    format!("{table}_{column}_seq")
}

/// The one definition of a sequence field's key in the `__sql_sequences__` table, scoped to
/// the owning tenant so two scopes never share a sequence.
pub fn sequence_row_key(scope: &str, name: &str, field: &str) -> String {
    format!("\0seq\0{scope}\0{name}\0{field}")
}
