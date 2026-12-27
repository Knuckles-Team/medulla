//! The lists of the policy door (MEDULLA-FEDERATED-QUERY-R706.13).

use super::*;

/// The methods that refuse when a policy binds the caller, one a line.
const REFUSED: &str = include_str!("refused_methods.txt");

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn every_method_has_one_entry() {
    let refused: Vec<&str> = REFUSED.lines().collect();
    assert!(refused.is_sorted(), "refused_methods.txt is sorted");
    let mut wrong = Vec::new();
    for name in Method::variant_names() {
        let computes = !READS_A_SERIES.contains(name)
            && medulla_capabilities::method_descriptors()
                .find(|method| method.id.as_str() == *name)
                .is_some_and(|method| COMPUTATIONS.contains(&method.policy.authz_action));
        let entries = [
            GOVERNED.contains(name),
            PLAIN_WRITES.contains(name),
            WITHOUT_ROWS.contains(name),
            computes,
            refused.contains(name),
        ];
        if entries.iter().filter(|entry| **entry).count() != 1 {
            wrong.push(*name);
        }
    }
    assert!(
        wrong.is_empty(),
        "a method belongs in exactly one list of the policy door; it is refused under a policy \
         until it is shown that it keeps the policies: {wrong:?}"
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn the_graphs_a_method_names_are_found_at_any_depth() {
    ANY_POLICY.store(true, std::sync::atomic::Ordering::Release);
    let method = Method::BeginTxn {
        graph: Some("other".to_string()),
        isolation: None,
    };
    assert!(named_graphs(&method).contains("other"));
    let batches = vec![("third", serde_bytes::ByteBuf::from(vec![0x90]))];
    let method = Method::MultiGraphBatchUpdate {
        batches_msgpack: rmp_serde::to_vec_named(&batches).unwrap(),
    };
    assert!(named_graphs(&method).contains("third"));
}

/// A template says in words which data its agent reads and writes. Nothing is read by those words,
/// so they are no graphs to ask; the request itself is judged in the graph it is sent to, by the
/// rule of a method that is not shown to keep the policies: it refuses.
// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn an_agent_template_is_judged_in_the_graph_it_is_sent_to() {
    for (name, op, id) in [
        ("AgentTemplate", "op", "template_id"),
        ("AgentLibrary", "operation", "agent_id"),
    ] {
        assert!(REFUSED.lines().any(|refused| refused == name), "{name}");
        let request = serde_json::json!({
            "method": name,
            "params": {"op": {op: "current", "tenant_id": "t", id: "x"}},
        });
        let method: Method = serde_json::from_value(request).unwrap();
        assert!(named_graphs(&method).is_empty(), "{name}");
        assert!(!without_rows(&method, name), "{name}");
        assert!(!keeps_policies(&method, name), "{name}");
    }
}

/// The functions `source` calls, one name each: every name in lower case before a parenthesis.
fn calls(source: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let code = source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default());
    for line in code {
        for (at, _) in line.match_indices('(') {
            let name = line[..at]
                .rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()
                .unwrap_or_default();
            if name.starts_with(|c: char| c.is_lowercase() || c == '_') {
                names.insert(name.to_string());
            }
        }
    }
    names
}

/// The part of `file` from `start` up to `end`.
fn part(file: &str, start: &str, end: &str) -> String {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let text = std::fs::read_to_string(crates.join(file)).unwrap();
    let (_, text) = text
        .split_once(start)
        .unwrap_or_else(|| panic!("{file} has no {start}"));
    let (part, _) = text
        .split_once(end)
        .unwrap_or_else(|| panic!("{file} has no {end}"));
    part.to_string()
}

/// What runs for a request before the door: the caller is verified, named in the request and held
/// to the scope of the method, and a write waits for its graph. A step that answers of a graph,
/// proposes or commits comes after [`Judged::of`] and takes what it gives.
// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn nothing_reads_proposes_or_writes_before_the_door() {
    const ENTRY: &str = "medulla-server-router/src/dispatch/request_boundary.rs";
    const PREAMBLE: &str =
        "medulla-server-router-arms-request-boundary/src/dispatch/request_boundary.rs";
    for (file, start, end, steps) in [
        (ENTRY, "async fn dispatch_inner(", "\n}\n", &INNER_STEPS[..]),
        (
            ENTRY,
            "async fn dispatch_authorized(",
            "\n}\n",
            &[
                "advance",
                "dispatch_admitted_request",
                "dispatch_preamble_checks",
            ],
        ),
        (
            PREAMBLE,
            "pub async fn dispatch_preamble_checks",
            "Judged::of(",
            &PREAMBLE_STEPS[..],
        ),
    ] {
        let found = calls(&part(file, start, end));
        let found: Vec<&str> = found.iter().map(String::as_str).collect();
        assert_eq!(
            found, steps,
            "the steps before the policy door in {file}, {start}"
        );
    }
}

const INNER_STEPS: [&str; 30] = [
    "admit_sandbox_agent",
    "admitted_rights",
    "agent_id",
    "as_deref",
    "auth_failure",
    "authentication_refusal",
    "cfg",
    "dispatch_authorized",
    "err",
    "has_admin_capability",
    "hop",
    "is_authenticated",
    "is_replicated_apply",
    "is_sandbox_tenant",
    "judged",
    "judged_after",
    "not",
    "of_system",
    "one_entry_for_each_use",
    "policy",
    "process",
    "reads_in_turn",
    "record_writes",
    "request_authority",
    "requires_write",
    "resolve_delegated_actor",
    "timed_read",
    "to_string",
    "with_record_writes",
    "writer_is_system",
];
// `refuse_during_import` asks the right to the graph and then only who holds its write lane.
const PREAMBLE_STEPS: [&str; 23] = [
    "as_deref",
    "cfg",
    "check",
    "check_scope_and_admin_authority",
    "compute_identity_bootstrap",
    "engine_internal_message",
    "enter_boundary",
    "err",
    "filter",
    "map_err",
    "new",
    "of",
    "policy",
    "refusal",
    "refuse_during_import",
    "stamp_bus_identity",
    "stamp_elevation_actor",
    "stamp_governed_actor",
    "stamp_identity_request",
    "stamp_work_item_actor",
    "tenant",
    "wait_for_own_graph",
    "writes_its_graph",
];

/// The names of the texts and bytes a request can hold that name no graph the door has to ask
/// about, one a line. The graph a `resource`, a `spec_msgpack` or a `request_msgpack` names is
/// asked where it is read, by `StreamingRequest::authorize_graph` and `program_score_rows`.
const OTHER_TEXTS: &str = include_str!("other_texts.txt");

/// Collects the keys of `schema` that hold a text or bytes and that the door does not look under.
fn texts(
    schema: &serde_json::Value,
    defs: &serde_json::Value,
    key: &str,
    seen: &mut BTreeSet<(String, String)>,
    found: &mut BTreeSet<String>,
) {
    use serde_json::Value;
    let Value::Object(schema) = schema else {
        return;
    };
    if names_a_graph(key) {
        return;
    }
    if let Some(name) = schema.get("$ref").and_then(Value::as_str) {
        let name = name.rsplit('/').next().unwrap();
        if seen.insert((name.to_string(), key.to_string())) {
            texts(&defs[name], defs, key, seen, found);
        }
    }
    let holds = |kind: &str| match schema.get("type") {
        Some(Value::String(own)) => own == kind,
        Some(Value::Array(own)) => own.iter().any(|own| own == kind),
        _ => false,
    };
    // A closed word and a digest name nothing.
    if holds("string")
        && !["enum", "const", "pattern"]
            .iter()
            .any(|word| schema.contains_key(*word))
    {
        found.insert(key.to_string());
    }
    let part = schema.get("items").and_then(|items| items.get("format"));
    if part.and_then(Value::as_str) == Some("uint8") {
        found.insert(format!("{key} (bytes)"));
    }
    for group in ["oneOf", "anyOf", "allOf", "prefixItems"] {
        for part in schema
            .get(group)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            texts(part, defs, key, seen, found);
        }
    }
    for one in ["items", "additionalProperties"] {
        if let Some(part) = schema.get(one) {
            texts(part, defs, key, seen, found);
        }
    }
    let fields = schema.get("properties").and_then(Value::as_object);
    for (name, field) in fields.into_iter().flatten() {
        texts(field, defs, name, seen, found);
    }
}

/// A graph a request names under another key than `graph` or `repo` would not be asked about.
// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn every_text_of_a_request_is_known_to_name_a_graph_or_not() {
    let schema = serde_json::to_value(schemars::schema_for!(Method)).unwrap();
    let mut found = BTreeSet::new();
    texts(
        &schema,
        &schema["$defs"],
        "",
        &mut BTreeSet::new(),
        &mut found,
    );
    let known: BTreeSet<String> = OTHER_TEXTS.lines().map(str::to_string).collect();
    let new: Vec<_> = found.difference(&known).collect();
    let gone: Vec<_> = known.difference(&found).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "other_texts.txt lists the texts that name no graph; one that names a graph has `graph` or \
         `repo` in its key: new {new:?}, gone {gone:?}"
    );
}
