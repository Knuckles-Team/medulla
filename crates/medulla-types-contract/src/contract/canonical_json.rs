//! The one canonical JSON form every digest over a `serde_json::Value` uses.
//!
//! The workspace unifies `serde_json` with `preserve_order` (workspace-hack), so a
//! `serde_json::Map` and a `json!{}` object keep INSERTION order and plain serialization digests
//! the order the value was built or arrived in. A digest that promises sorted keys, or that an
//! independent client must reproduce, goes through this function instead: object keys sorted by
//! code point at every depth, compact separators `,` and `:`, non-ASCII kept as UTF-8. The
//! bytes equal Python `json.dumps(value, sort_keys=True, separators=(",", ":"),
//! ensure_ascii=False)` for every value without a non-integral float.

use serde_json::Value;

/// Append the canonical compact JSON of `value` to `out`: keys sorted at every depth.
pub fn write_canonical_json(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_unstable_by(|left, right| left.0.cmp(right.0));
            out.push('{');
            for (index, (key, item)) in entries.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                write_canonical_json(item, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out);
            }
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

/// The canonical compact JSON text of `value`: keys sorted at every depth.
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canonical_json(value, &mut out);
    out
}

/// The canonical compact JSON bytes of `value`.
pub fn canonical_json_bytes(value: &Value) -> Vec<u8> {
    canonical_json(value).into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_sort_at_every_depth_whatever_the_insertion_order() {
        let a: Value =
            serde_json::from_str(r#"{"z":1,"a":{"y":[{"d":1,"c":2}],"b":"é"}}"#).unwrap();
        let b: Value =
            serde_json::from_str(r#"{"a":{"b":"é","y":[{"c":2,"d":1}]},"z":1}"#).unwrap();
        let expected = r#"{"a":{"b":"é","y":[{"c":2,"d":1}]},"z":1}"#;
        assert_eq!(canonical_json(&a), expected);
        assert_eq!(canonical_json(&b), expected);
        assert_eq!(canonical_json_bytes(&a), expected.as_bytes());
    }

    #[test]
    fn scalars_and_escapes_match_the_python_encoding() {
        let value: Value = serde_json::from_str(
            r#"{"t":true,"n":null,"i":-7,"s":"a\"b\\c\n\u0001 \u00e9 \u4e2d \ud83d\ude00"}"#,
        )
        .unwrap();
        assert_eq!(
            canonical_json(&value),
            "{\"i\":-7,\"n\":null,\"s\":\"a\\\"b\\\\c\\n\\u0001 é 中 😀\",\"t\":true}"
        );
    }
}
