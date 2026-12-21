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
    let bare = strip_qualifiers(sql);
    // MEDULLA-DURABLE-KERNEL-R035.2: the dump client's PostgreSQL type spellings
    // (`unnest('{…}'::oid[])`, `::oid`/`::reg*`/`::"char"` casts, `= '{…}'` array
    // comparisons) are normalized in the same pass, so a statement that classifies
    // also plans. The normalization only fires for a statement that reads the system
    // catalog, qualified or bare: an ordinary query is never rewritten, so a user's own
    // `WHERE meta = '{1,2}'` string comparison keeps its meaning.
    if reads_system_catalog(&bare) {
        return normalize_pg_dump_literals(&bare);
    }
    bare
}

/// Whether `sql` names `pg_catalog`, or reads a `pg_*` relation by its bare name (the
/// spelling `pg_dump` uses once it has cleared its search path). PostgreSQL reserves the
/// `pg_` prefix for the system, so a user relation never matches.
fn reads_system_catalog(sql: &str) -> bool {
    let lower = sql.to_ascii_lowercase();
    if lower.contains("pg_catalog") {
        return true;
    }
    let spans = quoted_spans(sql);
    ["from", "join"].iter().any(|keyword| {
        lower.match_indices(keyword).any(|(at, _)| {
            let after = &lower[at + keyword.len()..];
            let relation = after.trim_start();
            let starts_word = !lower[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
            starts_word
                && relation.len() < after.len()
                && relation.starts_with("pg_")
                && !inside_span(&spans, at)
        })
    })
}

fn strip_qualifiers(sql: &str) -> String {
    let lower = sql.to_ascii_lowercase();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0usize;
    while i < sql.len() {
        if let Some((end, operator)) = qualified_operator(sql, &lower, i) {
            // The bare operator keeps exactly one space on each side: pg_dump already
            // spaces `x OPERATOR(pg_catalog.=) y`, so a space is added only where the
            // source has none (`x OPERATOR(pg_catalog.=)y` still separates).
            if !out.ends_with(|c: char| c.is_ascii_whitespace()) {
                out.push(' ');
            }
            out.push_str(operator);
            if !sql[end..].starts_with(|c: char| c.is_ascii_whitespace()) {
                out.push(' ');
            }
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

// ── pg_dump type-dialect normalization (MEDULLA-DURABLE-KERNEL-R035.2) ─────────────

/// The pg type names the engine's planner cannot resolve: every one is a pg-only
/// spelling (`oid`, the `reg*` family, the `"char"` pseudo-type, …). A cast to one of
/// these names is dropped — the engine's catalog columns already carry the value's
/// true type, so on a column the cast is a no-op; a string literal cast to one of them
/// keeps the literal, except `oid`, whose numeric literals become bare numbers (the
/// catalog compares them against integer columns).
const PG_ONLY_CAST_TYPES: [&str; 16] = [
    "oid",
    "regclass",
    "regproc",
    "regprocedure",
    "regtype",
    "regoperator",
    "regdictionary",
    "regnamespace",
    "regcollation",
    "regconfig",
    "regrole",
    "name",
    "char",
    "int2",
    "int2vector",
    "oidvector",
];

/// The spans of every quoted run in `sql`: single-quoted string literals AND
/// double-quoted identifiers, `(start, end)` with `end` exclusive. `''`/`""` inside a
/// run is an escaped quote, not a terminator. The pass uses them to never touch text
/// inside a quoted run.
fn quoted_spans(sql: &str) -> Vec<(usize, usize)> {
    let bytes = sql.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let quote = match bytes[i] {
            b'\'' => b'\'',
            b'"' => b'"',
            _ => {
                i += 1;
                continue;
            }
        };
        let start = i;
        i += 1;
        while i < bytes.len() {
            if bytes[i] == quote {
                if i + 1 < bytes.len() && bytes[i + 1] == quote {
                    i += 2;
                    continue;
                }
                i += 1;
                break;
            }
            i += 1;
        }
        spans.push((start, i));
    }
    spans
}

/// True when byte offset `at` falls inside one of the spans.
fn inside_span(spans: &[(usize, usize)], at: usize) -> bool {
    spans.iter().any(|&(s, e)| at >= s && at < e)
}

/// The integer elements of an array literal's text: `{1,2,3}` (or a bare `1,2,3`) →
/// `Some([1, 2, 3])`. `None` when the text is not a plain integer list — a value the
/// rewrite cannot carry as an `array[…]` literal.
fn integer_list(text: &str) -> Option<Vec<i64>> {
    let trimmed = text.trim();
    let inner = trimmed
        .strip_prefix('{')
        .and_then(|t| t.strip_suffix('}'))
        .unwrap_or(trimmed);
    if inner.trim().is_empty() {
        return None;
    }
    inner
        .split(',')
        .map(|element| element.trim().parse::<i64>().ok())
        .collect()
}

/// `unnest('<integer list>'::<type>[])` → `unnest(array[<elements>])`: the dump
/// client's OID-list shape. Only the exact shape the client sends is rewritten — a
/// quoted literal argument with an optional pg-qualified type cast — so any other
/// `unnest(...)` argument (a column, as in `unnest(setconfig)`) is left for the
/// planner's native `unnest`.
fn rewrite_unnest_array_literals(sql: &str, spans: &[(usize, usize)]) -> String {
    let bytes = sql.as_bytes();
    let lower = sql.to_ascii_lowercase();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0usize;
    let mut copied_until = 0usize;
    while i < bytes.len() {
        if !lower[i..].starts_with("unnest(") || inside_span(spans, i) {
            i += 1;
            continue;
        }
        // Not a call to `unnest` when the name is a longer identifier's suffix.
        if i > 0
            && (bytes[i - 1].is_ascii_alphanumeric()
                || bytes[i - 1] == b'_'
                || bytes[i - 1] == b'"')
        {
            i += 1;
            continue;
        }
        // Scan to the matching `)`, jumping over quoted runs.
        let mut j = i + "unnest(".len();
        let mut depth = 1usize;
        while j < bytes.len() && depth > 0 {
            if let Some(&(_, end)) = spans.iter().find(|&&(s, e)| j >= s && j < e) {
                j = end;
                continue;
            }
            match bytes[j] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        if depth != 0 {
            i += 1;
            continue;
        }
        // j is past the matching `)`; the argument is sql[i + 7 .. j - 1].
        let content = &sql[i + "unnest(".len()..j - 1];
        if let Some(replacement) = unnest_content_replacement(content) {
            out.push_str(&sql[copied_until..i]);
            out.push_str(&replacement);
            copied_until = j;
            i = j;
        } else {
            i += 1;
        }
    }
    out.push_str(&sql[copied_until..]);
    out
}

/// The `unnest(...)` argument text → its `unnest(array[...])` replacement, when the
/// argument is exactly `'<integer list>'` with an optional `::[pg_catalog.]<type>[]`
/// cast and nothing else.
fn unnest_content_replacement(content: &str) -> Option<String> {
    let trimmed = content.trim();
    if trimmed.len() < 2 || !trimmed.starts_with('\'') {
        return None;
    }
    let bytes = trimmed.as_bytes();
    // The literal's closing quote: the first `'` after the opening one.
    let mut close = 1usize;
    while close < bytes.len() && bytes[close] != b'\'' {
        close += 1;
    }
    if close >= bytes.len() {
        return None;
    }
    let elements_text = &trimmed[1..close];
    let after = &trimmed[close + 1..];
    // A cast after the literal must be `::` + an optional pg_catalog qualifier + a
    // plain type name with an optional `[]` suffix.
    if !after.trim().is_empty() {
        let suffix = after.trim();
        let type_part = suffix.strip_prefix("::")?;
        let type_name = type_part
            .trim()
            .strip_prefix("pg_catalog.")
            .unwrap_or(type_part.trim())
            .trim()
            .trim_end_matches("[]")
            .trim();
        if type_name.is_empty()
            || !type_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return None;
        }
    }
    let elements = integer_list(elements_text)?;
    let joined: Vec<String> = elements.iter().map(i64::to_string).collect();
    Some(format!("unnest(array[{}])", joined.join(",")))
}

/// A `=` comparison against an array-literal-looking string (`= '{0}'`) becomes a
/// comparison against an `array[…]` literal, so it plans against a `List` catalog
/// column (`pg_policy.polroles`) instead of a type mismatch. Only the narrow shape —
/// `=`, optional whitespace, `'{digits, digits}'` — is rewritten; `= ANY(...)`, `>=`,
/// `<>` and every other operand are left alone.
fn rewrite_array_comparisons(sql: &str, spans: &[(usize, usize)]) -> String {
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0usize;
    let mut copied_until = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'=' && !matches!(bytes.get(i + 1), Some(b'=') | Some(b'>') | Some(b'<')) {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if bytes[j] == b'\'' {
                if let Some(&(_, end)) = spans.iter().find(|&&(s, _)| s == j) {
                    let literal = &sql[j + 1..end - 1];
                    if let Some(elements) = integer_list(literal) {
                        let joined: Vec<String> = elements.iter().map(i64::to_string).collect();
                        out.push_str(&sql[copied_until..j]);
                        out.push_str(&format!("array[{}]", joined.join(",")));
                        copied_until = end;
                        i = end;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out.push_str(&sql[copied_until..]);
    out
}

/// Drop every cast to a pg-only type name: `::oid`, `::pg_catalog.regclass`,
/// `::"char"`, `::oid[]`, … A numeric string literal cast to `oid` becomes the bare
/// number; every other operand keeps its value and loses the cast.
fn strip_pg_only_casts(sql: &str, spans: &[(usize, usize)]) -> String {
    let bytes = sql.as_bytes();
    let lower = sql.to_ascii_lowercase();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0usize;
    let mut copied_until = 0usize;
    while i + 1 < bytes.len() {
        if bytes[i] != b':' || bytes[i + 1] != b':' || inside_span(spans, i) {
            i += 1;
            continue;
        }
        // Parse the type name after the cast: an optional `pg_catalog.` qualifier,
        // then a bare or quoted identifier.
        let mut j = i + 2;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if lower[j..].starts_with(PG_CATALOG_PREFIX) {
            j += PG_CATALOG_PREFIX.len();
        }
        let name_start = j;
        if j < bytes.len() && bytes[j] == b'"' {
            j += 1;
            while j < bytes.len() && bytes[j] != b'"' {
                j += 1;
            }
            if j < bytes.len() {
                j += 1;
            }
        } else {
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
        }
        if j == name_start {
            i += 1;
            continue;
        }
        let type_name = sql[name_start..j].trim_matches('"').to_ascii_lowercase();
        if !PG_ONLY_CAST_TYPES.contains(&type_name.as_str()) {
            i += 1;
            continue;
        }
        // An array-type suffix (`::oid[]`) is part of the cast being dropped — the
        // `unnest(...)` rewrite already consumed the shapes that carry one inside its
        // argument, so anything still here is a bare cast to drop whole.
        let mut k = j;
        while k < bytes.len() && bytes[k].is_ascii_whitespace() {
            k += 1;
        }
        if bytes.get(k) == Some(&b'[') && bytes.get(k + 1) == Some(&b']') {
            j = k + 2;
        }
        // What precedes the cast: a string literal, or a column expression?
        let literal_span = spans.iter().rev().find(|&&(s, e)| {
            e <= i
                && sql[s..e].starts_with('\'')
                && sql[s..e].ends_with('\'')
                && sql[e..i].trim().is_empty()
        });
        match literal_span {
            Some(&(start, end)) => {
                let literal = &sql[start + 1..end - 1];
                if type_name == "oid" {
                    if let Ok(number) = literal.trim().parse::<i64>() {
                        out.push_str(&sql[copied_until..start]);
                        out.push_str(&number.to_string());
                        copied_until = j;
                        i = j;
                        continue;
                    }
                }
                // Keep the literal, drop the cast.
                out.push_str(&sql[copied_until..end]);
                copied_until = j;
                i = j;
            }
            None => {
                // Column expression: drop the cast text only.
                out.push_str(&sql[copied_until..i]);
                copied_until = j;
                i = j;
            }
        }
    }
    out.push_str(&sql[copied_until..]);
    out
}

/// `ARRAY(SELECT <expr> FROM <rest> [ORDER BY <ob>])` → `(SELECT array_agg(<expr>
/// [ORDER BY <ob>]) FROM <rest>)`: the dump client's array-subquery shape. The
/// engine's SQL planner has no array-subquery form; the aggregate subquery computes
/// the same list. A multi-element select list or a `DISTINCT` is left alone — it
/// does not appear in the dump client's corpus, and rewriting it would need grouping.
fn rewrite_array_subqueries(sql: &str, spans: &[(usize, usize)]) -> String {
    let bytes = sql.as_bytes();
    let lower = sql.to_ascii_lowercase();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0usize;
    let mut copied_until = 0usize;
    while i < bytes.len() {
        if !lower[i..].starts_with("array(") || inside_span(spans, i) {
            i += 1;
            continue;
        }
        if i > 0
            && (bytes[i - 1].is_ascii_alphanumeric()
                || bytes[i - 1] == b'_'
                || bytes[i - 1] == b'"')
        {
            i += 1;
            continue;
        }
        // The argument must be a SELECT (the array-subquery shape).
        let mut j = i + "array(".len();
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if !lower[j..].starts_with("select") {
            i += 1;
            continue;
        }
        let after_kw = j + "select".len();
        if after_kw < bytes.len()
            && (bytes[after_kw].is_ascii_alphanumeric() || bytes[after_kw] == b'_')
        {
            i += 1;
            continue;
        }
        // Scan to the matching `)`, jumping over quoted runs.
        let mut k = after_kw;
        let mut depth = 1usize;
        while k < bytes.len() && depth > 0 {
            if let Some(&(_, end)) = spans.iter().find(|&&(s, e)| k >= s && k < e) {
                k = end;
                continue;
            }
            match bytes[k] {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            k += 1;
        }
        if depth != 0 {
            i += 1;
            continue;
        }
        // k is past the matching `)`; the inner text (including the SELECT keyword)
        // is sql[j .. k - 1].
        let inner = &sql[j..k - 1];
        match array_subquery_replacement(inner) {
            Some(replacement) => {
                out.push_str(&sql[copied_until..i]);
                out.push_str(&replacement);
                copied_until = k;
                i = k;
            }
            None => i += 1,
        }
    }
    out.push_str(&sql[copied_until..]);
    out
}

/// The aggregate-subquery replacement of an `ARRAY(SELECT …)` inner text, when the
/// shape is the single-expression one the dump client writes. `None` leaves the
/// text alone.
fn array_subquery_replacement(inner: &str) -> Option<String> {
    let lower = inner.to_ascii_lowercase();
    // The select list runs to a top-level `FROM`.
    let from_at = top_level_keyword(inner, &lower, "from")?;
    let sel_part = &inner[..from_at];
    let rest = &inner[from_at..];
    let sel_trimmed = sel_part.trim();
    let expr_part = sel_trimmed["select".len()..].trim();
    // No DISTINCT, no multi-element select list.
    let expr_lower = expr_part.to_ascii_lowercase();
    if expr_lower.starts_with("distinct")
        && expr_part[8..]
            .chars()
            .next()
            .map(|c| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(true)
        || top_level_comma(expr_part).is_some()
    {
        return None;
    }
    // A trailing top-level `ORDER BY` moves inside the aggregate.
    let rest_lower = rest.to_ascii_lowercase();
    let (from_core, order_by) = match top_level_keyword(rest, &rest_lower, "order by") {
        Some(at) => (&rest[..at], Some(rest[at + "order by".len()..].trim())),
        None => (rest, None),
    };
    let order_sql = match order_by {
        Some(ob) if !ob.is_empty() => format!(" ORDER BY {ob}"),
        _ => String::new(),
    };
    // The rewrite emits one canonical shape whatever the input's casing: the
    // matched `from` keyword (`top_level_keyword` is case-insensitive, so
    // `from_core` starts at that keyword's first byte in any casing) is
    // re-spelled upper-case (MEDULLA-DURABLE-KERNEL-R035.2).
    let from_core = from_core.trim();
    let from_tail = from_core["from".len()..].trim();
    Some(format!(
        "(SELECT array_agg({expr_part}{order_sql}) FROM {from_tail})"
    ))
}

/// The offset of a top-level occurrence of `keyword` (case-insensitive, at paren
/// depth 0, outside quoted runs), or `None`. The keyword must stand alone: the
/// byte before is a delimiter and the byte after is not an identifier byte.
fn top_level_keyword(sql: &str, lower: &str, keyword: &str) -> Option<usize> {
    let spans = quoted_spans(sql);
    let bytes = sql.as_bytes();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if spans.iter().any(|&(s, e)| i >= s && i < e) {
            i += 1;
            continue;
        }
        match bytes[i] {
            b'(' => {
                depth += 1;
                i += 1;
                continue;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                i += 1;
                continue;
            }
            _ => {}
        }
        if i + keyword.len() <= bytes.len() && lower[i..].starts_with(keyword) && depth == 0 {
            let before_ok = i == 0 || {
                let c = bytes[i - 1];
                !(c.is_ascii_alphanumeric() || c == b'_' || c == b'"')
            };
            let after = i + keyword.len();
            let after_ok = after >= bytes.len()
                || !(bytes[after].is_ascii_alphanumeric() || bytes[after] == b'_');
            if before_ok && after_ok {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// The offset of the first top-level comma of `text` (paren depth 0, outside
/// quoted runs), or `None` when there is none.
fn top_level_comma(text: &str) -> Option<usize> {
    let spans = quoted_spans(text);
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if spans.iter().any(|&(s, e)| i >= s && i < e) {
            i += 1;
            continue;
        }
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// `generate_series(0, array_upper(<expr>, 1)) <alias>` → `unnest(<expr>) AS
/// <alias>(<alias>)`, and every `<expr>[<alias>]` list index → `<alias>`: the
/// dump client's publication-column-list shape. The engine's planner has no
/// generate_series over a non-literal bound; unnesting the column walks the same
/// elements, and the index reference becomes the element itself.
fn rewrite_publication_series(sql: &str, spans: &[(usize, usize)]) -> String {
    let mut aliases: Vec<String> = Vec::new();
    let rewritten = rewrite_series_calls(sql, spans, &mut aliases);
    if aliases.is_empty() {
        return rewritten;
    }
    replace_alias_indexes(&rewritten, &aliases)
}

fn rewrite_series_calls(sql: &str, spans: &[(usize, usize)], aliases: &mut Vec<String>) -> String {
    let bytes = sql.as_bytes();
    let lower = sql.to_ascii_lowercase();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0usize;
    let mut copied_until = 0usize;
    while i + "generate_series(".len() <= bytes.len() {
        if !lower[i..].starts_with("generate_series(") || inside_span(spans, i) {
            i += 1;
            continue;
        }
        if i > 0
            && (bytes[i - 1].is_ascii_alphanumeric()
                || bytes[i - 1] == b'_'
                || bytes[i - 1] == b'"')
        {
            i += 1;
            continue;
        }
        match series_call_parts(sql, &lower, i) {
            Some((expr, alias, end)) => {
                out.push_str(&sql[copied_until..i]);
                out.push_str(&format!("unnest({expr}) AS {alias}({alias})"));
                aliases.push(alias);
                copied_until = end;
                i = end;
            }
            None => i += 1,
        }
    }
    out.push_str(&sql[copied_until..]);
    out
}

/// The parts of a `generate_series(0, array_upper(<expr>, 1)) <alias>` call at
/// `start`: the list expression, the table alias, and the end offset. `None` when
/// the call is not that shape (a different bound, a nested expression, no alias).
fn series_call_parts(sql: &str, lower: &str, start: usize) -> Option<(String, String, usize)> {
    let bytes = sql.as_bytes();
    let mut j = start + "generate_series(".len();
    let skip_ws = |j: &mut usize| {
        while *j < bytes.len() && bytes[*j].is_ascii_whitespace() {
            *j += 1;
        }
    };
    skip_ws(&mut j);
    // The lower bound is 0.
    if !lower[j..].starts_with('0') {
        return None;
    }
    j += 1;
    if j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
        return None;
    }
    skip_ws(&mut j);
    if bytes.get(j) != Some(&b',') {
        return None;
    }
    j += 1;
    skip_ws(&mut j);
    // The upper bound is `array_upper(<expr>, 1)`.
    if !lower[j..].starts_with("array_upper(") {
        return None;
    }
    j += "array_upper(".len();
    skip_ws(&mut j);
    let expr_start = j;
    // The expression is a bare column path — no parens, no commas, no casts the
    // cast pass has not already removed.
    while j < bytes.len() {
        let c = bytes[j];
        if c == b',' {
            break;
        }
        if c == b'(' || c == b')' {
            return None;
        }
        if !(c.is_ascii_alphanumeric()
            || c == b'_'
            || c == b'.'
            || c == b':'
            || c == b'['
            || c == b']'
            || c.is_ascii_whitespace())
        {
            return None;
        }
        j += 1;
    }
    let expr = sql[expr_start..j].trim();
    if expr.is_empty() {
        return None;
    }
    skip_ws(&mut j);
    if bytes.get(j) != Some(&b',') {
        return None;
    }
    j += 1;
    skip_ws(&mut j);
    if !lower[j..].starts_with('1') {
        return None;
    }
    j += 1;
    if j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
        return None;
    }
    skip_ws(&mut j);
    if bytes.get(j) != Some(&b')') {
        return None;
    }
    j += 1;
    skip_ws(&mut j);
    if bytes.get(j) != Some(&b')') {
        return None;
    }
    j += 1;
    skip_ws(&mut j);
    // The table alias.
    let alias_start = j;
    if j >= bytes.len() || !(bytes[j].is_ascii_alphabetic() || bytes[j] == b'_') {
        return None;
    }
    while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
        j += 1;
    }
    let alias = sql[alias_start..j].to_string();
    Some((expr.to_string(), alias, j))
}

/// Every `<expr>[<alias>]` list index → `<alias>`, for the aliases the series
/// rewrite created.
fn replace_alias_indexes(sql: &str, aliases: &[String]) -> String {
    let spans = quoted_spans(sql);
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut i = 0usize;
    let mut copied_until = 0usize;
    'outer: while i < bytes.len() {
        if bytes[i] == b'[' && !inside_span(&spans, i) {
            for alias in aliases {
                let open = i + 1;
                if !sql[open..].starts_with(alias.as_str()) {
                    continue;
                }
                let close = open + alias.len();
                if bytes.get(close) != Some(&b']') {
                    continue;
                }
                // The indexed expression: the identifier run before `[`.
                let mut s = i;
                while s > 0
                    && (bytes[s - 1].is_ascii_alphanumeric()
                        || bytes[s - 1] == b'_'
                        || bytes[s - 1] == b'.')
                {
                    s -= 1;
                }
                if s == i {
                    continue;
                }
                out.push_str(&sql[copied_until..s]);
                out.push_str(alias);
                copied_until = close + 1;
                i = close + 1;
                continue 'outer;
            }
        }
        i += 1;
    }
    out.push_str(&sql[copied_until..]);
    out
}

/// The whole normalization: array subqueries, unnest array literals,
/// `= '{…}'` array comparisons, pg-only cast removal, and the publication-series
/// shape (MEDULLA-DURABLE-KERNEL-R035.2). Each pass recomputes the quoted spans of
/// its input, so a rewrite never desynchronizes the next pass.
fn normalize_pg_dump_literals(sql: &str) -> String {
    let spans = quoted_spans(sql);
    let with_arrays = rewrite_array_subqueries(sql, &spans);
    let spans = quoted_spans(&with_arrays);
    let with_unnest = rewrite_unnest_array_literals(&with_arrays, &spans);
    let spans = quoted_spans(&with_unnest);
    let with_comparisons = rewrite_array_comparisons(&with_unnest, &spans);
    let spans = quoted_spans(&with_comparisons);
    let with_casts = strip_pg_only_casts(&with_comparisons, &spans);
    let spans = quoted_spans(&with_casts);
    rewrite_publication_series(&with_casts, &spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    // The call-form qualifier comes off; the RELATION keeps its `pg_catalog.`
    // spelling -- the established R008.2 contract (the introspection fixture
    // reads qualified relations; `register_system_catalogs` resolves them and
    // mirrors them into `public` for bare reads).
    #[test]
    fn pg_catalog_qualifiers_still_come_off() {
        assert_eq!(
            strip_pg_catalog_fn_qualifier(
                "SELECT pg_catalog.pg_get_constraintdef(c.oid) FROM pg_catalog.pg_constraint c"
            ),
            "SELECT pg_get_constraintdef(c.oid) FROM pg_catalog.pg_constraint c"
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn a_bare_catalog_relation_loses_its_pg_only_casts() {
        assert_eq!(
            strip_pg_catalog_fn_qualifier("SELECT oid, oprcode::oid AS oprcode FROM pg_operator"),
            "SELECT oid, oprcode AS oprcode FROM pg_operator"
        );
        for own in [
            "SELECT * FROM notes WHERE meta = '{1,2}'",
            "SELECT * FROM notes WHERE meta = '{1,2}' AND body = 'read from pg_class'",
            "SELECT pg_note FROM notes WHERE meta = '{1,2}'",
        ] {
            assert_eq!(strip_pg_catalog_fn_qualifier(own), own);
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn unnest_oid_list_literal_becomes_an_array_literal() {
        assert_eq!(
            normalize_pg_dump_literals("unnest('{16415}'::pg_catalog.oid[])"),
            "unnest(array[16415])"
        );
        assert_eq!(
            normalize_pg_dump_literals("unnest('{1,2,3}'::oid[])"),
            "unnest(array[1,2,3])"
        );
        assert_eq!(
            normalize_pg_dump_literals("unnest('{1,2,3}')"),
            "unnest(array[1,2,3])"
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn unnest_of_a_column_is_left_to_the_planner() {
        assert_eq!(
            normalize_pg_dump_literals("unnest(setconfig)"),
            "unnest(setconfig)"
        );
        assert_eq!(
            normalize_pg_dump_literals("unnest(c.reloptions)"),
            "unnest(c.reloptions)"
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn pg_only_casts_on_columns_are_dropped() {
        assert_eq!(
            normalize_pg_dump_literals("t.tgfoid::pg_catalog.regproc"),
            "t.tgfoid"
        );
        assert_eq!(normalize_pg_dump_literals("x::\"char\""), "x");
        assert_eq!(
            normalize_pg_dump_literals("n.nspname::pg_catalog.regnamespace"),
            "n.nspname"
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn pg_only_casts_on_literals_are_dropped() {
        assert_eq!(normalize_pg_dump_literals("'10'::pg_catalog.oid"), "10");
        assert_eq!(
            normalize_pg_dump_literals("'pg_catalog.pg_type'::pg_catalog.regclass"),
            "'pg_catalog.pg_type'"
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn engine_type_casts_are_kept() {
        assert_eq!(
            normalize_pg_dump_literals("datconfig::text"),
            "datconfig::text"
        );
        assert_eq!(normalize_pg_dump_literals("x::int4"), "x::int4");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn array_literal_comparisons_become_array_literals() {
        assert_eq!(
            normalize_pg_dump_literals("pol.polroles = '{0}'"),
            "pol.polroles = array[0]"
        );
        assert_eq!(
            normalize_pg_dump_literals("oid = ANY(pol.polroles)"),
            "oid = ANY(pol.polroles)"
        );
        assert_eq!(normalize_pg_dump_literals("a <> '{1}'"), "a <> '{1}'");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn text_inside_literals_is_never_rewritten() {
        assert_eq!(
            normalize_pg_dump_literals("WHERE f = 'call unnest(1) and x::oid'"),
            "WHERE f = 'call unnest(1) and x::oid'"
        );
        // The literal's text is never rewritten; the `::oid` OUTSIDE the quotes is
        // a pg-only spelling and the cast pass drops it (the documented rule: a
        // non-numeric literal keeps the literal, loses the cast -- the same shape
        // as the qualified-cast case in `pg_only_casts_on_literals_are_dropped`).
        assert_eq!(
            normalize_pg_dump_literals("WHERE f = 'it''s {1}'::oid"),
            "WHERE f = 'it''s {1}'"
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn a_dump_clients_reflection_query_normalizes_end_to_end() {
        let sql = "SELECT pg_catalog.pg_get_constraintdef(c.oid) FROM pg_catalog.pg_constraint c WHERE c.conrelid = unnest('{16415}'::pg_catalog.oid[]) AND c.contype::pg_catalog.\"char\" = 'c'";
        assert_eq!(
            strip_pg_catalog_fn_qualifier(sql),
            "SELECT pg_get_constraintdef(c.oid) FROM pg_catalog.pg_constraint c WHERE c.conrelid = unnest(array[16415]) AND c.contype = 'c'"
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn array_subqueries_become_aggregate_subqueries() {
        assert_eq!(
            normalize_pg_dump_literals(
                "array_to_string(ARRAY(SELECT quote_ident(option_name) || ' ' || quote_literal(option_value) FROM pg_options_to_table(attfdwoptions) ORDER BY option_name), ', ')"
            ),
            "array_to_string((SELECT array_agg(quote_ident(option_name) || ' ' || quote_literal(option_value) ORDER BY option_name) FROM pg_options_to_table(attfdwoptions)), ', ')"
        );
        assert_eq!(
            normalize_pg_dump_literals(
                "array(select quote_literal(x) from unnest(evttags) as t(x))"
            ),
            "(SELECT array_agg(quote_literal(x)) FROM unnest(evttags) as t(x))"
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn a_multi_element_array_subquery_is_left_alone() {
        let sql = "ARRAY(SELECT a, b FROM t)";
        assert_eq!(normalize_pg_dump_literals(sql), sql);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn publication_series_shapes_become_unnest_walks() {
        let sql = "CASE WHEN pr.prattrs IS NOT NULL THEN (SELECT array_agg(attname) FROM pg_catalog.generate_series(0, pg_catalog.array_upper(pr.prattrs::pg_catalog.int2[], 1)) s, pg_catalog.pg_attribute WHERE attrelid = pr.prrelid AND attnum = prattrs[s]) ELSE NULL END";
        assert_eq!(
            strip_pg_catalog_fn_qualifier(sql),
            "CASE WHEN pr.prattrs IS NOT NULL THEN (SELECT array_agg(attname) FROM unnest(pr.prattrs) AS s(s), pg_catalog.pg_attribute WHERE attrelid = pr.prrelid AND attnum = s) ELSE NULL END"
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn other_series_shapes_are_left_alone() {
        let sql = "SELECT count(*) FROM generate_series(1, 10)";
        assert_eq!(normalize_pg_dump_literals(sql), sql);
        let sql = "SELECT count(*) FROM generate_series(0, array_upper(x, 2)) g";
        assert_eq!(normalize_pg_dump_literals(sql), sql);
    }
}
