//! Private HNSW traversal and graph wiring phases.

use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::ivfpq::SearchResult;

use super::{Cand, HnswIndex};

pub(super) fn assign_level(index: &HnswIndex, id: u64) -> usize {
    // SplitMix64 finaliser over id ^ seed.
    let mut x = id
        .wrapping_add(index.seed)
        .wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    // Map the top 53 bits to (0, 1): +1 in numerator and denominator keeps the
    // open interval so -ln(u) is finite and non-negative.
    let mantissa = (x >> 11) as f64;
    let u = (mantissa + 1.0) / ((1u64 << 53) as f64 + 1.0);
    let lvl = (-u.ln() * index.ml).floor();
    (lvl.max(0.0) as usize).min(super::MAX_LEVEL_CAP)
}

#[inline]
fn dist_to(index: &HnswIndex, query: &[f32], node: usize) -> f32 {
    index.metric.distance(query, &index.nodes[node].vector)
}

pub(super) fn greedy_closest(
    index: &HnswIndex,
    query: &[f32],
    entry: usize,
    layer: usize,
) -> usize {
    let mut best = entry;
    let mut best_d = dist_to(index, query, best);
    let mut best_id = index.nodes[best].id;
    loop {
        let mut improved = false;
        for &nb in &index.nodes[best].neighbors[layer] {
            let d = dist_to(index, query, nb);
            let nb_id = index.nodes[nb].id;
            if d < best_d || (d == best_d && nb_id < best_id) {
                best = nb;
                best_d = d;
                best_id = nb_id;
                improved = true;
            }
        }
        if !improved {
            break;
        }
    }
    best
}

/// Choose up to `m` neighbours of a base node from `cands` (each scored by its
/// distance to the base) with the neighbour-diversification heuristic (Malkov &
/// Yashunin Algorithm 4). Candidates are taken nearest-first and one is kept only
/// when it is nearer to the base than to every neighbour already kept, so a node
/// spends its edges on distinct directions — including the bridge out of its own
/// cluster — rather than on `m` near-duplicates. Without it, well-separated
/// clusters wire only to themselves, the graph falls apart into islands, and a
/// search that descends into the wrong island never leaves it. Pruned candidates
/// then backfill the free slots nearest-first (`keepPrunedConnections`), so the
/// out-degree stays `m` on dense data. Deterministic: the order is the total
/// `(distance, id, node)` order.
pub(super) fn select_neighbors(index: &HnswIndex, cands: &[Cand], m: usize) -> Vec<usize> {
    let mut ordered: Vec<Cand> = cands.to_vec();
    ordered.sort_unstable();
    let mut kept: Vec<Cand> = Vec::with_capacity(m);
    let mut pruned: Vec<Cand> = Vec::new();
    for candidate in ordered {
        if kept.len() == m {
            break;
        }
        if is_diverse(index, &candidate, &kept) {
            kept.push(candidate);
        } else {
            pruned.push(candidate);
        }
    }
    let free = m - kept.len();
    kept.extend(pruned.into_iter().take(free));
    kept.into_iter().map(|candidate| candidate.node).collect()
}

/// Whether `candidate` is nearer to the base than to every already-kept neighbour.
fn is_diverse(index: &HnswIndex, candidate: &Cand, kept: &[Cand]) -> bool {
    let vector = &index.nodes[candidate.node].vector;
    kept.iter().all(|neighbour| {
        candidate.dist
            < index
                .metric
                .distance(vector, &index.nodes[neighbour.node].vector)
    })
}

/// Re-select an over-full adjacency list with the same heuristic, scored from
/// the node that owns it.
pub(super) fn prune(index: &mut HnswIndex, node: usize, layer: usize, m: usize) {
    if index.nodes[node].neighbors[layer].len() <= m {
        return;
    }
    let base = &index.nodes[node].vector;
    let scored: Vec<Cand> = index.nodes[node].neighbors[layer]
        .iter()
        .map(|&nb| Cand {
            dist: index.metric.distance(base, &index.nodes[nb].vector),
            node: nb,
            id: index.nodes[nb].id,
        })
        .collect();
    let selected = select_neighbors(index, &scored, m);
    index.nodes[node].neighbors[layer] = selected;
}

pub(super) fn search(index: &HnswIndex, query: &[f32], k: usize, ef: usize) -> Vec<SearchResult> {
    search_with_allow(index, query, k, ef, None)
}

pub(super) fn search_filtered(
    index: &HnswIndex,
    query: &[f32],
    k: usize,
    ef: usize,
    allow: Option<&dyn Fn(u64) -> bool>,
) -> Vec<SearchResult> {
    search_with_allow(index, query, k, ef, allow)
}

fn search_with_allow(
    index: &HnswIndex,
    query: &[f32],
    k: usize,
    ef: usize,
    allow: Option<&dyn Fn(u64) -> bool>,
) -> Vec<SearchResult> {
    assert_eq!(query.len(), index.dim, "query length must equal dim");
    if k == 0 {
        return Vec::new();
    }
    let Some(mut ep) = index.entry_point else {
        return Vec::new();
    };
    for layer in (1..=index.max_level).rev() {
        ep = greedy_closest(index, query, ep, layer);
    }
    let ef = ef.max(k);
    let mut found = match allow {
        None => search_layer(index, query, &[ep], ef, 0),
        Some(allow) => search_layer_filtered(index, query, &[ep], ef, 0, allow),
    };
    super::truncate_nearest(&mut found, k);
    found
        .into_iter()
        .map(|candidate| SearchResult {
            id: candidate.id,
            distance: candidate.dist,
        })
        .collect()
}

/// Worker-scoped beam scratch (MEDULLA-ANN-INDEX-QUALITY-R002): the visit
/// marks and the two frontier heaps live in one pool per thread, so the
/// steady-state hot path allocates no visit container per query. Visits are
/// marked with the monotonic generation stamp instead of a per-query clear:
/// a mark belongs to the walk that stamped it, so a stale mark is impossible
/// and concurrent queries (one pool per worker) are race-free.
struct BeamScratch {
    /// The current walk's generation stamp; a mark equal to it is visited.
    generation: u64,
    /// One stamp slot per node, indexed by internal node index.
    marks: Vec<u64>,
    /// Nodes visited in this walk (for the traversal trace).
    explored: u64,
    /// The still-to-expand candidate frontier (min-pops nearest-first).
    candidates: BinaryHeap<Reverse<Cand>>,
    /// The best-so-far results (max-pops farthest-first, trimmed to `ef`).
    kept: BinaryHeap<Cand>,
}

impl BeamScratch {
    fn new() -> Self {
        Self {
            generation: 0,
            marks: Vec::new(),
            explored: 0,
            candidates: BinaryHeap::new(),
            kept: BinaryHeap::new(),
        }
    }

    /// Begin one walk: clear the candidate frontier (the kept heap is always
    /// drained by the walk itself), advance the generation stamp, and size the
    /// marks array to the node count. On stamp wraparound the marks are
    /// cleared, so no stale stamp can ever be mistaken for this walk's.
    fn begin(&mut self, nodes: usize) {
        self.candidates.clear();
        if self.generation == u64::MAX {
            self.marks.iter_mut().for_each(|mark| *mark = 0);
            self.generation = 1;
        } else {
            self.generation += 1;
        }
        if self.marks.len() < nodes {
            self.marks.resize(nodes, 0);
        }
        self.explored = 0;
    }

    /// Mark `node` visited for this walk; `true` when the mark is new (the
    /// walk has not visited the node before).
    #[inline]
    fn mark_if_new(&mut self, node: usize) -> bool {
        if self.marks[node] == self.generation {
            false
        } else {
            self.marks[node] = self.generation;
            self.explored += 1;
            true
        }
    }
}

thread_local! {
    /// The worker-scoped beam pool: one per hot path per thread. Concurrent
    /// queries on different threads never share containers; queries on one
    /// thread are separated by the generation stamp instead of a per-query
    /// clear.
    static BEAM_SCRATCH: RefCell<BeamScratch> = RefCell::new(BeamScratch::new());
}

/// Beam search at one layer (Malkov & Yashunin Algorithm 2). Explores from the
/// entry points and keeps the `ef` nearest nodes found, using exact distances.
pub(super) fn search_layer(
    index: &HnswIndex,
    query: &[f32],
    entries: &[usize],
    ef: usize,
    layer: usize,
) -> Vec<Cand> {
    run_beam(index, query, entries, ef, layer, None)
}

/// Filtered layer-0 traversal. Disallowed nodes remain routing bridges but never
/// enter the result beam.
pub(super) fn search_layer_filtered(
    index: &HnswIndex,
    query: &[f32],
    entries: &[usize],
    ef: usize,
    layer: usize,
    allow: &dyn Fn(u64) -> bool,
) -> Vec<Cand> {
    run_beam(index, query, entries, ef, layer, Some(allow))
}

fn run_beam(
    index: &HnswIndex,
    query: &[f32],
    entries: &[usize],
    ef: usize,
    layer: usize,
    allow: Option<&dyn Fn(u64) -> bool>,
) -> Vec<Cand> {
    // The walk takes the worker-scoped scratch. A re-entrant walk — the
    // filtered walk's `allow` predicate is caller code and may query again —
    // cannot borrow the pool and runs on local containers with the same
    // generation-mark algorithm. The borrow is consumed inside the closure:
    // a `RefMut` cannot outlive `try_with`, so the walk runs within it.
    let pooled = BEAM_SCRATCH.try_with(|cell| match cell.try_borrow_mut() {
        Ok(mut scratch) => {
            scratch.begin(index.nodes.len());
            Some(beam(index, query, entries, ef, layer, allow, &mut scratch))
        }
        Err(_) => None,
    });
    match pooled {
        Ok(Some(result)) => result,
        _ => {
            let mut local = BeamScratch::new();
            local.begin(index.nodes.len());
            beam(index, query, entries, ef, layer, allow, &mut local)
        }
    }
}

fn beam(
    index: &HnswIndex,
    query: &[f32],
    entries: &[usize],
    ef: usize,
    layer: usize,
    allow: Option<&dyn Fn(u64) -> bool>,
    scratch: &mut BeamScratch,
) -> Vec<Cand> {
    for &entry in entries {
        scratch.mark_if_new(entry);
        let candidate = Cand {
            dist: dist_to(index, query, entry),
            node: entry,
            id: index.nodes[entry].id,
        };
        scratch.candidates.push(Reverse(candidate));
        if allow.is_none_or(|predicate| predicate(candidate.id)) {
            scratch.kept.push(candidate);
        }
    }
    trim_kept(&mut scratch.kept, ef);

    while let Some(Reverse(candidate)) = scratch.candidates.pop() {
        if beam_should_stop(&scratch.kept, &candidate, ef) {
            break;
        }
        expand_beam_node(index, query, candidate.node, layer, ef, allow, scratch);
    }

    // The result container is the walk's output: drain the kept heap into a
    // fresh vector (the pooled heaps are retained for the next walk).
    let mut out: Vec<Cand> = Vec::with_capacity(scratch.kept.len());
    while let Some(cand) = scratch.kept.pop() {
        out.push(cand);
    }
    if allow.is_some() {
        tracing::trace!(
            target: "medulla_ann::hnsw",
            mode = "filtered",
            ef,
            explored = scratch.explored,
            allowed_found = out.len(),
            "hnsw filtered layer search",
        );
    }
    out
}

fn expand_beam_node(
    index: &HnswIndex,
    query: &[f32],
    node: usize,
    layer: usize,
    ef: usize,
    allow: Option<&dyn Fn(u64) -> bool>,
    scratch: &mut BeamScratch,
) {
    for &neighbor in &index.nodes[node].neighbors[layer] {
        if !scratch.mark_if_new(neighbor) {
            continue;
        }
        let distance = dist_to(index, query, neighbor);
        let next = Cand {
            dist: distance,
            node: neighbor,
            id: index.nodes[neighbor].id,
        };
        match allow {
            None => admit_layer_candidate(next, ef, &mut scratch.candidates, &mut scratch.kept),
            Some(allow) => {
                if filtered_candidate_is_promising(&scratch.kept, ef, distance) {
                    scratch.candidates.push(Reverse(next));
                    admit_filtered_candidate(next, ef, allow, &mut scratch.kept);
                }
            }
        }
    }
}

fn trim_kept(kept: &mut BinaryHeap<Cand>, ef: usize) {
    while kept.len() > ef {
        kept.pop();
    }
}

#[inline]
fn beam_should_stop(kept: &BinaryHeap<Cand>, candidate: &Cand, ef: usize) -> bool {
    kept.len() >= ef && kept.peek().is_some_and(|worst| candidate.dist > worst.dist)
}

fn admit_layer_candidate(
    next: Cand,
    ef: usize,
    candidates: &mut BinaryHeap<Reverse<Cand>>,
    kept: &mut BinaryHeap<Cand>,
) {
    if kept.len() < ef || kept.peek().is_none_or(|worst| next < *worst) {
        candidates.push(Reverse(next));
        kept.push(next);
        if kept.len() > ef {
            kept.pop();
        }
    }
}

#[inline]
fn filtered_candidate_is_promising(results: &BinaryHeap<Cand>, ef: usize, distance: f32) -> bool {
    results.len() < ef || results.peek().is_none_or(|worst| distance < worst.dist)
}

fn admit_filtered_candidate(
    next: Cand,
    ef: usize,
    allow: &dyn Fn(u64) -> bool,
    results: &mut BinaryHeap<Cand>,
) {
    if allow(next.id) {
        results.push(next);
        if results.len() > ef {
            results.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::HnswIndex;
    use super::BEAM_SCRATCH;
    use crate::flat::Metric;
    use rand::{Rng, SeedableRng};
    use rand_chacha::ChaCha8Rng;

    // spec: MEDULLA-ANN-INDEX-QUALITY-R002
    #[test]
    fn pooled_visited_marks_are_generation_scoped() {
        let dim = 8;
        let mut rng = ChaCha8Rng::seed_from_u64(17);
        let mut index = HnswIndex::new(dim, Metric::L2, 16, 64, 7);
        for id in 0..300u64 {
            let vector: Vec<f32> = (0..dim).map(|_| rng.gen::<f32>() * 2.0 - 1.0).collect();
            index.insert(id, vector);
        }
        let mut qr = ChaCha8Rng::seed_from_u64(2024);
        let q1: Vec<f32> = (0..dim).map(|_| qr.gen::<f32>() * 2.0 - 1.0).collect();
        let q2: Vec<f32> = (0..dim).map(|_| qr.gen::<f32>() * 2.0 - 1.0).collect();

        // Sequential reuse: the same query through one pool returns identical
        // results — the generation stamp makes the previous query's marks
        // invisible instead of clearing them.
        let base_q1 = index.search(&q1, 10, 50);
        assert_eq!(index.search(&q1, 10, 50), base_q1);

        // Interleaved queries: each query's visited set is independent; no
        // query observes another's marks.
        let base_q2 = index.search(&q2, 10, 50);
        assert_eq!(index.search(&q1, 10, 50), base_q1);
        assert_eq!(index.search(&q2, 10, 50), base_q2);

        // Mark-level: the pool's marks never outrun the generation stamp, so
        // a stale mark cannot be mistaken for this query's visit.
        BEAM_SCRATCH.with(|cell| {
            let scratch = cell.borrow();
            assert!(scratch.marks.iter().all(|&mark| mark <= scratch.generation));
            assert!(scratch.marks.iter().any(|&mark| mark == scratch.generation));
        });

        // Wraparound: a stamp at the ceiling clears the marks (the
        // overflow-safe reset); the next walk starts clean and results are
        // unchanged.
        BEAM_SCRATCH.with(|cell| {
            cell.borrow_mut().generation = u64::MAX;
            cell.borrow_mut().marks[0] = u64::MAX;
        });
        assert_eq!(index.search(&q1, 10, 50), base_q1);
        BEAM_SCRATCH.with(|cell| {
            let scratch = cell.borrow();
            assert!(scratch.generation < u64::MAX);
            assert!(scratch.marks.iter().all(|&mark| mark != u64::MAX));
        });

        // Concurrent workers: each thread runs its own pool; every walk
        // agrees with the sequential baseline.
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..8 {
                        assert_eq!(index.search(&q1, 10, 50), base_q1);
                        assert_eq!(index.search(&q2, 10, 50), base_q2);
                    }
                });
            }
        });

        // Re-entrant walk: an allow predicate that queries again cannot
        // borrow the pool (the outer walk holds it) and falls back to local
        // containers — the filtered result is unchanged.
        let plain = index.search_filtered(&q1, 10, 50, Some(&|id| id % 3 != 0));
        let reentrant = index.search_filtered(
            &q1,
            10,
            50,
            Some(&|id| {
                let _ = index.search(&q1, 3, 16);
                id % 3 != 0
            }),
        );
        assert_eq!(reentrant, plain);
    }
}
