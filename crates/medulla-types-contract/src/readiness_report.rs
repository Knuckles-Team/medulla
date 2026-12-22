//! The readiness report of the engine (MEDULLA-OBSERVE-R007.2).
//!
//! One report answers whether every graph serves complete reads and, when it does not, which
//! graph blocks and why. The `Health` call carries it as `HealthReport.readiness` and the
//! observability listener serves it as `GET /readyz`. A report holds graph names, state names and
//! reason codes only: never a token, a payload or graph content.

use serde::{Deserialize, Serialize};

/// The process environment variable of the explicit certification posture. A production
/// deploy never sets it; a process that carries it is a test engine, and the readiness
/// report says so, so a deployment probe can refuse it.
pub const CERTIFICATION_POSTURE_ENV: &str = "MEDULLA_EXACT_CERTIFICATION";

/// Whether this process was started in the certification posture (the variable is
/// exactly `1`).
pub fn certification_posture_set() -> bool {
    std::env::var_os(CERTIFICATION_POSTURE_ENV).as_deref() == Some(std::ffi::OsStr::new("1"))
}

/// The most refused sources one process remembers.
pub const MAX_REFUSED_SOURCES: usize = 1024;

static REFUSED_SOURCES: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

// Nothing panics while the lock is held, so a poisoned lock is a defect to show.
const REFUSED_SOURCES_POISONED: &str = "the set of refused sources is poisoned";

/// Remember that the source at `address` is refused until its connection is set up, or forget
/// it once a connection was opened. `address` holds no credential.
pub fn note_source_refused(address: &str, refused: bool) {
    let mut sources = REFUSED_SOURCES.lock().expect(REFUSED_SOURCES_POISONED);
    if !refused {
        sources.remove(address);
    } else if sources.len() < MAX_REFUSED_SOURCES {
        sources.insert(address.to_string());
    }
}

/// How many sources are refused now.
pub fn refused_source_count() -> usize {
    REFUSED_SOURCES
        .lock()
        .expect(REFUSED_SOURCES_POISONED)
        .len()
}

/// The name the report lists the refused sources under.
pub const REFUSED_SOURCES_NAME: &str = "foreign_sources";

/// The failed entry that counts the refused sources, or `None` while no source is refused. It is
/// an entry of the existing list, so a client that knows no other field reads the report, and it
/// does not make the engine not ready (MEDULLA-FEDERATED-QUERY-R043.1).
pub fn refused_sources_entry() -> Option<Warmup> {
    let count = refused_source_count();
    (count > 0).then(|| Warmup {
        name: REFUSED_SOURCES_NAME.to_string(),
        state_text: "failed".to_string(),
        since_unix_ms: 0,
        took_ms: None,
        waiting: 0,
        waited_calls: 0,
        waited_ms: 0,
        gave_up: 0,
        reason: Some(format!(
            "foreign sources refused because their connection needs a setting: {count}; the \
             refusal of each names the source and the setting"
        )),
    })
}

/// The most blockers one report lists.
pub const MAX_HEALTH_BLOCKERS: usize = 100;

/// The readiness of one graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GraphReadiness {
    /// The graph's storage name.
    pub graph: String,
    /// The stored text of the graph's `ReadinessMachine` state. The wire key
    /// stays `state` (MEDULLA-CONTRACT-R063): this report renders the state
    /// text of a machine that lives above this crate, so the field is named
    /// for the text it carries.
    #[serde(rename = "state")]
    pub state_text: String,
    /// The reason code of a degraded graph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason_code: Option<String>,
    /// Unix milliseconds of the graph's last state change.
    pub since_unix_ms: u64,
}

/// One reason a graph, or the process, is not ready.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct Blocker {
    /// The graph the blocker belongs to; empty when it belongs to the process.
    pub graph: String,
    /// The stored text of the graph's state; the wire key stays `state`
    /// (MEDULLA-CONTRACT-R063), for the reason on [`GraphReadiness`].
    #[serde(rename = "state")]
    pub state_text: String,
    /// The reason code: the degrade reason, or the upper-case state name of a graph still
    /// opening, migrating or materializing, or `STATE_LOCK_BUSY`.
    pub reason_code: String,
    /// Unix milliseconds since the blocker began; 0 for a process blocker.
    pub since_unix_ms: u64,
    /// The task that blocks the graph, or the holder of the busy state lock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}

/// Whether the engine is ready, with every graph's state and at most
/// [`MAX_HEALTH_BLOCKERS`] blockers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ReadinessReport {
    /// True when no graph blocks and the state lock answered in time.
    pub ready: bool,
    /// Every catalog graph's readiness, ascending by graph name.
    pub graphs: Vec<GraphReadiness>,
    /// The blockers, ascending by graph name; a process blocker comes first.
    pub blockers: Vec<Blocker>,
    /// The one-time background work the process runs after it starts, ascending by name. A
    /// warm-up that is still running does not make the engine not ready: it names work whose
    /// result later calls wait for, so a slow first call is attributable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warmups: Vec<Warmup>,
    /// True when the process was started in the certification posture
    /// (`MEDULLA_EXACT_CERTIFICATION=1`): a test engine whose certification fault may be
    /// armed. A production engine reports nothing here, and a deployment probe refuses an
    /// engine that reports true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub certification_posture: bool,
}

/// One background warm-up of the process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct Warmup {
    /// What is being warmed, for example `owl_core`.
    pub name: String,
    /// The stored text of the component's own typed fill state: `idle`, `filling`, `ready` or
    /// `failed`. The wire key stays `state` (MEDULLA-CONTRACT-R063): this report renders the
    /// text of a state that lives above this crate, so the field is named for the text.
    #[serde(rename = "state")]
    pub state_text: String,
    /// Unix milliseconds the warm-up began; 0 when it has not.
    pub since_unix_ms: u64,
    /// How long it took once ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took_ms: Option<u64>,
    /// Calls waiting for it right now.
    pub waiting: u64,
    /// Calls that waited for it, since the process started.
    pub waited_calls: u64,
    /// Milliseconds those calls waited in total.
    pub waited_ms: u64,
    /// Calls that stopped waiting at the wait limit.
    pub gave_up: u64,
    /// The refusal when it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
