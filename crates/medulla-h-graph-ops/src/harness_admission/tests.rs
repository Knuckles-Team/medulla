//! Direct AddNode admission of versioned harness-component writes
//! (MEDULLA-ORCH-VOCAB-R801.3).

use super::{decode_props, direct_add_node, HarnessBoundaryState};
use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Method;

fn harness_version_props(
    component_id: &str,
    kind: &str,
    content_ref: &str,
    valid_from: u64,
    confidence: f64,
) -> serde_json::Map<String, serde_json::Value> {
    let digest =
        medulla_work_types_orchestration::orchestration::HarnessComponentVersion::content_digest(
            content_ref,
        );
    let mut props = serde_json::Map::new();
    props.insert("_harness_component".into(), serde_json::json!(true));
    props.insert("component_id".into(), serde_json::json!(component_id));
    props.insert("kind".into(), serde_json::json!(kind));
    props.insert("content_ref".into(), serde_json::json!(content_ref));
    props.insert("content_digest".into(), serde_json::json!(digest));
    props.insert("valid_from".into(), serde_json::json!(valid_from));
    props.insert("confidence".into(), serde_json::json!(confidence));
    props.insert(
        "evidence_run_id".into(),
        serde_json::json!(format!("run-{component_id}-{valid_from}")),
    );
    props
}

fn harness_node_id(component_id: &str, content_ref: &str) -> String {
    format!(
        "harness-component:{component_id}:{}",
        medulla_work_types_orchestration::orchestration::HarnessComponentVersion::content_digest(
            content_ref
        )
    )
}

fn add_node(node_id: String, props: &serde_json::Map<String, serde_json::Value>) -> Method {
    Method::AddNode {
        node_id,
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::Value::Object(props.clone()))
            .unwrap(),
    }
}

/// The property blob the direct AddNode admission commits for `method`.
fn admitted_blob(method: &Method, core: &GraphCore, tx_now: u64) -> Vec<u8> {
    let admitted = direct_add_node(method, core, tx_now, None).unwrap();
    let Method::AddNode {
        properties_msgpack, ..
    } = admitted
    else {
        panic!("AddNode came back")
    };
    properties_msgpack
}

// spec: MEDULLA-ORCH-VOCAB-R801.7
#[test]
fn component_version_admits_without_supersession_and_refuses_cas() {
    let core = GraphCore::new();
    let component = "comp:prompt";
    let v1_id = harness_node_id(component, "blob:v1");
    let v2_id = harness_node_id(component, "blob:v2");

    // The first version is admitted and stamped with the transaction time.
    let first = add_node(
        v1_id.clone(),
        &harness_version_props(component, "system_prompt", "blob:v1", 10, 0.8),
    );
    let properties_msgpack = &admitted_blob(&first, &core, 1000);
    let stamped = decode_props(properties_msgpack);
    assert_eq!(stamped["tx_from"], serde_json::json!(1000));
    assert!(stamped.get("supersedes_id").is_none());
    core.add_node(v1_id.clone(), properties_msgpack.clone());

    // The second version is stamped and NOT linked: the engine fills no
    // supersedes pointer, because currency is the champion pointer.
    let second = add_node(
        v2_id.clone(),
        &harness_version_props(component, "system_prompt", "blob:v2", 20, 0.9),
    );
    let properties_msgpack = &admitted_blob(&second, &core, 2000);
    let stamped = decode_props(properties_msgpack);
    assert_eq!(stamped["tx_from"], serde_json::json!(2000));
    assert!(stamped.get("supersedes_id").is_none());
    assert!(stamped.get("valid_to").is_none());
    core.add_node(v2_id.clone(), properties_msgpack.clone());
    let v2_blob = properties_msgpack.clone();

    // The same write replays as an idempotent no-op: the stored blob
    // (its original stamp) comes back byte-exact, not a re-stamp.
    let replay = add_node(
        v2_id.clone(),
        &harness_version_props(component, "system_prompt", "blob:v2", 20, 0.9),
    );
    let properties_msgpack = &admitted_blob(&replay, &core, 3000);
    assert_eq!(properties_msgpack, &v2_blob);
    let replayed = decode_props(properties_msgpack);
    assert_eq!(replayed["tx_from"], serde_json::json!(2000));

    // A published version never mutates: same content, other metadata.
    let mutated = add_node(
        v2_id.clone(),
        &harness_version_props(component, "system_prompt", "blob:v2", 20, 0.95),
    );
    let error = direct_add_node(&mutated, &core, 4000, None).unwrap_err();
    assert!(
        error.starts_with("HarnessVersionImmutable:"),
        "got: {error}"
    );

    // A record that still carries a retired field does not decode.
    let v3_id = harness_node_id(component, "blob:v3");
    let mut retired = harness_version_props(component, "system_prompt", "blob:v3", 30, 0.9);
    retired.insert("supersedes_id".into(), serde_json::json!(v1_id));
    let error = direct_add_node(&add_node(v3_id.clone(), &retired), &core, 5000, None).unwrap_err();
    assert!(error.starts_with("HarnessRecordMalformed:"), "got: {error}");
    let mut retired = harness_version_props(component, "system_prompt", "blob:v3", 30, 0.9);
    retired.insert("valid_to".into(), serde_json::json!(40));
    let error = direct_add_node(&add_node(v3_id, &retired), &core, 5000, None).unwrap_err();
    assert!(error.starts_with("HarnessRecordMalformed:"), "got: {error}");

    // A compare-and-set on a stored component version refuses.
    let close_window = rmp_serde::to_vec_named(&serde_json::json!({"valid_to": 20})).unwrap();
    let error = HarnessBoundaryState::default()
        .check_cas(&v1_id, &close_window, &core)
        .unwrap_err();
    assert_eq!(
        error,
        format!("HarnessVersionImmutable: harness component version '{v1_id}' is immutable")
    );
    // A compare-and-set on a node that is not a harness record passes through.
    HarnessBoundaryState::default()
        .check_cas("some:other:node", &close_window, &core)
        .unwrap();

    // A non-harness AddNode passes through untouched.
    let mut plain = serde_json::Map::new();
    plain.insert("label".into(), serde_json::json!("Thing"));
    let plain_write = add_node("some:other:node".into(), &plain);
    let Method::AddNode {
        properties_msgpack: plain_blob,
        ..
    } = &plain_write
    else {
        panic!("AddNode was composed")
    };
    let passed = direct_add_node(&plain_write, &core, 6000, None).unwrap();
    let Method::AddNode {
        node_id,
        properties_msgpack,
    } = &passed
    else {
        panic!("AddNode came back")
    };
    assert_eq!(node_id, "some:other:node");
    assert_eq!(properties_msgpack, plain_blob);
}

// spec: MEDULLA-ORCH-VOCAB-R009.15
#[test]
fn invalid_trace_is_refused_and_not_stored() {
    let core = GraphCore::new();
    let mut valid = serde_json::Map::new();
    valid.insert("node_type".into(), serde_json::json!("RunTrace"));
    valid.insert(
        "terminationReason".into(),
        serde_json::json!("final_answer"),
    );
    valid.insert("peakContextTokens".into(), serde_json::json!(10));
    valid.insert("contextBudgetTokens".into(), serde_json::json!(20));
    valid.insert("costUsd".into(), serde_json::json!("0.042"));
    let passed = direct_add_node(&add_node("trace-ok".into(), &valid), &core, 7, None).unwrap();
    assert!(matches!(passed, Method::AddNode { .. }));

    let cases = [
        (
            "terminationReason",
            serde_json::json!("gave_up"),
            "RunTraceTerminationShape",
        ),
        ("turnCount", serde_json::json!(-1), "RunTraceCounterShape"),
        (
            "peakContextTokens",
            serde_json::json!(30),
            "RunTraceBudgetShape",
        ),
    ];
    for (key, value, shape) in cases {
        let mut props = valid.clone();
        props.insert(key.into(), value);
        let err =
            direct_add_node(&add_node("trace-bad".into(), &props), &core, 7, None).unwrap_err();
        assert!(err.starts_with("RUN_TRACE_SHAPE_INVALID"), "{err}");
        assert!(err.contains(shape), "{err} names {shape}");
        assert!(!core.has_node("trace-bad"));
    }
    let _ = decode_props;
}

/// The properties of one observation window exactly as the writer sends them
/// (the shape `tests/decide/test_error_adjustment_served.py` stores).
fn observation_window_props(run: &str, window: &str) -> serde_json::Map<String, serde_json::Value> {
    let measured = |value: serde_json::Value| {
        serde_json::json!({"state": "measured", "value": value})
    };
    let unknown = serde_json::json!({"state": "unknown", "value": "not reported"});
    let mut props = serde_json::Map::new();
    props.insert("node_type".into(), serde_json::json!("RunObservationWindow"));
    props.insert("run_id".into(), serde_json::json!(run));
    props.insert("run_revision".into(), serde_json::json!(1));
    props.insert("window_id".into(), serde_json::json!(window));
    props.insert("window_revision".into(), serde_json::json!(1));
    props.insert("start_ms".into(), serde_json::json!(1_000u64));
    props.insert("end_ms".into(), serde_json::json!(2_000u64));
    props.insert(
        "latency_samples_ms".into(),
        measured(serde_json::json!([20, 20, 20, 20, 20])),
    );
    props.insert("error_count".into(), measured(serde_json::json!(0)));
    props.insert("eligible_attempts".into(), measured(serde_json::json!(4)));
    props.insert(
        "usage".into(),
        serde_json::json!({
            "input_tokens": unknown.clone(),
            "output_tokens": unknown.clone(),
            "cache_read_tokens": unknown.clone(),
            "cache_write_tokens": unknown.clone(),
        }),
    );
    for key in [
        "cost",
        "model_ref",
        "profile_revision",
        "width",
        "budget_consumed",
        "budget_remaining",
        "capacity_receipt_ref",
    ] {
        props.insert(key.into(), unknown.clone());
    }
    props
}

// spec: MEDULLA-ORCH-VOCAB-R009.18.2
#[test]
fn observation_window_ignores_the_writer_stamps_and_refuses_every_other_field() {
    let core = GraphCore::new();

    // The window admits on its own properties: the strict decoder reads the
    // record the writer sent.
    let admitted = direct_add_node(
        &add_node("run:w-0".into(), &observation_window_props("run:w", "run:w-0")),
        &core,
        100,
        None,
    )
    .unwrap();
    assert!(matches!(admitted, Method::AddNode { .. }));

    // The writer's stamps the write chokepoint adds to every create it makes
    // (MEDULLA-IDENTITY-R760.6: the tenant and the RLS owner) join the
    // engine-owned key list, so the strict decoder ignores exactly them.
    let mut stamped = observation_window_props("run:w", "run:w-1");
    stamped.insert("tenant".into(), serde_json::json!("tenant:burn-b"));
    stamped.insert("_owner".into(), serde_json::json!("writer"));
    stamped.insert("_owner_id".into(), serde_json::json!("writer"));
    let admitted = direct_add_node(
        &add_node("run:w-1".into(), &stamped),
        &core,
        200,
        None,
    )
    .unwrap();
    assert!(matches!(admitted, Method::AddNode { .. }));

    // A field that is not engine-owned is still refused: the decoder ignores
    // exactly what the write chokepoint stamps and keeps refusing everything
    // else.
    let mut forged = observation_window_props("run:w", "run:w-2");
    forged.insert("surprise".into(), serde_json::json!(1));
    let error = direct_add_node(
        &add_node("run:w-2".into(), &forged),
        &core,
        300,
        None,
    )
    .unwrap_err();
    assert!(
        error.starts_with("HarnessRecordMalformed:"),
        "got: {error}"
    );
    assert!(!core.has_node("run:w-2"));
}
