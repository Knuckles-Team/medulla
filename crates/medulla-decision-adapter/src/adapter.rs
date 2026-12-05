//! The query-side adapter head (EH-396): fit, evaluate and apply.
//!
//! The model is `q' = q + sum_i g_i (u_i . q) u_i` over orthonormal `u_i` with
//! `|g_i| <= max_gain`. Directions come from the judged contrast operator
//! `M = sum_items 1/2 (q d^T + d q^T)`, `d = mean(cited) - mean(hard negatives)`:
//! its dominant eigen-directions are where moving the query most separates
//! what an independently judged answer cited from what it passed over.
//! Directions are found by projected power iteration (never forming the
//! `d x d` matrix); each gain is then chosen from a fixed grid (zero included)
//! to maximise training pairwise accuracy, so a direction that does not help
//! gets gain zero. Everything is serial over the caller's item order with
//! correctly rounded IEEE arithmetic only, so a fit replays bit-identically.

use medulla_decision_types::decision::statistical::feedback::{FeedbackEvent, FeedbackOutcome};
use medulla_decision_types::{
    decision::statistical::retrieval_adapter::AdapterDirection,
    decision::statistical::retrieval_adapter::AdapterScope,
    decision::statistical::retrieval_adapter::AdapterSide,
    decision::statistical::retrieval_adapter::QueryAdapterBody,
    decision::statistical::retrieval_adapter::QUERY_ADAPTER_SCHEMA_VERSION,
    decision::statistical::retrieval_adapter::UNIT_SCALE_BITS,
};
use medulla_types_contract::contract::BoundedVec;
use std::collections::BTreeMap;

/// Power-iteration steps per direction.
const POWER_STEPS: usize = 64;
/// Below this norm a vector is treated as zero.
const EPSILON: f64 = 1e-12;
/// The gain grid, as fractions of `max_gain`, zero first so ties keep zero.
const GAIN_GRID: [f64; 7] = [0.0, 0.25, -0.25, 0.5, -0.5, 1.0, -1.0];
/// The two-sided 95% normal quantile of the Wilson bound.
const WILSON_Z: f64 = 1.959_963_984_540_054;
const Q16: f64 = 65_536.0;

/// The training label a feedback event gives one evidence unit
/// (MEDULLA-DECISION-ENGINE-R100.1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedbackLabel {
    /// The unit helped: outcome `Ok`.
    Positive,
    /// The unit did not help: outcome `Error` or `Correction`.
    HardNegative,
}

/// The label of every `(record id, evidence id)` the `events` name. Outcome `Ok`
/// labels positive; `Error` and `Correction` label hard-negative. For one
/// record and evidence id the label with the latest `event_time_ms` wins, and a
/// tie goes to the hard-negative label. The result does not depend on the
/// order of `events`.
pub fn feedback_labels(events: &[FeedbackEvent]) -> BTreeMap<(String, String), FeedbackLabel> {
    let mut latest: BTreeMap<(String, String), (u64, FeedbackLabel)> = BTreeMap::new();
    for event in events {
        let label = match event.outcome {
            FeedbackOutcome::Ok => FeedbackLabel::Positive,
            FeedbackOutcome::Error | FeedbackOutcome::Correction => FeedbackLabel::HardNegative,
        };
        for evidence_id in event.evidence_ids.iter() {
            let key = (event.record_id.clone(), evidence_id.clone());
            let candidate = (event.event_time_ms, label);
            latest
                .entry(key)
                .and_modify(|held| {
                    let newer = candidate.0 > held.0;
                    let tie_to_negative =
                        candidate.0 == held.0 && candidate.1 == FeedbackLabel::HardNegative;
                    if newer || tie_to_negative {
                        *held = candidate;
                    }
                })
                .or_insert(candidate);
        }
    }
    latest
        .into_iter()
        .map(|(key, (_, label))| (key, label))
        .collect()
}

/// One judged retrieval: its query and the stored vectors of what the answer
/// cited (`positives`) and passed over while ranking it higher (`negatives`).
#[derive(Debug, Clone, PartialEq)]
pub struct JudgedItem {
    pub query: Vec<f64>,
    pub positives: Vec<Vec<f64>>,
    pub negatives: Vec<Vec<f64>>,
}

/// One fitted direction.
#[derive(Debug, Clone, PartialEq)]
pub struct Direction {
    pub unit: Vec<f64>,
    pub gain: f64,
}

/// The held-out comparison of adapted against base ranking.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Evaluation {
    pub n: u64,
    pub wins: u64,
    pub losses: u64,
    pub ties: u64,
    pub base_mrr: f64,
    pub adapted_mrr: f64,
    pub win_rate_lower: f64,
}

fn dot(left: &[f64], right: &[f64]) -> f64 {
    left.iter().zip(right).map(|(a, b)| a * b).sum()
}

fn norm(v: &[f64]) -> f64 {
    dot(v, v).sqrt()
}

fn mean(rows: &[Vec<f64>], dim: usize) -> Vec<f64> {
    let mut out = vec![0.0; dim];
    for row in rows {
        for (slot, value) in out.iter_mut().zip(row) {
            *slot += value;
        }
    }
    let n = rows.len() as f64;
    out.iter_mut().for_each(|slot| *slot /= n);
    out
}

/// `(q, d)` per usable item: both sides present and the declared width.
fn contrasts(items: &[JudgedItem], dim: usize) -> Vec<(&[f64], Vec<f64>)> {
    items
        .iter()
        .filter(|item| {
            item.query.len() == dim && !item.positives.is_empty() && !item.negatives.is_empty()
        })
        .map(|item| {
            let pos = mean(&item.positives, dim);
            let neg = mean(&item.negatives, dim);
            let d = pos.iter().zip(&neg).map(|(p, n)| p - n).collect();
            (item.query.as_slice(), d)
        })
        .collect()
}

fn apply_contrast(pairs: &[(&[f64], Vec<f64>)], v: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0; v.len()];
    for (q, d) in pairs {
        let (qv, dv) = (dot(q, v), dot(d, v));
        for ((slot, qi), di) in out.iter_mut().zip(q.iter()).zip(d) {
            *slot += 0.5 * (qi * dv + di * qv);
        }
    }
    out
}

/// Remove every found direction's component from `v`, then normalise it;
/// `None` when nothing is left.
fn orthonormalise(mut v: Vec<f64>, found: &[Vec<f64>]) -> Option<Vec<f64>> {
    for u in found {
        let projection = dot(&v, u);
        v.iter_mut()
            .zip(u)
            .for_each(|(slot, ui)| *slot -= projection * ui);
    }
    let length = norm(&v);
    (length > EPSILON).then(|| v.iter().map(|x| x / length).collect())
}

fn start_vector(pairs: &[(&[f64], Vec<f64>)], dim: usize, found: &[Vec<f64>]) -> Option<Vec<f64>> {
    let mut seed = vec![0.0; dim];
    for (_, d) in pairs {
        seed.iter_mut().zip(d).for_each(|(slot, di)| *slot += di);
    }
    orthonormalise(seed, found).or_else(|| {
        (0..dim).find_map(|axis| {
            let mut basis = vec![0.0; dim];
            basis[axis] = 1.0;
            orthonormalise(basis, found)
        })
    })
}

fn dominant_direction(
    pairs: &[(&[f64], Vec<f64>)],
    dim: usize,
    found: &[Vec<f64>],
) -> Option<Vec<f64>> {
    let mut v = start_vector(pairs, dim, found)?;
    for _ in 0..POWER_STEPS {
        v = orthonormalise(apply_contrast(pairs, &v), found)?;
    }
    Some(v)
}

/// Apply fitted directions to one query vector.
pub fn apply(directions: &[Direction], query: &[f64]) -> Vec<f64> {
    let mut out = query.to_vec();
    for direction in directions {
        let scale = direction.gain * dot(&direction.unit, query);
        out.iter_mut()
            .zip(&direction.unit)
            .for_each(|(slot, ui)| *slot += scale * ui);
    }
    out
}

/// `(correctly ordered pairs, pairs)` of one item under a query.
fn ordered_pairs(item: &JudgedItem, query: &[f64]) -> (u64, u64) {
    let mut right = 0;
    let mut total = 0;
    for p in &item.positives {
        let sp = dot(query, p);
        for n in &item.negatives {
            total += 1;
            right += u64::from(sp > dot(query, n));
        }
    }
    (right, total)
}

fn pairwise_accuracy(items: &[JudgedItem], directions: &[Direction]) -> f64 {
    let (right, total) = items.iter().fold((0_u64, 0_u64), |(r, t), item| {
        let (ri, ti) = ordered_pairs(item, &apply(directions, &item.query));
        (r + ri, t + ti)
    });
    if total == 0 {
        return 0.0;
    }
    right as f64 / total as f64
}

fn best_gain(items: &[JudgedItem], fitted: &mut Vec<Direction>, unit: Vec<f64>, max_gain: f64) {
    let mut best = (f64::MIN, 0.0);
    fitted.push(Direction { unit, gain: 0.0 });
    for fraction in GAIN_GRID {
        let gain = fraction * max_gain;
        if let Some(last) = fitted.last_mut() {
            last.gain = gain;
        }
        let score = pairwise_accuracy(items, fitted);
        if score > best.0 {
            best = (score, gain);
        }
    }
    if let Some(last) = fitted.last_mut() {
        last.gain = best.1;
    }
}

/// Fit at most `rank` directions of width `dim`, gains within `max_gain`.
/// Items of another width, or with no cited or no negative vector, are
/// skipped. An empty result means there was nothing to learn.
pub fn fit(items: &[JudgedItem], dim: usize, rank: usize, max_gain: f64) -> Vec<Direction> {
    let pairs = contrasts(items, dim);
    if pairs.is_empty() {
        return Vec::new();
    }
    let usable: Vec<JudgedItem> = items
        .iter()
        .filter(|item| item.query.len() == dim)
        .cloned()
        .collect();
    let mut units: Vec<Vec<f64>> = Vec::new();
    let mut fitted: Vec<Direction> = Vec::new();
    while units.len() < rank {
        let Some(unit) = dominant_direction(&pairs, dim, &units) else {
            break;
        };
        units.push(unit.clone());
        best_gain(&usable, &mut fitted, unit, max_gain);
    }
    fitted
}

/// The reciprocal rank of the best cited unit among cited and negatives.
fn reciprocal_rank(item: &JudgedItem, query: &[f64]) -> Option<f64> {
    let best = item
        .positives
        .iter()
        .map(|p| dot(query, p))
        .fold(None, |acc: Option<f64>, s| {
            Some(acc.map_or(s, |a| a.max(s)))
        })?;
    let above = item
        .negatives
        .iter()
        .filter(|n| dot(query, n) > best)
        .count();
    Some(1.0 / (above + 1) as f64)
}

/// Wilson 95% lower bound of `wins / n`; zero when `n == 0`.
pub fn wilson_lower(wins: u64, n: u64) -> f64 {
    if n == 0 {
        return 0.0;
    }
    let n_f = n as f64;
    let p = wins as f64 / n_f;
    let z2 = WILSON_Z * WILSON_Z;
    let centre = p + z2 / (2.0 * n_f);
    let spread = WILSON_Z * (p * (1.0 - p) / n_f + z2 / (4.0 * n_f * n_f)).sqrt();
    (centre - spread) / (1.0 + z2 / n_f)
}

/// Compare adapted against base ranking on held-out `items`.
pub fn evaluate(items: &[JudgedItem], directions: &[Direction]) -> Evaluation {
    let mut eval = Evaluation {
        n: 0,
        wins: 0,
        losses: 0,
        ties: 0,
        base_mrr: 0.0,
        adapted_mrr: 0.0,
        win_rate_lower: 0.0,
    };
    for item in items {
        let adapted_query = apply(directions, &item.query);
        let (Some(base), Some(adapted)) = (
            reciprocal_rank(item, &item.query),
            reciprocal_rank(item, &adapted_query),
        ) else {
            continue;
        };
        eval.n += 1;
        eval.base_mrr += base;
        eval.adapted_mrr += adapted;
        eval.wins += u64::from(adapted > base);
        eval.losses += u64::from(adapted < base);
        eval.ties += u64::from(adapted == base);
    }
    if eval.n > 0 {
        eval.base_mrr /= eval.n as f64;
        eval.adapted_mrr /= eval.n as f64;
    }
    eval.win_rate_lower = wilson_lower(eval.wins, eval.wins + eval.losses);
    eval
}

/// Angles a fitted index-side direction is searched over, per half turn.
const INDEX_ANGLE_STEPS: usize = 64;

/// The stored vector `d` after the index-side map, normalised: what a cosine
/// search ranks a materialized row by. `None` for a vector the map sends to zero.
fn indexed(directions: &[Direction], d: &[f64]) -> Option<Vec<f64>> {
    let mapped = apply(directions, d);
    let length = norm(&mapped);
    (length > EPSILON).then(|| mapped.iter().map(|x| x / length).collect())
}

/// An item's score of `d` under the index-side map: the cosine search over the
/// materialized rows, up to the query's own norm, which never reorders a row.
fn index_score(directions: &[Direction], query: &[f64], d: &[f64]) -> f64 {
    indexed(directions, d).map_or(f64::MIN, |row| dot(query, &row))
}

fn index_ordered_pairs(item: &JudgedItem, directions: &[Direction]) -> (u64, u64) {
    let mut right = 0;
    let mut total = 0;
    for p in &item.positives {
        let sp = index_score(directions, &item.query, p);
        for n in &item.negatives {
            total += 1;
            right += u64::from(sp > index_score(directions, &item.query, n));
        }
    }
    (right, total)
}

fn index_pairwise_accuracy(items: &[JudgedItem], directions: &[Direction]) -> f64 {
    let (right, total) = items.iter().fold((0_u64, 0_u64), |(r, t), item| {
        let (ri, ti) = index_ordered_pairs(item, directions);
        (r + ri, t + ti)
    });
    if total == 0 {
        return 0.0;
    }
    right as f64 / total as f64
}

/// The plane an index-side direction is searched in: the mean contrast and the
/// mean query, each with the found directions removed. A rescale along one
/// axis of axis-aligned rows is erased by the cosine normalisation, so the
/// direction is chosen by the score the search uses, not by the eigen-direction
/// of the query-side contrast operator.
fn index_plane(
    pairs: &[(&[f64], Vec<f64>)],
    dim: usize,
    found: &[Vec<f64>],
) -> Option<(Vec<f64>, Option<Vec<f64>>)> {
    let mut contrast = vec![0.0; dim];
    let mut query = vec![0.0; dim];
    for (q, d) in pairs {
        contrast.iter_mut().zip(d).for_each(|(slot, x)| *slot += x);
        query
            .iter_mut()
            .zip(q.iter())
            .for_each(|(slot, x)| *slot += x);
    }
    let first = orthonormalise(contrast, found)?;
    let mut with_first = found.to_vec();
    with_first.push(first.clone());
    let second = orthonormalise(query, &with_first);
    Some((first, second))
}

/// Fit at most `rank` index-side directions: each is the unit in the
/// contrast/query plane, and its gain the grid value, that maximise training
/// pairwise accuracy under the materialized cosine score; zero gain keeps
/// ties, so a direction that does not help gets gain zero.
fn fit_index(items: &[JudgedItem], dim: usize, rank: usize, max_gain: f64) -> Vec<Direction> {
    let pairs = contrasts(items, dim);
    if pairs.is_empty() {
        return Vec::new();
    }
    let usable: Vec<JudgedItem> = items
        .iter()
        .filter(|item| item.query.len() == dim)
        .cloned()
        .collect();
    let mut units: Vec<Vec<f64>> = Vec::new();
    let mut fitted: Vec<Direction> = Vec::new();
    while units.len() < rank {
        let Some((first, second)) = index_plane(&pairs, dim, &units) else {
            break;
        };
        let steps = if second.is_some() {
            INDEX_ANGLE_STEPS
        } else {
            1
        };
        let mut best: (f64, Vec<f64>, f64) = (f64::MIN, first.clone(), 0.0);
        for step in 0..steps {
            let angle = std::f64::consts::PI * step as f64 / steps as f64;
            let (c, s) = (angle.cos(), angle.sin());
            let unit: Vec<f64> = match &second {
                Some(second) => first
                    .iter()
                    .zip(second)
                    .map(|(a, b)| c * a + s * b)
                    .collect(),
                None => first.clone(),
            };
            for fraction in GAIN_GRID {
                let gain = fraction * max_gain;
                let mut trial = fitted.clone();
                trial.push(Direction {
                    unit: unit.clone(),
                    gain,
                });
                let score = index_pairwise_accuracy(&usable, &trial);
                if score > best.0 {
                    best = (score, unit.clone(), gain);
                }
            }
        }
        units.push(best.1.clone());
        fitted.push(Direction {
            unit: best.1,
            gain: best.2,
        });
    }
    fitted
}

/// The reciprocal rank of the best cited unit under the index-side score.
fn index_reciprocal_rank(item: &JudgedItem, directions: &[Direction]) -> Option<f64> {
    let best = item
        .positives
        .iter()
        .map(|p| index_score(directions, &item.query, p))
        .fold(None, |acc: Option<f64>, s| {
            Some(acc.map_or(s, |a| a.max(s)))
        })?;
    let above = item
        .negatives
        .iter()
        .filter(|n| index_score(directions, &item.query, n) > best)
        .count();
    Some(1.0 / (above + 1) as f64)
}

fn evaluate_index(items: &[JudgedItem], directions: &[Direction]) -> Evaluation {
    let mut eval = Evaluation {
        n: 0,
        wins: 0,
        losses: 0,
        ties: 0,
        base_mrr: 0.0,
        adapted_mrr: 0.0,
        win_rate_lower: 0.0,
    };
    for item in items {
        let (Some(base), Some(adapted)) = (
            index_reciprocal_rank(item, &[]),
            index_reciprocal_rank(item, directions),
        ) else {
            continue;
        };
        eval.n += 1;
        eval.base_mrr += base;
        eval.adapted_mrr += adapted;
        eval.wins += u64::from(adapted > base);
        eval.losses += u64::from(adapted < base);
        eval.ties += u64::from(adapted == base);
    }
    if eval.n > 0 {
        eval.base_mrr /= eval.n as f64;
        eval.adapted_mrr /= eval.n as f64;
    }
    eval.win_rate_lower = wilson_lower(eval.wins, eval.wins + eval.losses);
    eval
}

/// [`fit`] for the side the adapter applies to: a query-side adapter moves the
/// query; an index-side one is fitted under the cosine score of the
/// materialized, normalised stored vectors.
pub fn fit_for(
    side: AdapterSide,
    items: &[JudgedItem],
    dim: usize,
    rank: usize,
    max_gain: f64,
) -> Vec<Direction> {
    match side {
        AdapterSide::Query => fit(items, dim, rank, max_gain),
        AdapterSide::Index => fit_index(items, dim, rank, max_gain),
    }
}

/// [`evaluate`] for the side the adapter applies to.
pub fn evaluate_for(
    side: AdapterSide,
    items: &[JudgedItem],
    directions: &[Direction],
) -> Evaluation {
    match side {
        AdapterSide::Query => evaluate(items, directions),
        AdapterSide::Index => evaluate_index(items, directions),
    }
}

fn quantise_unit(value: f64) -> i32 {
    let scaled = (value * f64::from(1_u32 << UNIT_SCALE_BITS)).round();
    scaled.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// A value on `Q16`, rounded.
pub fn to_q16(value: f64) -> i64 {
    (value * Q16).round() as i64
}

/// The fixed-point body of fitted directions.
pub fn to_body(
    directions: &[Direction],
    space_digest: &str,
    dim: usize,
    training: (String, u64),
) -> Result<QueryAdapterBody, String> {
    let directions = directions
        .iter()
        .map(|d| {
            Ok(AdapterDirection {
                gain_q16: i32::try_from(to_q16(d.gain)).map_err(|e| e.to_string())?,
                unit_q30: BoundedVec::new(d.unit.iter().map(|x| quantise_unit(*x)).collect())?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let body = QueryAdapterBody {
        schema_version: QUERY_ADAPTER_SCHEMA_VERSION,
        space_digest: space_digest.to_string(),
        dimensions: u32::try_from(dim).map_err(|e| e.to_string())?,
        directions: BoundedVec::new(directions)?,
        training_digest: training.0,
        n_training: training.1,
        revision: 1,
        parent_digest: None,
        side: AdapterSide::Query,
    };
    body.check()?;
    Ok(body)
}

/// The directions a body encodes, dequantised: what evaluation must score,
/// since the quantised body is what would be served.
pub fn directions_of(body: &QueryAdapterBody) -> Vec<Direction> {
    let unit_scale = f64::from(1_u32 << UNIT_SCALE_BITS);
    body.directions
        .iter()
        .map(|d| Direction {
            unit: d
                .unit_q30
                .iter()
                .map(|x| f64::from(*x) / unit_scale)
                .collect(),
            gain: f64::from(d.gain_q16) / Q16,
        })
        .collect()
}

/// The served form of a checked body: `f32` units and gains.
#[derive(Debug, Clone, PartialEq)]
pub struct AdapterKernel {
    units: Vec<Vec<f32>>,
    gains: Vec<f32>,
}

impl AdapterKernel {
    /// Decode a body; refuses one that fails [`QueryAdapterBody::check`].
    pub fn of(body: &QueryAdapterBody) -> Result<Self, String> {
        body.check()?;
        let directions = directions_of(body);
        let units = directions
            .iter()
            .map(|d| d.unit.iter().map(|x| *x as f32).collect())
            .collect();
        let gains = directions.iter().map(|d| d.gain as f32).collect();
        Ok(Self { units, gains })
    }

    /// Width the kernel applies to.
    pub fn dimensions(&self) -> usize {
        self.units.first().map_or(0, Vec::len)
    }

    /// `q + sum_i g_i (u_i . q) u_i`; `None` for a query of another width.
    pub fn apply(&self, query: &[f32]) -> Option<Vec<f32>> {
        if query.len() != self.dimensions() {
            return None;
        }
        let mut out = query.to_vec();
        for (unit, gain) in self.units.iter().zip(&self.gains) {
            let projection: f32 = unit.iter().zip(query).map(|(u, q)| u * q).sum();
            let scale = gain * projection;
            out.iter_mut()
                .zip(unit)
                .for_each(|(slot, ui)| *slot += scale * ui);
        }
        Some(out)
    }
}

/// One judged outcome of a scoped fit: the decision it came from, its judged
/// item and an integer weight (`0` drops it; a capability outcome's reward
/// maps through [`reward_weight`], every other source carries `1`).
#[derive(Debug, Clone, PartialEq)]
pub struct ScopedItem {
    pub decision_id: String,
    pub item: JudgedItem,
    pub weight: u32,
}

/// The weight of a capability outcome: its reward on `Q16`, in whole units of
/// a quarter, so a reward of one counts four times and a reward below an
/// eighth drops out.
pub fn reward_weight(reward_q16: u32) -> u32 {
    (reward_q16.min(1 << 16) * 4 + (1 << 15)) >> 16
}

/// What a scoped fit is bounded by; every figure is a registry knob.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScopedFitParams {
    pub dim: usize,
    pub rank: usize,
    pub max_gain: f64,
    pub holdout_pct: u8,
    pub min_eval_items: u32,
    pub max_resident_bytes: u64,
    /// The side the adapter applies to: it picks the score the fit and its
    /// held-out evaluation use.
    pub side: AdapterSide,
}

/// Why a scoped fit produced no adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopedFitError {
    /// Fewer held-out items than the evaluation needs.
    InsufficientOutcomes { held_out: u64, needed: u32 },
    /// Rank times dimension would not fit the resident-bytes budget.
    MemoryBudget { bytes: u64, max: u64 },
    /// No outcome had both a cited unit and a hard negative.
    NothingToLearn,
}

/// A scoped fit: the snapped directions, their held-out evaluation, the
/// training ids in order, and whether the keep rule holds.
#[derive(Debug, Clone, PartialEq)]
pub struct ScopedFit {
    pub directions: Vec<Direction>,
    pub evaluation: Evaluation,
    pub training_ids: Vec<String>,
    pub held_out: u64,
    pub keep: bool,
}

/// Bytes one resident adapter holds: `rank * dim` single-precision units.
pub fn resident_bytes(rank: usize, dim: usize) -> u64 {
    (rank as u64) * (dim as u64) * 4
}

/// FNV-1a of a decision id: the held-out split hashes the id, so the split is
/// stable across refits and independent of item order.
fn holdout_bucket(decision_id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in decision_id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash % 100
}

/// Whether a decision id is in the held-out share of `holdout_pct` percent.
pub fn is_held_out(decision_id: &str, holdout_pct: u8) -> bool {
    holdout_bucket(decision_id) < u64::from(holdout_pct)
}

/// The directions snapped to the stored fixed point (units on `Q30`, gains
/// on `Q16`): what is evaluated and served, so a refit replays bit for bit.
pub fn snap(directions: &[Direction]) -> Vec<Direction> {
    let unit_scale = f64::from(1_u32 << UNIT_SCALE_BITS);
    directions
        .iter()
        .map(|d| Direction {
            unit: d
                .unit
                .iter()
                .map(|x| f64::from(quantise_unit(*x)) / unit_scale)
                .collect(),
            gain: to_q16(d.gain) as f64 / Q16,
        })
        .collect()
}

/// Fit one scoped adapter. Reuses [`fit`] and [`evaluate`] unchanged for the
/// directions and gains; the training half is repeated by each item's weight,
/// the held-out half (by decision id) is scored as is. Keep needs the Wilson
/// lower bound above one half and an adapted MRR at least the base MRR.
pub fn fit_scoped(
    items: &[ScopedItem],
    params: &ScopedFitParams,
) -> Result<ScopedFit, ScopedFitError> {
    let bytes = resident_bytes(params.rank, params.dim);
    if bytes > params.max_resident_bytes {
        return Err(ScopedFitError::MemoryBudget {
            bytes,
            max: params.max_resident_bytes,
        });
    }
    let mut train: Vec<JudgedItem> = Vec::new();
    let mut training_ids = Vec::new();
    let mut held: Vec<JudgedItem> = Vec::new();
    for scoped in items.iter().filter(|s| s.weight > 0) {
        if is_held_out(&scoped.decision_id, params.holdout_pct) {
            held.push(scoped.item.clone());
        } else {
            training_ids.push(scoped.decision_id.clone());
            train.extend((0..scoped.weight).map(|_| scoped.item.clone()));
        }
    }
    if (held.len() as u64) < u64::from(params.min_eval_items) {
        return Err(ScopedFitError::InsufficientOutcomes {
            held_out: held.len() as u64,
            needed: params.min_eval_items,
        });
    }
    let fitted = fit_for(
        params.side,
        &train,
        params.dim,
        params.rank,
        params.max_gain,
    );
    if fitted.is_empty() {
        return Err(ScopedFitError::NothingToLearn);
    }
    let directions = snap(&fitted);
    let evaluation = evaluate_for(params.side, &held, &directions);
    let keep = evaluation.win_rate_lower > 0.5 && evaluation.adapted_mrr >= evaluation.base_mrr;
    Ok(ScopedFit {
        directions,
        evaluation,
        training_ids,
        held_out: held.len() as u64,
        keep,
    })
}

/// Wilson 95% upper bound of `wins / n`; one when `n == 0`.
pub fn wilson_upper(wins: u64, n: u64) -> f64 {
    1.0 - wilson_lower(n.saturating_sub(wins), n)
}

/// What the post-activation monitor concludes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MonitorVerdict {
    /// Fewer outcomes than `adapter.monitor_min_outcomes`; keep watching.
    Insufficient { outcomes: u64 },
    /// The adapter still helps or is not shown to hurt.
    Healthy {
        evaluation: Evaluation,
        win_rate_upper: f64,
    },
    /// The Wilson upper bound of the win rate fell below one half.
    Rollback {
        evaluation: Evaluation,
        win_rate_upper: f64,
    },
}

/// Dual-score each outcome seen since activation against the base ranking and
/// decide whether to roll back: the win rate's Wilson upper bound below one
/// half over at least `min_outcomes` outcomes.
pub fn monitor_adapter(
    outcomes: &[JudgedItem],
    directions: &[Direction],
    min_outcomes: u64,
) -> MonitorVerdict {
    monitor_adapter_for(AdapterSide::Query, outcomes, directions, min_outcomes)
}

/// [`monitor_adapter`] under the score of the side the adapter applies to.
pub fn monitor_adapter_for(
    side: AdapterSide,
    outcomes: &[JudgedItem],
    directions: &[Direction],
    min_outcomes: u64,
) -> MonitorVerdict {
    let evaluation = evaluate_for(side, outcomes, directions);
    if evaluation.n < min_outcomes {
        return MonitorVerdict::Insufficient {
            outcomes: evaluation.n,
        };
    }
    let win_rate_upper = wilson_upper(evaluation.wins, evaluation.wins + evaluation.losses);
    if win_rate_upper < 0.5 {
        MonitorVerdict::Rollback {
            evaluation,
            win_rate_upper,
        }
    } else {
        MonitorVerdict::Healthy {
            evaluation,
            win_rate_upper,
        }
    }
}

/// What a query is made for, to pick the adapter that applies.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScopeContext {
    pub capability_iri: Option<String>,
    pub corpus_iri: Option<String>,
}

/// The adapter that applies: capability, then corpus, then graph, else
/// `None` (the base query). `active` holds each scope's active adapter.
pub fn resolve_scope<'a, T>(
    context: &ScopeContext,
    active: &'a [(AdapterScope, T)],
) -> Option<&'a T> {
    let find = |wanted: &AdapterScope| active.iter().find(|(s, _)| s == wanted).map(|(_, t)| t);
    context
        .capability_iri
        .as_ref()
        .and_then(|iri| {
            find(&AdapterScope::Capability {
                capability_iri: iri.clone(),
            })
        })
        .or_else(|| {
            context.corpus_iri.as_ref().and_then(|iri| {
                find(&AdapterScope::Corpus {
                    corpus_iri: iri.clone(),
                })
            })
        })
        .or_else(|| find(&AdapterScope::Graph))
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_decision_types::decision::statistical::feedback::FEEDBACK_SCHEMA_VERSION;

    fn event(
        id: &str,
        outcome: FeedbackOutcome,
        evidence: &[&str],
        event_time_ms: u64,
    ) -> FeedbackEvent {
        FeedbackEvent {
            schema_version: FEEDBACK_SCHEMA_VERSION,
            event_id: id.to_string(),
            source_revision: 1,
            record_id: "rec-1".to_string(),
            record_digest: "a".repeat(64),
            option_id: "plan".to_string(),
            actor_id: "user".to_string(),
            outcome,
            evidence_ids: BoundedVec::new(evidence.iter().map(|e| e.to_string()).collect())
                .unwrap(),
            evidence_digests: BoundedVec::new(evidence.iter().map(|_| "b".repeat(64)).collect())
                .unwrap(),
            event_time_ms,
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R100.1.2
    #[test]
    fn latest_feedback_label_wins_and_ties_go_negative() {
        let key = |evidence: &str| ("rec-1".to_string(), evidence.to_string());
        // Ok maps positive; Error and Correction map hard-negative.
        let labels = feedback_labels(&[
            event("a", FeedbackOutcome::Ok, &["u1"], 1),
            event("b", FeedbackOutcome::Error, &["u2"], 1),
            event("c", FeedbackOutcome::Correction, &["u3"], 1),
        ]);
        assert_eq!(labels[&key("u1")], FeedbackLabel::Positive);
        assert_eq!(labels[&key("u2")], FeedbackLabel::HardNegative);
        assert_eq!(labels[&key("u3")], FeedbackLabel::HardNegative);

        // The latest event wins, in either input order.
        let early_bad = event("a", FeedbackOutcome::Error, &["u1"], 5);
        let late_good = event("b", FeedbackOutcome::Ok, &["u1"], 9);
        for events in [
            vec![early_bad.clone(), late_good.clone()],
            vec![late_good.clone(), early_bad.clone()],
        ] {
            assert_eq!(
                feedback_labels(&events)[&key("u1")],
                FeedbackLabel::Positive
            );
        }

        // A tie goes to the hard-negative label, in either input order.
        let good = event("a", FeedbackOutcome::Ok, &["u1"], 7);
        let bad = event("b", FeedbackOutcome::Correction, &["u1"], 7);
        for events in [vec![good.clone(), bad.clone()], vec![bad, good]] {
            assert_eq!(
                feedback_labels(&events)[&key("u1")],
                FeedbackLabel::HardNegative
            );
        }
    }

    /// Cited units lie along axis 1, the negatives the query prefers along
    /// axis 0: the base query ranks the negative first.
    fn item(tilt: f64) -> JudgedItem {
        JudgedItem {
            query: vec![1.0, 0.6 + tilt, 0.0],
            positives: vec![vec![0.2, 1.0, 0.0]],
            negatives: vec![vec![1.0, 0.0, 0.1]],
        }
    }

    #[test]
    fn a_fit_moves_the_query_toward_what_was_cited() {
        let train: Vec<JudgedItem> = (0..8).map(|i| item(f64::from(i) * 0.01)).collect();
        let fitted = fit(&train, 3, 2, 0.5);
        assert!(!fitted.is_empty());
        let held_out: Vec<JudgedItem> = (0..6).map(|i| item(0.05 + f64::from(i) * 0.01)).collect();
        let eval = evaluate(&held_out, &fitted);
        assert_eq!(eval.n, 6);
        assert_eq!(eval.wins, 6);
        assert!(eval.adapted_mrr > eval.base_mrr);
        assert!(fitted.iter().all(|d| d.gain.abs() <= 0.5));
        assert_eq!(
            fit(&train, 3, 2, 0.5),
            fitted,
            "a fit replays bit-identically"
        );
    }

    #[test]
    fn nothing_to_learn_fits_nothing_and_the_body_round_trips() {
        let mut lone = item(0.0);
        lone.negatives.clear();
        assert!(fit(&[lone], 3, 2, 0.5).is_empty());
        let fitted = fit(&[item(0.0), item(0.02)], 3, 1, 0.5);
        let body = to_body(&fitted, "sha256:s", 3, ("sha256:t".to_string(), 2)).unwrap();
        let kernel = AdapterKernel::of(&body).unwrap();
        let served = kernel.apply(&[1.0, 0.6, 0.0]).unwrap();
        let exact = apply(&fitted, &[1.0, 0.6, 0.0]);
        for (a, b) in served.iter().zip(&exact) {
            assert!((f64::from(*a) - b).abs() < 1e-4);
        }
        assert!(kernel.apply(&[1.0]).is_none());
    }

    #[test]
    fn the_wilson_bound_needs_evidence() {
        assert_eq!(wilson_lower(0, 0), 0.0);
        assert!(wilson_lower(3, 3) < 0.5);
        assert!(wilson_lower(30, 30) > 0.5);
    }

    fn scoped_items(count: u32) -> Vec<ScopedItem> {
        (0..count)
            .map(|i| ScopedItem {
                decision_id: format!("decision-{i}"),
                item: item(f64::from(i % 10) * 0.01),
                weight: 1,
            })
            .collect()
    }

    fn params() -> ScopedFitParams {
        ScopedFitParams {
            dim: 3,
            rank: 2,
            max_gain: 0.5,
            holdout_pct: 30,
            min_eval_items: 10,
            max_resident_bytes: 40_960,
            side: AdapterSide::Query,
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R174.7.2
    #[test]
    fn scoped_refit_replays_bit_for_bit() {
        let items = scoped_items(120);
        let first = fit_scoped(&items, &params()).unwrap();
        let mut shuffled = items.clone();
        shuffled.reverse();
        let again = fit_scoped(&items, &params()).unwrap();
        assert_eq!(first, again, "a refit on the same items replays exactly");
        let reordered = fit_scoped(&shuffled, &params()).unwrap();
        assert_eq!(
            first.directions.len(),
            reordered.directions.len(),
            "the held-out split hashes the id, not the position"
        );
        assert_eq!(first.held_out, reordered.held_out);
        let body_a = to_body(&first.directions, "sha256:s", 3, ("t".to_string(), 1)).unwrap();
        let body_b = to_body(&again.directions, "sha256:s", 3, ("t".to_string(), 1)).unwrap();
        assert_eq!(body_a, body_b, "the snapped directions are the stored body");
        assert_eq!(
            directions_of(&body_a),
            first.directions,
            "what is evaluated is exactly what is served"
        );
    }

    // spec: MEDULLA-DECISION-ENGINE-R174.7.2
    #[test]
    fn keep_and_revert_rules() {
        let helpful = fit_scoped(&scoped_items(120), &params()).unwrap();
        assert!(helpful.keep, "{:?}", helpful.evaluation);
        assert!(helpful.evaluation.win_rate_lower > 0.5);
        assert!(helpful.evaluation.adapted_mrr >= helpful.evaluation.base_mrr);

        // Held out items that prefer the base ranking revert the fit.
        let mut items = scoped_items(120);
        for scoped in &mut items {
            if holdout_bucket(&scoped.decision_id) < 30 {
                scoped.item.positives = vec![vec![1.0, 0.0, 0.1]];
                scoped.item.negatives = vec![vec![0.2, 1.0, 0.0]];
            }
        }
        let reverted = fit_scoped(&items, &params()).unwrap();
        assert!(!reverted.keep);

        // Too few held-out outcomes refuse.
        let few = fit_scoped(&scoped_items(6), &params());
        assert!(matches!(
            few,
            Err(ScopedFitError::InsufficientOutcomes { needed: 10, .. })
        ));
        // A zero weight drops the outcome; a reward maps to a weight.
        assert_eq!(reward_weight(0), 0);
        assert_eq!(reward_weight(1 << 16), 4);
        assert_eq!(reward_weight(1 << 15), 2);
    }

    // spec: MEDULLA-DECISION-ENGINE-R174.7.2
    #[test]
    fn memory_cap_refuses_oversize_rank() {
        let big = ScopedFitParams {
            dim: 2_048,
            rank: 8,
            ..params()
        };
        assert_eq!(
            fit_scoped(&scoped_items(120), &big),
            Err(ScopedFitError::MemoryBudget {
                bytes: 65_536,
                max: 40_960
            })
        );
        assert_eq!(resident_bytes(8, 1_024), 32_768);
        let within = ScopedFitParams {
            dim: 1_024,
            rank: 8,
            ..params()
        };
        assert!(!matches!(
            fit_scoped(&[], &within),
            Err(ScopedFitError::MemoryBudget { .. })
        ));
    }

    // spec: MEDULLA-DECISION-ENGINE-R174.7.2.1
    #[test]
    fn monitor_rolls_back_on_degrading_outcomes() {
        let fitted = fit_scoped(&scoped_items(120), &params()).unwrap();
        let improving: Vec<JudgedItem> = (0..60).map(|i| item(f64::from(i % 10) * 0.01)).collect();
        assert!(matches!(
            monitor_adapter(&improving, &fitted.directions, 50),
            MonitorVerdict::Healthy { .. }
        ));
        let degrading: Vec<JudgedItem> = (0..60)
            .map(|_| JudgedItem {
                query: vec![1.0, 0.6, 0.0],
                positives: vec![vec![1.0, 0.0, 0.1]],
                negatives: vec![vec![0.2, 1.0, 0.0]],
            })
            .collect();
        match monitor_adapter(&degrading, &fitted.directions, 50) {
            MonitorVerdict::Rollback { win_rate_upper, .. } => assert!(win_rate_upper < 0.5),
            other => panic!("expected a rollback, got {other:?}"),
        }
        assert_eq!(
            monitor_adapter(&degrading[..10], &fitted.directions, 50),
            MonitorVerdict::Insufficient { outcomes: 10 }
        );
        assert!(wilson_upper(0, 0) > 0.99);
    }

    // spec: MEDULLA-DECISION-ENGINE-R174.7.2.1
    #[test]
    fn resolution_order_prefers_the_narrowest_scope() {
        let corpus = || AdapterScope::Corpus {
            corpus_iri: "urn:corpus".to_string(),
        };
        let capability = || AdapterScope::Capability {
            capability_iri: "urn:capability".to_string(),
        };
        let active = vec![
            (AdapterScope::Graph, "graph"),
            (corpus(), "corpus"),
            (capability(), "capability"),
        ];
        let both = ScopeContext {
            capability_iri: Some("urn:capability".to_string()),
            corpus_iri: Some("urn:corpus".to_string()),
        };
        assert_eq!(resolve_scope(&both, &active), Some(&"capability"));
        let corpus_only = ScopeContext {
            capability_iri: Some("urn:unfitted".to_string()),
            corpus_iri: Some("urn:corpus".to_string()),
        };
        assert_eq!(resolve_scope(&corpus_only, &active), Some(&"corpus"));
        assert_eq!(
            resolve_scope(&ScopeContext::default(), &active),
            Some(&"graph")
        );
        let none: Vec<(AdapterScope, &str)> = vec![(corpus(), "corpus")];
        assert_eq!(resolve_scope(&ScopeContext::default(), &none), None);
    }
}
