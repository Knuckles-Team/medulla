//! The canonical MessagePack form of a payload, written without a value tree.
//!
//! The bytes equal `rmp_serde::to_vec_named(&canonical_value_of(value))`: the JSON data model with
//! every map sorted by key at every depth, and a byte string as an array of its numbers. The value
//! tree of that expression takes 32 bytes and more for each payload byte; this writer keeps the
//! encoded bytes only. Stored digests depend on this form, so it can not change.

use serde::ser::{self, Serialize, Serializer};
use serde_json::{Error, Value};

/// The canonical MessagePack bytes of `value`.
pub(super) fn canonical_msgpack<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    value
        .serialize(Writer { out: &mut out })
        .map_err(|error| error.to_string())?;
    Ok(out)
}

struct Writer<'a> {
    out: &'a mut Vec<u8>,
}

fn header(len: usize, fix: u8, wide: u8) -> Result<Vec<u8>, Error> {
    let len = u32::try_from(len).map_err(ser::Error::custom)?;
    Ok(match (u8::try_from(len), u16::try_from(len)) {
        (Ok(len), _) if len < 16 => vec![fix | len],
        (_, Ok(len)) => [&[wide][..], &len.to_be_bytes()].concat(),
        _ => [&[wide + 1][..], &len.to_be_bytes()].concat(),
    })
}

fn array_header(len: usize) -> Result<Vec<u8>, Error> {
    header(len, 0x90, 0xdc)
}

fn map_header(len: usize) -> Result<Vec<u8>, Error> {
    header(len, 0x80, 0xde)
}

fn encode<T: Serialize + ?Sized>(out: &mut Vec<u8>, value: &T) -> Result<(), Error> {
    rmp_serde::encode::write(out, value).map_err(ser::Error::custom)
}

/// The text that `serde_json` gives `key` in a value map.
fn key_text<T: Serialize + ?Sized>(key: &T) -> Result<String, Error> {
    let mut map = serde_json::value::Serializer.serialize_map(Some(1))?;
    ser::SerializeMap::serialize_entry(&mut map, key, &())?;
    match ser::SerializeMap::end(map)? {
        Value::Object(map) => map.into_iter().next().map(|(key, _)| key),
        _ => None,
    }
    .ok_or_else(|| ser::Error::custom("a map key has no text"))
}

impl<'a> Writer<'a> {
    /// A scalar takes the number and null rules of a `serde_json` value.
    fn scalar(self, value: Result<Value, Error>) -> Result<(), Error> {
        encode(self.out, &value?)
    }

    fn array(self, len: Option<usize>) -> Result<ArrayWriter<'a>, Error> {
        let declared = len.unwrap_or(0);
        let header = array_header(declared)?;
        let start = self.out.len();
        self.out.extend_from_slice(&header);
        Ok(ArrayWriter {
            out: self.out,
            start,
            header: header.len(),
            declared,
            items: 0,
        })
    }

    fn map(self) -> MapWriter<'a> {
        MapWriter {
            out: self.out,
            key: None,
            entries: Vec::new(),
        }
    }

    /// The one-entry map of an enum variant with content; its value follows.
    fn variant(self, name: &str) -> Result<Self, Error> {
        self.out.extend_from_slice(&map_header(1)?);
        encode(self.out, name)?;
        Ok(self)
    }
}

struct ArrayWriter<'a> {
    out: &'a mut Vec<u8>,
    start: usize,
    header: usize,
    declared: usize,
    items: usize,
}

impl ArrayWriter<'_> {
    fn item<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.items += 1;
        value.serialize(Writer { out: self.out })
    }

    fn finish(self) -> Result<(), Error> {
        if self.items != self.declared {
            let header = array_header(self.items)?;
            self.out
                .splice(self.start..self.start + self.header, header);
        }
        Ok(())
    }
}

struct MapWriter<'a> {
    out: &'a mut Vec<u8>,
    key: Option<String>,
    entries: Vec<(String, Vec<u8>)>,
}

impl MapWriter<'_> {
    fn entry<T: Serialize + ?Sized>(&mut self, key: String, value: &T) -> Result<(), Error> {
        let mut out = Vec::new();
        value.serialize(Writer { out: &mut out })?;
        self.entries.push((key, out));
        Ok(())
    }

    fn finish(mut self) -> Result<(), Error> {
        // Of two entries with one key the later one stays, as in a value map.
        self.entries.reverse();
        self.entries.sort_by(|left, right| left.0.cmp(&right.0));
        self.entries.dedup_by(|later, kept| later.0 == kept.0);
        self.out.extend_from_slice(&map_header(self.entries.len())?);
        for (key, value) in self.entries {
            encode(self.out, key.as_str())?;
            self.out.extend_from_slice(&value);
        }
        Ok(())
    }
}

macro_rules! scalars {
    ($($method:ident: $kind:ty),+ $(,)?) => {
        $(fn $method(self, value: $kind) -> Result<(), Error> {
            self.scalar(serde_json::value::Serializer.$method(value))
        })+
    };
}

impl<'a> Serializer for Writer<'a> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = ArrayWriter<'a>;
    type SerializeTuple = ArrayWriter<'a>;
    type SerializeTupleStruct = ArrayWriter<'a>;
    type SerializeTupleVariant = ArrayWriter<'a>;
    type SerializeMap = MapWriter<'a>;
    type SerializeStruct = MapWriter<'a>;
    type SerializeStructVariant = MapWriter<'a>;

    scalars! {
        serialize_bool: bool, serialize_char: char, serialize_f32: f32, serialize_f64: f64,
        serialize_i8: i8, serialize_i16: i16, serialize_i32: i32, serialize_i64: i64,
        serialize_i128: i128, serialize_u8: u8, serialize_u16: u16, serialize_u32: u32,
        serialize_u64: u64, serialize_u128: u128,
    }

    fn serialize_str(self, value: &str) -> Result<(), Error> {
        encode(self.out, value)
    }

    fn serialize_bytes(self, value: &[u8]) -> Result<(), Error> {
        self.out.extend_from_slice(&array_header(value.len())?);
        let wide = value.iter().filter(|byte| **byte > 0x7f).count();
        self.out.reserve(value.len() + wide);
        for byte in value {
            if *byte > 0x7f {
                self.out.push(0xcc);
            }
            self.out.push(*byte);
        }
        Ok(())
    }

    fn serialize_none(self) -> Result<(), Error> {
        self.serialize_unit()
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), Error> {
        encode(self.out, &())
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), Error> {
        self.serialize_unit()
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
    ) -> Result<(), Error> {
        self.serialize_str(variant)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        value.serialize(self.variant(variant)?)
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<ArrayWriter<'a>, Error> {
        self.array(len)
    }

    fn serialize_tuple(self, len: usize) -> Result<ArrayWriter<'a>, Error> {
        self.array(Some(len))
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<ArrayWriter<'a>, Error> {
        self.array(Some(len))
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<ArrayWriter<'a>, Error> {
        self.variant(variant)?.array(Some(len))
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<MapWriter<'a>, Error> {
        Ok(self.map())
    }

    fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<MapWriter<'a>, Error> {
        Ok(self.map())
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<MapWriter<'a>, Error> {
        Ok(self.variant(variant)?.map())
    }
}

macro_rules! array_items {
    ($($kind:ident: $method:ident),+ $(,)?) => {
        $(impl ser::$kind for ArrayWriter<'_> {
            type Ok = ();
            type Error = Error;

            fn $method<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
                self.item(value)
            }

            fn end(self) -> Result<(), Error> {
                self.finish()
            }
        })+
    };
}

array_items! {
    SerializeSeq: serialize_element,
    SerializeTuple: serialize_element,
    SerializeTupleStruct: serialize_field,
    SerializeTupleVariant: serialize_field,
}

macro_rules! named_fields {
    ($($kind:ident),+ $(,)?) => {
        $(impl ser::$kind for MapWriter<'_> {
            type Ok = ();
            type Error = Error;

            fn serialize_field<T: Serialize + ?Sized>(
                &mut self,
                key: &'static str,
                value: &T,
            ) -> Result<(), Error> {
                self.entry(key.to_string(), value)
            }

            fn end(self) -> Result<(), Error> {
                self.finish()
            }
        })+
    };
}

named_fields!(SerializeStruct, SerializeStructVariant);

impl ser::SerializeMap for MapWriter<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        self.key = Some(key_text(key)?);
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let key = self.key.take();
        let key = key.ok_or_else(|| <Error as ser::Error>::custom("a map value has no key"))?;
        self.entry(key, value)
    }

    fn end(self) -> Result<(), Error> {
        self.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Serialize;
    use serde_json::json;
    use std::collections::{BTreeMap, HashMap};

    #[derive(Serialize)]
    struct Unit;

    #[derive(Serialize)]
    struct Pair(u8, Option<i64>);

    #[derive(Serialize)]
    struct Wrapped(Vec<u16>);

    #[derive(Serialize)]
    enum Shape {
        Plain,
        One(Value),
        Two(i32, f32),
        Named { z: u64, a: Vec<Shape> },
    }

    #[derive(Serialize)]
    #[serde(tag = "method", content = "params")]
    enum Tagged {
        Write {
            #[serde(with = "serde_bytes")]
            rows: Vec<u8>,
            #[serde(skip_serializing_if = "Option::is_none")]
            note: Option<String>,
        },
    }

    /// Entries in the order given, one key twice, and no length known in advance.
    struct Loose;

    impl Serialize for Loose {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = ser::Serializer::serialize_map(serializer, None)?;
            for (key, value) in [("b", 1), ("a", 2), ("b", 3)] {
                ser::SerializeMap::serialize_entry(&mut map, key, &value)?;
            }
            ser::SerializeMap::end(map)
        }
    }

    fn same<T: Serialize>(name: &str, value: &T) {
        let tree = medulla_types_contract::contract::canonical_value_of(value).unwrap();
        assert_eq!(
            canonical_msgpack(value).unwrap(),
            rmp_serde::to_vec_named(&tree).unwrap(),
            "{name}"
        );
    }

    #[test]
    fn the_written_bytes_equal_the_encoded_value_tree() {
        same(
            "unsigned",
            &[0, 1, 127, 128, 255, 256, 65_535, 65_536, u64::MAX],
        );
        same(
            "signed",
            &[0, -1, -32, -33, -128, -129, -32_769, i64::MIN, i64::MAX],
        );
        same("wide", &(1_u128, -1_i128));
        same("floats", &[0.0, -0.0, 1.5, 1e300, f64::NAN, f64::INFINITY]);
        same("small float", &(0.1_f32, f32::NAN));
        same("text", &("", "é", 'c', "x".repeat(40), "y".repeat(70_000)));
        same("nothing", &((), Unit, None::<u8>, Some(true)));
        same("structs", &(Pair(200, Some(-5)), Wrapped(vec![1, 300])));
        let shapes = Shape::Named {
            z: 1,
            a: vec![
                Shape::Plain,
                Shape::One(json!({"z": [1, {"y": null, "b": 2.5}], "a": "t"})),
                Shape::Two(-7, 2.25),
            ],
        };
        same("variants", &shapes);
        same(
            "number keys",
            &BTreeMap::from([(10, "a"), (9, "b"), (-1, "c")]),
        );
        let many: HashMap<String, usize> = (0..70_000).map(|n| (format!("k{n}"), n)).collect();
        same("large map", &many);
        same("loose map", &Loose);
        same(
            "lengths",
            &[vec![1; 15], vec![1; 16], vec![1; 65_535], vec![1; 65_536]],
        );
    }

    /// Constants from another MessagePack implementation: stored digests depend on these bytes.
    #[test]
    fn the_canonical_bytes_do_not_change() {
        use crate::protocol::Method;
        use medulla_types_contract::contract::Digest256;

        let value = json!({"z": [1, {"y": null, "b": 2.5}], "n": -129, "m": 65_536, "a": "é"});
        let hex: String = canonical_msgpack(&value)
            .unwrap()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            hex,
            "84a161a2c3a9a16dce00010000a16ed1ff7fa17a920182a162cb4004000000000000a179c0"
        );
        let node = Method::AddNode {
            node_id: "n1".to_string(),
            properties_msgpack: (0..=255).collect(),
        };
        let batch = Method::BatchUpdate {
            operations_msgpack: (0..=255).cycle().take(70_000).collect(),
        };
        for (method, digest) in [
            (
                Method::GetNodes,
                "f434522b7edcaf731e855e8f1487bb28187f83bffab6d8bdd4441694ff56bdd4",
            ),
            (
                node,
                "f052dd75af89157ab13a87ccd1c775ad8116634c29fb9cada70a3e76e6c86fb8",
            ),
            (
                batch,
                "6a1394b37b5e89e6a4e3c008dc20fdc5cfe6b103f05b450c138e955e88257f7f",
            ),
        ] {
            let bytes = canonical_msgpack(&method).unwrap();
            assert_eq!(Digest256::sha256(&bytes).to_hex(), digest, "{method:?}");
        }
    }

    #[test]
    fn a_byte_string_is_an_array_of_its_numbers() {
        for len in [0, 15, 16, 65_535, 65_536] {
            let rows: Vec<u8> = (0..=255).cycle().take(len).collect();
            let note = (len == 16).then(|| "n".to_string());
            same("rows", &Tagged::Write { rows, note });
        }
    }

    #[test]
    fn a_sequence_without_a_length_gets_the_real_one() {
        struct Open(usize);
        impl Serialize for Open {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                let mut items = serializer.serialize_seq(None)?;
                for item in 0..self.0 {
                    ser::SerializeSeq::serialize_element(&mut items, &item)?;
                }
                ser::SerializeSeq::end(items)
            }
        }
        for len in [0, 3, 16, 70_000] {
            same("open", &[Open(len), Open(1)]);
        }
    }
}
