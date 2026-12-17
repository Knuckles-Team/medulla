//! IVF-PQ index with an OPQ rotation and an SQ8 refine tier (CONCEPT:MEDULLA-KG.sharding.semantic-embedding-store-backed).
//!
//! Pipeline (the production recall recipe the spike deferred):
//!   1. **OPQ rotation** `R` — an orthogonal `dim*dim` matrix learned at train
//!      time that re-aligns the embedding axes so product-quantization distortion
//!      is minimised. Every vector is rotated by `R` before coarse-assignment and
//!      PQ encoding; queries are rotated the same way. This is the single biggest
//!      lever on raw-PQ candidate quality.
//!   2. **IVF coarse quantizer** — `nlist` k-means cells; a vector lands in its
//!      nearest cell's posting list. Search probes the `nprobe` nearest cells.
//!   3. **PQ codes** — the rotated residual (vector − cell centroid) is split into
//!      `m` subspaces, each encoded to one of 256 codebook entries → `m` bytes per
//!      vector. Search scores candidates with an Asymmetric Distance Computation
//!      (ADC) table: integer code → precomputed sub-distance, summed. No decode.
//!   4. **SQ8 refine tier** — a scalar-quantized (1 byte/dim) copy of each rotated
//!      vector. Search over-fetches `refine_factor*k` ADC candidates, then re-ranks
//!      them with the near-exact SQ8 distance. THIS is what recovers recall to the
//!      production target: ADC finds the right neighbourhood cheaply, SQ8 orders it
//!      accurately. The SQ8 tier costs `dim` bytes/vec (≈ the codes again), kept as
//!      a separate mmappable buffer so it can live on disk.

use crate::linalg::{identity, orthogonal_polar, rotate, transpose};
use medulla_numeric::cluster::{
    self, nearest as nearest_centroid, sq_dist, CancelToken, ClusterConfig, ClusterRefusal,
    FitArgs, NoProgress, ProgressSink, Rows,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::OnceLock;

mod search;

/// PQ codebook entries per subspace (8-bit codes).
pub const PQ_KSUB: usize = 256;

/// One encoded row produced by `add`: (id, ivf-cell, PQ code, SQ8 code, sq_min, sq_scale).
type EncodedRow = (u64, u32, Vec<u8>, Vec<u8>, f32, f32);

/// One row that survived the metadata/deletion checks during an ADC scan.
/// Keeping the row ordinal lets selection use the same deterministic total order
/// even when duplicate external ids have identical approximate distances.
#[derive(Clone, Copy, Debug)]
struct AdcCandidate {
    row: usize,
    distance: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IvfPqParams {
    /// Embedding dimension.
    pub dim: usize,
    /// Number of IVF (coarse) cells. Rule of thumb ≈ √N.
    pub nlist: usize,
    /// Number of PQ subquantizers (`dim` must be divisible by `m`).
    pub m: usize,
    /// Clustering-kernel settings for the coarse and PQ codebooks. The seed below
    /// replaces `cluster.seed`. Not persisted: a runtime choice of the trainer.
    #[serde(skip)]
    pub cluster: ClusterConfig,
    /// OPQ outer iterations (rotation ↔ PQ-retrain alternations). 0 ⇒ identity
    /// rotation (plain IVF-PQ, no OPQ).
    pub opq_iters: usize,
    /// Train RNG seed.
    pub seed: u64,
}

impl Default for IvfPqParams {
    fn default() -> Self {
        Self {
            dim: 768,
            nlist: 1024,
            m: 96,
            cluster: ClusterConfig::default(),
            opq_iters: 8,
            seed: 42,
        }
    }
}

/// A single hit: external id + (approximate, then refined) distance — smaller is
/// nearer. The semantic layer converts to a cosine-like similarity.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchResult {
    pub id: u64,
    pub distance: f32,
}

/// Per-search tuning. `nprobe` cells probed; `refine_factor*k` ADC candidates are
/// over-fetched and re-ranked by the SQ8 tier (set `refine = false` to skip it).
#[derive(Clone, Copy, Debug)]
pub struct SearchParams {
    pub nprobe: usize,
    pub refine: bool,
    pub refine_factor: usize,
}

impl Default for SearchParams {
    fn default() -> Self {
        Self {
            nprobe: 16,
            refine: true,
            refine_factor: 8,
        }
    }
}

/// The trained, persistable IVF-PQ+OPQ index with its SQ8 refine tier.
#[derive(Serialize, Deserialize)]
pub struct IvfPq {
    pub dim: usize,
    pub nlist: usize,
    pub m: usize,
    pub dsub: usize,
    /// OPQ rotation, row-major `dim*dim`. Identity when `opq_iters == 0`.
    pub rotation: Vec<f32>,
    /// IVF coarse centroids in the **rotated** space (`nlist*dim`).
    pub coarse_centroids: Vec<f32>,
    /// PQ codebooks in the **rotated residual** space (`m*256*dsub`).
    pub pq_centroids: Vec<f32>,
    /// PQ codes, `N*m` u8 — the bulk (mmappable on disk).
    pub codes: Vec<u8>,
    /// SQ8 refine tier: per-vector min/scale + `N*dim` u8 quantized rotated
    /// vectors. `sq_min`/`sq_scale` are per-row so each vector quantizes tightly.
    pub sq_codes: Vec<u8>,
    pub sq_min: Vec<f32>,
    pub sq_scale: Vec<f32>,
    /// External ids, parallel to rows.
    pub ids: Vec<u64>,
    /// Which IVF cell each row landed in (lets us rebuild postings in one pass).
    pub list_of: Vec<u32>,
    /// Tombstones: 1 byte/row (1 = deleted).
    pub deleted: Vec<u8>,
    /// Live posting lists, rebuilt from `list_of` on load (never serialized).
    #[serde(skip)]
    pub postings: Vec<Vec<u32>>,
    /// Derived row directory and tombstone count (never serialized, cold after a
    /// load or a compaction).
    #[serde(skip, default)]
    pub lookup: RowLookup,
}

/// What an insert, an overwrite or a tombstone check needs to know about the
/// stored rows without reading all of them (MEDULLA-CLUSTER-R009.3).
///
/// The directory maps an external id to its row ordinals, and the count holds the
/// tombstoned rows. Each is derived by one pass over the rows on first use, then
/// kept current by [`IvfPq::add`] and [`IvfPq::delete`], so the cost of one of
/// those calls does not depend on how many rows the index holds.
#[derive(Default)]
pub struct RowLookup {
    rows_by_id: OnceLock<HashMap<u64, Vec<u32>>>,
    /// Tombstoned rows plus one; zero while they have not been counted.
    dead_plus_one: AtomicUsize,
    /// Whole-index passes made to derive the two values above.
    passes: AtomicU64,
}

impl IvfPq {
    /// Train the OPQ rotation + coarse + PQ codebooks on a representative sample.
    /// Returns an empty (no rows) index ready for `add`.
    // CONCEPT:MEDULLA-KG.retrieval.ann-build-span — span ANN index-build (train) throughput; no-op without a subscriber.
    #[tracing::instrument(
        skip(params, training),
        fields(n_training = training.len(), nlist = params.nlist, m = params.m)
    )]
    pub fn train(params: &IvfPqParams, training: &[Vec<f32>]) -> Self {
        Self::train_with(params, training, &TrainHooks::default())
            .unwrap_or_else(|refusal| panic!("index training refused: {refusal}"))
    }

    /// [`IvfPq::train`] with cancellation and progress. A cancelled run returns
    /// `CLUSTERING_CANCELLED` and no index.
    pub fn train_with(
        params: &IvfPqParams,
        training: &[Vec<f32>],
        hooks: &TrainHooks<'_>,
    ) -> Result<Self, ClusterRefusal> {
        // The whole build, including the rotation and residual maps, runs on the
        // kernel's bounded pool and never on the global one (MEDULLA-CLUSTER-R011.3).
        cluster::run_in_pool(params.cluster.resolved_threads(), || {
            Self::train_inner(params, training, hooks)
        })
    }

    fn train_inner(
        params: &IvfPqParams,
        training: &[Vec<f32>],
        hooks: &TrainHooks<'_>,
    ) -> Result<Self, ClusterRefusal> {
        #[cfg(feature = "gpu-cuda")]
        crate::cuda_assign::register_cuda_backend();
        let dim = params.dim;
        assert!(
            params.m > 0 && dim.is_multiple_of(params.m),
            "dim must be divisible by m"
        );
        assert!(!training.is_empty(), "training set must be non-empty");
        let dsub = dim / params.m;

        // ---- OPQ: alternate (rotate data → train PQ → update rotation). The
        // coarse quantizer is trained ONCE on the rotated data after R converges;
        // the PQ codebooks here are bootstrap copies refined inside the loop.
        let mut rotation = identity(dim);
        let mut pq_centroids = vec![0.0f32; params.m * PQ_KSUB * dsub];

        for it in 0..params.opq_iters.max(1) {
            // Rotate the (whole-vector) training set by the current R.
            let rotated: Vec<Vec<f32>> = training
                .par_iter()
                .map(|v| rotate(&rotation, v, dim))
                .collect();

            // Train PQ subspace codebooks directly on the rotated vectors (OPQ
            // optimises the joint rotation+quantizer; the coarse residual is folded
            // in once R is fixed, below).
            pq_centroids = train_pq(&rotated, dim, params.m, dsub, params, hooks)?;

            // On the last OPQ iteration we keep R fixed; otherwise update it.
            if params.opq_iters == 0 || it + 1 == params.opq_iters.max(1) {
                break;
            }

            // Reconstruct each rotated vector from its PQ codes, then update R to
            // the orthogonal matrix best mapping originals → reconstructions:
            //   R = polar(  Σ x_i · x̂_iᵀ )  where x̂ is the PQ reconstruction.
            // Accumulate M = Σ recon · originalᵀ (rotated-space recon vs raw input).
            let m_acc =
                opq_cross_covariance(training, &rotated, &pq_centroids, params.m, dsub, dim);
            let m_f32: Vec<f32> = m_acc.iter().map(|&x| x as f32).collect();
            // R = U Vᵀ from SVD(M); apply as the new rotation (Rᵀ maps raw→rotated).
            rotation = transpose(&orthogonal_polar(&m_f32, dim), dim);
        }

        // ---- Coarse quantizer over the ROTATED training vectors.
        let rotated: Vec<Vec<f32>> = training
            .par_iter()
            .map(|v| rotate(&rotation, v, dim))
            .collect();
        let coarse_centroids = train_coarse(&rotated, dim, params, hooks)?;
        let nlist = coarse_centroids.len() / dim;

        // ---- Re-train PQ on the rotated RESIDUALS (vector − its coarse centroid),
        // which is what `add` encodes — the final production codebooks.
        let residuals: Vec<Vec<f32>> = rotated
            .par_iter()
            .map(|rv| {
                let c = nearest_centroid(rv, &coarse_centroids, dim, nlist);
                let base = c * dim;
                (0..dim)
                    .map(|d| rv[d] - coarse_centroids[base + d])
                    .collect()
            })
            .collect();
        let pq_centroids = train_pq(&residuals, dim, params.m, dsub, params, hooks)?;

        Ok(IvfPq {
            dim,
            nlist,
            m: params.m,
            dsub,
            rotation,
            coarse_centroids,
            pq_centroids,
            codes: Vec::new(),
            sq_codes: Vec::new(),
            sq_min: Vec::new(),
            sq_scale: Vec::new(),
            ids: Vec::new(),
            list_of: Vec::new(),
            deleted: Vec::new(),
            postings: vec![Vec::new(); nlist],
            lookup: RowLookup::default(),
        })
    }

    /// The image of `v` in the rotated space the coarse centroids live in.
    pub fn rotate_to_index_space(&self, v: &[f32]) -> Vec<f32> {
        rotate(&self.rotation, v, self.dim)
    }

    /// Encode + append a batch of `(id, vector)`. Append-only IVF-list insert — no
    /// rebuild. Both the PQ code and the SQ8 refine row are written.
    // CONCEPT:MEDULLA-KG.retrieval.ann-build-span — span ANN incremental-build (add) throughput; no-op without a subscriber.
    #[tracing::instrument(skip(self, items), fields(n_items = items.len(), dim = self.dim))]
    pub fn add(&mut self, items: &[(u64, Vec<f32>)]) {
        let dim = self.dim;
        let encoded: Vec<EncodedRow> = items
            .par_iter()
            .map(|(id, v)| {
                let rv = rotate(&self.rotation, v, dim);
                let c = nearest_centroid(&rv, &self.coarse_centroids, dim, self.nlist);
                let base = c * dim;
                let resid: Vec<f32> = (0..dim)
                    .map(|d| rv[d] - self.coarse_centroids[base + d])
                    .collect();
                let code = encode_residual(self, &resid);
                let (sq, mn, sc) = sq8_encode(&rv);
                (*id, c as u32, code, sq, mn, sc)
            })
            .collect();

        for (id, cell, code, sq, mn, sc) in encoded {
            let row = self.ids.len() as u32;
            self.ids.push(id);
            self.list_of.push(cell);
            self.deleted.push(0);
            self.codes.extend_from_slice(&code);
            self.sq_codes.extend_from_slice(&sq);
            self.sq_min.push(mn);
            self.sq_scale.push(sc);
            self.postings[cell as usize].push(row);
            if let Some(directory) = self.lookup.rows_by_id.get_mut() {
                directory.entry(id).or_default().push(row);
            }
        }
    }

    /// Tombstone every row carrying `id` (an overwrite re-adds then deletes the old
    /// row). Returns the number tombstoned. The rows are read from the id directory,
    /// so the call costs the rows of `id`, not the rows of the index.
    pub fn delete(&mut self, id: u64) -> usize {
        let Self {
            ids,
            deleted,
            lookup,
            ..
        } = self;
        let directory = lookup.rows_by_id.get_or_init(|| {
            lookup.passes.fetch_add(1, AtomicOrdering::Relaxed);
            let mut directory: HashMap<u64, Vec<u32>> = HashMap::with_capacity(ids.len());
            for (row, &stored) in ids.iter().enumerate() {
                directory.entry(stored).or_default().push(row as u32);
            }
            directory
        });
        let mut n = 0;
        for &row in directory.get(&id).into_iter().flatten() {
            if deleted[row as usize] == 0 {
                deleted[row as usize] = 1;
                n += 1;
            }
        }
        if n > 0 && lookup.dead_plus_one.load(AtomicOrdering::Relaxed) != 0 {
            lookup.dead_plus_one.fetch_add(n, AtomicOrdering::Relaxed);
        }
        n
    }

    /// Tombstoned rows. Counted by one pass on first use, then kept by `delete`.
    fn dead_rows(&self) -> usize {
        let known = self.lookup.dead_plus_one.load(AtomicOrdering::Relaxed);
        if known != 0 {
            return known - 1;
        }
        self.lookup.passes.fetch_add(1, AtomicOrdering::Relaxed);
        let dead = self.deleted.iter().filter(|&&d| d == 1).count();
        self.lookup
            .dead_plus_one
            .store(dead + 1, AtomicOrdering::Relaxed);
        dead
    }

    /// Whole-index passes made so far to derive the id directory and the tombstone
    /// count: at most one of each per loaded or compacted index, however many rows
    /// are added or tombstoned afterwards.
    pub fn lookup_passes(&self) -> u64 {
        self.lookup.passes.load(AtomicOrdering::Relaxed)
    }

    /// Rebuild in-RAM posting lists from `list_of` (after a no-rebuild mmap load).
    /// One O(N) integer pass — NO vector math, NO k-means, NO graph build.
    pub fn rebuild_postings(&mut self) {
        let mut postings = vec![Vec::new(); self.nlist];
        for (row, &cell) in self.list_of.iter().enumerate() {
            postings[cell as usize].push(row as u32);
        }
        self.postings = postings;
    }

    /// kNN search: probe `nprobe` cells, ADC-score the candidates, then (if
    /// `refine`) re-rank the top `refine_factor*k` with the SQ8 tier for recall.
    /// The returned hits are nearest-first with deterministic `(distance, id, row)`
    /// tie-breaking; distances are ADC distances without refinement and SQ8-decode
    /// distances after refinement. `nprobe` is clamped to `[1, nlist]`,
    /// `refine_factor` is clamped to at least one when refinement is active, and
    /// `k == 0` returns an empty vector. The search allocates one rotated query,
    /// one residual/table scratch pair reused across probed cells, and a candidate
    /// buffer over the live rows scanned.
    ///
    /// This is the unfiltered form of [`Self::search_filtered`].
    pub fn search(&self, query: &[f32], k: usize, sp: SearchParams) -> Vec<SearchResult> {
        search::search(self, query, k, sp)
    }

    /// kNN search with an optional metadata pre-filter (CONCEPT:MEDULLA-KG.retrieval.hybrid-metadata-prefilter).
    /// `allow`, when present, is tested against each candidate's external id
    /// (`self.ids[row]`) during the ADC probe/scan, so disallowed rows never enter
    /// the candidate buffer and the returned top-k already satisfies the predicate.
    /// `allow == None` is exactly the unfiltered [`Self::search`]. The refine tier
    /// re-ranks only rows that passed the filter, using the same deterministic
    /// `(distance, id, row)` ordering. `k == 0` returns an empty vector; live rows
    /// from the selected cells are scanned in posting order, with residual/table
    /// scratch reused across cells and candidate storage proportional to the rows
    /// admitted by the predicate.
    pub fn search_filtered(
        &self,
        query: &[f32],
        k: usize,
        sp: SearchParams,
        allow: Option<&dyn Fn(u64) -> bool>,
    ) -> Vec<SearchResult> {
        search::search_filtered(self, query, k, sp, allow)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
    /// Count of live (non-tombstoned) rows.
    pub fn live_len(&self) -> usize {
        self.ids.len() - self.dead_rows()
    }
    /// Tombstone fraction in `[0,1]` (drives compaction).
    pub fn tombstone_ratio(&self) -> f32 {
        if self.ids.is_empty() {
            return 0.0;
        }
        self.dead_rows() as f32 / self.ids.len() as f32
    }
}

fn encode_residual(index: &IvfPq, resid: &[f32]) -> Vec<u8> {
    let dsub = index.dsub;
    (0..index.m)
        .map(|sq| {
            let sv = &resid[sq * dsub..(sq + 1) * dsub];
            let book_base = sq * PQ_KSUB * dsub;
            let mut best = 0u8;
            let mut bestd = f32::MAX;
            for k in 0..PQ_KSUB {
                let cb = book_base + k * dsub;
                let mut d = 0.0f32;
                for (a, b) in sv.iter().zip(&index.pq_centroids[cb..cb + dsub]) {
                    let diff = a - b;
                    d += diff * diff;
                }
                if d < bestd {
                    bestd = d;
                    best = k as u8;
                }
            }
            best
        })
        .collect()
}

/// Keep the exact best `limit` items under a total order without ordering the
/// discarded suffix. This is expected O(N), with O(1) selection scratch.
#[inline]
fn retain_best_unordered_by<T, F>(values: &mut Vec<T>, limit: usize, cmp: F)
where
    F: Fn(&T, &T) -> Ordering + Copy,
{
    if limit == 0 {
        values.clear();
    } else if values.len() > limit {
        values.select_nth_unstable_by(limit, cmp);
        values.truncate(limit);
    }
}

/// Select in expected linear time, then order only the retained prefix.
#[inline]
fn retain_best_sorted_by<T, F>(values: &mut Vec<T>, limit: usize, cmp: F)
where
    F: Fn(&T, &T) -> Ordering + Copy,
{
    retain_best_unordered_by(values, limit, cmp);
    values.sort_unstable_by(cmp);
}

/// Nearest-first float order shared by coarse, ADC, and refine selection. NaN is
/// always last so malformed vectors cannot displace a finite candidate.
#[inline]
fn distance_cmp(left: f32, right: f32) -> Ordering {
    match (left.is_nan(), right.is_nan()) {
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (true, true) => left.to_bits().cmp(&right.to_bits()),
        (false, false) => left.total_cmp(&right),
    }
}

#[inline]
fn cell_distance_cmp(left: &(usize, f32), right: &(usize, f32)) -> Ordering {
    distance_cmp(left.1, right.1).then_with(|| left.0.cmp(&right.0))
}

#[inline]
fn search_result_cmp(left: &SearchResult, right: &SearchResult) -> Ordering {
    distance_cmp(left.distance, right.distance).then_with(|| left.id.cmp(&right.id))
}

/// Merge per-shard kNN result lists into ONE global top-k (CONCEPT:MEDULLA-KG.retrieval.scatter-gather). This is
/// the gather half of a cross-shard scatter-gather: each shard returns its LOCAL
/// top-k [`SearchResult`]s (smaller `distance` = nearer) over a SHARED id space, and
/// this reduces them to the globally-nearest `k`. A bounded binary-heap keeps only the
/// `k` best seen so far — the heap root is the CURRENT worst kept hit (largest
/// distance), so a new candidate nearer than the root evicts it. O(total · log k) time,
/// O(k) memory: the full cross-shard candidate list is never materialized. The result
/// is sorted nearest-first, identical to what a single combined index would return.
pub fn merge_topk(shards: &[Vec<SearchResult>], k: usize) -> Vec<SearchResult> {
    use std::cmp::Ordering;
    use std::collections::BinaryHeap;

    if k == 0 {
        return Vec::new();
    }

    // Max-heap on distance: `Ord` puts the LARGEST distance at the root so it is the
    // first evicted once the heap holds `k`. NaN distances sort as "worst" (evicted
    // first), never poisoning the ordering.
    struct Worst(SearchResult);
    impl PartialEq for Worst {
        fn eq(&self, o: &Self) -> bool {
            self.0.distance == o.0.distance
        }
    }
    impl Eq for Worst {}
    impl PartialOrd for Worst {
        fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
            Some(self.cmp(o))
        }
    }
    impl Ord for Worst {
        fn cmp(&self, o: &Self) -> Ordering {
            self.0
                .distance
                .partial_cmp(&o.0.distance)
                .unwrap_or(Ordering::Equal)
        }
    }

    let mut heap: BinaryHeap<Worst> = BinaryHeap::with_capacity(k + 1);
    for shard in shards {
        for r in shard {
            if heap.len() < k {
                heap.push(Worst(r.clone()));
            } else if let Some(top) = heap.peek() {
                if r.distance < top.0.distance {
                    heap.pop();
                    heap.push(Worst(r.clone()));
                }
            }
        }
    }
    let mut out: Vec<SearchResult> = heap.into_iter().map(|w| w.0).collect();
    out.sort_by(|a, b| {
        a.distance
            .partial_cmp(&b.distance)
            .unwrap_or(Ordering::Equal)
    });
    out
}

/// Deterministic gather for the cross-shard scatter (CONCEPT:MEDULLA-KG.query.scatter-knn-merge). Like
/// [`merge_topk`] but under a TOTAL order — distance ascending, then id ascending —
/// so ties resolve to the SMALLER id regardless of which shard delivered a hit or in
/// what order shards answered. This is what makes a scattered kNN reproducible: two
/// candidates at the same distance can straddle the k-boundary, and without an id
/// tiebreak which one is kept would depend on shard arrival order. Same bounded-heap
/// budget as [`merge_topk`]: O(total · log k) time, O(k) memory; the output order is
/// identical to a single combined index that sorts by `(distance, id)` (the
/// convention [`crate::FlatIndex`] uses for its ground-truth top-k).
pub fn merge_topk_stable(shards: &[Vec<SearchResult>], k: usize) -> Vec<SearchResult> {
    use std::cmp::Ordering;
    use std::collections::BinaryHeap;

    if k == 0 {
        return Vec::new();
    }

    // Total "worseness" order: a is worse (evicted sooner) if it is farther, or — at
    // equal distance — has the LARGER id. A NaN distance is treated as the worst.
    #[inline]
    fn worse_than(a: &SearchResult, b: &SearchResult) -> Ordering {
        match a.distance.partial_cmp(&b.distance) {
            Some(Ordering::Equal) | None => a.id.cmp(&b.id),
            Some(o) => o,
        }
    }

    // Max-heap on the total order: the root is the CURRENT worst kept hit, so a
    // candidate that is strictly better (by `(distance, id)`) than the root evicts it.
    struct Worst(SearchResult);
    impl PartialEq for Worst {
        fn eq(&self, o: &Self) -> bool {
            self.0.id == o.0.id && self.0.distance == o.0.distance
        }
    }
    impl Eq for Worst {}
    impl PartialOrd for Worst {
        fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
            Some(self.cmp(o))
        }
    }
    impl Ord for Worst {
        fn cmp(&self, o: &Self) -> Ordering {
            worse_than(&self.0, &o.0)
        }
    }

    let mut heap: BinaryHeap<Worst> = BinaryHeap::with_capacity(k + 1);
    for shard in shards {
        for r in shard {
            if heap.len() < k {
                heap.push(Worst(r.clone()));
            } else if let Some(top) = heap.peek() {
                // Keep the candidate iff it is strictly better than the worst kept.
                if worse_than(r, &top.0) == Ordering::Less {
                    heap.pop();
                    heap.push(Worst(r.clone()));
                }
            }
        }
    }
    let mut out: Vec<SearchResult> = heap.into_iter().map(|w| w.0).collect();
    out.sort_by(worse_than);
    out
}

/// `M = sum_i recon_i * orig_i^T` accumulated in row order. Output rows are computed
/// in parallel and each sums its inputs sequentially, so the bits do not depend on
/// the thread count.
fn opq_cross_covariance(
    training: &[Vec<f32>],
    rotated: &[Vec<f32>],
    pq: &[f32],
    m: usize,
    dsub: usize,
    dim: usize,
) -> Vec<f64> {
    let recons: Vec<Vec<f32>> = rotated
        .par_iter()
        .map(|rot| pq_reconstruct(rot, pq, m, dsub))
        .collect();
    let mut acc = vec![0.0f64; dim * dim];
    acc.par_chunks_mut(dim).enumerate().for_each(|(i, row)| {
        for (rec, orig) in recons.iter().zip(training) {
            let coef = f64::from(rec[i]);
            for (slot, &o) in row.iter_mut().zip(orig) {
                *slot += coef * f64::from(o);
            }
        }
    });
    acc
}

/// Contiguous row-major copy of `vectors` (or of one column range of each row).
fn flatten(vectors: &[Vec<f32>], cols: std::ops::Range<usize>) -> Vec<f32> {
    let mut out = Vec::with_capacity(vectors.len() * cols.len());
    for v in vectors {
        out.extend_from_slice(&v[cols.clone()]);
    }
    out
}

/// Cancellation and progress of one training call.
pub struct TrainHooks<'a> {
    pub cancel: &'a CancelToken,
    pub sink: &'a dyn ProgressSink,
}

impl Default for TrainHooks<'_> {
    fn default() -> Self {
        static NEVER: std::sync::OnceLock<CancelToken> = std::sync::OnceLock::new();
        TrainHooks {
            cancel: NEVER.get_or_init(CancelToken::new),
            sink: &NoProgress,
        }
    }
}

/// Train the coarse quantizer on the kernel. Cells beyond the distinct rows are
/// dropped, so the returned codebook may hold fewer than `nlist` cells.
fn train_coarse(
    rotated: &[Vec<f32>],
    dim: usize,
    params: &IvfPqParams,
    hooks: &TrainHooks<'_>,
) -> Result<Vec<f32>, ClusterRefusal> {
    let flat = flatten(rotated, 0..dim);
    let cfg = ClusterConfig {
        seed: params.seed,
        at_most_k: true,
        labels: false,
        ..params.cluster.clone()
    };
    cluster::fit(FitArgs {
        rows: Rows::new(&flat, rotated.len(), dim),
        k: params.nlist,
        cfg: &cfg,
        sink: hooks.sink,
        cancel: hooks.cancel,
    })
    .map(|out| out.centroids)
}

/// Train `m` PQ subspace codebooks (each 256 entries of `dsub`) over `vectors`,
/// one subspace after another; each fit runs on the kernel's pool.
fn train_pq(
    vectors: &[Vec<f32>],
    dim: usize,
    m: usize,
    dsub: usize,
    params: &IvfPqParams,
    hooks: &TrainHooks<'_>,
) -> Result<Vec<f32>, ClusterRefusal> {
    let mut out = vec![0.0f32; m * PQ_KSUB * dsub];
    for sq in 0..m {
        let sub = flatten(vectors, sq * dsub..(sq + 1) * dsub);
        let cfg = ClusterConfig {
            seed: params.seed ^ (0x9E3779B9u64.wrapping_mul(sq as u64 + 1)),
            at_most_k: true,
            labels: false,
            ..params.cluster.clone()
        };
        let book = cluster::fit(FitArgs {
            rows: Rows::new(&sub, vectors.len(), dsub),
            k: PQ_KSUB,
            cfg: &cfg,
            sink: hooks.sink,
            cancel: hooks.cancel,
        })?
        .centroids;
        let base = sq * PQ_KSUB * dsub;
        out[base..base + book.len()].copy_from_slice(&book);
    }
    let _ = dim;
    Ok(out)
}

/// Reconstruct a vector from its nearest PQ codewords (per subspace).
fn pq_reconstruct(v: &[f32], pq: &[f32], m: usize, dsub: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; m * dsub];
    for sq in 0..m {
        let sv = &v[sq * dsub..(sq + 1) * dsub];
        let book_base = sq * PQ_KSUB * dsub;
        let mut best = 0usize;
        let mut bestd = f32::MAX;
        for k in 0..PQ_KSUB {
            let cb = book_base + k * dsub;
            let mut d = 0.0f32;
            for j in 0..dsub {
                let diff = sv[j] - pq[cb + j];
                d += diff * diff;
            }
            if d < bestd {
                bestd = d;
                best = k;
            }
        }
        let cb = book_base + best * dsub;
        out[sq * dsub..(sq + 1) * dsub].copy_from_slice(&pq[cb..cb + dsub]);
    }
    out
}

/// SQ8-encode a vector: per-row min/scale, each dim → u8. Returns `(codes,min,scale)`.
pub(crate) fn sq8_encode(v: &[f32]) -> (Vec<u8>, f32, f32) {
    let mut mn = f32::MAX;
    let mut mx = f32::MIN;
    for &x in v {
        if x < mn {
            mn = x;
        }
        if x > mx {
            mx = x;
        }
    }
    let range = mx - mn;
    let scale = if range > 0.0 { range / 255.0 } else { 1.0 };
    let inv = if range > 0.0 { 255.0 / range } else { 0.0 };
    let codes = v
        .iter()
        .map(|&x| ((x - mn) * inv).round().clamp(0.0, 255.0) as u8)
        .collect();
    (codes, mn, scale)
}

#[cfg(test)]
mod selection_tests {
    use super::*;

    fn hand_built_index() -> IvfPq {
        IvfPq {
            dim: 1,
            nlist: 1,
            m: 1,
            dsub: 1,
            rotation: vec![1.0],
            coarse_centroids: vec![0.0],
            pq_centroids: vec![0.0; PQ_KSUB],
            // Every ADC code ties; ids/row ordinals therefore exercise the exact
            // selection boundary. SQ8 minima encode values 5,1,4,2,3 exactly.
            codes: vec![0; 5],
            sq_codes: vec![0; 5],
            sq_min: vec![5.0, 1.0, 4.0, 2.0, 3.0],
            sq_scale: vec![1.0; 5],
            ids: vec![50, 10, 40, 20, 30],
            list_of: vec![0; 5],
            deleted: vec![0; 5],
            postings: vec![vec![0, 1, 2, 3, 4]],
            lookup: RowLookup::default(),
        }
    }

    #[test]
    fn adc_and_refine_searches_return_exact_bounded_order() {
        let index = hand_built_index();
        let adc = index.search(
            &[0.0],
            2,
            SearchParams {
                nprobe: 1,
                refine: false,
                refine_factor: 1,
            },
        );
        assert_eq!(adc.iter().map(|hit| hit.id).collect::<Vec<_>>(), [10, 20]);

        let refined = index.search(
            &[0.0],
            2,
            SearchParams {
                nprobe: 1,
                refine: true,
                refine_factor: 10,
            },
        );
        assert_eq!(
            refined
                .iter()
                .map(|hit| (hit.id, hit.distance))
                .collect::<Vec<_>>(),
            [(10, 1.0), (20, 4.0)]
        );
        assert!(index.search(&[0.0], 0, SearchParams::default()).is_empty());
    }

    #[test]
    fn partial_refine_selection_matches_total_full_sort() {
        let input = vec![
            SearchResult {
                id: 90,
                distance: 3.0,
            },
            SearchResult {
                id: 40,
                distance: 1.0,
            },
            SearchResult {
                id: 20,
                distance: 1.0,
            },
            SearchResult {
                id: 10,
                distance: f32::NAN,
            },
            SearchResult {
                id: 50,
                distance: 2.0,
            },
        ];
        let mut expected = input.clone();
        expected.sort_unstable_by(search_result_cmp);
        expected.truncate(3);

        let mut selected = input;
        retain_best_sorted_by(&mut selected, 3, search_result_cmp);

        assert_eq!(selected, expected);
        assert_eq!(
            selected.iter().map(|hit| hit.id).collect::<Vec<_>>(),
            [20, 40, 50]
        );
    }

    #[test]
    fn partial_coarse_selection_matches_total_full_sort() {
        let input = vec![(4, 2.0), (3, 1.0), (1, 1.0), (0, f32::NAN), (2, 1.5)];
        let mut expected = input.clone();
        expected.sort_unstable_by(cell_distance_cmp);
        expected.truncate(3);

        let mut selected = input;
        retain_best_unordered_by(&mut selected, 3, cell_distance_cmp);
        selected.sort_unstable_by(cell_distance_cmp);

        assert_eq!(selected, expected);
        assert_eq!(selected, [(1, 1.0), (3, 1.0), (2, 1.5)]);
    }
}
