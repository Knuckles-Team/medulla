//! spec: MEDULLA-FORMAL-VERIFICATION-R001.8
//!
//! The Rust-side binding test of the statechart -> Lean generator
//! (`scripts/export_statecharts.py`). The REAL `medulla_statechart::transition`
//! (transition.rs) is replayed over every cell of the committed relation table
//! (`formal/models/manifest.json`) that the emitted Lean models prove under
//! `formal/lean-toolchain`. A changed chart, a changed table, or a table that
//! no longer matches the generator fails here; the table is regenerated only
//! by the generator, and the drift gate re-derives it from the Rust.
//!
//! These tests need cargo. This host's cargo guard blocks cargo, so they are
//! written here and run wherever cargo is available; they are NOT a silent
//! skip — the Python bound tests (`tests/formal/test_statechart_export.py`)
//! bind the generator itself.

use medulla_statechart::{Context, EventInput, NoOpReason, StatechartDef};
use medulla_store::belief_statechart::belief_statechart_def;
use medulla_store::claim_statechart::{claim_statechart_def, research_artifact_statechart_def};
use medulla_store::feature_ledger_statechart::feature_ledger_statechart_def;
use medulla_store::loop_statechart::{
    agent_instance_statechart_def, flag_statechart_def, friction_statechart_def,
    loop_record_statechart_def, loop_statechart_def, spec_proposal_statechart_def,
};

/// The committed generator manifest — the same bytes the drift gate checks.
fn manifest() -> serde_json::Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../formal/models/manifest.json"
    );
    let text = std::fs::read_to_string(path).expect("read formal/models/manifest.json");
    serde_json::from_str(&text).expect("parse formal/models/manifest.json")
}

/// Every explicit state machine this crate declares through medulla-statechart,
/// keyed by the manifest name (the chart's declared `name` field).
fn declared_machines() -> Vec<(&'static str, StatechartDef)> {
    vec![
        ("agent_instance", agent_instance_statechart_def()),
        ("belief_ledger", belief_statechart_def()),
        ("claim", claim_statechart_def()),
        ("feature_ledger", feature_ledger_statechart_def()),
        ("friction", friction_statechart_def()),
        ("knowledge_flag", flag_statechart_def()),
        ("loop", loop_statechart_def()),
        ("loop_record", loop_record_statechart_def()),
        ("research_artifact", research_artifact_statechart_def()),
        ("spec_proposal", spec_proposal_statechart_def()),
    ]
}

fn manifest_entry<'a>(manifest: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    let machines = manifest["machines"].as_array().expect("machines array");
    machines
        .iter()
        .find(|entry| entry["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("machine '{name}' is missing from the manifest"))
}

fn json_number(value: &serde_json::Value) -> serde_json::Value {
    if let Some(signed) = value["value"].as_i64() {
        serde_json::json!(signed)
    } else {
        serde_json::json!(value["value"].as_u64().expect("payload number"))
    }
}

fn json_value(value: &serde_json::Value) -> serde_json::Value {
    match value["kind"].as_str().expect("payload kind") {
        "bool" => serde_json::json!(value["value"].as_bool().expect("bool payload")),
        "string" => serde_json::json!(value["value"].as_str().expect("string payload")),
        "number" => json_number(value),
        other => panic!("unsupported payload kind '{other}'"),
    }
}

/// The event one committed cell fires with: the cell's payload replayed as the
/// event's JSON payload (an empty probe list is the no-payload event).
fn cell_event(cell: &serde_json::Value) -> EventInput {
    let event = cell["event"].as_str().expect("cell event");
    let pairs = cell["payload"].as_array().expect("cell payload");
    if pairs.is_empty() {
        return EventInput::new(event);
    }
    let mut object = serde_json::Map::new();
    for pair in pairs {
        let key = pair[0].as_str().expect("payload key").to_string();
        object.insert(key, json_value(&pair[1]));
    }
    EventInput::with_payload(event, serde_json::Value::Object(object))
}

/// One committed cell replayed through the real transition function: the
/// engine outcome must equal the outcome the emitted Lean model proves.
fn assert_cell_matches(def: &StatechartDef, cell: &serde_json::Value) {
    let state = cell["state"].as_str().expect("cell state");
    let outcome = medulla_statechart::transition(def, state, &Context::new(), &cell_event(cell))
        .unwrap_or_else(|error| panic!("transition on '{state}' failed: {error}"));
    match cell["outcome"]["kind"].as_str().expect("outcome kind") {
        "fired" => {
            assert!(outcome.fired, "'{state}': expected the transition to fire");
            assert_eq!(
                outcome.next_state,
                cell["outcome"]["target"].as_str().expect("fired target"),
                "'{state}': fired target mismatch"
            );
            assert_eq!(
                outcome.no_op_reason, None,
                "'{state}': a fired cell carries no reason"
            );
        }
        "noop" => {
            assert!(!outcome.fired, "'{state}': expected a no-op");
            assert_eq!(outcome.next_state, state, "'{state}': a no-op stays put");
            let reason = cell["outcome"]["reason"].as_str().expect("no-op reason");
            let expected = match reason {
                "noTransitionDefined" => NoOpReason::NoTransitionDefined,
                "allGuardsFalse" => NoOpReason::AllGuardsFalse,
                other => panic!("unknown no-op reason '{other}'"),
            };
            assert_eq!(
                outcome.no_op_reason,
                Some(expected),
                "'{state}': no-op reason mismatch"
            );
        }
        other => panic!("unknown outcome kind '{other}'"),
    }
}

#[test]
fn every_declared_machine_passes_the_definition_time_checks() {
    for (name, def) in declared_machines() {
        match medulla_statechart::validate(&def) {
            Ok(report) => assert!(report.is_valid(), "'{name}': validator reported errors"),
            Err(report) => panic!("'{name}': definition rejected: {:?}", report.errors),
        }
    }
}

#[test]
fn the_committed_shape_counts_equal_the_declared_charts() {
    let manifest = manifest();
    for (name, def) in declared_machines() {
        let entry = manifest_entry(&manifest, name);
        assert_eq!(def.name, name, "chart name drift for '{name}'");
        let counts = &entry["counts"];
        assert_eq!(
            counts["states"],
            serde_json::json!(def.states.len()),
            "{name}"
        );
        assert_eq!(
            counts["events"],
            serde_json::json!(def.alphabet.len()),
            "{name}"
        );
        assert_eq!(
            counts["transitions"],
            serde_json::json!(def.transitions.len()),
            "{name}"
        );
        assert_eq!(
            counts["finals"],
            serde_json::json!(def.finals.len()),
            "{name}"
        );
    }
}

#[test]
fn the_manifest_points_at_the_declared_chart_functions() {
    let manifest = manifest();
    let expected = [
        ("agent_instance", "agent_instance_statechart_def"),
        ("belief_ledger", "belief_statechart_def"),
        ("claim", "claim_statechart_def"),
        ("feature_ledger", "feature_ledger_statechart_def"),
        ("friction", "friction_statechart_def"),
        ("knowledge_flag", "flag_statechart_def"),
        ("loop", "loop_statechart_def"),
        ("loop_record", "loop_record_statechart_def"),
        ("research_artifact", "research_artifact_statechart_def"),
        ("spec_proposal", "spec_proposal_statechart_def"),
    ];
    for (name, function) in expected {
        let entry = manifest_entry(&manifest, name);
        assert_eq!(entry["chart_fn"], serde_json::json!(function), "{name}");
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let path = std::path::Path::new(source).join(entry["source"].as_str().expect("source"));
        assert!(path.is_file(), "'{name}': manifest source is missing");
    }
}

#[test]
fn every_committed_cell_equals_the_engine_on_every_machine() {
    let manifest = manifest();
    let machines = declared_machines();
    assert!(
        !machines.is_empty(),
        "the declared machine universe is empty"
    );
    for (name, def) in machines {
        let cells = manifest_entry(&manifest, name)["relation"]
            .as_array()
            .expect("relation array");
        assert!(
            !cells.is_empty(),
            "'{name}': the committed relation is empty"
        );
        for cell in cells {
            assert_cell_matches(&def, cell);
        }
    }
}
