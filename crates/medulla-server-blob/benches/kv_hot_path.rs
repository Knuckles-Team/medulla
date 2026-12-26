//! Latency of the served key-value hot path (MEDULLA-DURABLE-KERNEL-R102.5).
//!
//! Workload: 400 served `KvPut` and `KvGet` pairs of 256 B values through the real
//! authenticated dispatch against a durable (commit-before-ack) `kv.redb`.
//! Budget: `KvGet` p50 under 5 ms and p99 under 20 ms; `KvPut` p50 under 25 ms and p99 under
//! 500 ms (the put tail covers a hosted runner's fsync tail). The integration test
//! `tests/kv_dispatch.rs` holds the functional claims (every put succeeds, every get answers
//! a raw result); the percentiles are timing claims, so they are enforced here, in the
//! release profile.
//!
//! Run: `cargo bench -p medulla-server-blob --features kv --bench kv_hot_path`

use std::sync::Arc;
use std::time::Duration;

use medulla_protocol_contracts::support_04::ResultPayload;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_server_api::state::ServerState;
use medulla_server_authentication::auth::build_shared_test_request;
use medulla_server_authentication::auth::dispatch_test_on_heap as dispatch_on_heap;
use medulla_server_blob::kv::KvStateExt;
use medulla_test_ambient_auth as _;
use tokio::sync::RwLock;

const SECRET: &str = "kv-test-secret";
const TEST_AGENT: &str = "unit-test-agent";
const N: u64 = 400;

fn state_with_kv(dir: &str) -> Arc<RwLock<ServerState>> {
    let kv = Arc::new(medulla_server_blob::kv::KvStore::open(Some(dir)).unwrap());
    let mut state = medulla_server::seams_install::new_state_for_test(
        SECRET,
        ServerState::test_isolation(TEST_AGENT),
    );
    state.persist_dir = Some(dir.to_string());
    state.set_kv_store(Some(kv));
    Arc::new(RwLock::new(state))
}

fn req(id: u64, method: Method) -> Request {
    build_shared_test_request(SECRET, id, "__commons__", TEST_AGENT, method)
}

fn percentile(sorted: &[Duration], pct: usize) -> Duration {
    sorted[(sorted.len() * pct / 100).min(sorted.len() - 1)]
}

// spec: MEDULLA-DURABLE-KERNEL-R102.5
#[tokio::main]
async fn main() {
    let dir = std::env::temp_dir().join(format!("medulla-kv-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let state = state_with_kv(&dir.to_string_lossy());
    let (mut puts, mut gets) = (Vec::new(), Vec::new());
    for i in 0..N {
        let key = format!("hot/{i}");
        let put = Method::KvPut {
            namespace: "cfg".into(),
            key: key.clone(),
            value: vec![7u8; 256],
            shared: false,
        };
        let started = std::time::Instant::now();
        let r = dispatch_on_heap(&state, req(1_000 + i, put)).await;
        puts.push(started.elapsed());
        assert!(r.error.is_none(), "{:?}", r.error);
        let get = Method::KvGet {
            namespace: "cfg".into(),
            key,
            shared: false,
        };
        let started = std::time::Instant::now();
        let r = dispatch_on_heap(&state, req(10_000 + i, get)).await;
        gets.push(started.elapsed());
        assert!(matches!(r.result, Some(ResultPayload::Raw(_))));
    }
    puts.sort();
    gets.sort();
    let (put_p50, put_p99) = (percentile(&puts, 50), percentile(&puts, 99));
    let (get_p50, get_p99) = (percentile(&gets, 50), percentile(&gets, 99));
    println!(
        "kv served hot path (n={N}, 256 B values, durable): \
         KvPut p50={put_p50:?} p99={put_p99:?}; KvGet p50={get_p50:?} p99={get_p99:?}"
    );
    assert!(get_p50 < Duration::from_millis(5), "KvGet p50 {get_p50:?}");
    assert!(get_p99 < Duration::from_millis(20), "KvGet p99 {get_p99:?}");
    assert!(put_p50 < Duration::from_millis(25), "KvPut p50 {put_p50:?}");
    assert!(
        put_p99 < Duration::from_millis(500),
        "KvPut p99 {put_p99:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
