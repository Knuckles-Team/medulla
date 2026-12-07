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

/// Sentinel for "the ordered `[diverse..., backfilled...]` layout is not
/// established for this layer" (MEDULLA-EDGEVDB-ABSORPTION-R001): the next
/// overflow of the list takes the full re-selection path, which is the
/// pre-change behaviour.
pub(super) const DIVERSE_UNKNOWN: u16 = u16::MAX;

/// Record the accounted diverse prefix length for `node` at `layer`, keeping
/// `Node::diverse` parallel to `Node::neighbors` (transient: `#[serde(skip)]`,
/// so a reload starts from [`DIVERSE_UNKNOWN`] everywhere).
pub(super) fn set_diverse_count(index: &mut HnswIndex, node: usize, layer: usize, count: u16) {
    let diverse = &mut index.nodes[node].diverse;
    if diverse.len() <= layer {
        diverse.resize(layer + 1, DIVERSE_UNKNOWN);
    }
    diverse[layer] = count;
}

/// The accounted diverse prefix length for `node` at `layer`, or
/// [`DIVERSE_UNKNOWN`] when the layout is not established.
pub(super) fn diverse_count(index: &HnswIndex, node: usize, layer: usize) -> u16 {
    index.nodes[node]
        .diverse
        .get(layer)
        .copied()
        .unwrap_or(DIVERSE_UNKNOWN)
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
///
/// Returns the selected nodes in the ordered `[diverse..., backfilled...]` layout
/// together with the accounted diverse prefix length (MEDULLA-EDGEVDB-ABSORPTION-R001):
/// the first `diverse` entries are the heuristic-kept links, nearest-first; the
/// rest are the nearest-first backfill. Reverse-link placement
/// ([`add_reverse_link`]) depends on that layout and accounting.
pub(super) fn select_neighbors(index: &HnswIndex, cands: &[Cand], m: usize) -> (Vec<usize>, u16) {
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
    let diverse = u16::try_from(kept.len()).unwrap_or(DIVERSE_UNKNOWN);
    let free = m - kept.len();
    kept.extend(pruned.into_iter().take(free));
    (
        kept.into_iter().map(|candidate| candidate.node).collect(),
        diverse,
    )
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

/// Place `link` as a reverse link of `owner` at `layer`, trimming the list to
/// `m_max` when it is full (MEDULLA-EDGEVDB-ABSORPTION-R001).
///
/// Trimming uses the same diversity policy as [`select_neighbors`]: a plain
/// closest-`m` trim would discard the long-range links the heuristic kept,
/// which disconnects clusters from each other. Layer-0 lists are full for
/// almost their whole life, so nearly every reverse link overflows, and
/// re-running the O(M²) selection each time dominated build cost. With the
/// accounted `[diverse..., backfilled...]` layout (each part ordered by distance
/// to the owner) one new link is placed incrementally: it is tested only against
/// the diverse links closer than it, and if it is kept, only the diverse links
/// farther than it are re-tested against it. Demoted links merge into the
/// backfilled range; backfilled links are not re-promoted when the link that
/// pruned them is demoted, so the result can differ slightly from a full
/// re-selection.
///
/// Inactive accounting — upper layers, an `m_max` beyond the counter, or
/// [`DIVERSE_UNKNOWN`] (a fresh node, a non-overflowing push, or a reload) —
/// takes the full re-selection path over the existing neighbours plus the new
/// link, identical to the pre-change behaviour.
pub(super) fn add_reverse_link(
    index: &mut HnswIndex,
    owner: usize,
    link: usize,
    layer: usize,
    m_max: usize,
) {
    let n = index.nodes[owner].neighbors[layer].len();
    if n < m_max {
        index.nodes[owner].neighbors[layer].push(link);
        set_diverse_count(index, owner, layer, DIVERSE_UNKNOWN);
        return;
    }

    let incremental = layer == 0
        && n == m_max
        && m_max < usize::from(DIVERSE_UNKNOWN)
        && diverse_count(index, owner, layer) != DIVERSE_UNKNOWN;
    if !incremental {
        // Full re-selection over the existing neighbours plus the new link —
        // the pre-change path — and record the accounted prefix.
        let base = &index.nodes[owner].vector;
        let mut scored: Vec<Cand> = Vec::with_capacity(n + 1);
        for &nb in index.nodes[owner].neighbors[layer].iter() {
            scored.push(Cand {
                dist: index.metric.distance(base, &index.nodes[nb].vector),
                node: nb,
                id: index.nodes[nb].id,
            });
        }
        scored.push(Cand {
            dist: index.metric.distance(base, &index.nodes[link].vector),
            node: link,
            id: index.nodes[link].id,
        });
        let (selected, diverse) = select_neighbors(index, &scored, m_max);
        index.nodes[owner].neighbors[layer] = selected;
        set_diverse_count(index, owner, layer, diverse);
        return;
    }

    // `list[0..sc)` are the diverse links, `list[sc..n)` the backfilled ones;
    // each part is ordered by distance to the owner. Owner distances are not
    // stored, so they are computed on demand and only where needed.
    let sc = usize::from(diverse_count(index, owner, layer)).min(n);
    let dist_of = |i: usize| -> f32 {
        index.metric.distance(
            &index.nodes[owner].vector,
            &index.nodes[index.nodes[owner].neighbors[layer][i]].vector,
        )
    };
    let d_link = index
        .metric
        .distance(&index.nodes[owner].vector, &index.nodes[link].vector);

    // Is the new link kept? Only diverse links closer to the owner can prune
    // it, and under this crate's heuristic a candidate too close to an
    // already-kept neighbour is rejected.
    let mut kept = true;
    let mut pos = 0usize;
    while pos < sc && dist_of(pos) < d_link {
        if index.metric.distance(
            &index.nodes[link].vector,
            &index.nodes[index.nodes[owner].neighbors[layer][pos]].vector,
        ) <= d_link
        {
            kept = false;
            break;
        }
        pos += 1;
    }

    if !kept {
        // Pruned: it competes with the backfilled links only. The farthest of
        // those is dropped; if that is the new link (or there are none),
        // nothing changes.
        if sc == n || dist_of(n - 1) <= d_link {
            return;
        }
        let mut lo = sc;
        let mut hi = n - 1;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if dist_of(mid) <= d_link {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        index.nodes[owner].neighbors[layer].pop();
        index.nodes[owner].neighbors[layer].insert(lo, link);
        return;
    }

    // Kept: it joins the diverse links and may prune diverse links that are
    // farther from the owner than it is — a kept neighbour it is closer to than
    // the owner is redundant, and demotes into the backfilled range.
    let mut diverse_out: Vec<usize> = Vec::with_capacity(sc + 1);
    let mut demoted: Vec<(f32, usize)> = Vec::new();
    diverse_out.extend_from_slice(&index.nodes[owner].neighbors[layer][..pos]);
    diverse_out.push(link);
    for i in pos..sc {
        let nb = index.nodes[owner].neighbors[layer][i];
        let d_owner = dist_of(i);
        if index
            .metric
            .distance(&index.nodes[link].vector, &index.nodes[nb].vector)
            <= d_owner
        {
            demoted.push((d_owner, nb));
        } else {
            diverse_out.push(nb);
        }
    }

    // Merge the demoted links into the backfilled range (both ordered by
    // distance to the owner), then drop one link: the farthest backfilled one,
    // or the farthest diverse one when there are none.
    let mut merged: Vec<usize> = Vec::with_capacity(n - sc + demoted.len());
    let mut next = sc;
    for &(d_dem, dem) in &demoted {
        let mut lo = next;
        let mut hi = n;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if dist_of(mid) <= d_dem {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        while next < lo {
            merged.push(index.nodes[owner].neighbors[layer][next]);
            next += 1;
        }
        merged.push(dem);
    }
    while next < n {
        merged.push(index.nodes[owner].neighbors[layer][next]);
        next += 1;
    }

    if merged.is_empty() {
        diverse_out.pop();
    } else {
        merged.pop();
    }

    let count = u16::try_from(diverse_out.len()).unwrap_or(DIVERSE_UNKNOWN);
    diverse_out.extend(merged);
    index.nodes[owner].neighbors[layer] = diverse_out;
    set_diverse_count(index, owner, layer, count);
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

/// Worker-scoped beam scratch (MEDULLA-EDGEVDB-ABSORPTION-R002): the visit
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
    use super::super::{Cand, HnswIndex};
    use super::{
        add_reverse_link, diverse_count, select_neighbors, set_diverse_count, BEAM_SCRATCH,
        DIVERSE_UNKNOWN,
    };
    use crate::flat::Metric;
    use rand::{Rng, SeedableRng};
    use rand_chacha::ChaCha8Rng;

    // spec: MEDULLA-EDGEVDB-ABSORPTION-R001
    #[test]
    fn diversity_selection_rejects_redundant_neighbors() {
        // Hand-checkable squared-L2 geometry (owner at the origin):
        //   d1 = (1, 0)     dist 1     — east diverse link
        //   d2 = (0, 3)     dist 9     — north diverse link, dist(d1,d2) = 10
        //   b1 = (1.2, 0)   dist 1.44  — too close to d1 (0.04): backfill only
        //   b2 = (0, 3.1)   dist 9.61  — too close to d2 (0.01): backfill only
        //   link = (0.9, 0) dist 0.81  — the reverse link under test
        let mut index = HnswIndex::new(2, Metric::L2, 2, 4, 42);
        for (id, vector) in [
            (0u64, vec![0.0f32, 0.0]),
            (1, vec![1.0, 0.0]),
            (2, vec![0.0, 3.0]),
            (3, vec![1.2, 0.0]),
            (4, vec![0.0, 3.1]),
            (5, vec![0.9, 0.0]),
        ] {
            index.insert(id, vector);
        }

        // ── Unit: the diversity invariant and the accounted ordered layout. ──
        let cands = [
            Cand {
                dist: 1.0,
                node: 1,
                id: 1,
            },
            Cand {
                dist: 1.44,
                node: 3,
                id: 3,
            },
            Cand {
                dist: 9.0,
                node: 2,
                id: 2,
            },
            Cand {
                dist: 9.61,
                node: 4,
                id: 4,
            },
        ];
        // m = 2: b1 is rejected (too close to the already-selected d1) and
        // the farther d2 in a distinct direction wins — the selection covers
        // distinct directions instead of two copies of the east direction.
        let (selected, diverse) = select_neighbors(&index, &cands, 2);
        assert_eq!(selected, vec![1, 2]);
        assert_eq!(diverse, 2);
        // m = 3: the rejected b1 backfills the free slot — the result is laid
        // out [diverse..., backfilled...] and the accounted prefix (2) marks
        // the boundary.
        let (selected, diverse) = select_neighbors(&index, &cands, 3);
        assert_eq!(selected, vec![1, 2, 3]);
        assert_eq!(diverse, 2);

        // ── Construction: the reverse links `insert` adds follow the ordered
        // backfill. The owner's full layer-0 list is hand-set to the fixture's
        // post-construction shape: [d1, d2, b1, b2] with accounted prefix 2. ──
        let owner = 0usize;
        index.nodes[owner].neighbors[0] = vec![1, 2, 3, 4];

        // (a) Accounting inactive (as after a reload): full re-selection over
        // the existing neighbours plus the new link — the pre-change path,
        // reusing `select_neighbors` on the same candidate multiset.
        set_diverse_count(&mut index, owner, 0, DIVERSE_UNKNOWN);
        add_reverse_link(&mut index, owner, 5, 0, 4);
        let with_link = [
            Cand {
                dist: 1.0,
                node: 1,
                id: 1,
            },
            Cand {
                dist: 9.0,
                node: 2,
                id: 2,
            },
            Cand {
                dist: 1.44,
                node: 3,
                id: 3,
            },
            Cand {
                dist: 9.61,
                node: 4,
                id: 4,
            },
            Cand {
                dist: 0.81,
                node: 5,
                id: 5,
            },
        ];
        let (expected, expected_diverse) = select_neighbors(&index, &with_link, 4);
        assert_eq!(index.nodes[owner].neighbors[0], expected);
        assert_eq!(diverse_count(&index, owner, 0), expected_diverse);
        // Hand-check: the kept link leads the diverse prefix, d2 stays
        // diverse, d1 (pruned by the link) and b1 backfill nearest-first, and
        // b2 (the farthest backfilled) is evicted.
        assert_eq!(expected, vec![5, 2, 1, 3]);
        assert_eq!(expected_diverse, 2);

        // (b) Accounting established: the incremental placement reaches the
        // same ordered-backfill result — the link joins the diverse prefix,
        // d1 demotes into the backfilled range, the farthest backfilled (b2)
        // is evicted, and capacity holds at m_max.
        index.nodes[owner].neighbors[0] = vec![1, 2, 3, 4];
        set_diverse_count(&mut index, owner, 0, 2);
        add_reverse_link(&mut index, owner, 5, 0, 4);
        assert_eq!(index.nodes[owner].neighbors[0], vec![5, 2, 1, 3]);
        assert_eq!(diverse_count(&index, owner, 0), 2);
    }

    /// A real `insert` build keeps the accounting invariants at every layer:
    /// capacity is never exceeded, the accounted prefix is in range, and an
    /// established layout has both halves ordered by distance to the owner.
    #[test]
    fn add_reverse_link_invariants_hold_on_a_real_build() {
        let mut rng = ChaCha8Rng::seed_from_u64(3);
        let mut index = HnswIndex::new(4, Metric::L2, 8, 64, 7);
        for id in 0..300u64 {
            // Two separated clusters: layer-0 lists fill and overflow
            // repeatedly, exercising both placement paths.
            let mut vector: Vec<f32> = (0..4).map(|_| rng.gen::<f32>() * 2.0 - 1.0).collect();
            vector[0] += if id % 2 == 0 { -3.0 } else { 3.0 };
            index.insert(id, vector);
        }
        for (node_idx, node) in index.nodes.iter().enumerate() {
            for layer in 0..node.neighbors.len() {
                let m_max = if layer == 0 { index.m0 } else { index.m };
                let list = &node.neighbors[layer];
                assert!(
                    list.len() <= m_max,
                    "capacity exceeded at node {node_idx} layer {layer}"
                );
                let count = diverse_count(&index, node_idx, layer);
                if count != DIVERSE_UNKNOWN {
                    // Established accounting: the accounted prefix is in
                    // range, and both halves are ordered by distance to the
                    // owner. An unaccounted list (a fresh push, a reload)
                    // carries no prefix claim.
                    assert!(
                        usize::from(count) <= list.len(),
                        "accounted prefix out of range at node {node_idx} layer {layer}"
                    );
                    let ordered = usize::from(count);
                    for (i, window) in list.windows(2).enumerate() {
                        let in_same_half = (i < ordered) == (i + 1 < ordered);
                        if in_same_half {
                            let near = index
                                .metric
                                .distance(&node.vector, &index.nodes[window[0]].vector);
                            let far = index
                                .metric
                                .distance(&node.vector, &index.nodes[window[1]].vector);
                            assert!(
                                near <= far,
                                "layout unsorted at node {node_idx} layer {layer}"
                            );
                        }
                    }
                }
            }
        }
    }

    // spec: MEDULLA-EDGEVDB-ABSORPTION-R002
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
