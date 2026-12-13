//! The wall-clock bound of the community-detection kernels (CONCEPT:MEDULLA-KG.compute.louvain-community-detection).
//!
//! Workload: a deterministic clustered graph (blocks of 40 nodes, 8 random intra-block edges
//! per node, blocks joined in a ring) under a 50 ms budget: 60,000 nodes for Louvain and
//! 20,000 for Leiden and the Leiden hierarchy.
//! Budget: the kernel returns within 3 s of entry, which is the proof that it stops on TIME
//! (a handler-side timeout would bound the response while the compute thread kept running).
//! The unit tests hold the functional claims (the expiry is flagged, the truncated partition
//! still covers every node); the elapsed bound is a timing claim, so it is enforced here, in
//! the release profile.
//!
//! Run: `cargo bench -p medulla-graph-algos --bench wall_clock_budget`

use std::time::{Duration, Instant};

use medulla_graph_community::graph::AdjacencyGraph;
use medulla_graph_community::leiden::{leiden, leiden_hierarchy, LeidenConfig};
use medulla_graph_community::louvain::{louvain, LouvainConfig};

const BUDGET: Duration = Duration::from_millis(50);
/// The bound of the rows: the kernel returns within 3 s of entry.
const BOUND: Duration = Duration::from_secs(3);

fn graph(n: usize, cluster_size: usize, intra_degree: usize) -> AdjacencyGraph<usize> {
    let mut word = 7_u64;
    let mut below =
        |bound: usize| (medulla_compute_assemble::splitmix64_next(&mut word) as usize) % bound;
    let mut adjacency: Vec<(usize, Vec<(usize, f64)>)> = (0..n).map(|i| (i, Vec::new())).collect();
    for (i, row) in adjacency.iter_mut().enumerate() {
        let start = (i / cluster_size) * cluster_size;
        let end = (start + cluster_size).min(n);
        if end <= start + 1 {
            continue;
        }
        for _ in 0..intra_degree {
            let j = start + below(end - start);
            if j != i {
                row.1.push((j, 1.0));
            }
        }
    }
    let clusters = n.div_ceil(cluster_size);
    for cluster in 0..clusters {
        let a = cluster * cluster_size;
        let b = ((cluster + 1) % clusters) * cluster_size;
        if a < n && b < n && a != b {
            adjacency[a].1.push((b, 1.0));
        }
    }
    AdjacencyGraph::from_adjacency(adjacency)
}

fn bounded(label: &str, run: impl FnOnce()) {
    let started = Instant::now();
    run();
    let elapsed = started.elapsed();
    println!("wall_clock_budget {label}: {elapsed:?}");
    assert!(
        elapsed < BOUND,
        "budget {BUDGET:?} did not bound {label}: elapsed={elapsed:?}"
    );
}

fn main() {
    let large = graph(60_000, 40, 8);
    bounded("louvain over 60000 nodes", || {
        let _ = louvain(
            &large,
            &LouvainConfig {
                budget: BUDGET,
                ..Default::default()
            },
        );
    });
    let medium = graph(20_000, 40, 8);
    bounded("leiden over 20000 nodes", || {
        let _ = leiden(
            &medium,
            &LeidenConfig {
                budget: BUDGET,
                ..Default::default()
            },
        );
    });
    bounded("leiden hierarchy over 20000 nodes", || {
        let _ = leiden_hierarchy(
            &medium,
            &LeidenConfig {
                budget: BUDGET,
                ..Default::default()
            },
        );
    });
}
