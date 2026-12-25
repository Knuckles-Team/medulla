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

/// One address of registered sources: how many sources name it, and whether it is refused.
/// The address has no parameters, so sources that differ only in these share the last result.
struct SourceAddress {
    sources: usize,
    refused: bool,
}

static SOURCE_ADDRESSES: std::sync::Mutex<std::collections::BTreeMap<String, SourceAddress>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

// Nothing panics while the lock is held, so a poisoned lock is a defect to show.
const SOURCE_ADDRESSES_POISONED: &str = "the addresses of the registered sources are poisoned";

/// The catalogue holds one more source at `address`, which holds no credential.
pub fn source_registered(address: &str) {
    let mut addresses = SOURCE_ADDRESSES.lock().expect(SOURCE_ADDRESSES_POISONED);
    addresses
        .entry(address.to_string())
        .or_insert(SourceAddress {
            sources: 0,
            refused: false,
        })
        .sources += 1;
}

/// The catalogue holds one source less at `address`.
pub fn source_removed(address: &str) {
    let mut addresses = SOURCE_ADDRESSES.lock().expect(SOURCE_ADDRESSES_POISONED);
    if let Some(known) = addresses.get_mut(address) {
        known.sources -= 1;
        if known.sources == 0 {
            addresses.remove(address);
        }
    }
}

/// Note whether the last connection to `address` was refused. An address that no registered
/// source names is not noted, so a caller cannot fill the count.
pub fn note_source_refused(address: &str, refused: bool) {
    let mut addresses = SOURCE_ADDRESSES.lock().expect(SOURCE_ADDRESSES_POISONED);
    if let Some(known) = addresses.get_mut(address) {
        known.refused = refused;
    }
}

/// How many registered sources are refused now.
pub fn refused_source_count() -> usize {
    SOURCE_ADDRESSES
        .lock()
        .expect(SOURCE_ADDRESSES_POISONED)
        .values()
        .filter(|known| known.refused)
        .map(|known| known.sources)
        .sum()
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

/// The name the report lists settings without effect under.
pub const IGNORED_SETTINGS_NAME: &str = "ignored_settings";

static IGNORED_SETTINGS: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Note, once per process, the set settings that this build reads nowhere.
pub fn note_ignored_settings(warning: String) {
    // The service notes them once at its start; a second note would say the same.
    IGNORED_SETTINGS.set(warning).ok();
}

/// The failed entry that names the settings without effect, or `None`. Like the refused sources
/// it does not make the engine not ready (MEDULLA-ENGINE-PARITY-R016.1).
pub fn ignored_settings_entry() -> Option<Warmup> {
    IGNORED_SETTINGS.get().map(|warning| Warmup {
        name: IGNORED_SETTINGS_NAME.to_string(),
        state_text: "failed".to_string(),
        since_unix_ms: 0,
        took_ms: None,
        waiting: 0,
        waited_calls: 0,
        waited_ms: 0,
        gave_up: 0,
        reason: Some(warning.clone()),
    })
}

/// The name the report lists refused audit lines under.
pub const REFUSED_AUDITS_NAME: &str = "audit_chain";

/// The audit lines the store refused since the start.
#[derive(Clone)]
struct RefusedAudits {
    count: u64,
    /// The time of the first refusal after the last line that was written.
    since_unix_ms: u64,
    /// The code of the last refusal.
    code: String,
    /// No line was written since.
    refused_now: bool,
}

static REFUSED_AUDITS: std::sync::Mutex<Option<RefusedAudits>> = std::sync::Mutex::new(None);

const REFUSED_AUDITS_POISONED: &str = "the count of refused audit lines is poisoned";

/// Note that the store refused an audit line, with its refusal and the time.
pub fn note_audit_refused(refusal: &str, at_unix_ms: u64) {
    let code = refusal.split(':').next().unwrap_or_default().to_string();
    let mut noted = REFUSED_AUDITS.lock().expect(REFUSED_AUDITS_POISONED);
    let (count, since_unix_ms) = match noted.as_ref() {
        Some(known) if known.refused_now => (known.count, known.since_unix_ms),
        Some(known) => (known.count, at_unix_ms),
        None => (0, at_unix_ms),
    };
    *noted = Some(RefusedAudits {
        count: count + 1,
        since_unix_ms,
        code,
        refused_now: true,
    });
}

/// Note that the store took an audit line.
pub fn note_audit_written() {
    let mut noted = REFUSED_AUDITS.lock().expect(REFUSED_AUDITS_POISONED);
    if let Some(known) = noted.as_mut() {
        known.refused_now = false;
    }
}

/// Whether the store refused the last audit line. No audited read is taken then
/// (MEDULLA-IDENTITY-R610.5).
pub fn audit_is_refused() -> bool {
    let noted = REFUSED_AUDITS.lock().expect(REFUSED_AUDITS_POISONED);
    noted.as_ref().is_some_and(|known| known.refused_now)
}

/// The entry that counts the refusals of audit lines in this run of the engine, or `None`: failed
/// while audited reads are refused, ready after the store took a line again. It does not make the
/// engine not ready (MEDULLA-IDENTITY-R610.5).
pub fn refused_audits_entry() -> Option<Warmup> {
    let noted = REFUSED_AUDITS
        .lock()
        .expect(REFUSED_AUDITS_POISONED)
        .clone();
    noted.map(|known| {
        let (state, now) = if known.refused_now {
            ("failed", "Audited reads are refused until it takes one")
        } else {
            ("ready", "It has taken every line since")
        };
        Warmup {
            name: REFUSED_AUDITS_NAME.to_string(),
            state_text: state.to_string(),
            since_unix_ms: known.since_unix_ms,
            took_ms: None,
            waiting: 0,
            waited_calls: 0,
            waited_ms: 0,
            gave_up: 0,
            reason: Some(format!(
                "the store refused an audit line; refusals since this start: {}, the last one: \
                 {}. {now}",
                known.count, known.code
            )),
        }
    })
}

/// The name the report lists the hold of a restored engine under.
pub const ENGINE_HOLD_NAME: &str = "engine_hold";

/// The state text of a held engine.
pub const HELD_STATE: &str = "held";

static ENGINE_HOLD: std::sync::RwLock<Option<(String, u64)>> = std::sync::RwLock::new(None);

const ENGINE_HOLD_POISONED: &str = "the noted hold of the engine is poisoned";

/// Note the reason of the hold and its start in Unix milliseconds, or that the engine is not held.
pub fn note_engine_hold(hold: Option<(String, u64)>) {
    *ENGINE_HOLD.write().expect(ENGINE_HOLD_POISONED) = hold;
}

/// The entry that says the engine is held and why, or `None`. A held engine answers reads and
/// writes, so the entry does not make it not ready (MEDULLA-DURABLE-KERNEL-R862.20).
pub fn engine_hold_entry() -> Option<Warmup> {
    let hold = ENGINE_HOLD.read().expect(ENGINE_HOLD_POISONED).clone();
    hold.map(|(reason, since_unix_ms)| Warmup {
        name: ENGINE_HOLD_NAME.to_string(),
        state_text: HELD_STATE.to_string(),
        since_unix_ms,
        took_ms: None,
        waiting: 0,
        waited_calls: 0,
        waited_ms: 0,
        gave_up: 0,
        reason: Some(reason),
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
    /// The graph the blocker belongs to; empty when it belongs to the process. With the reason
    /// `STORAGE_FAULT_LATCHED` it is the file name of the faulted store.
    pub graph: String,
    /// The stored text of the graph's state; the wire key stays `state`
    /// (MEDULLA-CONTRACT-R063), for the reason on [`GraphReadiness`].
    #[serde(rename = "state")]
    pub state_text: String,
    /// The reason code: the degrade reason, or the upper-case state name of a graph still
    /// opening, migrating or materializing, or `STATE_LOCK_BUSY`, or `STORAGE_FAULT_LATCHED`.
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
    /// `failed`; `held` for the hold of a restored engine. The wire key stays `state` (MEDULLA-CONTRACT-R063): this report renders the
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
