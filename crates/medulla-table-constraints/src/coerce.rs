//! Cell coercion for `ALTER COLUMN … TYPE`: whether a stored cell already fits a new
//! column type, and the best-effort conversion of one that does not.

use medulla_tables::schema::Cell;
use medulla_tables::schema::ColumnType;
use serde_json::Value;

/// Best-effort coerce an already-stored [`Cell`] to `ty` for an `ALTER COLUMN … TYPE`
/// migration (CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog). A cell already of the target shape is kept verbatim; a
/// NULL passes through subject to `nullable`; otherwise the value is rendered into a
/// JSON value tuned for the target and run through the SAME [`Cell::coerce`] the write
/// path uses — so an incompatible value (e.g. `'abc'` → int) is rejected identically.
pub fn coerce_cell(old: &Cell, ty: ColumnType, nullable: bool) -> Result<Cell, String> {
    if matches!(old, Cell::Null) {
        return Cell::coerce(&Value::Null, ty, nullable);
    }
    if cell_matches_type(old, ty) {
        return Ok(old.clone());
    }
    let v = coercion_value(old, ty);
    Cell::coerce(&v, ty, nullable)
}

/// Whether `cell`'s stored shape already matches `ty` (so an ALTER TYPE is a no-op for
/// that cell). `Int`/`BigInt` share `Cell::Int`; `Float`/`Double` share `Cell::Float`.
fn cell_matches_type(cell: &Cell, ty: ColumnType) -> bool {
    // CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-002 — deliberately NOT extended for `Uuid`/`Numeric`/
    // `TimestampTz`/`Array`, even though they share a storage `Cell` variant with an
    // existing type (`Text`/`Float`/`Timestamp`/`Json`): those four have EXTRA
    // validation beyond their storage shape (UUID format, NUMERIC precision/scale,
    // an explicit TIMESTAMPTZ offset, a well-typed array), so an `ALTER COLUMN …
    // TYPE` onto one of them must always run the full `Cell::coerce` re-validation
    // below — treating "same storage shape" as "already valid" would silently skip
    // that check.
    matches!(
        (cell, ty),
        (Cell::Int(_), ColumnType::Int | ColumnType::BigInt)
            | (Cell::Timestamp(_), ColumnType::Timestamp)
            | (Cell::Float(_), ColumnType::Float | ColumnType::Double)
            | (Cell::Text(_), ColumnType::Text)
            | (Cell::Bool(_), ColumnType::Bool)
            | (Cell::Bytes(_), ColumnType::Bytes)
            | (Cell::Json(_), ColumnType::Json)
            | (Cell::Vector(_), ColumnType::Vector(_))
    )
}

/// Render `old` into a JSON value best-tuned for coercion into `ty` (CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog):
/// numeric text is parsed into a JSON number, integral floats become integers, booleans
/// map to 0/1, etc. Anything that cannot be represented falls back to the cell's plain
/// JSON form, so the downstream [`Cell::coerce`] produces a precise rejection error.
fn coercion_value(old: &Cell, ty: ColumnType) -> Value {
    match ty {
        ColumnType::Int | ColumnType::BigInt | ColumnType::Timestamp => {
            coercion_value_integral(old)
        }
        ColumnType::Float | ColumnType::Double => coercion_value_float(old),
        ColumnType::Bool => coercion_value_bool(old),
        ColumnType::Uuid
        | ColumnType::Numeric(_)
        | ColumnType::TimestampTz
        | ColumnType::Array(_) => old.to_typed_json(ty),
        // Text / Json / Bytes / Vector reuse the cell's plain JSON form; `Cell::coerce`
        // renders a scalar into text, parses a string into bytes, etc.
        _ => old.to_json(),
    }
}

/// A JSON number for `f`, or `Null` when the value is one JSON cannot represent
/// (NaN / infinity) — the downstream `Cell::coerce` then rejects it precisely.
fn coercion_json_f64(f: f64) -> Value {
    serde_json::Number::from_f64(f)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

/// [`coercion_value`] for an integral target (`Int` / `BigInt` / `Timestamp`).
fn coercion_value_integral(old: &Cell) -> Value {
    match old {
        Cell::Int(i) | Cell::Timestamp(i) => Value::Number((*i).into()),
        Cell::Float(f) if f.fract() == 0.0 && f.is_finite() => Value::Number((*f as i64).into()),
        Cell::Bool(b) => Value::Number((*b as i64).into()),
        Cell::Text(s) => s
            .trim()
            .parse::<i64>()
            .map(|n| Value::Number(n.into()))
            .unwrap_or_else(|_| Value::String(s.clone())),
        other => other.to_json(),
    }
}

/// [`coercion_value`] for a floating-point target (`Float` / `Double`).
fn coercion_value_float(old: &Cell) -> Value {
    match old {
        Cell::Int(i) | Cell::Timestamp(i) => coercion_json_f64(*i as f64),
        Cell::Float(f) => coercion_json_f64(*f),
        Cell::Text(s) => s
            .trim()
            .parse::<f64>()
            .map(coercion_json_f64)
            .unwrap_or_else(|_| Value::String(s.clone())),
        other => other.to_json(),
    }
}

/// [`coercion_value`] for a `Bool` target.
fn coercion_value_bool(old: &Cell) -> Value {
    match old {
        Cell::Bool(b) => Value::Bool(*b),
        Cell::Int(i) => Value::Bool(*i != 0),
        Cell::Text(s) => parse_bool_text(s)
            .map(Value::Bool)
            .unwrap_or_else(|| Value::String(s.clone())),
        other => other.to_json(),
    }
}

/// Parse the common SQL/Postgres textual boolean spellings for an ALTER-TYPE migration
/// (CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog). Returns `None` for an unrecognized spelling (→ rejected downstream).
fn parse_bool_text(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "t" | "yes" | "y" | "on" | "1" => Some(true),
        "false" | "f" | "no" | "n" | "off" | "0" => Some(false),
        _ => None,
    }
}
