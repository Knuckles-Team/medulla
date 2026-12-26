//! The one way a write that is planned from the rows of a graph keeps to those rows
//! (MEDULLA-DURABLE-KERNEL-R956).
//!
//! A plan reads rows, and its write waits for the lane of the graph. The plan carries the version
//! of the graph it was made on. If another write moved it, the plan is made again while the lane
//! is held, so what commits was planned on the rows it changes. That is one repeat at most: no
//! write passes a held lane.

use medulla_graph_core::graph::GraphCore;
use medulla_server_request_context::routed_write_coalescer::{lock_graph, GraphLockGuard};

/// Plan a write on `core` and answer the plan with the lane of `graph` it holds for. The caller
/// commits under that lane.
pub async fn under_lane<P, E>(
    graph: &str,
    core: &GraphCore,
    plan: impl Fn() -> Result<P, E>,
) -> Result<(GraphLockGuard, P), E> {
    let version = core.version();
    let planned = plan()?;
    let lane = lock_graph(graph).await;
    let planned = match core.version() == version {
        true => planned,
        false => plan()?,
    };
    Ok((lane, planned))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R956
    #[tokio::test]
    async fn a_plan_is_made_again_when_a_write_passed_it_and_only_then() {
        let core = GraphCore::new();
        let rounds = std::cell::Cell::new(0);
        let plan = || -> Result<usize, String> {
            rounds.set(rounds.get() + 1);
            Ok(core.node_count())
        };
        let (lane, planned) = under_lane("planned-g", &core, &plan).await.unwrap();
        assert_eq!((planned, rounds.get()), (0, 1));

        let write = async {
            tokio::task::yield_now().await;
            core.put_node("n".into(), rmp_serde::to_vec_named(&()).unwrap());
            drop(lane);
        };
        let (waited, ()) = tokio::join!(under_lane("planned-g", &core, &plan), write);
        assert_eq!((waited.unwrap().1, rounds.get()), (1, 3));
    }
}
