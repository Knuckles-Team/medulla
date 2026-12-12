//! spec: MEDULLA-FORMAL-VERIFICATION-R001.8
//!
//! The Rust-side binding test of the statechart -> Lean generator for this
//! crate's one explicit state machine (MEDULLA-FORMAL-VERIFICATION-R001.8).
//! The REAL `medulla_statechart::transition` is replayed over every cell of
//! the committed `agent_lifecycle` relation (`formal/models/manifest.json`)
//! that the emitted Lean model proves under `formal/lean-toolchain`, and the
//! activation cycle the module doc declares is asserted directly.
//!
//! These tests need cargo. This host's cargo guard blocks cargo, so they are
//! written here and run wherever cargo is available; they are NOT a silent
//! skip — the Python bound tests (`tests/formal/test_statechart_export.py`)
//! bind the generator itself.

use medulla_h_jobs::agent_lifecycle_statechart::{
    agent_lifecycle_statechart_def, EV_ACTIVATE, EV_DEACTIVATE, EV_TERMINATE, STATE_ACTIVE,
    STATE_DORMANT, STATE_TERMINATED,
};
use medulla_statechart::{transition, validate, Context, EventInput};

/// The committed generator manifest — the same bytes the drift gate checks.
fn manifest() -> serde_json::Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../formal/models/manifest.json"
    );
    let text = std::fs::read_to_string(path).expect("read formal/models/manifest.json");
    serde_json::from_str(&text).expect("parse formal/models/manifest.json")
}

fn lifecycle_entry(manifest: &serde_json::Value) -> &serde_json::Value {
    let machines = manifest["machines"].as_array().expect("machines array");
    machines
        .iter()
        .find(|entry| entry["name"].as_str() == Some("agent_lifecycle"))
        .expect("agent_lifecycle is missing from the manifest")
}

/// Replay one committed cell through the engine and demand the proven outcome.
/// Every agent_lifecycle edge is unconditional, so every cell here is either a
/// fired edge or a no-transition no-op — never an all-guards-false cell.
fn replay_cell(cell: &serde_json::Value) {
    let def = agent_lifecycle_statechart_def();
    let state = cell["state"].as_str().expect("cell state");
    let event = cell["event"].as_str().expect("cell event");
    let pairs = cell["payload"].as_array().expect("cell payload");
    assert!(
        pairs.is_empty(),
        "the lifecycle chart declares no payload guards"
    );
    let outcome = transition(&def, state, &Context::new(), &EventInput::new(event))
        .unwrap_or_else(|error| panic!("transition on '{state}'/'{event}' failed: {error}"));
    let kind = cell["outcome"]["kind"].as_str().expect("outcome kind");
    if kind == "fired" {
        assert!(
            outcome.fired,
            "'{state}'/'{event}': expected a fired transition"
        );
        assert_eq!(
            outcome.next_state,
            cell["outcome"]["target"].as_str().expect("fired target")
        );
    } else {
        assert_eq!(kind, "noop", "unknown outcome kind '{kind}'");
        assert!(!outcome.fired);
        assert_eq!(outcome.next_state, state);
        assert_eq!(
            cell["outcome"]["reason"],
            serde_json::json!("noTransitionDefined")
        );
    }
}

#[test]
fn the_lifecycle_chart_passes_the_definition_time_checks() {
    let def = agent_lifecycle_statechart_def();
    validate(&def).expect("agent_lifecycle must pass medulla-statechart's validator");
    assert_eq!(def.name, "agent_lifecycle");
    assert_eq!(def.initial, STATE_DORMANT);
    assert!(def.is_final(STATE_TERMINATED));
}

#[test]
fn the_committed_lifecycle_entry_matches_the_declared_chart() {
    let manifest = manifest();
    let entry = lifecycle_entry(&manifest);
    assert_eq!(
        entry["chart_fn"],
        serde_json::json!("agent_lifecycle_statechart_def")
    );
    assert_eq!(entry["initial"], serde_json::json!(STATE_DORMANT));
    assert_eq!(entry["finals"], serde_json::json!([STATE_TERMINATED]));
    let counts = &entry["counts"];
    assert_eq!(counts["states"], serde_json::json!(3));
    assert_eq!(counts["events"], serde_json::json!(3));
    assert_eq!(counts["transitions"], serde_json::json!(4));
    assert_eq!(counts["finals"], serde_json::json!(1));
}

#[test]
fn every_committed_lifecycle_cell_equals_the_engine() {
    let manifest = manifest();
    let entry = lifecycle_entry(&manifest);
    let cells = entry["relation"].as_array().expect("relation array");
    assert!(
        !cells.is_empty(),
        "the committed agent_lifecycle relation is empty"
    );
    for cell in cells {
        replay_cell(cell);
    }
}

#[test]
fn the_activation_cycle_is_the_declared_one() {
    let def = agent_lifecycle_statechart_def();
    let activated = transition(
        &def,
        STATE_DORMANT,
        &Context::new(),
        &EventInput::new(EV_ACTIVATE),
    )
    .expect("activate is a declared edge");
    assert!(activated.fired);
    assert_eq!(activated.next_state, STATE_ACTIVE);

    let deactivated = transition(
        &def,
        STATE_ACTIVE,
        &Context::new(),
        &EventInput::new(EV_DEACTIVATE),
    )
    .expect("deactivate is a declared edge");
    assert!(deactivated.fired);
    assert_eq!(deactivated.next_state, STATE_DORMANT);

    for from in [STATE_DORMANT, STATE_ACTIVE] {
        let retired = transition(&def, from, &Context::new(), &EventInput::new(EV_TERMINATE))
            .expect("terminate is a declared edge from both lifecycles");
        assert!(retired.fired, "terminate must fire from '{from}'");
        assert_eq!(retired.next_state, STATE_TERMINATED);
        assert!(def.is_final(STATE_TERMINATED));
    }
}
