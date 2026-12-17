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
use std::sync::{Arc, Mutex, MutexGuard};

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

/// Take the memo lock even after a holder panicked, and say so.
///
/// A poisoned lock means a build panicked while holding this memo's guard. The memo
/// holds only finished immutable values, so the recovered state is at worst the
/// pre-panic memo and the interrupted build is retried on the next call.
/// `medulla-reasoner` sits below the root crate's `lock_recovery`, so it reports
/// locally, like the derived-tensor CAS in `medulla-exec`.
fn recover_memo<G>(locked: std::sync::LockResult<G>) -> G {
    // Invariant `reporting-recovery`: docs/architecture/liveness_invariants.md.
    #[allow(clippy::disallowed_methods)]
    locked.unwrap_or_else(|poisoned| {
        eprintln!(
            "medulla-reasoner: recovered the poisoned tableau core memo lock; a previous \
             holder panicked mid-build, so the interrupted build is retried on the next call."
        );
        poisoned.into_inner()
    })
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    recover_memo(mutex.lock())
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
    reasoned: Slot<DlReasoningResult>,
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

    /// A reasoner composed from [`ReasonerConfig::from_environment`], for a caller with no
    /// instance of its own: it shares nothing with any other call. A caller that asks
    /// repeatedly over the same triples owns a reasoner and reuses it.
    pub fn from_environment() -> Self {
        Self::new(ReasonerConfig::from_environment())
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

    /// [`TableauReasoner::reason_dl`] over an immutable core: the result for one triple set
    /// is computed once and shared by every later call over the same triples, so a
    /// served call over an unchanged ontology does not classify it again.
    pub fn reason_dl_shared(&self, triples: &[Triple]) -> DlReasoningResult {
        let core = self.cores.core(triples);
        let result = core
            .reasoned
            .get_or_build(&self.cores.built.classifications, || {
                self.reason_dl(triples)
            });
        (*result).clone()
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
    TableauReasoner::from_environment().is_consistent_within(ont, budget)
}

/// [`is_consistent_within`] over a parsed triple set: the full-ABox check run where
/// schema enters a graph (pack import, schema attach). The parse and the ABox partition
/// of an immutable core are built once per reasoner instance.
pub fn abox_consistency_within(
    triples: &[Triple],
    budget: DerivationBudget,
) -> Result<bool, BudgetExhausted> {
    TableauReasoner::from_environment().abox_consistency_within(triples, budget)
}

/// The witness of an inconsistent triple set within the budget: the least individual of the first
/// inconsistent ABox component, `owl:Thing` for an unsatisfiable TBox, `None` when the set has a
/// model. `Err` when the tableau needed more than `budget` steps.
pub fn inconsistency_witness_within(
    triples: &[Triple],
    budget: DerivationBudget,
) -> Result<Option<String>, BudgetExhausted> {
    TableauReasoner::from_environment().inconsistency_witness_within(triples, budget)
}

/// The bounded reasoning check for ontology that is about to ENTER a graph (pack
/// import G14, EH-355 ruling (c)): the EL⁺/RL classification (no unsatisfiable named
/// class) and then the full-ABox tableau, each within `max_steps` deterministic steps —
/// the same verdict on every host.
pub fn check_pack_ontology(triples: &[Triple], max_steps: u64) -> Result<(), BoundedCheckRefusal> {
    TableauReasoner::from_environment().check_pack_ontology(triples, max_steps)
}

#[cfg(test)]
mod tests {
    use medulla_rdf::mapping::parse_turtle;

    use super::super::DlReasoningResult;
    use super::{CoreBuilds, ReasonerConfig, TableauReasoner};
    use crate::owl::DerivationBudget;

    const PRE: &str = r#"
@prefix ex:  <http://example.org/> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs:<http://www.w3.org/2000/01/rdf-schema#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
"#;

    /// A TBox outside the EL⁺/RL envelope (a cardinality restriction), with a hierarchy
    /// and a disjoint pair: every call over it takes the tableau path.
    const TBOX: &str = r#"
ex:Animal rdfs:subClassOf ex:LivingThing .
ex:Dog rdfs:subClassOf ex:Animal .
ex:Cat rdfs:subClassOf ex:Animal .
ex:Dog owl:disjointWith ex:Cat .
ex:Pet owl:equivalentClass [ owl:intersectionOf ( ex:Animal
    [ a owl:Restriction ; owl:onProperty ex:ownedBy ;
      owl:minCardinality "1"^^xsd:nonNegativeInteger ] ) ] .
"#;

    const ABOX: &str = r#"
ex:rex a ex:Dog .
ex:rex ex:ownedBy ex:ann .
ex:tom a ex:Cat .
"#;

    /// A consistent addition over the same TBox: one more individual of a class.
    const DELTA: &str = r#"
ex:bob a ex:Dog .
ex:bob ex:ownedBy ex:ann .
"#;

    /// `tom` is both a Cat and a Dog: the disjoint pair makes the set inconsistent.
    const CLASH: &str = r#"
ex:tom a ex:Dog .
"#;

    /// A budget every call in these tests completes inside.
    const BUDGET: DerivationBudget = DerivationBudget::new(1_000_000);

    /// The fixture triples: the shared TBox and ABox, plus the body appended.
    fn fixture(body: &str) -> Vec<oxrdf::Triple> {
        parse_turtle(&format!("{PRE}{TBOX}{ABOX}{body}")).expect("the fixture parses")
    }

    /// `DlReasoningResult` is clone-only, so the comparison names every field.
    fn answers_alike(cold: &DlReasoningResult, warm: &DlReasoningResult) {
        assert_eq!(cold.engine, warm.engine);
        assert_eq!(cold.consistent, warm.consistent);
        assert_eq!(cold.subsumers, warm.subsumers);
        assert_eq!(cold.roles, warm.roles);
        assert_eq!(cold.instances, warm.instances);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R010.2
    #[test]
    fn the_shared_reasoning_of_one_core_is_built_once() {
        let triples = fixture("");
        let reasoner = TableauReasoner::new(ReasonerConfig::default());

        let cold = reasoner.reason_dl_shared(&triples);
        let built = reasoner.core_builds();
        assert!(
            built.classifications >= 1,
            "the first call reasoned over the core"
        );
        let warm = reasoner.reason_dl_shared(&triples);
        assert_eq!(
            reasoner.core_builds(),
            built,
            "a second call over the same triples rebuilt nothing"
        );
        answers_alike(&cold, &warm);
        answers_alike(&cold, &reasoner.reason_dl(&triples));

        let other = TableauReasoner::new(ReasonerConfig::default());
        other.reason_dl_shared(&triples);
        assert_eq!(
            other.core_builds().classifications,
            built.classifications,
            "a second reasoner shares nothing with the first: it builds its own"
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R010.2
    #[test]
    fn repeated_calls_over_one_core_build_it_once() {
        let triples = fixture("");
        let reasoner = TableauReasoner::new(ReasonerConfig::default());

        let term_cold = reasoner.reason_dl_terminology(&triples);
        let term_built = reasoner.core_builds();
        assert!(
            term_built.classifications >= 1,
            "the first terminology call classified the core"
        );
        let term_warm = reasoner.reason_dl_terminology(&triples);
        assert_eq!(
            reasoner.core_builds(),
            term_built,
            "a second terminology call rebuilt nothing"
        );
        answers_alike(&term_cold, &term_warm);

        let cold = reasoner
            .abox_consistency_within(&triples, BUDGET)
            .expect("the search completes within the budget");
        let abox_built = reasoner.core_builds();
        assert!(
            abox_built.ontologies >= 1 && abox_built.partitions >= 1,
            "the first consistency call parsed and partitioned the core"
        );
        assert!(
            reasoner.cache.consistency_len() > 0,
            "the first call stored its decisions"
        );
        let warm = reasoner
            .abox_consistency_within(&triples, BUDGET)
            .expect("the search completes within the budget");
        assert_eq!(
            reasoner.core_builds(),
            abox_built,
            "a second consistency call rebuilt nothing"
        );
        assert_eq!(
            warm, cold,
            "the memoized core and the warm cache answer alike"
        );

        // A fresh reasoner builds its own cores and answers what this one answers.
        let fresh = TableauReasoner::new(ReasonerConfig::default());
        assert_eq!(fresh.core_builds(), CoreBuilds::default());
        answers_alike(&term_cold, &fresh.reason_dl_terminology(&triples));
        assert_eq!(
            fresh
                .abox_consistency_within(&triples, BUDGET)
                .expect("the search completes within the budget"),
            cold
        );
        assert!(fresh.core_builds().classifications >= 1);
        assert_eq!(
            reasoner.core_builds(),
            abox_built,
            "one reasoner's builds are another's none"
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R010.2
    #[test]
    fn an_abox_delta_reuses_the_tbox_module_index() {
        let base = fixture("");
        let delta = fixture(DELTA);
        let clash = fixture(CLASH);
        let reasoner = TableauReasoner::new(ReasonerConfig::default());

        assert!(
            reasoner
                .abox_consistency_within(&base, BUDGET)
                .expect("the search completes within the budget"),
            "the base is consistent"
        );
        let built = reasoner.core_builds();
        assert!(built.indexes >= 1, "the first call built the TBox index");

        assert!(
            reasoner
                .abox_consistency_within(&delta, BUDGET)
                .expect("the search completes within the budget"),
            "the delta is consistent"
        );
        let built_delta = reasoner.core_builds();
        assert_eq!(
            built_delta.indexes, built.indexes,
            "the delta reuses the TBox module index"
        );
        assert!(
            built_delta.ontologies > built.ontologies,
            "the delta's ontology is its own core"
        );
        assert!(
            built_delta.partitions > built.partitions,
            "the delta's ABox is partitioned anew"
        );

        assert!(
            !reasoner
                .abox_consistency_within(&clash, BUDGET)
                .expect("the search completes within the budget"),
            "the clash delta is reasoned, not ignored"
        );
        assert_eq!(
            reasoner.core_builds().indexes,
            built.indexes,
            "the clash delta reuses the index too"
        );
        assert!(
            reasoner
                .abox_consistency_within(&base, BUDGET)
                .expect("the search completes within the budget"),
            "the base is still consistent after the clash"
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R010.3
    #[test]
    fn each_reasoner_keeps_its_own_decisions_and_zero_disables_its_cache() {
        let triples = fixture("");
        let first = TableauReasoner::new(ReasonerConfig::default());
        let second = TableauReasoner::new(ReasonerConfig::default());
        let off = TableauReasoner::new(ReasonerConfig {
            decision_cache_entries: 0,
        });

        assert!(
            first
                .abox_consistency_within(&triples, BUDGET)
                .expect("the search completes within the budget"),
            "the first reasoner answers"
        );
        assert!(
            first.cache.consistency_len() > 0,
            "the first reasoner stored its decisions"
        );
        assert_eq!(
            second.cache.consistency_len(),
            0,
            "no decision crosses reasoners"
        );
        assert!(
            second
                .abox_consistency_within(&triples, BUDGET)
                .expect("the search completes within the budget"),
            "the second reasoner answers"
        );
        assert!(
            second.cache.consistency_len() > 0,
            "the second reasoner decided for itself"
        );

        assert_eq!(
            off.cache.capacity(),
            0,
            "the configured bound is the cache's bound"
        );
        assert!(
            off.abox_consistency_within(&triples, BUDGET)
                .expect("the search completes within the budget"),
            "a disabled cache still answers"
        );
        assert_eq!(
            off.cache.consistency_len(),
            0,
            "a zero capacity keeps nothing"
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R010.3
    #[test]
    fn the_built_once_core_answers_alike_cold_and_warm() {
        let base = fixture("");
        let clash = fixture(CLASH);
        let reasoner = TableauReasoner::new(ReasonerConfig::default());

        // Cold: the core is built here and every piece is decided by search.
        let cold_term = reasoner.reason_dl_terminology(&base);
        let cold = reasoner
            .abox_consistency_within(&base, BUDGET)
            .expect("the search completes within the budget");
        assert!(
            reasoner.cache.consistency_len() > 0,
            "the cold run stored its decisions"
        );

        // Warm: the memoized core and the cached decisions answer alike.
        answers_alike(&cold_term, &reasoner.reason_dl_terminology(&base));
        let warm = reasoner
            .abox_consistency_within(&base, BUDGET)
            .expect("the search completes within the budget");
        assert_eq!(
            warm, cold,
            "a warm cache answers what the cold search answered"
        );

        // A changed assertion is a different decision, not a stale hit: a cat that is
        // also a dog is inconsistent, though every other piece is still cached.
        assert!(
            !reasoner
                .abox_consistency_within(&clash, BUDGET)
                .expect("the search completes within the budget"),
            "the changed assertion is decided, not answered from a stale entry"
        );
        assert!(
            reasoner
                .abox_consistency_within(&base, BUDGET)
                .expect("the search completes within the budget"),
            "the original input is still consistent"
        );
    }
}
