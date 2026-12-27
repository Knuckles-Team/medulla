//! Every field of a request that names a person says what the name is worth
//! (MEDULLA-IDENTITY-R760.39): a new one without a statement fails here.

use medulla_protocol_types::protocol::Method;
use std::collections::{BTreeMap, BTreeSet};

/// One line for each field, `Type.field: statement`.
const PERSON_FIELDS: &str = include_str!("person_fields.txt");

/// What a line may say of its field.
///
/// - `note`: written down or shown as the caller stated it; nothing is decided by it.
/// - `caller`: compared with the verified caller, or written over with it.
/// - `stored`: compared with the name the engine stored, or read from its store.
/// - `target`: the person or row owner the caller acts on, with the caller's own right to do so.
/// - `sealed`: part of a value the engine itself wrote and checks by its digest or signature.
/// - `other`: no person; the word means something else here.
const STATEMENTS: [&str; 6] = ["note", "caller", "stored", "target", "sealed", "other"];

/// The words of a key that names a person.
const PERSON_WORDS: [&str; 28] = [
    "actor",
    "actors",
    "agent",
    "approver",
    "approvers",
    "assignee",
    "author",
    "authors",
    "by",
    "caller",
    "decider",
    "delegate",
    "grantee",
    "grantees",
    "holder",
    "operator",
    "owner",
    "owners",
    "principal",
    "principals",
    "proposer",
    "recipient",
    "reviewer",
    "reviewers",
    "sender",
    "steward",
    "stewards",
    "user",
];

fn names_a_person(key: &str) -> bool {
    key.split('_').any(|word| PERSON_WORDS.contains(&word))
}

/// Collects `Type.field` for every field under `schema` whose key names a person.
fn fields(
    schema: &serde_json::Value,
    defs: &serde_json::Value,
    owner: &str,
    seen: &mut BTreeSet<String>,
    found: &mut BTreeSet<String>,
) {
    use serde_json::Value;
    match schema {
        Value::Array(parts) => {
            for part in parts {
                fields(part, defs, owner, seen, found);
            }
        }
        Value::Object(map) => {
            if let Some(name) = map.get("$ref").and_then(Value::as_str) {
                let name = name.rsplit('/').next().unwrap();
                if seen.insert(name.to_string()) {
                    fields(&defs[name], defs, name, seen, found);
                }
            }
            let own = map.get("properties").and_then(Value::as_object);
            // A variant of the request type is named by its tag.
            let tag = own
                .and_then(|own| own.get("method"))
                .and_then(|method| method.get("const"))
                .and_then(Value::as_str)
                .unwrap_or(owner);
            for (key, field) in own.into_iter().flatten() {
                if names_a_person(key) {
                    found.insert(format!("{tag}.{key}"));
                }
                fields(field, defs, tag, seen, found);
            }
            for (key, part) in map {
                if !["properties", "$ref", "$defs"].contains(&key.as_str()) {
                    fields(part, defs, tag, seen, found);
                }
            }
        }
        _ => {}
    }
}

// spec: MEDULLA-IDENTITY-R760.39
#[test]
fn every_person_a_request_names_has_a_statement() {
    let schema = serde_json::to_value(schemars::schema_for!(Method)).unwrap();
    let mut found = BTreeSet::new();
    fields(
        &schema,
        &schema["$defs"],
        "Method",
        &mut BTreeSet::new(),
        &mut found,
    );
    let stated: BTreeMap<&str, &str> = PERSON_FIELDS
        .lines()
        .map(|line| line.split_once(": ").expect("Type.field: statement"))
        .collect();
    let unknown: Vec<_> = stated
        .iter()
        .filter(|(_, statement)| !STATEMENTS.contains(statement))
        .collect();
    let new: Vec<_> = found
        .iter()
        .filter(|field| !stated.contains_key(field.as_str()))
        .collect();
    let gone: Vec<_> = stated
        .keys()
        .filter(|field| !found.contains(**field))
        .collect();
    assert!(
        new.is_empty() && gone.is_empty() && unknown.is_empty(),
        "person_fields.txt states what each person a request names is worth ({STATEMENTS:?}): \
         new {new:#?}, gone {gone:?}, unknown statement {unknown:?}"
    );
}
