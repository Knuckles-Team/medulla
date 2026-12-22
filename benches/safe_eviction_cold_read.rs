//! Cold-read latency of a node that is not in memory through the served durable read-through
//! (MEDULLA-DURABLE-KERNEL-R086.9).
//!
//! A 100,000-node durable graph keeps one node in memory, then 1,000 of the other nodes are
//! read through the served `GetNodeProperties` dispatch of an already-signed request. Each sample
//! is the process CPU time the read consumed (engines in this binary run one at a time, so that is
//! the read's own work on every thread it touches); wall time is printed beside it. Budget: p99 at
//! most 5 ms. The run exits non-zero when the budget is exceeded. The correctness half of the row
//! (scope, acknowledgment, residency, backend outcome, restart read) is gated by
//! `tests/safe_eviction_read_through.rs`; a latency bound is measured here, in the release profile,
//! not in the debug test build.
//!
// spec: MEDULLA-DURABLE-KERNEL-R086.9
//!
//! Run: cargo bench --features server,security,redb --bench safe_eviction_cold_read

#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/test_support.rs"]
mod test_support;

use std::sync::Arc;
use std::time::Duration;

use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::ResultPayload;

const SECRET: &str = "safe-eviction-cold-read-bench-secret";
const KEY: &str = "safe-eviction-cold-read-bench-encryption-key";
const GRAPH: &str = "safeevictbench";
const NODE_COUNT: usize = 100_000;
const SAMPLE: usize = 1_000;
const P99_BUDGET: Duration = Duration::from_millis(5);

/// CPU time consumed by every thread of this process so far.
fn process_cpu_time() -> Duration {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

async fn write_nodes(state: &test_support::SharedState) {
    const BLOCK: usize = 5_000;
    for (id, start) in (10..).zip((0..NODE_COUNT).step_by(BLOCK)) {
        let ops: Vec<serde_json::Value> = (start..(start + BLOCK).min(NODE_COUNT))
            .map(|i| {
                serde_json::json!({
                    "op": "add_node",
                    "id": format!("k{i:06}"),
                    "properties": {"type": "Row", "i": i},
                })
            })
            .collect();
        test_support::call_ok(
            state,
            SECRET,
            id,
            GRAPH,
            Method::BatchUpdate {
                operations_msgpack: test_support::json_bytes(serde_json::Value::Array(ops)),
            },
        )
        .await;
    }
}

async fn body() {
    let (dir, backend, state) = test_support::durable_graph_state(
        SECRET,
        KEY,
        "medulla-evict-bench",
        common::current_isolation(),
        GRAPH,
    )
    .await;
    let factory = Arc::new(
        medulla_persistence_auxiliary_stores::read_through::BackendReadThroughFactory::new(
            backend.clone(),
        ),
    );
    state
        .write()
        .await
        .registry
        .set_read_through_factory(factory);
    write_nodes(&state).await;
    // Memory without these rows, as while a graph is still being loaded.
    {
        let guard = state.read().await;
        let core = &guard.registry.get(GRAPH).expect("graph").core;
        core.evict_resident_nodes(&core.node_ids()[1..]);
    }

    let mut cpu = Vec::with_capacity(SAMPLE);
    let mut wall = Vec::with_capacity(SAMPLE);
    for n in 0..SAMPLE {
        let node = format!("k{:06}", (n * 97) % NODE_COUNT);
        let request = test_support::request(
            SECRET,
            1_000 + n as u64,
            GRAPH,
            Method::GetNodeProperties {
                node_id: node.clone(),
            },
        );
        let started = std::time::Instant::now();
        let cpu_started = process_cpu_time();
        let response = test_support::dispatch(&state, request).await;
        cpu.push(process_cpu_time().saturating_sub(cpu_started));
        wall.push(started.elapsed());
        assert!(
            matches!(&response.result, Some(ResultPayload::Raw(_))),
            "{node} reads from the durable tier: {response:?}"
        );
    }
    cpu.sort();
    wall.sort();
    let at = (SAMPLE * 99 / 100).min(SAMPLE - 1);
    println!(
        "durable/safe_eviction_cold_read p99 over {SAMPLE} evicted nodes of {NODE_COUNT}: {:?} CPU (budget {P99_BUDGET:?}), {:?} wall",
        cpu[at], wall[at]
    );
    assert!(
        cpu[at] <= P99_BUDGET,
        "cold read p99 {:?} exceeds {P99_BUDGET:?}",
        cpu[at]
    );
    backend.shutdown();
    state.write().await.persistence = None;
    drop(state);
    let _ = std::fs::remove_dir_all(dir);
}

fn main() {
    common::configure_authority();
    test_support::on_engine(body);
}
