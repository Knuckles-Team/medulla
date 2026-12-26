//! What a write was planned on, compared when the write is its turn (MEDULLA-DURABLE-KERNEL-R956).
//!
//! A long plan reads rows, decides, and sends its write through the ordinary commit path of the
//! graph. The plan names the version it began at and the rows it decided from. The commit
//! compares these rows under the lane of the graph: when another write changed one, nothing is
//! stored and the planner plans again.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;

/// How often a write is planned before it is refused.
pub const PLAN_ROUNDS: usize = 3;

/// The refusal of a write whose rows changed in every round.
pub const ROWS_CHANGED: &str =
    "WRITE_CONFLICT: rows this write was planned on changed while it waited; nothing is stored. \
     Sent again, it is planned on the rows as they are then";

struct PlannedOn {
    graph: String,
    version: u64,
    rows: Vec<String>,
    /// Whether everything else the plan read of the graph stands.
    stands: Box<dyn Fn(&GraphCore) -> bool + Send + Sync>,
    changed: AtomicBool,
}

tokio::task_local! {
    static PLANNED_ON: Arc<PlannedOn>;
}

/// Run `write`, which commits to `graph` only while `rows` are what they were at `version`.
/// `None` when one of them changed, and then the write stored nothing.
pub async fn planned_on<T>(
    graph: &str,
    version: u64,
    rows: Vec<String>,
    write: impl std::future::Future<Output = T>,
) -> Option<T> {
    planned_on_all(graph, version, rows, |_| true, write).await
}

/// [`planned_on`], and only while the rest of what the plan read `stands` in the graph too.
pub async fn planned_on_all<T>(
    graph: &str,
    version: u64,
    rows: Vec<String>,
    stands: impl Fn(&GraphCore) -> bool + Send + Sync + 'static,
    write: impl std::future::Future<Output = T>,
) -> Option<T> {
    let planned = Arc::new(PlannedOn {
        graph: graph.to_string(),
        version,
        rows,
        stands: Box::new(stands),
        changed: AtomicBool::new(false),
    });
    let answer = PLANNED_ON.scope(Arc::clone(&planned), write).await;
    (!planned.changed.load(Ordering::Acquire)).then_some(answer)
}

/// Run `job`, which the worker of a graph drives, with the plan of the write that made it.
pub(super) fn carried<F: std::future::Future>(
    job: F,
) -> impl std::future::Future<Output = F::Output> {
    let planned = PLANNED_ON.try_with(Arc::clone).ok();
    async move {
        match planned {
            Some(planned) => PLANNED_ON.scope(planned, job).await,
            None => job.await,
        }
    }
}

/// Refuse the commit to `graph` when a row it was planned on changed. The caller holds the lane
/// of the graph.
pub(super) fn admit(graph: &str, core: &GraphCore) -> Result<(), String> {
    let Ok(planned) = PLANNED_ON.try_with(Arc::clone) else {
        return Ok(());
    };
    if planned.graph != graph || core.version() == planned.version {
        return Ok(());
    }
    // A version the history no longer reaches proves nothing, so it counts as a change.
    let unchanged = planned.rows.iter().all(|row| {
        core.node_properties_at(row, planned.version)
            .is_ok_and(|then| then.as_deref() == core.get_node_properties(row).as_ref())
    });
    if unchanged && (planned.stands)(core) {
        return Ok(());
    }
    planned.changed.store(true, Ordering::Release);
    Err(ROWS_CHANGED.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(value: u64) -> Vec<u8> {
        rmp_serde::to_vec_named(&serde_json::json!({ "v": value })).unwrap()
    }

    // spec: MEDULLA-DURABLE-KERNEL-R956
    #[tokio::test]
    async fn a_commit_is_refused_only_when_a_row_of_its_plan_changed() {
        let core = GraphCore::new();
        core.put_node("read".into(), props(1));
        let commit = |version: u64, rows: &[&str]| {
            let rows = rows.iter().map(|row| (*row).to_string()).collect();
            let core = &core;
            async move { planned_on("g", version, rows, async { admit("g", core) }).await }
        };
        let version = core.version();
        assert_eq!(commit(version, &["read"]).await, Some(Ok(())));
        core.put_node("other".into(), props(1));
        assert_eq!(commit(version, &["read"]).await, Some(Ok(())));
        assert_eq!(commit(version, &["read", "other"]).await, None, "a new row");
        core.put_node("read".into(), props(2));
        assert_eq!(commit(version, &["read"]).await, None);
        // Another graph and a write without a plan are not concerned.
        let elsewhere = planned_on("h", version, vec!["read".into()], async {
            admit("g", &core)
        });
        assert_eq!(elsewhere.await, Some(Ok(())));
        assert_eq!(admit("g", &core), Ok(()));
    }
}
