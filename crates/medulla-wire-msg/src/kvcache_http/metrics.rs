//! Evidence for the KV-cache tier policy (MEDULLA-DURABLE-KERNEL-R800.5).
//!
//! The counter `medulla_kvcache_policy_total{tier,event}` counts every decision of
//! every [`medulla_kvcache::PolicyTier`] in the process: the served answer cache
//! (`tier="answer"`) and the shared block store (`tier="block"`). The newest
//! [`TRACE_CAPACITY`] decisions are kept in a fixed-size ring so `GET /kv/stats` can
//! replay them in O(1) per decision and O(1) overall. An entry holds a key digest,
//! a tenant digest, the event, the worth and the refusal reason; it never holds a
//! key, a value or a tenant name.
//!
//! The rendition and promotion evidence of MEDULLA-DURABLE-KERNEL-R083.9.7 lives here
//! too: `medulla_kvcache_rendition_total{precision,event}`,
//! `medulla_kvcache_promote_total{event}` and the histogram
//! `medulla_kvcache_promote_plan_seconds`. None of them holds a session token, a block
//! body, a bearer credential or a tenant name; a promotion enters the trace as the digest
//! of its session, its step and its promote and demote counts.

use medulla_kernel::lock_recovery::LockRecovery;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, OnceLock};

use medulla_kvcache::{content_hash, PolicyDecision, PolicyEvent, PolicyObserver};

/// How many decisions the replayable trace keeps.
pub(super) const TRACE_CAPACITY: usize = 1_024;

/// Hex digits of a digest kept in the trace.
const DIGEST_HEX: usize = 16;

struct TraceEntry {
    seq: u64,
    tier: String,
    event: PolicyEvent,
    key_digest: String,
    tenant_digest: String,
    worth: f64,
    reason: Option<&'static str>,
}

/// A rendition route outcome (MEDULLA-DURABLE-KERNEL-R083.9.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RenditionEvent {
    /// A rendition was stored or deduplicated.
    Stored,
    /// A rendition was served.
    Hit,
    /// A rendition read found nothing of that precision.
    Unavailable,
    /// A rendition route refused its input.
    Refused,
}

impl RenditionEvent {
    fn as_str(self) -> &'static str {
        match self {
            Self::Stored => "stored",
            Self::Hit => "hit",
            Self::Unavailable => "unavailable",
            Self::Refused => "refused",
        }
    }
}

/// A promotion route outcome (MEDULLA-DURABLE-KERNEL-R083.9.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PromoteEvent {
    /// A report was accepted.
    Report,
    /// Blocks were named for promotion (counted per block).
    Promoted,
    /// Blocks were named for demotion (counted per block).
    Demoted,
    /// A report repeated the last step and got the stored plan.
    Replayed,
    /// A report carried a step below the last one.
    Stale,
    /// A report was refused for any other reason.
    Refused,
}

impl PromoteEvent {
    fn as_str(self) -> &'static str {
        match self {
            Self::Report => "report",
            Self::Promoted => "promoted",
            Self::Demoted => "demoted",
            Self::Replayed => "replayed",
            Self::Stale => "stale",
            Self::Refused => "refused",
        }
    }
}

/// Upper bounds, in seconds, of the plan-time histogram buckets.
const PLAN_BUCKETS_SECONDS: [f64; 7] = [0.000_05, 0.000_1, 0.000_25, 0.000_5, 0.001, 0.0025, 0.005];

/// How many recent plan times the p99 is read from.
const PLAN_SAMPLES: usize = 1_024;

struct PromotionTrace {
    seq: u64,
    session_digest: String,
    step: u64,
    promote: u64,
    demote: u64,
}

#[derive(Default)]
struct State {
    counts: BTreeMap<(String, &'static str), u64>,
    ring: VecDeque<TraceEntry>,
    next_seq: u64,
    renditions: BTreeMap<(String, &'static str), u64>,
    rendition_stored: BTreeMap<String, (u64, u64)>,
    promote: BTreeMap<&'static str, u64>,
    plan_buckets: [u64; PLAN_BUCKETS_SECONDS.len() + 1],
    plan_count: u64,
    plan_sum_seconds: f64,
    plan_recent_us: VecDeque<u64>,
    promotions: VecDeque<PromotionTrace>,
}

/// The decision counters and the newest-decision ring.
pub(super) struct PolicyMetrics {
    state: Mutex<State>,
}

/// A short, stable digest of `text`: what the trace keeps instead of the text.
fn digest(text: &str) -> String {
    content_hash(text.as_bytes())[..DIGEST_HEX].to_string()
}

impl PolicyMetrics {
    fn new() -> Self {
        Self {
            state: Mutex::new(State::default()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // A poisoned lock only means another thread panicked mid-record; the counters
        // are still valid integers, so keep serving them.
        self.state.lock_recovering("kvcache metrics counters")
    }

    /// Total decisions of `event` in `tier`.
    #[cfg(test)]
    pub(super) fn total(&self, tier: &str, event: PolicyEvent) -> u64 {
        self.lock()
            .counts
            .get(&(tier.to_string(), event.as_str()))
            .copied()
            .unwrap_or(0)
    }

    /// Hits over hits plus misses across every tier; `0.0` before any lookup.
    pub(super) fn hit_ratio(&self) -> f64 {
        let state = self.lock();
        let sum = |event: PolicyEvent| -> u64 {
            state
                .counts
                .iter()
                .filter(|((_, name), _)| *name == event.as_str())
                .map(|(_, total)| *total)
                .sum()
        };
        let (hits, misses) = (sum(PolicyEvent::Hit), sum(PolicyEvent::Miss));
        if hits + misses == 0 {
            0.0
        } else {
            hits as f64 / (hits + misses) as f64
        }
    }

    /// One rendition route outcome for `precision` (a wire token, or `invalid` for a token
    /// the store refused).
    pub(super) fn rendition_event(&self, precision: &str, event: RenditionEvent) {
        *self
            .lock()
            .renditions
            .entry((precision.to_string(), event.as_str()))
            .or_insert(0) += 1;
    }

    /// A newly stored rendition of `bytes` bytes, for the per-precision totals of
    /// `GET /kv/stats`.
    pub(super) fn rendition_stored(&self, precision: &str, bytes: u64) {
        let mut state = self.lock();
        let totals = state
            .rendition_stored
            .entry(precision.to_string())
            .or_default();
        totals.0 += 1;
        totals.1 += bytes;
    }

    /// `n` promotion outcomes of `event`.
    pub(super) fn promote_event(&self, event: PromoteEvent, n: u64) {
        if n > 0 {
            *self.lock().promote.entry(event.as_str()).or_insert(0) += n;
        }
    }

    /// One plan computed in `elapsed`.
    pub(super) fn observe_plan(&self, elapsed: std::time::Duration) {
        let seconds = elapsed.as_secs_f64();
        let mut state = self.lock();
        let bucket = PLAN_BUCKETS_SECONDS
            .iter()
            .position(|bound| seconds <= *bound)
            .unwrap_or(PLAN_BUCKETS_SECONDS.len());
        state.plan_buckets[bucket] += 1;
        state.plan_count += 1;
        state.plan_sum_seconds += seconds;
        if state.plan_recent_us.len() == PLAN_SAMPLES {
            state.plan_recent_us.pop_front();
        }
        state.plan_recent_us.push_back(elapsed.as_micros() as u64);
    }

    /// One promotion in the trace: the digest of its session, never the token itself.
    pub(super) fn record_promotion(&self, session: &str, step: u64, promote: usize, demote: usize) {
        let mut state = self.lock();
        let seq = state.next_seq;
        state.next_seq += 1;
        if state.promotions.len() == TRACE_CAPACITY {
            state.promotions.pop_front();
        }
        state.promotions.push_back(PromotionTrace {
            seq,
            session_digest: digest(session),
            step,
            promote: promote as u64,
            demote: demote as u64,
        });
    }

    /// Count and bytes of the renditions stored so far, per precision.
    pub(super) fn renditions_json(&self) -> serde_json::Value {
        let state = self.lock();
        let mut out = serde_json::Map::new();
        for (precision, (count, bytes)) in &state.rendition_stored {
            out.insert(
                precision.clone(),
                serde_json::json!({ "count": count, "bytes": bytes }),
            );
        }
        let counters: Vec<_> = state
            .renditions
            .iter()
            .map(|((precision, event), total)| {
                serde_json::json!({ "precision": precision, "event": event, "value": total })
            })
            .collect();
        serde_json::json!({
            "stored": out,
            "counter": "medulla_kvcache_rendition_total",
            "counters": counters,
        })
    }

    /// Live sessions, the report totals, the plan p99 in microseconds and the trace.
    pub(super) fn promote_json(&self, live_sessions: usize) -> serde_json::Value {
        let state = self.lock();
        let mut recent: Vec<u64> = state.plan_recent_us.iter().copied().collect();
        recent.sort_unstable();
        let plan_p99_us = recent.len().checked_sub(1).map_or(0, |last| {
            recent[((recent.len() as f64 * 0.99) as usize).min(last)]
        });
        let counters: Vec<_> = state
            .promote
            .iter()
            .map(|(event, total)| serde_json::json!({ "event": event, "value": total }))
            .collect();
        let trace: Vec<_> = state
            .promotions
            .iter()
            .map(|entry| {
                serde_json::json!({
                    "seq": entry.seq,
                    "session_digest": entry.session_digest,
                    "step": entry.step,
                    "promote": entry.promote,
                    "demote": entry.demote,
                })
            })
            .collect();
        serde_json::json!({
            "sessions": live_sessions,
            "reports": state.promote.get("report").copied().unwrap_or(0),
            "plan_p99_us": plan_p99_us,
            "counter": "medulla_kvcache_promote_total",
            "counters": counters,
            "histogram": "medulla_kvcache_promote_plan_seconds",
            "plan_count": state.plan_count,
            "trace_capacity": TRACE_CAPACITY,
            "trace": trace,
        })
    }

    /// The counters, the hit ratio and the replayable trace, oldest decision first.
    pub(super) fn snapshot_json(&self) -> serde_json::Value {
        let hit_ratio = self.hit_ratio();
        let state = self.lock();
        let counters: Vec<_> = state
            .counts
            .iter()
            .map(|((tier, event), total)| {
                serde_json::json!({ "tier": tier, "event": event, "value": total })
            })
            .collect();
        let trace: Vec<_> = state
            .ring
            .iter()
            .map(|entry| {
                serde_json::json!({
                    "seq": entry.seq,
                    "tier": entry.tier,
                    "event": entry.event.as_str(),
                    "key_digest": entry.key_digest,
                    "tenant_digest": entry.tenant_digest,
                    "worth": entry.worth,
                    "reason": entry.reason,
                })
            })
            .collect();
        serde_json::json!({
            "counter": "medulla_kvcache_policy_total",
            "counters": counters,
            "hit_ratio": hit_ratio,
            "trace_capacity": TRACE_CAPACITY,
            "trace": trace,
        })
    }

    /// The counter in Prometheus text exposition.
    #[cfg(test)]
    pub(super) fn render_prometheus(&self) -> String {
        let state = self.lock();
        state
            .counts
            .iter()
            .map(|((tier, event), total)| {
                format!(
                    "medulla_kvcache_policy_total{{tier=\"{tier}\",event=\"{event}\"}} {total}\n"
                )
            })
            .collect()
    }

    /// The rendition counter, the promotion counter and the plan-time histogram in
    /// Prometheus text exposition.
    #[cfg(test)]
    pub(super) fn render_promotion_prometheus(&self) -> String {
        let state = self.lock();
        let mut text = String::new();
        for ((precision, event), total) in &state.renditions {
            text.push_str(&format!(
                "medulla_kvcache_rendition_total{{precision=\"{precision}\",event=\"{event}\"}} {total}\n"
            ));
        }
        for (event, total) in &state.promote {
            text.push_str(&format!(
                "medulla_kvcache_promote_total{{event=\"{event}\"}} {total}\n"
            ));
        }
        let mut cumulative = 0;
        for (bound, count) in PLAN_BUCKETS_SECONDS.iter().zip(state.plan_buckets.iter()) {
            cumulative += count;
            text.push_str(&format!(
                "medulla_kvcache_promote_plan_seconds_bucket{{le=\"{bound}\"}} {cumulative}\n"
            ));
        }
        text.push_str(&format!(
            "medulla_kvcache_promote_plan_seconds_bucket{{le=\"+Inf\"}} {}\n\
             medulla_kvcache_promote_plan_seconds_sum {}\n\
             medulla_kvcache_promote_plan_seconds_count {}\n",
            state.plan_count, state.plan_sum_seconds, state.plan_count
        ));
        text
    }
}

impl PolicyObserver for PolicyMetrics {
    fn record(&self, decision: &PolicyDecision<'_>) {
        let entry = TraceEntry {
            seq: 0,
            tier: decision.tier.to_string(),
            event: decision.event,
            key_digest: digest(decision.key_digest),
            tenant_digest: digest(decision.tenant),
            worth: decision.worth,
            reason: decision.reason,
        };
        let mut state = self.lock();
        *state
            .counts
            .entry((entry.tier.clone(), decision.event.as_str()))
            .or_insert(0) += 1;
        let seq = state.next_seq;
        state.next_seq += 1;
        if state.ring.len() == TRACE_CAPACITY {
            state.ring.pop_front();
        }
        state.ring.push_back(TraceEntry { seq, ..entry });
    }
}

/// Forwards to the process-wide metrics, which the tier observer slot owns.
struct Forward(&'static PolicyMetrics);

impl PolicyObserver for Forward {
    fn record(&self, decision: &PolicyDecision<'_>) {
        self.0.record(decision);
    }
}

static GLOBAL: OnceLock<PolicyMetrics> = OnceLock::new();

/// The process-wide metrics, registered as the tier observer on first use.
pub(super) fn global() -> &'static PolicyMetrics {
    let metrics = GLOBAL.get_or_init(PolicyMetrics::new);
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    REGISTERED.get_or_init(|| medulla_kvcache::install_observer(Box::new(Forward(metrics))));
    metrics
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decision<'a>(event: PolicyEvent, key: &'a str) -> PolicyDecision<'a> {
        PolicyDecision {
            tier: "block",
            event,
            tenant: "tenant-a",
            key_digest: key,
            worth: 0.5,
            reason: None,
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R800.5
    #[test]
    fn ring_keeps_the_newest_decisions_and_no_names() {
        let metrics = PolicyMetrics::new();
        for index in 0..(TRACE_CAPACITY + 10) {
            metrics.record(&decision(PolicyEvent::Admitted, &format!("key-{index}")));
        }
        metrics.record(&decision(PolicyEvent::Hit, "key-0"));
        metrics.record(&decision(PolicyEvent::Miss, "key-1"));

        let snapshot = metrics.snapshot_json();
        let trace = snapshot["trace"].as_array().unwrap();
        assert_eq!(trace.len(), TRACE_CAPACITY);
        assert_eq!(trace.last().unwrap()["event"], "miss");
        assert_eq!(
            metrics.total("block", PolicyEvent::Admitted),
            (TRACE_CAPACITY + 10) as u64
        );
        assert_eq!(metrics.hit_ratio(), 0.5);
        let text = snapshot.to_string();
        assert!(!text.contains("tenant-a"), "no tenant name in the trace");
        assert!(!text.contains("key-0\""), "no key in the trace");
        assert!(metrics
            .render_prometheus()
            .contains("medulla_kvcache_policy_total{tier=\"block\",event=\"hit\"} 1"));
    }

    // spec: MEDULLA-DURABLE-KERNEL-R083.9.7
    #[test]
    fn rendition_and_promotion_counters_render_without_tokens() {
        let metrics = PolicyMetrics::new();
        metrics.rendition_event("q8", RenditionEvent::Stored);
        metrics.rendition_stored("q8", 4_096);
        metrics.rendition_event("q8", RenditionEvent::Hit);
        metrics.rendition_event("k2v1-g128", RenditionEvent::Unavailable);
        metrics.rendition_event("invalid", RenditionEvent::Refused);
        metrics.promote_event(PromoteEvent::Report, 1);
        metrics.promote_event(PromoteEvent::Promoted, 5);
        metrics.promote_event(PromoteEvent::Demoted, 0);
        metrics.promote_event(PromoteEvent::Stale, 1);
        metrics.observe_plan(std::time::Duration::from_micros(120));
        metrics.observe_plan(std::time::Duration::from_micros(900));
        metrics.record_promotion("secret-session-token", 9, 5, 2);

        let text = metrics.render_promotion_prometheus();
        for line in [
            "medulla_kvcache_rendition_total{precision=\"q8\",event=\"stored\"} 1",
            "medulla_kvcache_rendition_total{precision=\"k2v1-g128\",event=\"unavailable\"} 1",
            "medulla_kvcache_promote_total{event=\"promoted\"} 5",
            "medulla_kvcache_promote_total{event=\"stale\"} 1",
            "medulla_kvcache_promote_plan_seconds_bucket{le=\"0.00025\"} 1",
            "medulla_kvcache_promote_plan_seconds_bucket{le=\"+Inf\"} 2",
            "medulla_kvcache_promote_plan_seconds_count 2",
        ] {
            assert!(text.contains(line), "missing {line:?} in\n{text}");
        }
        assert!(!text.contains("demoted"), "a zero count adds no series");

        let renditions = metrics.renditions_json();
        assert_eq!(renditions["stored"]["q8"]["count"], 1);
        assert_eq!(renditions["stored"]["q8"]["bytes"], 4_096);
        let promote = metrics.promote_json(3);
        assert_eq!(promote["sessions"], 3);
        assert_eq!(promote["reports"], 1);
        assert_eq!(promote["plan_p99_us"], 900);
        assert_eq!(promote["trace"][0]["step"], 9);
        assert_eq!(promote["trace"][0]["promote"], 5);
        assert_eq!(promote["trace"][0]["demote"], 2);
        for rendered in [text, renditions.to_string(), promote.to_string()] {
            assert!(
                !rendered.contains("secret-session-token"),
                "no session token in any series, stat or trace entry"
            );
        }
        assert_ne!(
            promote["trace"][0]["session_digest"],
            serde_json::Value::Null
        );
    }
}
