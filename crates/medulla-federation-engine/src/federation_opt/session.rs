//! The per-query federation state: budget meter, fragment trace, and the LIMIT hints the
//! lookahead pass derived from the plan about to run.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use medulla_catalog_source_types::consolidation_isolation::SourceQuota;
use medulla_query_types::wire::{Op, Pred};

use super::accel::CopyKnobs;
use super::budget::BudgetMeter;
use super::cache::FragmentCacheScope;
use super::snapshot::{Consistency, SnapshotBound, SnapshotHandle};
use super::stats::Fingerprint;
use super::trace::FragmentTrace;
use medulla_exec_incremental::budget::FederationBudget;
use medulla_query_types::wire::ForeignSourceSpec;

/// One foreign source op of the plan and the limit that immediately follows EVERY
/// occurrence of it (`None` when an occurrence has no `Limit` or the limits disagree —
/// the op is then fetched unlimited, which is always correct).
#[derive(Debug)]
struct Hint {
    op: Op,
    limit: Option<usize>,
}

#[derive(Debug)]
struct SessionState {
    meter: BudgetMeter,
    trace: Vec<FragmentTrace>,
    hints: Vec<Hint>,
    /// The text of the `RankText` branch each search-source `ForeignScan` is fused with.
    search_texts: Vec<(Op, String)>,
    cache_scope: Option<Arc<FragmentCacheScope>>,
    /// The predicates each scan's source evaluates, or why it cannot
    /// (MEDULLA-FEDERATED-QUERY-R069.1).
    source_filters: Vec<(Op, Result<Vec<Pred>, String>)>,
    /// How many foreign fragments of each source spec the prepared plan holds.
    source_counts: Vec<(ForeignSourceSpec, usize)>,
    /// One snapshot per source, opened by the first fragment and dropped with the session.
    snapshots: HashMap<Fingerprint, SnapshotHandle>,
    bound: SnapshotBound,
    consistency: Consistency,
    /// The quota of a source that carries none of its own (the resolved
    /// `foreign.default_quota.*` knobs; MEDULLA-UNIFIED-DATA-PLANE-R031.2).
    default_quota: Option<SourceQuota>,
    /// The copy route's knobs (MEDULLA-UNIFIED-DATA-PLANE-R038.2.2).
    copy_knobs: CopyKnobs,
    /// Rows each source has returned to this query.
    source_rows: HashMap<Fingerprint, u64>,
    /// Cost units one KiB a raw-access source scans is worth: the resolved
    /// `federated.raw_scan_cost_per_kib` knob (MEDULLA-FEDERATED-QUERY-R729).
    raw_scan_cost_per_kib: f64,
}

/// One federated query's optimizer state, bound on the `PlanCtx` with
/// [`medulla_exec_incremental::exec::PlanCtx::with_federation`]. A served query creates one per request;
/// without one, each foreign op runs under a fresh default budget and records no trace.
#[derive(Debug)]
pub struct FederationSession {
    state: Mutex<SessionState>,
}

impl FederationSession {
    /// A session spending at most `budget`.
    pub fn new(budget: FederationBudget) -> Self {
        Self {
            state: Mutex::new(SessionState {
                meter: BudgetMeter::new(budget),
                trace: Vec::new(),
                hints: Vec::new(),
                search_texts: Vec::new(),
                cache_scope: None,
                source_filters: Vec::new(),
                source_counts: Vec::new(),
                snapshots: HashMap::new(),
                bound: SnapshotBound::default(),
                consistency: Consistency::default(),
                default_quota: None,
                copy_knobs: CopyKnobs::default(),
                source_rows: HashMap::new(),
                raw_scan_cost_per_kib: 1.0,
            }),
        }
    }

    /// A session under the server budget ([`FederationBudget::from_env`]).
    pub fn from_env() -> Self {
        Self::new(FederationBudget::from_env())
    }

    /// The session is per query: a fragment that panicked mid-update already failed the
    /// query, so a poisoned lock is not recovered.
    fn lock(&self) -> MutexGuard<'_, SessionState> {
        self.state
            .lock()
            .expect("federation session lock poisoned: a fragment of this query panicked")
    }

    /// The budget this session enforces.
    pub fn budget(&self) -> FederationBudget {
        self.lock().meter.budget()
    }

    /// Attach the verified caller's fresh source checkpoints. Standalone plans
    /// retain no cache authority, even when they register a source by name.
    pub fn set_cache_scope(&self, scope: Option<Arc<FragmentCacheScope>>) {
        self.lock().cache_scope = scope;
    }

    // MEDULLA-CONTRACT-R076.3 (row-17 upward-ref resolution): widened for
    // cross-crate use from medulla-federation.
    pub fn cache_scope(&self) -> Option<Arc<FragmentCacheScope>> {
        self.lock().cache_scope.clone()
    }

    /// Apply an untrusted request hint only as a field-wise reduction of the server cap.
    /// UQL calls this before its first fragment; no hint can grant extra network work.
    pub fn narrow_budget(&self, requested: FederationBudget) {
        self.lock().meter.narrow(requested);
    }

    /// The quota a source without its own runs under: the resolved
    /// `foreign.default_quota.*` knobs (MEDULLA-UNIFIED-DATA-PLANE-R031.2).
    pub fn set_default_quota(&self, quota: SourceQuota) {
        self.lock().default_quota = Some(quota);
    }

    /// The resolved `acceleration.max_copy_rows` and `acceleration.watermark_ttl_ms` the copy
    /// route reads (MEDULLA-UNIFIED-DATA-PLANE-R038.2.2).
    pub fn set_copy_knobs(&self, knobs: CopyKnobs) {
        self.lock().copy_knobs = knobs;
    }

    /// The resolved `federated.raw_scan_cost_per_kib` knob a raw-access scan prices its bytes by.
    pub fn set_raw_scan_cost_per_kib(&self, cost_per_kib: f64) {
        self.lock().raw_scan_cost_per_kib = cost_per_kib;
    }

    pub fn raw_scan_cost_per_kib(&self) -> f64 {
        self.lock().raw_scan_cost_per_kib
    }

    pub fn copy_knobs(&self) -> CopyKnobs {
        self.lock().copy_knobs
    }

    /// The quota one source runs under in this query: its own, else the default, narrowed by
    /// the query's budget so a request never widens it. `None` when neither exists.
    pub fn quota_for(&self, own: Option<SourceQuota>) -> Option<SourceQuota> {
        let state = self.lock();
        let budget = state.meter.budget();
        own.or(state.default_quota).map(|quota| {
            quota.narrowed(
                u64::try_from(budget.max_rows).unwrap_or(u64::MAX),
                budget.max_wall_ms,
            )
        })
    }

    /// Account `rows` returned by the source `fingerprint` against its quota. A source over its
    /// own row bound refuses `SOURCE_QUOTA_EXCEEDED`, which names that source only.
    pub fn charge_source_rows(
        &self,
        fingerprint: Fingerprint,
        label: &str,
        rows: usize,
        quota: SourceQuota,
    ) -> Result<(), String> {
        let mut state = self.lock();
        let spent = state.source_rows.entry(fingerprint).or_default();
        *spent = spent.saturating_add(u64::try_from(rows).unwrap_or(u64::MAX));
        if *spent > quota.max_rows {
            return Err(super::budget::quota_refusal(
                label,
                "max_rows",
                quota.max_rows,
            ));
        }
        Ok(())
    }

    /// The bounds snapshots of this query open under (the server knobs).
    pub fn set_snapshot_bound(&self, bound: SnapshotBound) {
        self.lock().bound = bound;
    }

    pub fn snapshot_bound(&self) -> SnapshotBound {
        self.lock().bound
    }

    /// Accept per-fragment reads for this query (the request field `consistency`).
    pub fn set_consistency(&self, consistency: Consistency) {
        self.lock().consistency = consistency;
    }

    /// How this query's fragments of one source relate in time.
    pub fn consistency(&self) -> Consistency {
        self.lock().consistency
    }

    /// How many foreign fragments of `source` the prepared plan holds.
    pub fn fragments_of(&self, source: &ForeignSourceSpec) -> usize {
        self.lock()
            .source_counts
            .iter()
            .find(|(spec, _)| spec == source)
            .map_or(0, |(_, n)| *n)
    }

    /// The snapshot already open for a source, if an earlier fragment opened it.
    pub fn snapshot_of(&self, fingerprint: &Fingerprint) -> Option<SnapshotHandle> {
        self.lock().snapshots.get(fingerprint).cloned()
    }

    pub fn hold_snapshot(&self, fingerprint: Fingerprint, handle: SnapshotHandle) {
        self.lock().snapshots.insert(fingerprint, handle);
    }

    /// Every fragment executed so far, in execution order.
    pub fn trace(&self) -> Vec<FragmentTrace> {
        self.lock().trace.clone()
    }

    /// Derive the LIMIT hints of `ops` (and of every nested `FuseRrf` branch): a source op
    /// (`ForeignScan { join: false }` / `Foreign`) immediately followed by `Limit k`, or a
    /// fused branch's foreign scan bounded by the `Limit` trailing its `FuseRrf`
    /// (MEDULLA-UNIFIED-DATA-PLANE-R038.5.6).
    pub fn prepare(&self, ops: &[Op]) {
        let mut hints = Vec::new();
        collect_hints(ops, &mut hints);
        let mut counts = Vec::new();
        count_sources(ops, &mut counts);
        let mut texts = Vec::new();
        collect_search_texts(ops, &mut texts);
        let mut state = self.lock();
        state.search_texts = texts;
        state.hints = hints;
        state.source_counts = counts;
    }

    /// Record what the source of `scan` filters by its own columns. One statement may plan its
    /// scans more than once; a second plan that filters the same scan otherwise is refused,
    /// because a scan is known here by its source alone.
    pub fn set_source_filter(&self, scan: &Op, filter: Result<Vec<Pred>, String>) {
        let mut state = self.lock();
        match state
            .source_filters
            .iter_mut()
            .find(|(known, _)| known == scan)
        {
            Some((_, held)) if *held != filter => {
                *held = Err(
                    "federation: one statement filters the same source in two ways".to_string(),
                );
            }
            Some(_) => {}
            None => state.source_filters.push((scan.clone(), filter)),
        }
    }

    /// The predicates the source of `scan` evaluates; empty when the statement names none.
    pub fn source_filter(&self, scan: &Op) -> Result<Vec<Pred>, String> {
        self.lock()
            .source_filters
            .iter()
            .find(|(known, _)| known == scan)
            .map_or_else(|| Ok(Vec::new()), |(_, filter)| filter.clone())
    }

    /// The limit that may be pushed into `op`'s source.
    pub fn limit_hint(&self, op: &Op) -> Option<usize> {
        self.lock()
            .hints
            .iter()
            .find(|h| &h.op == op)
            .and_then(|h| h.limit)
    }

    /// Bind the text query a search or raw source `op` is fused with, as `prepare` does for the
    /// `RankText` branch of an enclosing `FuseRrf`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn bind_search_text(&self, op: &Op, text: &str) {
        self.lock()
            .search_texts
            .push((op.clone(), text.to_string()));
    }

    /// The full-text query pushed into the search source `op`: the `RankText` query of the
    /// `FuseRrf` that holds `op` as a branch (MEDULLA-UNIFIED-DATA-PLANE-R038.5.3).
    pub fn search_text(&self, op: &Op) -> Option<String> {
        self.lock()
            .search_texts
            .iter()
            .find(|(known, _)| known == op)
            .map(|(_, text)| text.clone())
    }

    /// Run `f` against the budget meter.
    pub fn with_meter<R>(&self, f: impl FnOnce(&mut BudgetMeter) -> R) -> R {
        f(&mut self.lock().meter)
    }

    /// Append one fragment's trace.
    pub fn record(&self, fragment: FragmentTrace) {
        tracing::debug!(fragment = ?fragment, "federation fragment (EH-563)");
        self.lock().trace.push(fragment);
    }
}

/// Is `op` a foreign SOURCE op (one whose rows replace the input)?
fn is_foreign_source(op: &Op) -> bool {
    matches!(op, Op::ForeignScan { join: false, .. } | Op::Foreign { .. })
}

/// The nested op sequences of `op` (the `FuseRrf` branches), each its own plan.
fn nested_branches(op: &Op) -> &[Vec<Op>] {
    #[cfg(feature = "text")]
    if let Op::FuseRrf { branches, .. } = op {
        return branches;
    }
    let _ = op;
    &[]
}

/// Count every foreign fragment of `ops` (and of every nested branch) by source spec.
/// How many foreign fragments of `source` the plan `ops` holds, nested branches included.
pub fn scans_of(ops: &[Op], source: &ForeignSourceSpec) -> usize {
    let mut counts = Vec::new();
    count_sources(ops, &mut counts);
    counts
        .iter()
        .find(|(known, _)| known == source)
        .map_or(0, |(_, n)| *n)
}

fn count_sources(ops: &[Op], counts: &mut Vec<(ForeignSourceSpec, usize)>) {
    for op in ops {
        for branch in nested_branches(op) {
            count_sources(branch, counts);
        }
        let spec = match op {
            Op::ForeignScan { source, .. } => (**source).clone(),
            Op::Foreign { name } => ForeignSourceSpec::Named { name: name.clone() },
            _ => continue,
        };
        match counts.iter_mut().find(|(known, _)| *known == spec) {
            Some((_, n)) => *n += 1,
            None => counts.push((spec, 1)),
        }
    }
}

fn collect_hints(ops: &[Op], hints: &mut Vec<Hint>) {
    collect_hints_in(ops, hints, None);
}

/// `collect_hints` under `enclosing`, the limit an enclosing `FuseRrf`'s trailing `Limit`
/// states (MEDULLA-UNIFIED-DATA-PLANE-R038.5.6): a fused branch's foreign scan pushes the
/// plan's limit, which the branch-local adjacency rule below never sees — the `Limit`
/// trails the `FuseRrf` itself, outside every branch.
fn collect_hints_in(ops: &[Op], hints: &mut Vec<Hint>, enclosing: Option<usize>) {
    for (i, op) in ops.iter().enumerate() {
        for branch in nested_branches(op) {
            let bound = match ops.get(i + 1) {
                Some(Op::Limit { k }) => Some(*k),
                _ => None,
            };
            collect_hints_in(branch, hints, enclosing.or(bound));
        }
        if matches!(op, Op::ForeignScan { .. } | Op::Foreign { .. }) {
            let limit = match ops.get(i + 1) {
                Some(Op::Limit { k }) if is_foreign_source(op) => Some(*k),
                _ => None,
            };
            record_occurrence(hints, op, limit.or(enclosing));
        }
    }
}

/// Merge one occurrence: every occurrence of an op must agree on its limit.
fn record_occurrence(hints: &mut Vec<Hint>, op: &Op, limit: Option<usize>) {
    match hints.iter_mut().find(|h| &h.op == op) {
        Some(existing) if existing.limit != limit => existing.limit = None,
        Some(_) => {}
        None => hints.push(Hint {
            op: op.clone(),
            limit,
        }),
    }
}

/// Pair every `ForeignScan` branch of a `FuseRrf` with the `RankText` query of a sibling branch.
fn collect_search_texts(ops: &[Op], out: &mut Vec<(Op, String)>) {
    for op in ops {
        let branches = nested_branches(op);
        for branch in branches {
            collect_search_texts(branch, out);
        }
        let text: Option<String> = branches.iter().flatten().find_map(|inner| match inner {
            #[cfg(feature = "text")]
            Op::RankText { query } => Some(query.clone()),
            _ => None,
        });
        let Some(text) = text else { continue };
        for scan in branches.iter().flatten() {
            if matches!(scan, Op::ForeignScan { .. }) && !out.iter().any(|(known, _)| known == scan)
            {
                out.push((scan.clone(), text.clone()));
            }
        }
    }
}
