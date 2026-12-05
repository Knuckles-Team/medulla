//! Attention-guided promotion of KV-cache renditions (MEDULLA-DURABLE-KERNEL-R083.9.1,
//! R083.9.3, R083.9.4).
//!
//! An inference connector reports the attention mass of every block of one session. The
//! [`PromotionPredictor`] keeps a moving average per block and answers with the blocks to
//! promote to `q8` and the blocks to demote. The predictor is a choice, so the engine owns
//! it; the connector only applies the plan. Session state is a bounded in-memory map entry
//! that exists or does not: it holds no lifecycle states and is rebuilt from the next
//! report, so it is never stored as a row.
//!
//! Every threshold arrives as a [`PromoteKnobs`] value; this leaf crate reads no
//! environment variable.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

use crate::contract::KvTierError;

/// The attention mass one block drew since the last report.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockMass {
    /// The block hash.
    pub hash: String,
    /// The attention mass; finite and not negative.
    pub mass: f32,
}

/// One attention report of a session. `blocks` lists every block of the session in token
/// order; `resident` names the blocks the connector currently holds promoted.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AttentionReport {
    /// The model the session decodes with.
    pub model_id: String,
    /// The model revision.
    pub model_version: String,
    /// Monotonic step counter of the session.
    pub step: u64,
    /// How many blocks may be promoted at once.
    pub capacity_blocks: u32,
    /// The hashes of the blocks currently promoted.
    pub resident: Vec<String>,
    /// Every block of the session, in token order.
    pub blocks: Vec<BlockMass>,
}

/// The answer to one report: what to promote and what to demote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PromotionPlan {
    /// The step the plan answers.
    pub step: u64,
    /// Selected blocks that are not resident.
    pub promote: Vec<String>,
    /// Resident blocks that were not selected.
    pub demote: Vec<String>,
}

/// The thresholds of the predictor and the session map, resolved from the registry knobs
/// `kvcache.promote_*`, `kvcache.attention_*` and `kvcache.session_max_bytes`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PromoteKnobs {
    /// Weight of the newest mass in the moving average.
    pub ema_alpha: f64,
    /// A resident block keeps its place against a newcomer when its average is at least
    /// `1 - hysteresis` times the newcomer's.
    pub hysteresis: f64,
    /// Neighbours promoted beside each ranked block, in token positions.
    pub neighbor_radius: u32,
    /// Leading blocks always selected.
    pub sink_blocks: u32,
    /// Trailing blocks always selected.
    pub recent_blocks: u32,
    /// Most blocks one report may list.
    pub report_max_blocks: u32,
    /// Most live sessions.
    pub sessions_max: u32,
    /// A session idle for longer than this is dropped.
    pub session_idle_ms: u64,
    /// Host-memory bytes one session may hold in renditions.
    pub session_max_bytes: u64,
}

impl Default for PromoteKnobs {
    /// The `KnobConfig` defaults.
    fn default() -> Self {
        Self {
            ema_alpha: 0.5,
            hysteresis: 0.1,
            neighbor_radius: 1,
            sink_blocks: 1,
            recent_blocks: 2,
            report_max_blocks: 65_536,
            sessions_max: 64,
            session_idle_ms: 600_000,
            session_max_bytes: 103_079_215_104,
        }
    }
}

/// FNV-1a over the bytes written: a cheap hasher for the per-report map of resident block
/// hashes. The keys are block hashes the connector already chose, the map lives for one
/// report, and a collision costs only a slower lookup, so the default hasher's
/// flooding resistance buys nothing here and costs a third of the plan time.
#[derive(Default)]
struct Fnv(u64);

impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut hash = if self.0 == 0 {
            0xcbf2_9ce4_8422_2325
        } else {
            self.0
        };
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = hash;
    }
}

type FnvMap<'a, V> = HashMap<&'a str, V, BuildHasherDefault<Fnv>>;

/// Whether `token` is a legal session token: 1 to 128 characters of `[A-Za-z0-9._-]`.
pub fn valid_session_token(token: &str) -> bool {
    (1..=128).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The state of one session: its model identity, last step and plan, the moving average of
/// every block, and the bytes its renditions hold.
#[derive(Debug, Default)]
pub struct AttentionSession {
    model: Option<(String, String)>,
    last_step: Option<u64>,
    last_plan: Option<PromotionPlan>,
    touched_ms: u64,
    ema: Vec<f32>,
    bytes: u64,
}

impl AttentionSession {
    /// Heap bytes this session holds: the averages, the stored plan and the model identity.
    pub fn heap_bytes(&self) -> usize {
        let string = std::mem::size_of::<String>();
        let plan = self.last_plan.as_ref().map_or(0, |plan| {
            plan.promote
                .iter()
                .chain(plan.demote.iter())
                .map(|hash| hash.len() + string)
                .sum()
        });
        let model = self
            .model
            .as_ref()
            .map_or(0, |(id, version)| id.len() + version.len());
        self.ema.len() * std::mem::size_of::<f32>() + plan + model
    }

    /// Bytes of renditions this session holds.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// The last step reported, if any.
    pub fn last_step(&self) -> Option<u64> {
        self.last_step
    }

    /// The tracked block count.
    pub fn tracked_blocks(&self) -> usize {
        self.ema.len()
    }
}

/// The attention predictor: one in-memory map of sessions.
#[derive(Debug, Default)]
pub struct PromotionPredictor {
    sessions: HashMap<String, AttentionSession>,
}

impl PromotionPredictor {
    /// An empty predictor.
    pub fn new() -> Self {
        Self::default()
    }

    /// Live sessions.
    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }

    /// The state of one session.
    pub fn session(&self, session: &str) -> Option<&AttentionSession> {
        self.sessions.get(session)
    }

    /// End a session and clear its tally; `false` when it was not live.
    pub fn end(&mut self, session: &str) -> bool {
        self.sessions.remove(session).is_some()
    }

    /// Plan the promotions a report asks for. See [`observe_with_replay`](Self::observe_with_replay).
    pub fn observe(
        &mut self,
        session: &str,
        report: &AttentionReport,
        knobs: &PromoteKnobs,
        now_ms: u64,
    ) -> Result<PromotionPlan, KvTierError> {
        self.observe_with_replay(session, report, knobs, now_ms)
            .map(|(plan, _)| plan)
    }

    /// [`observe`](Self::observe) that also says whether the plan is the stored plan of a
    /// repeated step.
    ///
    /// A report with the last step returns the stored plan unchanged. A lower step refuses
    /// [`KvTierError::AttentionStepStale`]. A session keeps its first model identity, and a
    /// report under another identity refuses [`KvTierError::ModelVersionMismatch`]. A
    /// refusal changes no state.
    pub fn observe_with_replay(
        &mut self,
        session: &str,
        report: &AttentionReport,
        knobs: &PromoteKnobs,
        now_ms: u64,
    ) -> Result<(PromotionPlan, bool), KvTierError> {
        if !valid_session_token(session) {
            return Err(KvTierError::AttentionReportInvalid);
        }
        let is_resident = validate(report, knobs)?;
        self.sweep(now_ms, knobs);
        if let Some(state) = self.sessions.get_mut(session) {
            if let Some((id, version)) = &state.model {
                if *id != report.model_id || *version != report.model_version {
                    return Err(KvTierError::ModelVersionMismatch);
                }
            }
            match state.last_step {
                Some(last) if report.step < last => return Err(KvTierError::AttentionStepStale),
                Some(last) if report.step == last => {
                    if let Some(plan) = state.last_plan.clone() {
                        state.touched_ms = now_ms;
                        return Ok((plan, true));
                    }
                }
                _ => {}
            }
        }
        let state = self.entry(session, knobs, now_ms);
        state
            .model
            .get_or_insert_with(|| (report.model_id.clone(), report.model_version.clone()));
        state.touched_ms = now_ms;
        let plan = plan_report(state, report, &is_resident, knobs);
        state.last_step = Some(report.step);
        state.last_plan = Some(plan.clone());
        Ok((plan, false))
    }

    /// Add `bytes` of renditions to the session's tally, creating the session when it is
    /// new. A put that would pass `knobs.session_max_bytes` refuses
    /// [`KvTierError::SessionBudgetExceeded`] and changes nothing.
    pub fn charge(
        &mut self,
        session: &str,
        bytes: u64,
        model: Option<(&str, &str)>,
        knobs: &PromoteKnobs,
        now_ms: u64,
    ) -> Result<(), KvTierError> {
        if !valid_session_token(session) {
            return Err(KvTierError::AttentionReportInvalid);
        }
        self.sweep(now_ms, knobs);
        let held = self.sessions.get(session).map_or(0, |state| state.bytes);
        if held.saturating_add(bytes) > knobs.session_max_bytes {
            return Err(KvTierError::SessionBudgetExceeded);
        }
        if let (Some(state), Some((id, version))) = (self.sessions.get(session), model) {
            if let Some((stored_id, stored_version)) = &state.model {
                if stored_id != id || stored_version != version {
                    return Err(KvTierError::ModelVersionMismatch);
                }
            }
        }
        let state = self.entry(session, knobs, now_ms);
        if let Some((id, version)) = model {
            state
                .model
                .get_or_insert_with(|| (id.to_string(), version.to_string()));
        }
        state.bytes += bytes;
        state.touched_ms = now_ms;
        Ok(())
    }

    /// Take back `bytes` of a charge whose put did not store.
    pub fn refund(&mut self, session: &str, bytes: u64) {
        if let Some(state) = self.sessions.get_mut(session) {
            state.bytes = state.bytes.saturating_sub(bytes);
        }
    }

    /// Drop every session idle for longer than `session_idle_ms`.
    fn sweep(&mut self, now_ms: u64, knobs: &PromoteKnobs) {
        self.sessions
            .retain(|_, state| now_ms.saturating_sub(state.touched_ms) <= knobs.session_idle_ms);
    }

    /// The live session `session`, created when absent after evicting the least recently
    /// touched sessions down to `sessions_max - 1`.
    fn entry(&mut self, session: &str, knobs: &PromoteKnobs, now_ms: u64) -> &mut AttentionSession {
        if !self.sessions.contains_key(session) {
            let limit = (knobs.sessions_max as usize).max(1);
            while self.sessions.len() >= limit {
                let oldest = self
                    .sessions
                    .iter()
                    .min_by(|a, b| (a.1.touched_ms, a.0).cmp(&(b.1.touched_ms, b.0)))
                    .map(|(key, _)| key.clone());
                match oldest {
                    Some(key) => self.sessions.remove(&key),
                    None => break,
                };
            }
            self.sessions.insert(
                session.to_string(),
                AttentionSession {
                    touched_ms: now_ms,
                    ..AttentionSession::default()
                },
            );
        }
        self.sessions
            .get_mut(session)
            .expect("the session was just inserted")
    }
}

/// Refuse a report that breaks a bound; otherwise say which of its blocks are resident.
/// One pass over the blocks serves the mass check and the resident check.
fn validate(report: &AttentionReport, knobs: &PromoteKnobs) -> Result<Vec<bool>, KvTierError> {
    let max = knobs.report_max_blocks as usize;
    if report.blocks.len() > max || report.capacity_blocks as usize > max {
        return Err(KvTierError::AttentionReportInvalid);
    }
    let mut resident: FnvMap<'_, bool> = report
        .resident
        .iter()
        .map(|hash| (hash.as_str(), false))
        .collect();
    let mut is_resident = vec![false; report.blocks.len()];
    for (index, block) in report.blocks.iter().enumerate() {
        if !block.mass.is_finite() || block.mass < 0.0 {
            return Err(KvTierError::AttentionReportInvalid);
        }
        if let Some(listed) = resident.get_mut(block.hash.as_str()) {
            *listed = true;
            is_resident[index] = true;
        }
    }
    // A resident block the report does not list is invalid.
    if resident.values().any(|listed| !listed) {
        return Err(KvTierError::AttentionReportInvalid);
    }
    Ok(is_resident)
}

/// Update the averages of `state` from `report` and select the blocks to hold promoted.
fn plan_report(
    state: &mut AttentionSession,
    report: &AttentionReport,
    is_resident: &[bool],
    knobs: &PromoteKnobs,
) -> PromotionPlan {
    let n = report.blocks.len();
    // (1) The moving average; a new block starts at its mass.
    let alpha = knobs.ema_alpha;
    let previous = std::mem::take(&mut state.ema);
    state.ema = report
        .blocks
        .iter()
        .enumerate()
        .map(|(index, block)| match previous.get(index) {
            Some(prev) => {
                (alpha * f64::from(block.mass) + (1.0 - alpha) * f64::from(*prev) + 0.0) as f32
            }
            None => block.mass + 0.0,
        })
        .collect();
    let ema = &state.ema;

    let capacity = (report.capacity_blocks as usize).min(n);
    let mut selected = vec![false; n];
    let mut pinned = vec![false; n];
    let mut count = 0usize;
    let add = |index: usize, selected: &mut [bool], count: &mut usize| {
        if *count < capacity && !selected[index] {
            selected[index] = true;
            *count += 1;
            true
        } else {
            false
        }
    };
    // (2) Sinks and recents, unconditionally.
    let sinks = (knobs.sink_blocks as usize).min(n);
    let recents = (knobs.recent_blocks as usize).min(n);
    for index in (0..sinks).chain(n - recents..n) {
        if add(index, &mut selected, &mut count) {
            pinned[index] = true;
        }
    }
    // (3) Descending average, ties to the lower index; (4) neighbours after each block.
    // The average is never negative or NaN, so its bit pattern orders like its value.
    let mut heap: BinaryHeap<(u32, Reverse<u32>)> = ema
        .iter()
        .enumerate()
        .map(|(index, value)| (value.to_bits(), Reverse(index as u32)))
        .collect();
    let radius = knobs.neighbor_radius as usize;
    while count < capacity {
        let Some((_, Reverse(index))) = heap.pop() else {
            break;
        };
        let index = index as usize;
        if selected[index] || !add(index, &mut selected, &mut count) {
            continue;
        }
        let low = index.saturating_sub(radius);
        let high = (index + radius).min(n - 1);
        for neighbour in low..=high {
            if neighbour != index {
                add(neighbour, &mut selected, &mut count);
            }
        }
    }
    // (5) A resident block that missed selection replaces the weakest newcomer when its
    // average is at least (1 - hysteresis) times the newcomer's.
    let mut missed: Vec<usize> = (0..n).filter(|&i| is_resident[i] && !selected[i]).collect();
    missed.sort_by(|&a, &b| ema[b].total_cmp(&ema[a]).then(a.cmp(&b)));
    let mut newcomers: Vec<usize> = (0..n)
        .filter(|&i| selected[i] && !is_resident[i] && !pinned[i])
        .collect();
    newcomers.sort_by(|&a, &b| ema[a].total_cmp(&ema[b]).then(b.cmp(&a)));
    let keep = 1.0 - knobs.hysteresis;
    for (weakest, &keeper) in newcomers.iter().zip(missed.iter()) {
        if f64::from(ema[keeper]) >= keep * f64::from(ema[*weakest]) {
            selected[*weakest] = false;
            selected[keeper] = true;
        } else {
            break;
        }
    }

    let mut plan = PromotionPlan {
        step: report.step,
        promote: Vec::new(),
        demote: Vec::new(),
    };
    for index in 0..n {
        match (selected[index], is_resident[index]) {
            (true, false) => plan.promote.push(report.blocks[index].hash.clone()),
            (false, true) => plan.demote.push(report.blocks[index].hash.clone()),
            _ => {}
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R083.9.1
    #[cfg(feature = "serde")]
    #[test]
    fn report_and_plan_round_trip_through_json() {
        let report = AttentionReport {
            model_id: "m".into(),
            model_version: "r1".into(),
            step: 7,
            capacity_blocks: 3,
            resident: vec!["b0".into()],
            blocks: vec![
                BlockMass {
                    hash: "b0".into(),
                    mass: 0.25,
                },
                BlockMass {
                    hash: "b1".into(),
                    mass: 1.5,
                },
            ],
        };
        let text = serde_json::to_string(&report).unwrap();
        assert_eq!(
            serde_json::from_str::<AttentionReport>(&text).unwrap(),
            report
        );
        let plan = PromotionPlan {
            step: 7,
            promote: vec!["b1".into()],
            demote: vec![],
        };
        let text = serde_json::to_string(&plan).unwrap();
        assert_eq!(text, r#"{"step":7,"promote":["b1"],"demote":[]}"#);
        assert_eq!(serde_json::from_str::<PromotionPlan>(&text).unwrap(), plan);
        assert!(serde_json::from_str::<AttentionReport>(r#"{"step":1}"#).is_err());
    }

    #[test]
    fn session_tokens_follow_the_grammar() {
        assert!(valid_session_token("run-1.a_B"));
        assert!(valid_session_token(&"x".repeat(128)));
        assert!(!valid_session_token(""));
        assert!(!valid_session_token(&"x".repeat(129)));
        assert!(!valid_session_token("a/b"));
        assert!(!valid_session_token("a b"));
    }
}
