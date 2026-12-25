//! MEDULLA-IDENTITY-R779.3 budget: what the door of the graph right adds to a request.
//!
//! One caller with a share in one of 10,000 graphs of the tenant asks 100,000 times each: a read
//! that names no other graph, a read of a branch, and a method that asks nothing. Budget: p99 at
//! most 20 us. The report is one JSON object on stdout; a missed budget exits non-zero.
//!
//! Run: cargo bench --features full --bench graph_right

use std::sync::Arc;
use std::time::{Duration, Instant};

use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_graph_request_boundary::dispatch::graph_right;
use serde_json::json;
use tokio::sync::RwLock;

const CALLER: &str = "bench";
const TENANT: &str = "bench-tenant";
const GRAPHS: usize = 10_000;
const ROUNDS: usize = 100_000;
const P99_BUDGET: Duration = Duration::from_micros(20);

fn request(method: Method) -> Request {
    Request {
        id: 1,
        graph: "graph-1".into(),
        auth_token: String::new(),
        agent_id: Some(CALLER.into()),
        method,
        trace_id: None,
    }
}

async fn measure(state: &Arc<RwLock<ServerState>>, method: Method) -> (Duration, Duration) {
    let caller = VerifiedRequestContext::verified_for_test_in_tenant(CALLER, TENANT);
    let request = request(method);
    let mut samples = Vec::with_capacity(ROUNDS);
    for _ in 0..ROUNDS {
        let started = Instant::now();
        let refused = graph_right::refusal(state, std::hint::black_box(&request), &caller).await;
        samples.push(started.elapsed());
        assert_eq!(refused, None);
    }
    samples.sort();
    (samples[ROUNDS / 2], samples[ROUNDS * 99 / 100])
}

fn main() {
    let mut state = ServerState::new(
        "bench-secret",
        ServerState::test_isolation(CALLER),
        Arc::new(medulla_server_api_knob_config::server_context::ServerContext::fixture()),
    );
    for graph in 0..GRAPHS {
        state
            .registry
            .create_graph(
                &format!("graph-{graph}"),
                GraphType::Tenant,
                Some(TENANT.into()),
            )
            .expect("a graph");
    }
    let state = Arc::new(RwLock::new(state));
    let branch = Method::BranchReadAt {
        tenant: TENANT.into(),
        graph: "graph-2".into(),
        branch: "main".into(),
        engine_version: 1,
    };
    let asked = [
        ("asks_nothing", Method::Ping),
        ("own_graph", Method::GetNodes),
        ("named_graph", branch),
    ];
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    let mut within = true;
    let mut report = serde_json::Map::new();
    for (name, method) in asked {
        let (p50, p99) = runtime.block_on(measure(&state, method));
        within &= p99 <= P99_BUDGET;
        report.insert(
            name.into(),
            json!({ "p50_ns": p50.as_nanos(), "p99_ns": p99.as_nanos() }),
        );
    }
    println!("{}", json!({ "bench": "graph_right", "cases": report }));
    assert!(within, "p99 is over the budget of {P99_BUDGET:?}");
}
