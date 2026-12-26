//! The one canonical JSON form every digest over a `serde_json::Value` uses.
//!
//! A build of `serde_json` with `preserve_order` keeps a `serde_json::Map` and a `json!{}`
//! object in INSERTION order, and plain serialization then digests the order the value was built
//! or arrived in. No shipped or test build has that feature, but one dependency that asks for it
//! would turn it on for all. A digest that promises sorted keys, or that an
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

/// `value` with every object rebuilt in sorted key order at every depth. A digest over a typed
/// struct that holds a `serde_json::Value` calls this on each such field first, so the struct
/// keeps its declared field order and the `Value` parts no longer depend on insertion order.
pub fn sorted_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_unstable_by(|left, right| left.0.cmp(right.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(key, item)| (key.clone(), sorted_value(item)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted_value).collect()),
        scalar => scalar.clone(),
    }
}

/// `value` as a [`Value`] with every object sorted at every depth: the form a digest over a typed
/// payload that embeds `serde_json::Value` fields (a method, a request) hashes, so equal
/// content digests alike whatever key order a client wrote. Struct field order is no longer
/// observable in the result; an independent client reproduces it by sorting every object.
pub fn canonical_value_of<T: serde::Serialize + ?Sized>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value)
        .map(|plain| sorted_value(&plain))
        .map_err(|error| error.to_string())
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

    #[test]
    fn sorted_value_and_canonical_value_of_sort_every_depth_and_keep_arrays() {
        let value: Value =
            serde_json::from_str(r#"{"b":[{"y":1,"x":2},3],"a":{"d":null,"c":true}}"#).unwrap();
        let sorted = sorted_value(&value);
        let keys: Vec<&String> = sorted.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["a", "b"]);
        assert_eq!(
            canonical_json(&sorted),
            r#"{"a":{"c":true,"d":null},"b":[{"x":2,"y":1},3]}"#
        );
        let typed = std::collections::BTreeMap::from([("k", value)]);
        assert_eq!(
            canonical_json(&canonical_value_of(&typed).unwrap()),
            r#"{"k":{"a":{"c":true,"d":null},"b":[{"x":2,"y":1},3]}}"#
        );
    }
}
