//! Synthetic attention trace for MEDULLA-DURABLE-KERNEL-R042.8, shared by the nightly
//! bench `promote` and the determinism test.
//!
//! Block ranks follow a Zipf law. Every `move_every` steps a fraction of the hot set
//! trades places with cold blocks, so the predictor has to follow a moving target. A
//! fixed seed makes every run produce the same masses.

/// The fixed seed of the R042.8 trace.
pub const SEED: u64 = 0x5eed;

/// Parameters of a trace.
#[derive(Clone, Copy, Debug)]
pub struct TraceSpec {
    pub seed: u64,
    pub blocks: usize,
    pub steps: usize,
    /// Zipf exponent of the mass by rank.
    pub exponent: f64,
    /// Blocks in the hot set (the top ranks).
    pub hot_set: usize,
    /// The hot set moves every this many steps.
    pub move_every: usize,
    /// Share of the hot set that moves.
    pub move_fraction: f64,
}

impl Default for TraceSpec {
    /// 4 096 blocks, 2 000 steps, Zipf 1.1, 1 percent of the hot set moving every 50 steps.
    fn default() -> Self {
        Self {
            seed: SEED,
            blocks: 4_096,
            steps: 2_000,
            exponent: 1.1,
            hot_set: 256,
            move_every: 50,
            move_fraction: 0.01,
        }
    }
}

/// The masses of every step.
pub struct AttentionTrace {
    pub spec: TraceSpec,
    /// `masses[step][block]`.
    pub masses: Vec<Vec<f32>>,
}

fn next(state: &mut u64) -> u64 {
    // SplitMix64.
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn unit(state: &mut u64) -> f64 {
    (next(state) >> 11) as f64 / (1u64 << 53) as f64
}

/// The block hashes of a trace, in token order.
pub fn hashes(blocks: usize) -> Vec<String> {
    (0..blocks).map(|i| format!("blk-{i:06}")).collect()
}

/// Generate the trace of `spec`.
pub fn generate(spec: &TraceSpec) -> AttentionTrace {
    let mut rng = spec.seed;
    let mut rank: Vec<usize> = (0..spec.blocks).collect();
    for i in (1..spec.blocks).rev() {
        let j = (next(&mut rng) % (i as u64 + 1)) as usize;
        rank.swap(i, j);
    }
    let weight: Vec<f64> = (0..spec.blocks)
        .map(|r| 1.0 / ((r + 1) as f64).powf(spec.exponent))
        .collect();
    let moving = ((spec.hot_set as f64 * spec.move_fraction).round() as usize).max(1);
    let mut masses = Vec::with_capacity(spec.steps);
    for step in 0..spec.steps {
        if step > 0 && step % spec.move_every == 0 {
            for _ in 0..moving {
                let hot = loop {
                    let candidate = (next(&mut rng) % spec.blocks as u64) as usize;
                    if rank[candidate] < spec.hot_set {
                        break candidate;
                    }
                };
                let cold = loop {
                    let candidate = (next(&mut rng) % spec.blocks as u64) as usize;
                    if rank[candidate] >= spec.hot_set {
                        break candidate;
                    }
                };
                rank.swap(hot, cold);
            }
        }
        masses.push(
            (0..spec.blocks)
                .map(|block| {
                    let jitter = 1.0 + (unit(&mut rng) - 0.5) * 0.02;
                    (weight[rank[block]] * jitter) as f32
                })
                .collect(),
        );
    }
    AttentionTrace {
        spec: *spec,
        masses,
    }
}

impl AttentionTrace {
    /// The `k` blocks with the most mass summed over the `horizon` steps after `step`
    /// (fewer when the trace ends), ties to the lower index.
    pub fn oracle_top(&self, step: usize, k: usize, horizon: usize) -> Vec<usize> {
        let end = (step + horizon + 1).min(self.masses.len());
        let mut sum = vec![0f64; self.spec.blocks];
        for masses in &self.masses[(step + 1).min(end)..end] {
            for (total, mass) in sum.iter_mut().zip(masses) {
                *total += f64::from(*mass);
            }
        }
        let mut order: Vec<usize> = (0..self.spec.blocks).collect();
        order.sort_by(|&a, &b| sum[b].total_cmp(&sum[a]).then(a.cmp(&b)));
        order.truncate(k);
        order
    }
}

/// Share of `oracle` that `selected` covers.
pub fn recall(selected: &[bool], oracle: &[usize]) -> f64 {
    if oracle.is_empty() {
        return 1.0;
    }
    oracle.iter().filter(|&&index| selected[index]).count() as f64 / oracle.len() as f64
}
