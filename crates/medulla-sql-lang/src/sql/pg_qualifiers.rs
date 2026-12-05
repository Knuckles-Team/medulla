//! The pg_dump and ORM spellings the SQL engine reads as bare names: `pg_catalog.<fn>(..)`,
//! `OPERATOR(pg_catalog.<op>)` and `COLLATE pg_catalog.default`.

/// Rewrite schema-qualified catalog FUNCTION calls `pg_catalog.<fn>(...)` to bare
/// `<fn>(...)` (CONCEPT:MEDULLA-KG.query.route-create-view-create). DataFusion resolves scalar UDFs by bare name only, but
/// psql's `\d`/`\dt` and many ORMs qualify catalog functions with `pg_catalog.`
/// (`pg_catalog.format_type(...)`, `pg_catalog.pg_table_is_visible(...)`). The qualifier
/// is stripped ONLY when the identifier is immediately followed by `(` (a call), so
/// schema-qualified TABLE references (`pg_catalog.pg_class`, NOT followed by `(`) are
/// left intact and still resolve via the synthesized schema provider. Case-insensitive
/// on the `pg_catalog.` prefix.
const PG_CATALOG_PREFIX: &str = "pg_catalog.";

/// The end offset of the identifier in a `pg_catalog.<ident>` FUNCTION CALL starting at
/// `i` — only when that identifier is followed, past whitespace, by `(`. `None` otherwise,
/// so a `pg_catalog.<table>` reference keeps its qualifier. `lower` is `sql` lowercased.
fn pg_catalog_call_ident_end(sql: &str, lower: &str, i: usize) -> Option<usize> {
    if !lower[i..].starts_with(PG_CATALOG_PREFIX) {
        return None;
    }
    let bytes = sql.as_bytes();
    let id_start = i + PG_CATALOG_PREFIX.len();
    let mut end = id_start;
    while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
        end += 1;
    }
    if end == id_start {
        return None;
    }
    let mut paren = end;
    while paren < bytes.len() && bytes[paren].is_ascii_whitespace() {
        paren += 1;
    }
    (paren < bytes.len() && bytes[paren] == b'(').then_some(end)
}

/// `OPERATOR(pg_catalog.<op>)`, the schema-qualified operator form `pg_dump` writes: the end
/// offset of the whole form at `i` and the bare operator it names. `lower` is `sql` lowercased.
fn qualified_operator<'a>(sql: &'a str, lower: &str, i: usize) -> Option<(usize, &'a str)> {
    const OPEN: &str = "operator(pg_catalog.";
    if !lower[i..].starts_with(OPEN) {
        return None;
    }
    let body = i + OPEN.len();
    let close = body + sql[body..].find(')')?;
    let operator = sql[body..close].trim();
    (!operator.is_empty() && operator.chars().all(|c| "=<>!~*+-/%^&|@#".contains(c)))
        .then_some((close + 1, operator))
}

/// The end offset of ` COLLATE pg_catalog.default` at `i`: the default collation `pg_dump`
/// names on its pattern matches, which the engine's one collation already is.
fn default_collation_end(lower: &str, i: usize) -> Option<usize> {
    const CLAUSE: &str = "collate pg_catalog.\"default\"";
    const BARE: &str = "collate pg_catalog.default";
    [CLAUSE, BARE]
        .iter()
        .find(|clause| lower[i..].starts_with(*clause))
        .map(|clause| i + clause.len())
}

pub fn strip_pg_catalog_fn_qualifier(sql: &str) -> String {
    let lower = sql.to_ascii_lowercase();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0usize;
    while i < sql.len() {
        if let Some((end, operator)) = qualified_operator(sql, &lower, i) {
            out.push(' ');
            out.push_str(operator);
            out.push(' ');
            i = end;
            continue;
        }
        if let Some(end) = default_collation_end(&lower, i) {
            i = end;
            continue;
        }
        if let Some(end) = pg_catalog_call_ident_end(sql, &lower, i) {
            out.push_str(&sql[i + PG_CATALOG_PREFIX.len()..end]);
            i = end;
            continue;
        }
        let ch = sql[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}
