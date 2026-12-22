//! The canonical digest form of every wire method (MEDULLA-DURABLE-KERNEL-R070): the bytes the
//! digest hashes equal the encoded value tree that defines them, for the schema sample of the
//! method and for random requests its decoder accepts. The seeds are fixed.

use medulla_capabilities::wire_vectors::build_vectors;
use medulla_protocol_types::mutation_batch::canonical_method_bytes_for_test;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::protocol_fixtures::method_bodies::typed_samples;
use serde_json::{json, Map, Value};

const ROUNDS: u64 = 4;
const INTEGERS: [u64; 11] = [
    0,
    1,
    127,
    128,
    255,
    256,
    65_535,
    65_536,
    u32::MAX as u64,
    1 << 40,
    u64::MAX,
];
const NEGATIVES: [i64; 6] = [-1, -32, -33, -129, -32_769, i64::MIN];
const FLOATS: [f64; 5] = [0.1, -2.5, 1e300, 1e-7, 3.0];

struct Random(u64);

impl Random {
    /// One step of SplitMix64.
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    fn number(&mut self) -> Value {
        match self.below(4) {
            0 => json!(INTEGERS[self.below(INTEGERS.len())]),
            1 => json!(NEGATIVES[self.below(NEGATIVES.len())]),
            2 => json!(FLOATS[self.below(FLOATS.len())]),
            _ => {
                let shift = self.below(64);
                json!(self.next() >> shift)
            }
        }
    }

    fn text(&mut self) -> String {
        const LETTERS: [char; 8] = ['a', 'Z', '0', '_', ' ', '"', 'é', '😀'];
        let len = [0, 1, 7, 31, 32, 255, 256][self.below(7)];
        (0..len)
            .map(|_| LETTERS[self.below(LETTERS.len())])
            .collect()
    }

    fn tree(&mut self, depth: usize) -> Value {
        match self.below(if depth == 0 { 4 } else { 6 }) {
            0 => Value::Null,
            1 => json!(self.below(2) == 0),
            2 => self.number(),
            3 => Value::String(self.text()),
            4 => (0..self.below(20)).map(|_| self.tree(depth - 1)).collect(),
            _ => Value::Object(self.object(depth - 1)),
        }
    }

    fn object(&mut self, depth: usize) -> Map<String, Value> {
        (0..self.below(20))
            .map(|_| (self.text(), self.tree(depth)))
            .collect()
    }

    /// Another value of the same JSON kind as `old`; anything for a null.
    fn another(&mut self, old: &Value) -> Value {
        match old {
            Value::Null => self.tree(2),
            Value::Bool(value) => json!(!value),
            Value::Number(_) => self.number(),
            Value::String(_) => Value::String(self.text()),
            Value::Array(items) if items.is_empty() => (0..self.below(300))
                .map(|_| json!(self.below(256)))
                .collect(),
            Value::Array(items) => (0..self.below(40))
                .map(|_| items[self.below(items.len())].clone())
                .collect(),
            Value::Object(entries) => {
                let mut entries = entries.clone();
                entries.extend(self.object(2));
                Value::Object(entries)
            }
        }
    }
}

fn pointers(value: &Value, at: String, found: &mut Vec<String>) {
    match value {
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                pointers(item, format!("{at}/{index}"), found);
            }
        }
        Value::Object(entries) => {
            for (key, item) in entries {
                let key = key.replace('~', "~0").replace('/', "~1");
                pointers(item, format!("{at}/{key}"), found);
            }
        }
        _ => {}
    }
    found.push(at);
}

/// Replace each part of the parameters that the decoder accepts in another form. Returns the
/// number of replaced parts.
fn vary(request: &mut Value, random: &mut Random) -> usize {
    let mut parts = Vec::new();
    if let Some(params) = request.get("params") {
        pointers(params, "/params".to_string(), &mut parts);
    }
    let mut replaced = 0;
    for part in parts {
        // An earlier replacement can have removed this part.
        let Some(other) = request.pointer(&part).map(|old| random.another(old)) else {
            continue;
        };
        let mut trial = request.clone();
        *trial.pointer_mut(&part).expect("the part is there") = other;
        if serde_json::from_value::<Method>(trial.clone()).is_ok() {
            *request = trial;
            replaced += 1;
        }
    }
    replaced
}

fn check(name: &str, method: &Method) {
    let (written, defined) = canonical_method_bytes_for_test(method).expect("the method encodes");
    assert!(written == defined, "{name}: the canonical bytes differ");
}

#[test]
fn the_canonical_bytes_of_every_method_equal_its_encoded_value_tree() {
    for (name, method) in typed_samples() {
        check(name, &method);
    }
    let vectors = build_vectors().unwrap_or_else(|failures| panic!("{}", failures.join("\n")));
    let (mut methods, mut replaced) = (0, 0);
    for row in vectors.values().flatten() {
        let name = row["method"].as_str().expect("a method name");
        methods += 1;
        for seed in 0..ROUNDS {
            let mut request = row["request"].clone();
            let mut random = Random((seed << 32) | methods as u64);
            if seed > 0 {
                replaced += vary(&mut request, &mut random);
            }
            let method: Method = serde_json::from_value(request).expect("the request decodes");
            check(name, &method);
        }
    }
    assert!(
        replaced > methods,
        "{replaced} replaced parts for {methods} methods"
    );
}
