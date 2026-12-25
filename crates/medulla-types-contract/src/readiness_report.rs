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

/// The name the report lists the cores of the engine under.
pub const CORES_NAME: &str = "cores";

static CORES: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Note, once per process, how many cores the pools are sized for and where the number is from.
pub fn note_cores(description: String) {
    // The service decides it once at its start; a second note would say the same.
    CORES.set(description).ok();
}

/// The entry that names the cores of the engine, or `None` in a process that is no service. It
/// is ready from the start and holds nothing up (MEDULLA-DURABLE-KERNEL-R957).
pub fn cores_entry() -> Option<Warmup> {
    CORES.get().map(|description| Warmup {
        name: CORES_NAME.to_string(),
        state_text: "ready".to_string(),
        since_unix_ms: 0,
        took_ms: None,
        waiting: 0,
        waited_calls: 0,
        waited_ms: 0,
        gave_up: 0,
        reason: Some(description.clone()),
    })
}

/// The name the report lists refused audit lines under.
pub const REFUSED_AUDITS_NAME: &str = "audit_chain";

/// What became of the audit lines that were not written at their first try, since the start.
#[derive(Clone, Default)]
struct AuditTrouble {
    /// How often a store file did not take a line, and the code of the last refusal.
    refused: u64,
    refusal: String,
    /// How many lines were replaced for their content, and the code of the last one.
    replaced: u64,
    replacement: String,
    /// The store files that did not take their last line, by index.
    refusing: std::collections::BTreeSet<usize>,
    /// The time of the first refusal while no file was refusing, or of the first replacement.
    since_unix_ms: u64,
}

static AUDIT_TROUBLE: std::sync::Mutex<Option<AuditTrouble>> = std::sync::Mutex::new(None);

const AUDIT_TROUBLE_POISONED: &str = "the count of refused audit lines is poisoned";

fn code_of(refusal: &str) -> String {
    refusal.split(':').next().unwrap_or_default().to_string()
}

/// Note that store file `store` did not take an audit line, with its refusal and the time.
pub fn note_audit_refused(store: usize, refusal: &str, at_unix_ms: u64) {
    let mut noted = AUDIT_TROUBLE.lock().expect(AUDIT_TROUBLE_POISONED);
    let known = noted.get_or_insert_with(AuditTrouble::default);
    if known.refusing.is_empty() {
        known.since_unix_ms = at_unix_ms;
    }
    known.refused += 1;
    known.refusal = code_of(refusal);
    known.refusing.insert(store);
}

/// Note that store file `store` took an audit line again.
pub fn note_audit_written(store: usize) {
    let mut noted = AUDIT_TROUBLE.lock().expect(AUDIT_TROUBLE_POISONED);
    if let Some(known) = noted.as_mut() {
        known.refusing.remove(&store);
    }
}

/// Note that an audit line was replaced, since its content was refused with `code`.
pub fn note_audit_replaced(code: &str, at_unix_ms: u64) {
    let mut noted = AUDIT_TROUBLE.lock().expect(AUDIT_TROUBLE_POISONED);
    let known = noted.get_or_insert_with(|| AuditTrouble {
        since_unix_ms: at_unix_ms,
        ..AuditTrouble::default()
    });
    known.replaced += 1;
    known.replacement = code_of(code);
}

/// The entry that counts the audit lines refused and replaced in this run of the engine, or
/// `None`: failed while a store file refuses its lines, ready after each file took a line again.
/// It does not make the engine not ready (MEDULLA-IDENTITY-R610.5).
pub fn refused_audits_entry() -> Option<Warmup> {
    let known = AUDIT_TROUBLE
        .lock()
        .expect(AUDIT_TROUBLE_POISONED)
        .clone()?;
    let mut said = Vec::new();
    if known.refused > 0 {
        said.push(format!(
            "a store file did not take an audit line; refusals since this start: {}, the last \
             one: {}",
            known.refused, known.refusal
        ));
    }
    if known.replaced > 0 {
        said.push(format!(
            "lines replaced for their content since this start: {}, the last one: {}",
            known.replaced, known.replacement
        ));
    }
    let state = if known.refusing.is_empty() {
        "ready"
    } else {
        let files: Vec<String> = known.refusing.iter().map(usize::to_string).collect();
        said.push(format!(
            "audited requests whose line goes to store file {} are refused until it takes one",
            files.join(", ")
        ));
        "failed"
    };
    Some(Warmup {
        name: REFUSED_AUDITS_NAME.to_string(),
        state_text: state.to_string(),
        since_unix_ms: known.since_unix_ms,
        took_ms: None,
        waiting: 0,
        waited_calls: 0,
        waited_ms: 0,
        gave_up: 0,
        reason: Some(said.join(". ")),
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

/// An entry of a fault the operator repairs. It does not make the engine not ready.
fn fault_entry(name: &str, since_unix_ms: u64, reason: String) -> Warmup {
    Warmup {
        name: name.to_string(),
        state_text: "failed".to_string(),
        since_unix_ms,
        took_ms: None,
        waiting: 0,
        waited_calls: 0,
        waited_ms: 0,
        gave_up: 0,
        reason: Some(reason),
    }
}

/// The name the report lists the graphs that stay closed under.
pub const CLOSED_GRAPHS_NAME: &str = "closed_graphs";

/// The graphs whose stored rows could not be loaded, each with the code of the failure and the
/// time since which it is closed.
static CLOSED_GRAPHS: std::sync::Mutex<std::collections::BTreeMap<String, (String, u64)>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

const CLOSED_GRAPHS_POISONED: &str = "the list of closed graphs is poisoned";

/// The code `failure` starts with, or `LOAD_FAILED` when it starts with none: a failure text can
/// name a graph or a path, which the report does not repeat.
fn failure_code(failure: &str) -> &str {
    let code = failure.split(':').next().unwrap_or_default();
    let is_code = !code.is_empty()
        && code
            .bytes()
            .all(|byte| byte == b'_' || byte.is_ascii_uppercase() || byte.is_ascii_digit());
    if is_code {
        code
    } else {
        "LOAD_FAILED"
    }
}

/// Note that the stored rows of `graph` could not be loaded, so every request on it is refused.
pub fn note_graph_closed(graph: &str, failure: &str, at_unix_ms: u64) {
    let mut closed = CLOSED_GRAPHS.lock().expect(CLOSED_GRAPHS_POISONED);
    let (code, _) = closed
        .entry(graph.to_string())
        .or_insert_with(|| (String::new(), at_unix_ms));
    *code = failure_code(failure).to_string();
}

/// Note that `graph` was loaded, or is deleted.
pub fn note_graph_open(graph: &str) {
    CLOSED_GRAPHS
        .lock()
        .expect(CLOSED_GRAPHS_POISONED)
        .remove(graph);
}

/// How many graphs stay closed now, by the code of the failure.
pub fn closed_graphs() -> std::collections::BTreeMap<String, u64> {
    let mut counts = std::collections::BTreeMap::new();
    for (code, _) in CLOSED_GRAPHS.lock().expect(CLOSED_GRAPHS_POISONED).values() {
        *counts.entry(code.clone()).or_default() += 1;
    }
    counts
}

/// The failed entry that counts the graphs that stay closed by reason, or `None`. It names no
/// graph (MEDULLA-DURABLE-KERNEL-R907.1).
pub fn closed_graphs_entry() -> Option<Warmup> {
    let since = CLOSED_GRAPHS
        .lock()
        .expect(CLOSED_GRAPHS_POISONED)
        .values()
        .map(|(_, since)| *since)
        .min()?;
    let counts: Vec<String> = closed_graphs()
        .into_iter()
        .map(|(code, count)| format!("{count} {code}"))
        .collect();
    Some(fault_entry(
        CLOSED_GRAPHS_NAME,
        since,
        format!(
            "graphs that stay closed because their stored rows could not be loaded: {}; the rows \
             are kept, do not delete the graph. The log names each graph",
            counts.join(", ")
        ),
    ))
}

/// The name the report lists the damaged node records under.
pub const DAMAGED_RECORDS_NAME: &str = "damaged_records";

/// The most damaged records that are kept by name to count them.
pub const MAX_DAMAGED_RECORDS: usize = 10_000;

/// One damaged node record: its store file, its graph and its id.
type DamagedRecord = (String, String, String);

/// The damaged records the scrub knows now, and since when it knows any.
static DAMAGED_RECORDS: std::sync::Mutex<(std::collections::BTreeSet<DamagedRecord>, u64)> =
    std::sync::Mutex::new((std::collections::BTreeSet::new(), 0));

const DAMAGED_RECORDS_POISONED: &str = "the list of damaged records is poisoned";

/// The part of one store file that a pass has read: after the first place, up to and with the
/// second. A place is a graph and a record in it; no graph is the start or the end of the file,
/// and no record the start of its graph.
#[derive(Debug, Clone, Copy)]
pub struct ScrubbedPart<'a> {
    /// The store file.
    pub file: &'a str,
    /// Where the pass began.
    pub from: (Option<&'a str>, Option<&'a str>),
    /// Where the pass ended.
    pub to: (Option<&'a str>, Option<&'a str>),
}

impl ScrubbedPart<'_> {
    fn holds(&self, (file, graph, record): &DamagedRecord) -> bool {
        let place = (graph.as_str(), Some(record.as_str()));
        file == self.file
            && self.from.0.is_none_or(|from| place > (from, self.from.1))
            && self.to.0.is_none_or(|to| place <= (to, self.to.1))
    }
}

/// Replace what is known of `part` by what a pass `found` there, a graph and a record each. A
/// record that was repaired or removed is not found again, so it is no longer counted.
pub fn note_scrubbed<'a>(
    part: ScrubbedPart<'_>,
    found: impl IntoIterator<Item = (&'a str, &'a str)>,
    at_unix_ms: u64,
) -> usize {
    let mut known = DAMAGED_RECORDS.lock().expect(DAMAGED_RECORDS_POISONED);
    known.0.retain(|record| !part.holds(record));
    for (graph, record) in found {
        if known.0.len() >= MAX_DAMAGED_RECORDS {
            break;
        }
        known
            .0
            .insert((part.file.into(), graph.into(), record.into()));
    }
    if known.0.is_empty() {
        known.1 = 0;
    } else if known.1 == 0 {
        known.1 = at_unix_ms;
    }
    known.0.len()
}

/// The failed entry that counts the damaged node records known now, or `None`. It names no record
/// (MEDULLA-DURABLE-KERNEL-R907.1).
pub fn damaged_records_entry() -> Option<Warmup> {
    let known = DAMAGED_RECORDS.lock().expect(DAMAGED_RECORDS_POISONED);
    let count = known.0.len();
    if count == 0 {
        return None;
    }
    let least = if count < MAX_DAMAGED_RECORDS {
        ""
    } else {
        "at least "
    };
    Some(fault_entry(
        DAMAGED_RECORDS_NAME,
        known.1,
        format!(
            "node records that can not be read, found since the start of the engine: \
             {least}{count}; the check reads node records only. The log names each one"
        ),
    ))
}

#[cfg(test)]
mod damage_tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R907.1
    #[test]
    fn a_damaged_record_counts_once_until_it_is_gone() {
        let part = |from, to| ScrubbedPart {
            file: "one",
            from,
            to,
        };
        let whole = part((None, None), (None, None));
        let found = [("a", "1"), ("a", "3"), ("b", "2")];
        assert_eq!(damaged_records_entry(), None);
        for at in [5, 6] {
            assert_eq!(
                note_scrubbed(whole, found, at),
                3,
                "a second check adds none"
            );
        }
        let entry = damaged_records_entry().expect("listed");
        assert_eq!(entry.since_unix_ms, 5);
        let reason = entry.reason.expect("a reason");
        assert!(reason.contains("engine: 3;"), "{reason}");
        // A part of the file replaces what is known of this part alone.
        let part_of_a = part((Some("a"), Some("1")), (Some("a"), Some("3")));
        assert_eq!(note_scrubbed(part_of_a, [], 7), 2);
        let up_to_b = part((Some("a"), Some("3")), (Some("b"), None));
        assert_eq!(note_scrubbed(up_to_b, [], 8), 2);
        let other = ScrubbedPart {
            file: "two",
            ..whole
        };
        assert_eq!(note_scrubbed(other, [], 9), 2);
        assert_eq!(note_scrubbed(whole, [], 10), 0);
        assert_eq!(damaged_records_entry(), None);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R907.1
    #[test]
    fn a_closed_graph_is_counted_by_reason_and_not_named() {
        assert_eq!(closed_graphs_entry(), None);
        note_graph_closed("secret-one", "NODE_UNREADABLE: row 7", 5);
        note_graph_closed("secret-two", "could not open secret-two", 6);
        note_graph_closed("secret-two", "could not open secret-two", 7);
        let entry = closed_graphs_entry().expect("listed");
        assert_eq!(entry.since_unix_ms, 5);
        let reason = entry.reason.expect("a reason");
        assert!(
            reason.contains("1 LOAD_FAILED, 1 NODE_UNREADABLE;"),
            "{reason}"
        );
        assert!(!reason.contains("secret"), "{reason}");
        note_graph_open("secret-one");
        note_graph_open("secret-two");
        assert_eq!(closed_graphs_entry(), None);
    }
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
    /// The graph the blocker belongs to; empty when it belongs to the process, or to a graph the
    /// reader may not see. With the reason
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
    /// The readiness of every catalog graph the reader may see, ascending by graph name.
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

/// The name of the warm-up entry that says the stored vectors of a graph cannot be read, before
/// the name of the graph.
pub const VECTORS_OF: &str = "vectors:";

impl ReadinessReport {
    /// The report for one reader. A graph is named only when `may_see` admits it. What blocks
    /// another graph stays and is counted, without the name of the graph and of its task
    /// (MEDULLA-OBSERVE-R007.8).
    #[must_use]
    pub fn shown_to(mut self, may_see: impl Fn(&str) -> bool) -> Self {
        self.graphs.retain(|row| may_see(&row.graph));
        for blocker in &mut self.blockers {
            // This blocker names a store file and no graph.
            let of_a_store = blocker.reason_code == crate::storage_faults::STORAGE_FAULT_LATCHED;
            if !of_a_store && !blocker.graph.is_empty() && !may_see(&blocker.graph) {
                blocker.graph.clear();
                blocker.task = None;
            }
        }
        for entry in &mut self.warmups {
            let graph = entry.name.strip_prefix(VECTORS_OF);
            if graph.is_some_and(|graph| !may_see(graph)) {
                entry.name = VECTORS_OF.trim_end_matches(':').to_string();
            }
        }
        self
    }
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

#[cfg(test)]
mod shown_to_tests {
    use super::*;

    fn blocker(graph: &str, reason_code: &str) -> Blocker {
        Blocker {
            graph: graph.to_string(),
            state_text: "materializing".to_string(),
            reason_code: reason_code.to_string(),
            since_unix_ms: 1,
            task: Some(format!("task:{graph}")),
        }
    }

    // spec: MEDULLA-OBSERVE-R007.8
    #[test]
    fn a_reader_sees_that_a_graph_blocks_and_not_which() {
        let row = |graph: &str| GraphReadiness {
            graph: graph.to_string(),
            state_text: "materializing".to_string(),
            reason_code: None,
            since_unix_ms: 1,
        };
        let vectors = Warmup {
            name: format!("{VECTORS_OF}theirs"),
            state_text: "failed".to_string(),
            since_unix_ms: 0,
            took_ms: None,
            waiting: 0,
            waited_calls: 0,
            waited_ms: 0,
            gave_up: 0,
            reason: None,
        };
        let report = ReadinessReport {
            ready: false,
            graphs: vec![row("mine"), row("theirs")],
            blockers: vec![
                blocker("", "STATE_LOCK_BUSY"),
                blocker("cost.redb", crate::storage_faults::STORAGE_FAULT_LATCHED),
                blocker("mine", "MATERIALIZING"),
                blocker("theirs", "MATERIALIZING"),
            ],
            warmups: vec![vectors],
            certification_posture: false,
        };
        assert_eq!(report.clone().shown_to(|_| true), report);
        let shown = report.shown_to(|graph| graph == "mine");
        assert_eq!(shown.graphs, [row("mine")]);
        assert_eq!(shown.blockers.len(), 4);
        assert_eq!(shown.blockers[0], blocker("", "STATE_LOCK_BUSY"));
        assert_eq!(shown.blockers[1].graph, "cost.redb");
        assert_eq!(shown.blockers[2], blocker("mine", "MATERIALIZING"));
        let text = serde_json::to_string(&shown).unwrap();
        assert!(!shown.ready && !text.contains("theirs"), "{text}");
    }
}
