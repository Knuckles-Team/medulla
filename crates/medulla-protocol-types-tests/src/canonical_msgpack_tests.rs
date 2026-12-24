//! Tests of `medulla_protocol_types_result_contract::canonical_msgpack`.

use medulla_protocol_types_result_contract::canonical_msgpack::*;
use serde::ser::{self, Serializer};
use serde::Serialize;
use serde_json::json;
use serde_json::Value;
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
    use medulla_protocol_types::protocol::Method;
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
