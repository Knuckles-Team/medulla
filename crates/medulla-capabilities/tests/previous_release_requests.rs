//! A client of the previous release signs the request as its own types encode it. The engine
//! checks the signature over its own encoding, so both must give the same bytes
//! (MEDULLA-CONTRACT-R081.3).
//!
//! The fixture holds requests the released client accepts, with the digest of the body it
//! signed. It is a record of that release: no build of this tree can write it.

use std::collections::BTreeSet;

use medulla_method_contract::contract::Digest256;
use medulla_protocol_types::protocol::Method;
use serde_json::{json, Value};

const REQUESTS: &str = include_str!("../../../tests/fixtures/previous_release/requests.json");

/// The requests of the previous release this engine refuses, with the field its refusal is
/// about. The release notes name each of them.
const REFUSED: [(&str, &str); 7] = [
    ("AgentTemplate", "instantiated_from"),
    ("AnalyticsJob", "stage"),
    ("ApplyChangeEnvelope", "outbox_digest"),
    ("ConnectorPack", "uris"),
    ("DecisionLog", "decision"),
    ("EncodeDocument", "space"),
    ("PolicyEvolution", "baseline_version_id"),
];

fn rows() -> Vec<Value> {
    let fixture: Value = serde_json::from_str(REQUESTS).expect("the fixture is JSON");
    fixture["rows"].as_array().expect("rows").clone()
}

fn request(row: &Value) -> Value {
    let mut request = json!({ "method": row["method"] });
    if let Some(params) = row.get("params") {
        request["params"] = params.clone();
    }
    request
}

// spec: MEDULLA-CONTRACT-R081.3
#[test]
fn a_request_of_the_previous_release_has_the_same_signed_body() {
    let (mut changed, mut refused) = (Vec::new(), BTreeSet::new());
    for row in rows() {
        let name = row["method"].as_str().expect("method");
        match serde_json::from_value::<Method>(request(&row)) {
            Ok(method) => {
                let body = method.canonical_body_bytes();
                if row["body_sha256"].as_str() != Some(Digest256::sha256(&body).to_hex().as_str()) {
                    changed.push(format!(
                        "{name}: {}",
                        serde_json::to_string(&method).expect("encodes")
                    ));
                }
            }
            Err(error) => {
                let error = error.to_string();
                let known = REFUSED.iter().find(|(method, field)| {
                    *method == name && error.contains(&format!("`{field}`"))
                });
                match known {
                    Some(entry) => {
                        refused.insert(*entry);
                    }
                    None => changed.push(format!("{name}: {error}")),
                }
            }
        }
    }
    assert!(
        changed.is_empty(),
        "{} request(s) of the previous release no longer verify:\n{}",
        changed.len(),
        changed.join("\n")
    );
    assert_eq!(
        refused,
        REFUSED.into_iter().collect(),
        "the named list is exact"
    );
}

// spec: MEDULLA-CONTRACT-R081.3
#[test]
fn the_fixture_reaches_every_repaired_field() {
    let methods: BTreeSet<String> = rows()
        .iter()
        .filter_map(|row| row["method"].as_str().map(str::to_string))
        .collect();
    for method in [
        "AcquireCapacity",
        "AddTriples",
        "BrokerAck",
        "BrokerAckTag",
        "Consolidate",
        "ForeignReadOpen",
        "IcvConfigure",
        "IndexRepository",
        "RegisterForeignSource",
        "SyncMemorySnapshot",
        "UnifiedQuery",
        "Usage",
    ] {
        assert!(methods.contains(method), "{method} has no row");
    }
    assert!(rows().len() > 600);
}

/// Every form a method is kept or sent in gives the method back: the named MessagePack of the
/// wire, the log and the stored rows, and JSON.
fn assert_round_trip(method: &Method, context: &str) {
    let expected = serde_json::to_value(method).expect("encodes");
    let named = rmp_serde::to_vec_named(method).expect("encodes");
    let from_named: Method = rmp_serde::from_slice(&named).expect(context);
    assert_eq!(
        serde_json::to_value(&from_named).unwrap(),
        expected,
        "{context}"
    );
    assert_eq!(named, method.canonical_body_bytes(), "{context}");
    let text = serde_json::to_vec(method).expect("encodes");
    let from_text: Method = serde_json::from_slice(&text).expect(context);
    assert_eq!(
        serde_json::to_value(&from_text).unwrap(),
        expected,
        "{context}"
    );
}

// spec: MEDULLA-CONTRACT-R081.3
#[test]
fn a_request_without_the_new_fields_survives_every_stored_form() {
    for row in rows() {
        if let Ok(method) = serde_json::from_value::<Method>(request(&row)) {
            assert_round_trip(&method, row["method"].as_str().expect("method"));
        }
    }
}

// spec: MEDULLA-CONTRACT-R081.3
#[test]
fn a_positional_request_is_read_right_or_does_not_verify() {
    for row in rows() {
        let Ok(method) = serde_json::from_value::<Method>(request(&row)) else {
            continue;
        };
        let positional = rmp_serde::to_vec(&method).expect("encodes");
        if let Ok(read) = rmp_serde::from_slice::<Method>(&positional) {
            let same =
                serde_json::to_value(&read).unwrap() == serde_json::to_value(&method).unwrap();
            let verifies = read.canonical_body_bytes() == method.canonical_body_bytes();
            assert_eq!(same, verifies, "{}", row["method"]);
        }
    }
}

/// The first request of `method` in the fixture that has `pointer`.
fn sample(method: &str, pointer: &str) -> Value {
    rows()
        .iter()
        .filter(|row| row["method"] == method)
        .map(request)
        .find(|request| request.pointer(pointer).is_some_and(Value::is_object))
        .unwrap_or_else(|| panic!("no {method} row holds {pointer}"))
}

// spec: MEDULLA-CONTRACT-R081.3
#[test]
fn a_new_field_with_a_value_is_sent_and_kept() {
    let source = "/params/source/Api/capabilities";
    let outcome = "/params/op/write/outcome";
    for (method, holder, field, value) in [
        (
            "UnifiedQuery",
            "/params/plan/scope",
            "tenant_reach",
            json!(["t"]),
        ),
        (
            "AcquireCapacity",
            "/params/request",
            "queue_ttl_ms",
            json!(5),
        ),
        ("AddTriples", "/params", "nquads", json!("q")),
        ("AddTriples", "/params", "trig", json!("t")),
        ("IcvConfigure", "/params", "inferences", json!(true)),
        ("IndexRepository", "/params/scope", "branch", json!("b")),
        ("RegisterForeignSource", source, "raw", json!(true)),
        (
            "Usage",
            "/params/op/catalog/entries/0",
            "currency",
            json!("EUR"),
        ),
        ("Usage", "/params/op/records/0", "agent_id", json!("a")),
        ("Usage", "/params/op/records/0", "project_id", json!("p")),
        ("DecisionLog", outcome, "scorer_version", json!("v")),
        (
            "DecisionLog",
            "/params/op/write/outcome/returned/0",
            "source",
            json!("s"),
        ),
        (
            "DecisionLog",
            "/params/op/write/outcome/returned/0",
            "raw_score_ppm",
            json!(7),
        ),
        (
            "SyncMemorySnapshot",
            "/params/request",
            "doc_kind",
            json!("search_state"),
        ),
        (
            "SyncMemorySnapshot",
            "/params/request",
            "admit_receipt_digests",
            json!(["r"]),
        ),
        (
            "Consolidate",
            "/params",
            "admit_receipt_digests",
            json!(["r"]),
        ),
        ("BrokerAck", "/params", "consumer", json!("c")),
        ("SourceIngest", "/params", "full", json!(true)),
        ("ConnectorPack", "/params/op/request", "full", json!(true)),
        ("BrokerAck", "/params", "now_ms", json!(0)),
        ("BrokerAckTag", "/params", "now_ms", json!(0)),
    ] {
        let context = format!("{method}.{field}");
        let mut request = sample(method, holder);
        let without: Method = serde_json::from_value(request.clone()).expect(&context);
        let encoded = serde_json::to_value(&without).unwrap();
        assert_eq!(
            encoded.pointer(holder).unwrap().get(field),
            None,
            "{context}"
        );
        request.pointer_mut(holder).unwrap()[field] = value.clone();
        let with: Method = serde_json::from_value(request).expect(&context);
        let encoded = serde_json::to_value(&with).unwrap();
        assert_eq!(encoded.pointer(holder).unwrap()[field], value, "{context}");
        assert_round_trip(&with, &context);
    }
}
