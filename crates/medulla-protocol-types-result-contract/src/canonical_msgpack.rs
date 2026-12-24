//! The canonical MessagePack form of a payload, written without a value tree.
//!
//! The bytes equal `rmp_serde::to_vec_named(&canonical_value_of(value))`: the JSON data model with
//! every map sorted by key at every depth, and a byte string as an array of its numbers. The value
//! tree of that expression takes 32 bytes and more for each payload byte; this writer keeps the
//! encoded bytes only. Stored digests depend on this form, so it can not change.

use serde::ser::{self, Serialize, Serializer};
use serde_json::{Error, Value};

/// The canonical MessagePack bytes of `value`.
pub fn canonical_msgpack<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, String> {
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
