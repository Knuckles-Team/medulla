//! Allocation-free MessagePack structural validation.
//!
//! A byte-length limit alone does not protect a serde decoder: a five-byte
//! `array32` header can advertise billions of elements and influence a visitor's
//! allocation before the truncated body is noticed.  This module lives in
//! `medulla-types` so both the outer RPC transport and every nested MessagePack field
//! can run the same grammar-level preflight before deserialization.

use std::fmt;

use serde::de::{DeserializeOwned, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

/// Conservative default nesting ceiling used by the native wire protocol.
pub const DEFAULT_MAX_DEPTH: usize = 64;
/// Shared ceiling for one graph property blob recovered from durable storage or a
/// nested protocol field. Individual transports may impose a smaller outer limit.
pub const MAX_PROPERTY_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_PROPERTY_ITEMS: usize = 1_000_000;

/// Resource limits for exactly one MessagePack value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgpackLimits {
    pub max_bytes: usize,
    pub max_items: usize,
    pub max_depth: usize,
}

impl MsgpackLimits {
    pub const fn new(max_bytes: usize, max_items: usize, max_depth: usize) -> Self {
        Self {
            max_bytes,
            max_items,
            max_depth,
        }
    }

    /// The limits of a row that this engine wrote, for its writer and its reader
    /// (MEDULLA-DURABLE-KERNEL-R895).
    ///
    /// A msgpack item takes at least one byte, so the byte limit is the item limit too: a
    /// writer that checks its bytes can not store a row that the reader refuses. A row nests
    /// a request payload, which the wire admits to its own full depth.
    pub const fn stored_row(max_bytes: usize) -> Self {
        Self::new(max_bytes, max_bytes, 2 * DEFAULT_MAX_DEPTH)
    }
}

/// Deliberately opaque error: callers should not reflect parser internals or
/// attacker-controlled content into logs or protocol responses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgpackValidationError;

fn take(input: &[u8], cursor: &mut usize, len: usize) -> Result<(), MsgpackValidationError> {
    *cursor = (*cursor)
        .checked_add(len)
        .filter(|end| *end <= input.len())
        .ok_or(MsgpackValidationError)?;
    Ok(())
}

fn length(input: &[u8], cursor: &mut usize, width: usize) -> Result<usize, MsgpackValidationError> {
    let start = *cursor;
    take(input, cursor, width)?;
    Ok(match width {
        1 => input[start] as usize,
        2 => u16::from_be_bytes([input[start], input[start + 1]]) as usize,
        4 => u32::from_be_bytes([
            input[start],
            input[start + 1],
            input[start + 2],
            input[start + 3],
        ]) as usize,
        _ => return Err(MsgpackValidationError),
    })
}

fn scan_collection(
    input: &[u8],
    cursor: &mut usize,
    count: usize,
    depth: usize,
    remaining_items: &mut usize,
    max_depth: usize,
) -> Result<(), MsgpackValidationError> {
    // Every encoded value consumes at least one byte. Reject impossible declared
    // lengths before looping, independently of the item budget.
    if count > input.len().saturating_sub(*cursor) || count > *remaining_items {
        return Err(MsgpackValidationError);
    }
    for _ in 0..count {
        scan_value(input, cursor, depth + 1, remaining_items, max_depth)?;
    }
    Ok(())
}

fn scan_map(
    input: &[u8],
    cursor: &mut usize,
    pairs: usize,
    depth: usize,
    remaining_items: &mut usize,
    max_depth: usize,
) -> Result<(), MsgpackValidationError> {
    let values = pairs.checked_mul(2).ok_or(MsgpackValidationError)?;
    scan_collection(input, cursor, values, depth, remaining_items, max_depth)
}

fn scan_value(
    input: &[u8],
    cursor: &mut usize,
    depth: usize,
    remaining_items: &mut usize,
    max_depth: usize,
) -> Result<(), MsgpackValidationError> {
    if depth > max_depth || *remaining_items == 0 {
        return Err(MsgpackValidationError);
    }
    *remaining_items -= 1;
    let marker = *input.get(*cursor).ok_or(MsgpackValidationError)?;
    *cursor += 1;
    match marker {
        // Positive/negative fixint, nil, and booleans have no payload.
        0x00..=0x7f | 0xc0 | 0xc2 | 0xc3 | 0xe0..=0xff => Ok(()),
        0x80..=0x8f => scan_map(
            input,
            cursor,
            (marker & 0x0f) as usize,
            depth,
            remaining_items,
            max_depth,
        ),
        0x90..=0x9f => scan_collection(
            input,
            cursor,
            (marker & 0x0f) as usize,
            depth,
            remaining_items,
            max_depth,
        ),
        0xa0..=0xbf => take(input, cursor, (marker & 0x1f) as usize),
        0xc4 | 0xd9 => {
            let len = length(input, cursor, 1)?;
            take(input, cursor, len)
        }
        0xc5 | 0xda => {
            let len = length(input, cursor, 2)?;
            take(input, cursor, len)
        }
        0xc6 | 0xdb => {
            let len = length(input, cursor, 4)?;
            take(input, cursor, len)
        }
        // ext8/ext16/ext32: one type byte followed by `len` data bytes.
        0xc7 => {
            let len = length(input, cursor, 1)?
                .checked_add(1)
                .ok_or(MsgpackValidationError)?;
            take(input, cursor, len)
        }
        0xc8 => {
            let len = length(input, cursor, 2)?
                .checked_add(1)
                .ok_or(MsgpackValidationError)?;
            take(input, cursor, len)
        }
        0xc9 => {
            let len = length(input, cursor, 4)?
                .checked_add(1)
                .ok_or(MsgpackValidationError)?;
            take(input, cursor, len)
        }
        0xca | 0xce | 0xd2 => take(input, cursor, 4),
        0xcb | 0xcf | 0xd3 => take(input, cursor, 8),
        0xcc | 0xd0 => take(input, cursor, 1),
        0xcd | 0xd1 => take(input, cursor, 2),
        // fixext payload includes the signed extension type byte.
        0xd4 => take(input, cursor, 2),
        0xd5 => take(input, cursor, 3),
        0xd6 => take(input, cursor, 5),
        0xd7 => take(input, cursor, 9),
        0xd8 => take(input, cursor, 17),
        0xdc => {
            let count = length(input, cursor, 2)?;
            scan_collection(input, cursor, count, depth, remaining_items, max_depth)
        }
        0xdd => {
            let count = length(input, cursor, 4)?;
            scan_collection(input, cursor, count, depth, remaining_items, max_depth)
        }
        0xde => {
            let count = length(input, cursor, 2)?;
            scan_map(input, cursor, count, depth, remaining_items, max_depth)
        }
        0xdf => {
            let count = length(input, cursor, 4)?;
            scan_map(input, cursor, count, depth, remaining_items, max_depth)
        }
        // 0xc1 is reserved and every OTHER marker byte is covered above, so it is
        // named explicitly instead of behind `_`: this match is exhaustive over
        // the full `u8` range (rustc proves the range patterns above plus this
        // literal cover all 256 values), which is what lets a future marker
        // byte -- there is no such thing; MessagePack's marker space is fixed --
        // or, more realistically, a typo'd/removed range above, fail to compile
        // instead of silently falling through here.
        0xc1 => Err(MsgpackValidationError),
    }
}

/// Validate exactly one complete MessagePack value without allocating.
pub fn validate_single_value(
    input: &[u8],
    limits: MsgpackLimits,
) -> Result<(), MsgpackValidationError> {
    if input.is_empty()
        || input.len() > limits.max_bytes
        || limits.max_items == 0
        || limits.max_depth == 0
    {
        return Err(MsgpackValidationError);
    }
    let mut cursor = 0usize;
    let mut remaining_items = limits.max_items;
    scan_value(
        input,
        &mut cursor,
        0,
        &mut remaining_items,
        limits.max_depth,
    )?;
    if cursor == input.len() {
        Ok(())
    } else {
        Err(MsgpackValidationError)
    }
}

/// The number of entries that the array or map at `cursor` states, and whether it is a map.
/// `None` for another value.
fn entries(input: &[u8], cursor: &mut usize) -> Option<(usize, bool)> {
    let marker = *input.get(*cursor)?;
    *cursor += 1;
    let width = match marker {
        0x80..=0x8f => return Some(((marker & 0x0f) as usize, true)),
        0x90..=0x9f => return Some(((marker & 0x0f) as usize, false)),
        0xdc | 0xde => 2,
        0xdd | 0xdf => 4,
        _ => return None,
    };
    let count = length(input, cursor, width).ok()?;
    Some((count, marker >= 0xde))
}

/// The entries of the array `input`, or the keys and values of the map `input` in turn, each as
/// its own bytes. `None` for another value, and for one that [`validate_single_value`] refuses.
/// Nothing is decoded, so what only looks at some fields of a value pays for those.
pub fn entries_of(input: &[u8], map: bool) -> Option<Vec<&[u8]>> {
    let mut cursor = 0;
    let (count, is_map) = entries(input, &mut cursor)?;
    if is_map != map || count > input.len() {
        return None;
    }
    let count = if map { count * 2 } else { count };
    let mut entries = Vec::with_capacity(count);
    let mut items = MAX_PROPERTY_ITEMS;
    for _ in 0..count {
        let start = cursor;
        scan_value(input, &mut cursor, 0, &mut items, DEFAULT_MAX_DEPTH).ok()?;
        entries.push(&input[start..cursor]);
    }
    (cursor == input.len()).then_some(entries)
}

/// The text of the string `input`; `None` for another value.
pub fn string_of(input: &[u8]) -> Option<&str> {
    let mut cursor = 1;
    let len = match *input.first()? {
        marker @ 0xa0..=0xbf => (marker & 0x1f) as usize,
        0xd9 => length(input, &mut cursor, 1).ok()?,
        0xda => length(input, &mut cursor, 2).ok()?,
        0xdb => length(input, &mut cursor, 4).ok()?,
        _ => return None,
    };
    let end = cursor.checked_add(len)?;
    (end == input.len()).then(|| std::str::from_utf8(&input[cursor..end]).ok())?
}

/// Whether `input` is what `rmp_serde::to_vec_named` gives for the JSON value it holds: every
/// length and number in its shortest form, the keys of each map in order and only once. Such
/// bytes need no decoding to be stored. `input` is one value that [`validate_single_value`]
/// accepts.
pub fn is_encoded_json(input: &[u8]) -> bool {
    let mut cursor = 0;
    encoded_json(input, &mut cursor, 0).is_some() && cursor == input.len()
}

fn encoded_json(input: &[u8], cursor: &mut usize, depth: usize) -> Option<()> {
    if depth > DEFAULT_MAX_DEPTH {
        return None;
    }
    let start = *cursor;
    let marker = *input.get(start)?;
    if matches!(marker, 0x80..=0x9f | 0xdc..=0xdf) {
        let (count, map) = entries(input, cursor)?;
        let shortest = match marker {
            0xdc | 0xde => count > 0x0f,
            0xdd | 0xdf => count > 0xffff,
            _ => true,
        };
        let mut before: Option<&str> = None;
        for _ in 0..count {
            if map {
                let at = *cursor;
                encoded_json(input, cursor, depth + 1)?;
                let key = string_of(&input[at..*cursor])?;
                if before.is_some_and(|before| before >= key) {
                    return None;
                }
                before = Some(key);
            }
            encoded_json(input, cursor, depth + 1)?;
        }
        return shortest.then_some(());
    }
    scan_value(input, cursor, 0, &mut 1, 0).ok()?;
    let value = &input[start + 1..*cursor];
    let number = || {
        value
            .iter()
            .fold(0u64, |number, byte| number << 8 | u64::from(*byte))
    };
    let shortest = match marker {
        0x00..=0x7f | 0xc0 | 0xc2 | 0xc3 | 0xe0..=0xff => true,
        0xcb => f64::from_bits(number()).is_finite(),
        0xcc => number() > 0x7f,
        0xcd => number() > 0xff,
        0xce => number() > 0xffff,
        0xcf => number() > 0xffff_ffff,
        0xd0 => i64::from(number() as u8 as i8) < -32,
        0xd1 => i64::from(number() as u16 as i16) < i64::from(i8::MIN),
        0xd2 => i64::from(number() as u32 as i32) < i64::from(i16::MIN),
        0xd3 => (number() as i64) < i64::from(i32::MIN),
        0xa0..=0xbf | 0xd9..=0xdb => {
            let text = string_of(&input[start..*cursor])?;
            match marker {
                0xd9 => text.len() > 0x1f,
                0xda => text.len() > 0xff,
                0xdb => text.len() > 0xffff,
                _ => true,
            }
        }
        // Bytes, extensions and the short float are no JSON value of this encoder.
        _ => false,
    };
    shortest.then_some(())
}

/// Encode one row that this engine stores, under the limits its reader decodes it with
/// (MEDULLA-DURABLE-KERNEL-R895). A row over them refuses here, before anything is stored.
pub fn encode_stored_row<T: Serialize + ?Sized>(
    value: &T,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let bytes = rmp_serde::to_vec_named(value).map_err(|error| error.to_string())?;
    admit_stored_row(&bytes, max_bytes)?;
    Ok(bytes)
}

/// Refuse an encoded row over the limits its reader decodes it with, for a writer with an
/// encoding of its own.
pub fn admit_stored_row(bytes: &[u8], max_bytes: usize) -> Result<(), String> {
    validate_single_value(bytes, MsgpackLimits::stored_row(max_bytes))
        .map_err(|_| stored_row_too_large(max_bytes))
}

/// The refusal of a row over the limits of [`MsgpackLimits::stored_row`].
pub fn stored_row_too_large(max_bytes: usize) -> String {
    format!(
        "ENGINE_RESOURCE_EXHAUSTED: a stored row may hold {max_bytes} bytes and {} levels; \
         nothing was written",
        MsgpackLimits::stored_row(max_bytes).max_depth
    )
}

/// Deserialize exactly one MessagePack value only after the allocation-free
/// structural preflight has accepted its byte, item, and nesting budgets.
///
/// This is the required entry point for bytes recovered from durable storage or
/// embedded in another protocol.  Those surfaces do not pass through the native
/// RPC frame validator and therefore must not call `rmp_serde::from_slice`
/// directly.  The deliberately opaque error prevents parser details or stored
/// attacker-controlled content from being reflected into logs and responses.
pub fn decode_bounded<T: DeserializeOwned>(
    input: &[u8],
    limits: MsgpackLimits,
) -> Result<T, MsgpackValidationError> {
    validate_single_value(input, limits)?;
    rmp_serde::from_slice(input).map_err(|_| MsgpackValidationError)
}

/// Decode the repository's canonical MessagePack-encoded JSON property value under
/// one allocation/depth policy. Keeping this in `medulla-types` prevents query, compute,
/// indexing, and server adapters from accidentally reintroducing unbounded serde
/// allocation hints at each property read site.
pub fn decode_property_value(input: &[u8]) -> Result<serde_json::Value, MsgpackValidationError> {
    validate_single_value(
        input,
        MsgpackLimits::new(MAX_PROPERTY_BYTES, MAX_PROPERTY_ITEMS, DEFAULT_MAX_DEPTH),
    )?;
    rmp_serde::from_slice::<UniqueJsonValue>(input)
        .map(|value| value.0)
        .map_err(|_| MsgpackValidationError)
}

/// Decode the canonical relationship label from an edge property blob.
///
/// RDF readers use this bounded, duplicate-key-safe projection when selecting
/// among parallel edge-property entries.
pub fn decode_edge_relationship(input: &[u8]) -> Option<String> {
    let value = decode_property_value(input).ok()?;
    let properties = value.as_object()?;
    properties.get("relationship")?.as_str().map(str::to_owned)
}

/// JSON-compatible MessagePack value whose map visitor rejects a repeated key at
/// every nesting level. Deserializing directly into `serde_json::Value` would make
/// duplicate maps last-write-wins, which is ambiguous for schemas, authorization
/// metadata, and graph properties.
pub struct UniqueJsonValue(pub serde_json::Value);

impl<'de> Deserialize<'de> for UniqueJsonValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(UniqueJsonVisitor)
    }
}

struct UniqueJsonVisitor;

impl<'de> Visitor<'de> for UniqueJsonVisitor {
    type Value = UniqueJsonValue;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON-compatible MessagePack value with unique map keys")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
        Ok(UniqueJsonValue(serde_json::Value::Bool(value)))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
        Ok(UniqueJsonValue(serde_json::Value::Number(value.into())))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
        Ok(UniqueJsonValue(serde_json::Value::Number(value.into())))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        serde_json::Number::from_f64(value)
            .map(serde_json::Value::Number)
            .map(UniqueJsonValue)
            .ok_or_else(|| E::custom("non-finite JSON number"))
    }

    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
        Ok(UniqueJsonValue(serde_json::Value::String(value.to_owned())))
    }

    fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
        Ok(UniqueJsonValue(serde_json::Value::String(value)))
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(UniqueJsonValue(serde_json::Value::Null))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(UniqueJsonValue(serde_json::Value::Null))
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        UniqueJsonValue::deserialize(deserializer)
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut values = Vec::with_capacity(seq.size_hint().unwrap_or(0));
        while let Some(UniqueJsonValue(value)) = seq.next_element()? {
            values.push(value);
        }
        Ok(UniqueJsonValue(serde_json::Value::Array(values)))
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut values = serde_json::Map::new();
        while let Some((key, UniqueJsonValue(value))) =
            map.next_entry::<String, UniqueJsonValue>()?
        {
            if values.insert(key, value).is_some() {
                return Err(serde::de::Error::custom("duplicate MessagePack map key"));
            }
        }
        Ok(UniqueJsonValue(serde_json::Value::Object(values)))
    }
}

/// Decode a canonical property object, rejecting valid non-map values as malformed
/// for call sites whose schema requires an object.
pub fn decode_property_object(
    input: &[u8],
) -> Result<serde_json::Map<String, serde_json::Value>, MsgpackValidationError> {
    match decode_property_value(input)? {
        serde_json::Value::Object(object) => Ok(object),
        _ => Err(MsgpackValidationError),
    }
}

/// Reserved node-property key holding `{ predicate_iri: [typed_literal, ...] }` for
/// second-and-later literal values of one predicate. The first value stays at its ordinary
/// predicate key for property-graph query compatibility. The RDF mapping writes it and the
/// lexical ranking of retrieval reads it.
pub const RDF_MULTI_VALUE_KEY: &str = "__rdf_multivalue_literals";

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(items: usize) -> MsgpackLimits {
        MsgpackLimits::new(1024, items, 8)
    }

    /// [`is_encoded_json`] says yes to exactly the bytes that come out of an encoding again.
    // spec: MEDULLA-DURABLE-KERNEL-R064.12
    #[test]
    fn encoded_json_is_what_the_encoder_gives() {
        let again = |bytes: &[u8]| {
            let value: Result<serde_json::Value, _> = rmp_serde::from_slice(bytes);
            value.is_ok_and(|value| rmp_serde::to_vec_named(&value).unwrap() == bytes)
        };
        let check = |bytes: &[u8]| {
            assert_eq!(is_encoded_json(bytes), again(bytes), "{bytes:02x?}");
        };
        // Every marker, with small and large values behind it, also inside of a map.
        for marker in 0..=u8::MAX {
            for fill in [0x00, 0x01, 0x20, 0x61, 0x7f, 0x80, 0xff] {
                let mut bytes = vec![marker];
                bytes.resize(1 + 2 * 0x10000, fill);
                let mut end = 0;
                let limits = scan_value(&bytes, &mut end, 0, &mut 1_000_000, 64);
                if limits.is_ok() {
                    check(&bytes[..end]);
                    check(&[&[0x81, 0xa1, 0x61][..], &bytes[..end]].concat());
                }
            }
        }
        for bits in 0..64 {
            let power = 1i64 << bits;
            for number in [power, power.wrapping_sub(1), power.wrapping_neg(), !power] {
                for bytes in [
                    rmp_serde::to_vec(&number).unwrap(),
                    rmp_serde::to_vec(&(number as f64)).unwrap(),
                    [&[0xd3][..], &number.to_be_bytes()].concat(),
                    [&[0xcf][..], &number.to_be_bytes()].concat(),
                    [&[0xd2][..], &(number as i32).to_be_bytes()].concat(),
                    [&[0xce][..], &(number as u32).to_be_bytes()].concat(),
                    [&[0xd1][..], &(number as i16).to_be_bytes()].concat(),
                ] {
                    check(&bytes);
                }
            }
        }
        for float in [f64::NAN, f64::INFINITY, -0.0, 0.1] {
            check(&rmp_serde::to_vec(&float).unwrap());
        }
        for keys in [["a", "b"], ["b", "a"], ["a", "a"], ["", "\u{e9}"]] {
            let entry = |key: &str| [rmp_serde::to_vec(key).unwrap(), vec![1]].concat();
            check(&[vec![0x82], entry(keys[0]), entry(keys[1])].concat());
        }
        let long = serde_json::json!({"text": "x".repeat(70_000), "list": vec![1; 70_000]});
        let long = rmp_serde::to_vec_named(&long).unwrap();
        assert!(is_encoded_json(&long));
        let fields = entries_of(&long, true).unwrap();
        assert_eq!(string_of(fields[0]), Some("list"));
        assert_eq!(entries_of(fields[1], false).unwrap().len(), 70_000);
        assert_eq!(string_of(fields[3]).unwrap().len(), 70_000);
        assert_eq!(entries_of(&long, false), None);
    }

    #[test]
    fn rejects_declared_allocation_bombs_and_truncation() {
        assert!(validate_single_value(&[0xdd, 0xff, 0xff, 0xff, 0xff], limits(1000)).is_err());
        assert!(validate_single_value(&[0xdc, 0x00, 0x02, 0xc0], limits(1000)).is_err());
        let three_nils = [0x93, 0xc0, 0xc0, 0xc0];
        assert!(validate_single_value(&three_nils, limits(3)).is_err());
        assert!(validate_single_value(&three_nils, limits(4)).is_ok());
    }

    #[test]
    fn bounds_depth_bytes_and_exact_framing() {
        let nested = [0x91, 0x91, 0x91, 0x91, 0x91, 0x91, 0x91, 0x91, 0x91, 0xc0];
        assert!(validate_single_value(&nested, limits(100)).is_err());
        assert!(validate_single_value(&[0x81, 0xa1, b'k', 0x92, 0x01, 0x02], limits(10)).is_ok());
        assert!(validate_single_value(&[0xc0, 0xc0], limits(10)).is_err());
        assert!(
            validate_single_value(&[0xa3, b'a', b'b', b'c'], MsgpackLimits::new(3, 2, 2)).is_err()
        );
    }

    #[test]
    fn bounded_decode_rejects_declared_collection_before_serde() {
        let allocation_bomb = [0xdd, 0xff, 0xff, 0xff, 0xff];
        assert!(decode_bounded::<Vec<serde_json::Value>>(&allocation_bomb, limits(1000)).is_err());

        let encoded = [0x92, 0x01, 0x02];
        assert_eq!(
            decode_bounded::<Vec<u8>>(&encoded, limits(3)).unwrap(),
            vec![1, 2]
        );
    }

    #[test]
    fn property_decode_rejects_duplicate_keys_at_every_depth() {
        let duplicate_root = [0x82, 0xa1, b'a', 0x01, 0xa1, b'a', 0x02];
        assert!(decode_property_value(&duplicate_root).is_err());

        let duplicate_nested = [0x81, 0xa1, b'o', 0x82, 0xa1, b'a', 0x01, 0xa1, b'a', 0x02];
        assert!(decode_property_value(&duplicate_nested).is_err());

        let unique = [0x82, 0xa1, b'a', 0x01, 0xa1, b'b', 0x92, 0x02, 0x03];
        assert_eq!(
            decode_property_value(&unique).unwrap(),
            serde_json::json!({"a": 1, "b": [2, 3]})
        );
    }
}
