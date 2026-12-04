//! Fixtures shared by the sole-envelope replay proofs (MEDULLA-DURABLE-KERNEL-R043.101): the
//! L3 test `tests/mutation_batch_sole_envelope.rs` and the release-profile budget bench
//! `benches/mutation_batch_replay.rs` drive the same members, requests and replay loop.
//! The including crate declares `mod common;` and `mod test_support;` at its root.

#![allow(dead_code)]

use std::time::{Duration, Instant};

use medulla_protocol_types::protocol::{GraphType, Method, Request, Response};

use crate::{common, test_support};

pub const REPLAYS_PER_MEMBER: usize = 50;

pub const SECRET: &str = "sole-envelope-replay-secret";
pub const GRAPH: &str = "soleenvelope";

/// Install the key-value store the `kvput` member writes through, under the state's directory
/// (the served profile wires one at startup; a bare test state has none).
pub async fn install_kv(state: &test_support::SharedState, dir: &str) {
    use medulla_server_blob::kv::KvStateExt;
    let kv = std::sync::Arc::new(
        medulla_server_blob::kv::KvStore::open(Some(dir)).expect("open the kv store"),
    );
    state.write().await.set_kv_store(Some(kv));
}

fn signed(id: u64, method: Method, nonce: &str, key: &str) -> Request {
    common::signed_request_with_key(SECRET, id, GRAPH, method, nonce, key)
}

async fn send(state: &test_support::SharedState, request: Request) -> Response {
    Box::pin(test_support::dispatch(state, request)).await
}

/// The outcome of a response as comparable text: its result and its error.
fn outcome(response: &Response) -> String {
    format!("{:?}|{:?}", response.result, response.error)
}

pub fn signed(id: u64, method: Method, nonce: &str, key: &str) -> Request {
    common::signed_request_with_key(SECRET, id, GRAPH, method, nonce, key)
}

pub async fn send(state: &test_support::SharedState, request: Request) -> Response {
    Box::pin(test_support::dispatch(state, request)).await
}

/// The outcome of a response as comparable text: its result and its error.
pub fn outcome(response: &Response) -> String {
    format!("{:?}|{:?}", response.result, response.error)
}

fn points() -> Vec<u8> {
    rmp_serde::to_vec(&vec![
        (1_000_000_000i64, vec![1.0f64]),
        (2_000_000_000i64, vec![2.0f64]),
    ])
    .expect("points")
}

pub fn members() -> Vec<(&'static str, Method, Method)> {
    vec![
        (
            "applymutation",
            Method::AddNode {
                node_id: "sole-node".to_string(),
                properties_msgpack: test_support::json_bytes(serde_json::json!({"type": "Doc"})),
            },
            Method::GetNodeProperties {
                node_id: "sole-node".to_string(),
            },
        ),
        (
            "kvput",
            Method::KvPut {
                namespace: "sole".to_string(),
                key: "k".to_string(),
                value: b"v".to_vec(),
                shared: false,
            },
            Method::KvGet {
                namespace: "sole".to_string(),
                key: "k".to_string(),
                shared: false,
            },
        ),
        (
            "sqlinsert",
            Method::Sql {
                query: "INSERT INTO sole_t (id) VALUES (1)".to_string(),
                params_msgpack: Vec::new(),
            },
            Method::Sql {
                query: "SELECT count(*) FROM sole_t".to_string(),
                params_msgpack: Vec::new(),
            },
        ),
        (
            "tsappend",
            Method::TsAppend {
                series_id: "sole-series".to_string(),
                n_fields: 1,
                bucket_ns: 60_000_000_000,
                field_names: vec!["value".to_string()],
                points_msgpack: points(),
            },
            Method::TsRange {
                series_id: "sole-series".to_string(),
                from: 0,
                to: 10_000_000_000,
            },
        ),
    ]
}

/// A durable state with the key-value store installed, the graph created and the table the
/// `sqlinsert` member writes to, under a fresh directory named for `tag`.
pub async fn budget_state(tag: &str) -> test_support::SharedState {
    let dir = test_support::fresh_dir(tag);
    let dir_s = dir.to_string_lossy().to_string();
    test_support::provision_encryption_key_once("sole-envelope-encryption-key");
    let series = test_support::temporary_series(tag);
    let backend = test_support::open_redb_backend(dir_s.clone()).unwrap();
    let state = test_support::state_with_tsdb(
        SECRET,
        common::current_isolation(),
        Some(dir_s.clone()),
        Some(backend),
        Some(series),
    );
    install_kv(&state, &dir_s).await;
    let created = send(
        &state,
        signed(
            1,
            Method::CreateGraph {
                graph_name: GRAPH.to_string(),
                graph_type: GraphType::Global,
            },
            "budget-create-nonce",
            "budget-create-key",
        ),
    )
    .await;
    assert!(created.error.is_none(), "CreateGraph: {:?}", created.error);
    let table = send(
        &state,
        signed(
            2,
            Method::Sql {
                query: "CREATE TABLE sole_t (id BIGINT PRIMARY KEY)".to_string(),
                params_msgpack: Vec::new(),
            },
            "budget-table-nonce",
            "budget-table-key",
        ),
    )
    .await;
    assert!(table.error.is_none(), "CREATE TABLE: {:?}", table.error);
    state
}

/// What replaying one member's first request under fresh envelopes measured.
pub struct Replays {
    /// The 99th-percentile latency of one replay.
    pub p99: Duration,
    /// The most bytes any one replay allocated, by the `allocated` counter.
    pub max_allocated: usize,
}

/// Send member `label`'s request once, then replay it `REPLAYS_PER_MEMBER` times under fresh
/// nonces and the same idempotency key; each replay must return the first terminal outcome.
/// `allocated` reads the calling thread's allocation counter (`|| 0` where none is kept).
pub async fn replay_member(
    state: &test_support::SharedState,
    index: usize,
    label: &str,
    method: &Method,
    allocated: impl Fn() -> usize,
) -> Replays {
    let id = 900 + index as u64;
    let key = format!("budget-{label}-key");
    let first = send(
        state,
        signed(id, method.clone(), &format!("budget-{label}-first"), &key),
    )
    .await;
    assert!(
        first.error.is_none(),
        "{label} first request: {:?}",
        first.error
    );
    let mut latencies = Vec::with_capacity(REPLAYS_PER_MEMBER);
    let mut max_allocated = 0usize;
    for round in 0..REPLAYS_PER_MEMBER {
        // The fresh signed envelope is built outside the measured section.
        let request = signed(
            id,
            method.clone(),
            &format!("budget-{label}-nonce-{round}"),
            &key,
        );
        let allocated_before = allocated();
        let started = Instant::now();
        let replay = send(state, request).await;
        latencies.push(started.elapsed());
        max_allocated = max_allocated.max(allocated() - allocated_before);
        assert!(
            replay.error.is_none(),
            "{label} replay {round}: {:?}",
            replay.error
        );
        assert_eq!(
            outcome(&replay),
            outcome(&first),
            "{label}: replay {round} returns the terminal outcome"
        );
    }
    latencies.sort();
    Replays {
        p99: latencies[(latencies.len() * 99).div_ceil(100) - 1],
        max_allocated,
    }
}
