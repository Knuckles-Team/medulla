//! The reasoner instance: its configuration, its decision cache and its immutable cores.
//!
//! A [`TableauReasoner`] owns everything a reasoning call may remember: the bounded
//! decision cache ([`super::decision_cache`]) and the analyses of the immutable core
//! ontology. Nothing is process-global state that a test can change: the capacity is a
//! field of [`ReasonerConfig`], read once where the reasoner is composed and passed in, and
//! a test composes a reasoner of its own.
//!
//! **Cores.** The shipped core ontology is immutable for a build, yet every call over it
//! used to rebuild the same structures. A core is keyed by the digest of its triples and
//! holds, each built at most once and shared by [`Arc`]: the EL/RL and tableau
//! classification of its terminology, its parsed DL ontology, and its ABox partition
//! (`Prepared`). The locality-module index depends only on a TBox, so it is keyed by the
//! digest of the TBox and shared by every call over that TBox, whatever ABox the caller
//! adds: a call with a delta over the core pays for the delta's parse and partition and
//! reuses the index of the core's TBox.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use oxrdf::Triple;

use super::abox::{self, BoundedCheckRefusal, Prepared, SearchBudget};
use super::decision_cache::{digest, DecisionCache};
use super::module::ModuleIndex;
use super::{
    needs_tableau, parse_dl_ontology, reason_el_rl_ontology, reason_hybrid_ontology, terminology,
    DlOntology, DlReasoningResult,
};
use crate::owl::{BudgetExhausted, DerivationBudget};

/// Decisions of each kind a reasoner keeps when nothing is configured.
pub const DEFAULT_DECISION_CACHE_ENTRIES: usize = 8192;

/// The setting that names the decision-cache capacity where a reasoner is composed.
pub const DECISION_CACHE_ENTRIES_SETTING: &str = "MEDULLA_REASONER_DECISION_CACHE_ENTRIES";

/// How many cores one reasoner keeps before it starts again.
const CORE_LIMIT: usize = 8;

/// How many TBox indexes one reasoner keeps before it starts again.
const TBOX_LIMIT: usize = 16;

/// The configuration of a [`TableauReasoner`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReasonerConfig {
    /// Decisions of each kind the cache keeps; `0` disables it.
    pub decision_cache_entries: usize,
}

impl Default for ReasonerConfig {
    fn default() -> Self {
        Self {
            decision_cache_entries: DEFAULT_DECISION_CACHE_ENTRIES,
        }
    }
}

impl ReasonerConfig {
    /// The configuration the environment names, read once by whoever composes the
    /// reasoner; a malformed value is the default.
    pub fn from_environment() -> Self {
        let entries = std::env::var(DECISION_CACHE_ENTRIES_SETTING)
            .ok()
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(DEFAULT_DECISION_CACHE_ENTRIES);
        Self {
            decision_cache_entries: entries,
        }
    }
}

/// How many times each shared structure of the cores has been built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoreBuilds {
    /// Terminology classifications (the EL/RL pass and the tableau pass).
    pub classifications: usize,
    /// Parsed DL ontologies.
    pub ontologies: usize,
    /// Locality-module indexes.
    pub indexes: usize,
    /// ABox partitions.
    pub partitions: usize,
}

#[derive(Default)]
struct Builds {
    classifications: AtomicUsize,
    ontologies: AtomicUsize,
    indexes: AtomicUsize,
    partitions: AtomicUsize,
}

/// A value built at most once and then shared. A build that was interrupted is returned
/// to its caller but not kept: an interrupted search is not an answer.
struct Slot<T>(Mutex<Option<Arc<T>>>);

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A poisoned lock means a build panicked; the memo holds only finished values.
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl<T> Slot<T> {
    fn get_or_build(&self, built: &AtomicUsize, build: impl FnOnce() -> T) -> Arc<T> {
        let mut slot = locked(&self.0);
        if let Some(value) = slot.as_ref() {
            return Arc::clone(value);
        }
        built.fetch_add(1, Ordering::Relaxed);
        let value = Arc::new(build());
        if !medulla_semantic_index::interrupt::requested() {
            *slot = Some(Arc::clone(&value));
        }
        value
    }
}

/// What is built once for one immutable core, keyed by the digest of its triples.
#[derive(Default)]
struct Core {
    terminology: Slot<DlReasoningResult>,
    ontology: Slot<DlOntology>,
    prepared: Slot<Prepared>,
}

#[derive(Default)]
struct Cores {
    cores: Mutex<HashMap<String, Arc<Core>>>,
    tboxes: Mutex<HashMap<String, Arc<ModuleIndex>>>,
    built: Builds,
}

impl Cores {
    fn core(&self, triples: &[Triple]) -> Arc<Core> {
        let mut text = String::new();
        for triple in triples {
            text.push_str(&triple.to_string());
            text.push('\n');
        }
        let key = digest(&[&text]);
        let mut cores = locked(&self.cores);
        if let Some(core) = cores.get(&key) {
            return Arc::clone(core);
        }
        if cores.len() >= CORE_LIMIT {
            cores.clear();
        }
        let core = Arc::new(Core::default());
        cores.insert(key, Arc::clone(&core));
        core
    }

    /// The locality index of the TBox of `ont`, shared by every call over that TBox.
    fn tbox_index(&self, ont: &DlOntology) -> Arc<ModuleIndex> {
        let key = digest(&[&format!(
            "{:?}",
            (
                &ont.gcis,
                &ont.domains,
                &ont.ranges,
                &ont.sub_roles,
                &ont.transitive,
                &ont.disjoint_groups
            )
        )]);
        if let Some(index) = locked(&self.tboxes).get(&key) {
            return Arc::clone(index);
        }
        // Build outside the lock so a long build never blocks another caller's lookup.
        self.built.indexes.fetch_add(1, Ordering::Relaxed);
        let index = Arc::new(ModuleIndex::build(ont));
        if !medulla_semantic_index::interrupt::requested() {
            let mut tboxes = locked(&self.tboxes);
            if tboxes.len() >= TBOX_LIMIT {
                tboxes.clear();
            }
            tboxes.insert(key, Arc::clone(&index));
        }
        index
    }
}

/// A reasoner instance: a configuration, the decision cache it sizes, and the immutable
/// cores it has analysed.
pub struct TableauReasoner {
    config: ReasonerConfig,
    pub(super) cache: Arc<DecisionCache>,
    cores: Cores,
}

impl TableauReasoner {
    /// Compose a reasoner from its configuration.
    pub fn new(config: ReasonerConfig) -> Self {
        Self {
            config,
            cache: Arc::new(DecisionCache::new(config.decision_cache_entries)),
            cores: Cores::default(),
        }
    }

    /// The process's reasoner, composed on first use from [`ReasonerConfig::from_environment`].
    /// It is what the free functions of the module use; code that needs its own cache or
    /// configuration composes a reasoner with [`TableauReasoner::new`].
    pub fn process() -> &'static TableauReasoner {
        static PROCESS: OnceLock<TableauReasoner> = OnceLock::new();
        PROCESS.get_or_init(|| TableauReasoner::new(ReasonerConfig::from_environment()))
    }

    /// The configuration this reasoner was composed with.
    pub fn config(&self) -> ReasonerConfig {
        self.config
    }

    /// How many times each shared structure has been built so far.
    pub fn core_builds(&self) -> CoreBuilds {
        let built = &self.cores.built;
        CoreBuilds {
            classifications: built.classifications.load(Ordering::Relaxed),
            ontologies: built.ontologies.load(Ordering::Relaxed),
            indexes: built.indexes.load(Ordering::Relaxed),
            partitions: built.partitions.load(Ordering::Relaxed),
        }
    }

    /// The ABox of `ont` cut into groups, over the shared index of its TBox.
    pub(super) fn prepare(&self, ont: &DlOntology) -> Prepared {
        self.cores.built.partitions.fetch_add(1, Ordering::Relaxed);
        Prepared::build(ont, self.cores.tbox_index(ont))
    }

    /// The shared locality index of `ont`'s TBox: the one every call over this TBox
    /// uses, whatever ABox it adds.
    pub(super) fn tbox_index(&self, ont: &DlOntology) -> Arc<ModuleIndex> {
        self.cores.tbox_index(ont)
    }

    /// The engine picker of [`super::reason_dl`], over this reasoner's cache and indexes.
    pub fn reason_dl(&self, triples: &[Triple]) -> DlReasoningResult {
        if needs_tableau(triples) {
            let ontology = parse_dl_ontology(triples);
            let index = self.cores.tbox_index(&ontology);
            let prepared = Prepared::build(&ontology, Arc::clone(&index));
            reason_hybrid_ontology(&self.cache, triples, &ontology, &index, &prepared)
        } else {
            reason_el_rl_ontology(triples)
        }
    }

    /// [`super::reason_dl_terminology`]: the terminology of an immutable core is
    /// classified once and the result shared by every later call over the same triples.
    pub fn reason_dl_terminology(&self, triples: &[Triple]) -> DlReasoningResult {
        let core = self.cores.core(triples);
        let result = core
            .terminology
            .get_or_build(&self.cores.built.classifications, || {
                terminology::classify(self, triples)
            });
        (*result).clone()
    }

    /// The parsed ontology and ABox partition of an immutable core, each built once.
    fn prepared_core(&self, triples: &[Triple]) -> Arc<Prepared> {
        let core = self.cores.core(triples);
        let built = &self.cores.built;
        let ontology = core
            .ontology
            .get_or_build(&built.ontologies, || parse_dl_ontology(triples));
        core.prepared.get_or_build(&built.partitions, || {
            Prepared::build(&ontology, self.cores.tbox_index(&ontology))
        })
    }

    /// [`super::abox_consistency_within`].
    pub fn abox_consistency_within(
        &self,
        triples: &[Triple],
        budget: DerivationBudget,
    ) -> Result<bool, BudgetExhausted> {
        self.inconsistency_witness_within(triples, budget)
            .map(|witness| witness.is_none())
    }

    /// [`super::inconsistency_witness_within`].
    pub fn inconsistency_witness_within(
        &self,
        triples: &[Triple],
        budget: DerivationBudget,
    ) -> Result<Option<String>, BudgetExhausted> {
        let prepared = self.prepared_core(triples);
        abox::inconsistency_within(budget, &self.cache, &prepared)
    }

    /// [`super::is_consistent_within`].
    pub fn is_consistent_within(
        &self,
        ont: &DlOntology,
        budget: DerivationBudget,
    ) -> Result<bool, BudgetExhausted> {
        let prepared = self.prepare(ont);
        abox::inconsistency_within(budget, &self.cache, &prepared).map(|witness| witness.is_none())
    }

    /// [`super::is_consistent`].
    pub fn is_consistent(&self, ont: &DlOntology) -> bool {
        let prepared = self.prepare(ont);
        let meter = Rc::new(SearchBudget::unlimited(Arc::clone(&self.cache)));
        abox::consistent_with(&meter, &prepared)
    }

    /// [`super::check_pack_ontology`].
    pub fn check_pack_ontology(
        &self,
        triples: &[Triple],
        max_steps: u64,
    ) -> Result<(), BoundedCheckRefusal> {
        abox::check_pack_ontology(self, triples, max_steps)
    }
}

/// **Ontology consistency within a search budget** (TBox + ABox). `Err` when the
/// tableau needed more than `budget` search steps; no verdict is implied then.
pub fn is_consistent_within(
    ont: &DlOntology,
    budget: DerivationBudget,
) -> Result<bool, BudgetExhausted> {
    TableauReasoner::process().is_consistent_within(ont, budget)
}

/// [`is_consistent_within`] over a parsed triple set: the full-ABox check run where
/// schema enters a graph (pack import, schema attach). The parse and the ABox partition
/// of an immutable core are built once per process.
pub fn abox_consistency_within(
    triples: &[Triple],
    budget: DerivationBudget,
) -> Result<bool, BudgetExhausted> {
    TableauReasoner::process().abox_consistency_within(triples, budget)
}

/// The witness of an inconsistent triple set within the budget: the least individual of the first
/// inconsistent ABox component, `owl:Thing` for an unsatisfiable TBox, `None` when the set has a
/// model. `Err` when the tableau needed more than `budget` steps.
pub fn inconsistency_witness_within(
    triples: &[Triple],
    budget: DerivationBudget,
) -> Result<Option<String>, BudgetExhausted> {
    TableauReasoner::process().inconsistency_witness_within(triples, budget)
}

/// The bounded reasoning check for ontology that is about to ENTER a graph (pack
/// import G14, EH-355 ruling (c)): the EL⁺/RL classification (no unsatisfiable named
/// class) and then the full-ABox tableau, each within `max_steps` deterministic steps —
/// the same verdict on every host.
pub fn check_pack_ontology(triples: &[Triple], max_steps: u64) -> Result<(), BoundedCheckRefusal> {
    TableauReasoner::process().check_pack_ontology(triples, max_steps)
}
