//! Unified scheduling, leader election and cost-bounded resource allocation
//! (MEDULLA-PLACEMENT-R751).
//!
//! One schedule engine computes the due windows of cron, interval and one-shot
//! specs from an injected clock. Ticks are idempotent per schedule and window;
//! a tick replayed after acknowledgement is refused. Singleton daemons act only
//! under a live fence; a stale leader cannot act. Allocation slices never sum
//! above their budget.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::schedule_run::{validate_group, ScheduleBudget};
use medulla_method_contract::schedule_machine::{ScheduleEvent, ScheduleState};
use medulla_method_contract::transition_refused::TransitionRefused;

pub const TICK_REPLAYED_AFTER_ACK: &str = "TICK_REPLAYED_AFTER_ACK";
pub const LEADER_FENCE_EXPIRED: &str = "LEADER_FENCE_EXPIRED";
pub const SLICE_SUM_OVER_BUDGET: &str = "SLICE_SUM_OVER_BUDGET";
pub const INVALID_SCHEDULE: &str = "INVALID_SCHEDULE";
pub const SCHEDULE_NOT_OWNER: &str = "SCHEDULE_NOT_OWNER";
pub const SCHEDULE_NOT_FOUND: &str = "SCHEDULE_NOT_FOUND";
pub const SCHEDULE_EXISTS: &str = "SCHEDULE_EXISTS";

const MINUTE_MS: u64 = 60_000;

/// A refused schedule input, with its stable code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleError {
    pub code: &'static str,
    pub detail: String,
}

impl ScheduleError {
    pub fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for ScheduleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for ScheduleError {}

/// When a schedule fires.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ScheduleSpec {
    /// `minute hour` cron fields (`*`, `n`, `*/n`, comma lists), evaluated per
    /// UTC minute.
    Cron {
        minute: String,
        hour: String,
    },
    Interval {
        every_ms: u64,
        start_ms: u64,
    },
    OneShot {
        at_ms: u64,
    },
}

fn field_matches(field: &str, value: u64, max: u64) -> Result<bool, ScheduleError> {
    let invalid = || ScheduleError::new(INVALID_SCHEDULE, format!("cron field {field:?}"));
    let mut hit = false;
    for part in field.split(',') {
        hit |= match part.strip_prefix("*/") {
            Some(step) => {
                let step: u64 = step.parse().map_err(|_| invalid())?;
                if step == 0 {
                    return Err(invalid());
                }
                value.is_multiple_of(step)
            }
            None if part == "*" => true,
            None => {
                let exact: u64 = part.parse().map_err(|_| invalid())?;
                if exact > max {
                    return Err(invalid());
                }
                value == exact
            }
        };
    }
    Ok(hit)
}

impl ScheduleSpec {
    /// Refuse a zero interval and malformed cron fields.
    pub fn validate(&self) -> Result<(), ScheduleError> {
        match self {
            Self::Interval { every_ms: 0, .. } => Err(ScheduleError::new(
                INVALID_SCHEDULE,
                "interval must be positive",
            )),
            Self::Cron { minute, hour } => {
                field_matches(minute, 0, 59)?;
                field_matches(hour, 0, 23)?;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Refuse a one-shot whose time is over at `now_ms`: it has no window left to fire in.
    pub fn refuse_past(&self, now_ms: u64) -> Result<(), ScheduleError> {
        match self {
            Self::OneShot { at_ms } if *at_ms <= now_ms => Err(ScheduleError::new(
                INVALID_SCHEDULE,
                format!("the one-shot time {at_ms} is over, it is {now_ms} now"),
            )),
            _ => Ok(()),
        }
    }

    /// The window starts in `[from_ms, to_ms)` at which this spec fires.
    pub fn due_windows(&self, from_ms: u64, to_ms: u64) -> Result<Vec<u64>, ScheduleError> {
        self.validate()?;
        Ok(match self {
            Self::OneShot { at_ms } => (from_ms..to_ms)
                .contains(at_ms)
                .then_some(*at_ms)
                .into_iter()
                .collect(),
            Self::Interval { every_ms, start_ms } => {
                let first = if from_ms <= *start_ms {
                    *start_ms
                } else {
                    start_ms + (from_ms - start_ms).div_ceil(*every_ms) * every_ms
                };
                (0..)
                    .map(|k| first + k * every_ms)
                    .take_while(|t| *t < to_ms)
                    .collect()
            }
            Self::Cron { minute, hour } => {
                let mut due = Vec::new();
                let mut t = from_ms.div_ceil(MINUTE_MS) * MINUTE_MS;
                while t < to_ms {
                    let minutes = t / MINUTE_MS;
                    if field_matches(minute, minutes % 60, 59)?
                        && field_matches(hour, (minutes / 60) % 24, 23)?
                    {
                        due.push(t);
                    }
                    t += MINUTE_MS;
                }
                due
            }
        })
    }
}

/// One firing of one schedule for one window.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleTick {
    pub schedule_id: String,
    pub window_start_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickStatus {
    /// First sight: run it.
    Fresh,
    /// Seen and not yet acknowledged: the same tick, run once.
    Duplicate,
}

/// The idempotent tick ledger.
#[derive(Clone, Debug, Default)]
pub struct TickLedger {
    ticks: BTreeMap<ScheduleTick, bool>,
}

impl TickLedger {
    pub fn record(&mut self, tick: &ScheduleTick) -> Result<TickStatus, ScheduleError> {
        match self.ticks.get(tick) {
            None => {
                self.ticks.insert(tick.clone(), false);
                Ok(TickStatus::Fresh)
            }
            Some(false) => Ok(TickStatus::Duplicate),
            Some(true) => Err(ScheduleError::new(
                TICK_REPLAYED_AFTER_ACK,
                format!("{} @ {}", tick.schedule_id, tick.window_start_ms),
            )),
        }
    }

    pub fn acknowledge(&mut self, tick: &ScheduleTick) {
        self.ticks.insert(tick.clone(), true);
    }
}

/// Fenced leadership of one singleton daemon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DaemonLeadership {
    pub daemon: String,
    pub holder: Option<String>,
    pub fence: u64,
    pub expires_ms: u64,
}

impl DaemonLeadership {
    pub fn new(daemon: &str) -> Self {
        Self {
            daemon: daemon.to_string(),
            holder: None,
            fence: 0,
            expires_ms: 0,
        }
    }

    /// Take or renew leadership. A new holder gets a higher fence; a live
    /// lease held by another host is not taken.
    pub fn acquire(&mut self, host: &str, now_ms: u64, ttl_ms: u64) -> Option<u64> {
        let live = now_ms < self.expires_ms;
        match self.holder.as_deref() {
            Some(current) if live && current != host => return None,
            Some(current) if current == host && live => {}
            _ => {
                self.fence += 1;
                self.holder = Some(host.to_string());
            }
        }
        self.expires_ms = now_ms + ttl_ms;
        Some(self.fence)
    }

    /// Whether `host` may act with `fence` now; a stale or expired fence is
    /// refused.
    pub fn authorize(&self, host: &str, fence: u64, now_ms: u64) -> Result<(), ScheduleError> {
        let current = self.holder.as_deref() == Some(host) && fence == self.fence;
        if current && now_ms < self.expires_ms {
            Ok(())
        } else {
            Err(ScheduleError::new(
                LEADER_FENCE_EXPIRED,
                format!(
                    "{host} fence {fence} (current {}) for {}",
                    self.fence, self.daemon
                ),
            ))
        }
    }
}

/// A per-process resource budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceBudget {
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllocationSlice {
    pub owner: String,
    pub amount: u64,
}

/// Accept `slices` only when they sum within the budget.
pub fn allocate(
    budget: ResourceBudget,
    slices: Vec<AllocationSlice>,
) -> Result<Vec<AllocationSlice>, ScheduleError> {
    let sum = slices
        .iter()
        .try_fold(0u64, |acc, s| acc.checked_add(s.amount));
    match sum {
        Some(sum) if sum <= budget.total => Ok(slices),
        _ => Err(ScheduleError::new(
            SLICE_SUM_OVER_BUDGET,
            format!("slices exceed budget {}", budget.total),
        )),
    }
}

/// Release channel visibility: a viewer on a channel sees components on that
/// channel or a more stable one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseChannel {
    Stable,
    Beta,
    Nightly,
}

impl ReleaseChannel {
    pub fn sees(self, component: ReleaseChannel) -> bool {
        component <= self
    }
}

/// Longest schedule name or task kind, in characters.
pub const MAX_SCHEDULE_TEXT: usize = 128;

/// The job a scheduled task kind submits (MEDULLA-PLACEMENT-R751.762).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScheduledJob {
    /// The task kind a schedule names.
    pub task_kind: &'static str,
    /// Association-rule mining parameters of the submitted job.
    pub algorithm: &'static str,
    pub min_support: f64,
    pub min_confidence: f64,
    /// The worker capability the submitted job requires; empty for the engine's own executor.
    pub required_capability: &'static str,
}

/// The task kind whose firing enqueues one `paper_intake` task on the ingest queue instead of
/// submitting an analytics job (MEDULLA-REPO-INGEST-R006.6).
pub const PAPER_INTAKE_TASK_KIND: &str = "paper_intake";
/// The name of the boot-registered paper intake schedule.
pub const PAPER_INTAKE_SCHEDULE: &str = "paper_intake";
/// Refused: a firing whose `run_id` already holds a queue row.
pub const PAPER_INTAKE_DUPLICATE_RUN: &str = "PAPER_INTAKE_DUPLICATE_RUN";

/// The task kind whose firing enqueues one task on the `agent_run` queue of the schedule's tenant
/// (MEDULLA-PLACEMENT-R751.762.1). The engine runs nothing: a consumer claims the queued task and
/// executes the run itself.
pub const AGENT_RUN_TASK_KIND: &str = "agent_run";
/// The tenant queue a fired `agent_run` schedule enqueues its task on.
pub const AGENT_RUN_QUEUE: &str = "agent_run";

/// The closed table of task kinds. A kind has exactly one job spec; a kind without an entry is
/// refused at schedule creation.
pub const SCHEDULE_TASK_KINDS: &[ScheduledJob] = &[
    // A queue task, not a mining job: the mining fields are unused.
    ScheduledJob {
        task_kind: PAPER_INTAKE_TASK_KIND,
        algorithm: "",
        min_support: 0.0,
        min_confidence: 0.0,
        required_capability: "",
    },
    // A queue task, not a mining job: the mining fields are unused.
    ScheduledJob {
        task_kind: AGENT_RUN_TASK_KIND,
        algorithm: "",
        min_support: 0.0,
        min_confidence: 0.0,
        required_capability: "",
    },
    ScheduledJob {
        task_kind: "association.refresh",
        algorithm: "fpgrowth",
        min_support: 0.1,
        min_confidence: 0.5,
        required_capability: "",
    },
    ScheduledJob {
        task_kind: "association.rebuild",
        algorithm: "eclat",
        min_support: 0.05,
        min_confidence: 0.5,
        required_capability: "",
    },
    ScheduledJob {
        task_kind: "association.remote",
        algorithm: "fpgrowth",
        min_support: 0.1,
        min_confidence: 0.5,
        required_capability: "association-remote-worker",
    },
];

/// The job spec of `task_kind`, or `INVALID_SCHEDULE`.
pub fn job_for_task_kind(task_kind: &str) -> Result<&'static ScheduledJob, ScheduleError> {
    SCHEDULE_TASK_KINDS
        .iter()
        .find(|job| job.task_kind == task_kind)
        .ok_or_else(|| {
            ScheduleError::new(
                INVALID_SCHEDULE,
                format!("task kind {task_kind:?} has no job spec"),
            )
        })
}

/// One owned schedule: the body of a `Schedule` node in the tenant graph
/// (MEDULLA-PLACEMENT-R751.754). The owner is the principal that created it;
/// only the owner may update or delete it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleRecord {
    pub name: String,
    pub owner: String,
    pub tenant: String,
    pub spec: ScheduleSpec,
    pub task_kind: String,
    /// The machine state (`ScheduleMachine`); written only by [`Self::transition`].
    #[serde(default)]
    pub state: ScheduleState,
    /// The state the schedule had before it waited for its owner; none in every other state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_wait: Option<ScheduleState>,
    /// The instant of the last resume; windows before it came due while paused.
    #[serde(default)]
    pub resumed_ms: u64,
    /// Most run seconds and tokens the schedule's runs may use per budget period.
    pub budget: ScheduleBudget,
    /// The exclusion group this schedule belongs to, within its tenant.
    #[serde(default)]
    pub exclusion_group: Option<String>,
    /// Least seconds between a group member's fired window and the next member's window.
    #[serde(default)]
    pub min_spacing_s: u64,
    /// The verified agent id of the principal that created or last updated the schedule: the
    /// resolvable originator of its fired jobs (MEDULLA-IDENTITY-R761.1.3). Empty on a schedule
    /// stored before the field, or written under a delegation whose agent is not the owning
    /// principal: its fired jobs then record no authority and end failed, never run.
    #[serde(default)]
    pub originator: String,
}

impl ScheduleRecord {
    /// The only writer of [`ScheduleRecord::state`] (MEDULLA-PLACEMENT-R785.1): applies
    /// `event` through `ScheduleState::apply`. An illegal event changes nothing and returns
    /// the typed refusal.
    pub fn transition(&mut self, event: ScheduleEvent) -> Result<(), TransitionRefused> {
        let next = self.state.apply(event, self.before_wait)?;
        self.before_wait = match (event, next) {
            (ScheduleEvent::OwnerLost, _) => Some(self.state),
            (ScheduleEvent::Pause, ScheduleState::AwaitingOwner) => Some(ScheduleState::Paused),
            (_, ScheduleState::AwaitingOwner) => self.before_wait,
            _ => None,
        };
        self.state = next;
        Ok(())
    }

    /// The graph node id of a tenant's schedule.
    pub fn node_id(tenant: &str, name: &str) -> String {
        format!("schedule:{tenant}:{name}")
    }

    /// Refuse a blank or over-long name or task kind and an invalid spec.
    pub fn validate(&self) -> Result<(), ScheduleError> {
        for (label, text) in [("name", &self.name), ("task kind", &self.task_kind)] {
            let length = text.chars().count();
            if text.trim().is_empty() || length > MAX_SCHEDULE_TEXT {
                return Err(ScheduleError::new(
                    INVALID_SCHEDULE,
                    format!("schedule {label} must be 1 to {MAX_SCHEDULE_TEXT} characters"),
                ));
            }
        }
        job_for_task_kind(&self.task_kind)?;
        self.budget.validate()?;
        validate_group(self.exclusion_group.as_deref(), self.min_spacing_s)?;
        self.spec.validate()
    }

    /// Only the owner may change or remove the schedule.
    pub fn authorize_write(&self, principal: &str) -> Result<(), ScheduleError> {
        if self.owner == principal {
            Ok(())
        } else {
            Err(ScheduleError::new(
                SCHEDULE_NOT_OWNER,
                format!("schedule {:?} is owned by another principal", self.name),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tick(window: u64) -> ScheduleTick {
        ScheduleTick {
            schedule_id: "nightly-sweep".into(),
            window_start_ms: window,
        }
    }

    // spec: MEDULLA-PLACEMENT-R751.750
    #[test]
    fn schedule_types_round_trip_and_compute_due_windows() {
        let golden = r#"{"interval":{"every_ms":1000,"start_ms":500}}"#;
        let spec: ScheduleSpec = serde_json::from_str(golden).unwrap();
        assert_eq!(serde_json::to_string(&spec).unwrap(), golden);
        assert_eq!(spec.due_windows(0, 3_000).unwrap(), [500, 1_500, 2_500]);
        assert_eq!(spec.due_windows(1_500, 2_501).unwrap(), [1_500, 2_500]);
        let once = ScheduleSpec::OneShot { at_ms: 42 };
        assert_eq!(once.due_windows(0, 42).unwrap(), Vec::<u64>::new());
        assert_eq!(once.due_windows(42, 43).unwrap(), [42]);
        assert!(once.refuse_past(41).is_ok());
        for now_ms in [42, 43] {
            assert_eq!(once.refuse_past(now_ms).unwrap_err().code, INVALID_SCHEDULE);
        }
        assert!(spec.refuse_past(u64::MAX).is_ok());
        let cron = ScheduleSpec::Cron {
            minute: "*/30".into(),
            hour: "1".into(),
        };
        let day = 24 * 60 * MINUTE_MS;
        assert_eq!(
            cron.due_windows(0, day).unwrap(),
            [60 * MINUTE_MS, 90 * MINUTE_MS]
        );
        assert!(ReleaseChannel::Nightly.sees(ReleaseChannel::Stable));
        assert!(!ReleaseChannel::Stable.sees(ReleaseChannel::Beta));
    }

    // spec: MEDULLA-PLACEMENT-R751.751
    #[test]
    fn ticks_are_idempotent_leadership_is_fenced_and_slices_fit() {
        let mut ledger = TickLedger::default();
        assert_eq!(ledger.record(&tick(1)).unwrap(), TickStatus::Fresh);
        assert_eq!(ledger.record(&tick(1)).unwrap(), TickStatus::Duplicate);
        assert_eq!(ledger.record(&tick(2)).unwrap(), TickStatus::Fresh);

        let mut leadership = DaemonLeadership::new("reaper");
        let fence_a = leadership.acquire("host-a", 0, 100).unwrap();
        assert_eq!(
            leadership.acquire("host-b", 50, 100),
            None,
            "live lease held"
        );
        assert!(leadership.authorize("host-a", fence_a, 99).is_ok());
        let fence_b = leadership.acquire("host-b", 150, 100).unwrap();
        assert!(fence_b > fence_a);
        assert!(leadership.authorize("host-b", fence_b, 160).is_ok());

        let budget = ResourceBudget { total: 10 };
        let slices = vec![
            AllocationSlice {
                owner: "a".into(),
                amount: 4,
            },
            AllocationSlice {
                owner: "b".into(),
                amount: 6,
            },
        ];
        assert_eq!(
            allocate(budget, slices.clone()).unwrap(),
            slices,
            "at the budget"
        );
    }

    // spec: MEDULLA-PLACEMENT-R751.752
    #[test]
    fn replay_after_ack_stale_leader_and_over_budget_are_refused() {
        let mut ledger = TickLedger::default();
        ledger.record(&tick(1)).unwrap();
        ledger.acknowledge(&tick(1));
        assert_eq!(
            ledger.record(&tick(1)).unwrap_err().code,
            TICK_REPLAYED_AFTER_ACK
        );

        let mut leadership = DaemonLeadership::new("reaper");
        let old = leadership.acquire("host-a", 0, 100).unwrap();
        assert_eq!(
            leadership.authorize("host-a", old, 100).unwrap_err().code,
            LEADER_FENCE_EXPIRED
        );
        leadership.acquire("host-b", 200, 100).unwrap();
        assert_eq!(
            leadership.authorize("host-a", old, 210).unwrap_err().code,
            LEADER_FENCE_EXPIRED
        );

        let over = vec![
            AllocationSlice {
                owner: "a".into(),
                amount: 6,
            },
            AllocationSlice {
                owner: "b".into(),
                amount: 5,
            },
        ];
        assert_eq!(
            allocate(ResourceBudget { total: 10 }, over)
                .unwrap_err()
                .code,
            SLICE_SUM_OVER_BUDGET
        );
        let overflow = vec![
            AllocationSlice {
                owner: "a".into(),
                amount: u64::MAX,
            },
            AllocationSlice {
                owner: "b".into(),
                amount: 1,
            },
        ];
        assert!(allocate(ResourceBudget { total: u64::MAX }, overflow).is_err());
        assert_eq!(
            ScheduleSpec::Interval {
                every_ms: 0,
                start_ms: 0
            }
            .validate()
            .unwrap_err()
            .code,
            INVALID_SCHEDULE
        );
    }

    // spec: MEDULLA-PLACEMENT-R751.754
    #[test]
    fn schedule_record_is_owner_scoped_and_validates_cron() {
        let record = ScheduleRecord {
            name: "nightly".into(),
            owner: "alice".into(),
            originator: "alice".into(),
            tenant: "t1".into(),
            spec: ScheduleSpec::Cron {
                minute: "0".into(),
                hour: "*/6".into(),
            },
            task_kind: "association.refresh".into(),
            state: ScheduleState::Enabled,
            before_wait: None,
            resumed_ms: 0,
            budget: ScheduleBudget {
                max_run_s: 3_600,
                max_tokens: 1_000,
                period_s: 86_400,
            },
            exclusion_group: None,
            min_spacing_s: 0,
        };
        assert!(record.validate().is_ok());
        assert!(record.authorize_write("alice").is_ok());
        assert_eq!(
            record.authorize_write("mallory").unwrap_err().code,
            SCHEDULE_NOT_OWNER
        );
        let bad_cron = ScheduleRecord {
            spec: ScheduleSpec::Cron {
                minute: "61".into(),
                hour: "*".into(),
            },
            ..record.clone()
        };
        assert_eq!(bad_cron.validate().unwrap_err().code, INVALID_SCHEDULE);
        let blank = ScheduleRecord {
            name: " ".into(),
            ..record
        };
        assert_eq!(blank.validate().unwrap_err().code, INVALID_SCHEDULE);
        assert_eq!(
            ScheduleRecord::node_id("t1", "nightly"),
            "schedule:t1:nightly"
        );
    }
}
