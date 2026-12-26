//! The RDF operations of a change envelope as the rows they write (MEDULLA-ORCH-VOCAB-R003.6.1).
//!
//! The envelope kernel commits rows and a change cursor in one transaction; it does not read
//! RDF. `AddTriples` and `RemoveTriples` are therefore evaluated here, against a copy of only the
//! nodes and edges they name, and the envelope goes on with the row difference. The evaluation
//! runs under the graph lock. A writer that comes again when it lost a race has it made before
//! the lock is taken; under it the result counts only when the graph and the rights of the writer
//! are still the ones it was made with (MEDULLA-TYPED-PACKS-R106.19). The guards are
//! the ones of the direct RDF write: the parse, the catalog guard, the integrity guard over the
//! net change, the rows the caller may see and change (MEDULLA-IDENTITY-R760.9), and the writer's
//! stamps.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use medulla_graph_core::graph::{GraphCore, WriteWatch};
use medulla_graph_schema_sources::GraphSchemaSources;
use medulla_kernel::graph_delta::GraphRowDelta;
use medulla_kernel::kernel::dispatch_support::{marked_row_work, MarkedRowWork};
use medulla_kernel::lock_recovery::LockRecovery;
use medulla_protocol_types::change_envelope::ChangeEnvelope;
use medulla_protocol_types::mutation_batch::VersionExpectation;
use medulla_protocol_types::protocol::Method;
use medulla_rdf::mapping::{subject_id, term_node_id};
use medulla_rdf::oxrdf::Triple;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::batch_compile::{
    batch_actor, lowered_from, replace_with_committed, replace_with_rows, submitted_payload_digest,
    SourceDirtyBasis,
};
use medulla_server_api::icv_guard::EntailmentFreshness;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::caller_rows::{AccessKeys, CallerRows};
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_api_knob_config::mutation_batch::node_stamp::{
    stamp_staged_nodes, NodeWriter, OwnerStamp,
};
use medulla_server_api_knob_config::rows_touched::{RowsRead, RowsWritten};
use medulla_server_api_knob_config::seen_rows::{SeenRows, StagedRows};
use medulla_server_api_knob_config::violation_rows::ViolationLog;
use tokio::sync::RwLock;

use super::catalog_rows_machine::{RowsEvent, RowsState};
use super::triples::{guard_refusal, parse_either, parse_one_of};

/// The graph an envelope writes and the authority it writes under.
#[derive(Clone, Copy)]
pub struct EnvelopeRdfWrite<'a> {
    /// The server the entailment status is read from.
    pub state: &'a Arc<RwLock<ServerState>>,
    /// The logical name of the graph.
    pub graph: &'a str,
    /// The serving image of the graph.
    pub core: &'a Arc<GraphCore>,
    /// The verified read authority, which carries the writer's markings.
    pub read_authority: Option<&'a GraphReadAuthority>,
    /// The durable store of the graph, read for a retry.
    pub backend: &'a dyn PersistenceBackend,
}

/// One parsed RDF operation.
enum RdfOperation {
    Add(Vec<Triple>),
    Remove(Vec<Triple>),
    /// The values a replacing addition removes, before its `Add`.
    Replaced(Vec<Triple>),
}

impl RdfOperation {
    fn triples(&self) -> &[Triple] {
        match self {
            Self::Add(triples) | Self::Remove(triples) | Self::Replaced(triples) => triples,
        }
    }
}

/// An envelope whose operations are to be evaluated, with what was asked of the server for it.
#[derive(PartialEq)]
struct Unlowered {
    /// Its place among the envelopes of the commit.
    index: usize,
    /// The agent that writes it. The rows carry the agent the row rules read; only a store without
    /// row security has none.
    agent: Option<String>,
    /// Whose the rows are that it creates: a `System` identity owns none.
    owner: OwnerStamp,
    /// Whether the agent is a `System` identity, which sees every row.
    system: bool,
    entailments: EntailmentFreshness,
}

/// The nodes and edges that envelopes of one commit touched. Each evaluation has a stage of its
/// own; the stage of all envelopes so far is what the next ones find in place of the graph.
#[derive(Default)]
struct RdfRowStage {
    staged: StagedRows,
    /// Whether the evaluation wrote to the violation log.
    logged: bool,
}

/// The rows of the envelopes of one commit, evaluated before the graph lock was taken.
pub struct Evaluated {
    core: Arc<GraphCore>,
    /// What is written to the graph since, begun before any row of it was read.
    watch: WriteWatch,
    /// The revision of the policy the rows were judged by.
    policy: Option<u64>,
    /// The shapes and the terms they were judged by.
    sources: Arc<GraphSchemaSources>,
    open: Vec<Unlowered>,
    rows: Result<Vec<Alone>, (usize, String)>,
}

impl Evaluated {
    /// What others wrote to `core`, which nobody writes now, since the evaluation began. `None`
    /// when an evaluation of `open` under the policy of the revision `policy` could give other
    /// rows for another reason, or when it is not known what was written. What a row says of its
    /// owner, its sharing and its markings is a part of the graph. Without a revision nothing
    /// tells that the rights are the same.
    ///
    /// Only the catalog of a connector goes on over the writes of others. The `System` identity
    /// writes it, so no row of the graph has a say in what it sees, and each envelope of it is
    /// the difference the engine itself found.
    fn since(
        &self,
        core: &Arc<GraphCore>,
        policy: Option<u64>,
        open: &[Unlowered],
    ) -> Option<RowsWritten> {
        let same = Arc::ptr_eq(&self.core, core)
            && Arc::ptr_eq(&self.sources, &core.schema_sources())
            && policy.is_some()
            && self.policy == policy
            && self.open == open;
        if !same {
            return None;
        }
        let mut written = RowsWritten::default();
        for rows in self.watch.written()? {
            written.add_committed(&rows);
        }
        let of_the_engine = open
            .iter()
            .all(|one| one.system && one.owner == OwnerStamp::Shared);
        let nobody_wrote = written.is_empty() && self.watch.from() == core.version();
        (nobody_wrote || of_the_engine).then_some(written)
    }
}

/// Evaluate the RDF operations of `envelopes` without the graph lock, for [`lower_envelopes`] to
/// take under it. `None` when there is nothing to gain: no envelope carries RDF, or one of them
/// is a retry or is malformed, which is judged under the lock.
///
/// The rights the caller brings were read before this. The writes of others are watched from
/// before the first row is read, so a writer that is at work meanwhile is not missed: it names
/// its rows when they are there, and then publishes their version.
pub async fn evaluate_envelopes(
    write: EnvelopeRdfWrite<'_>,
    envelopes: &[ChangeEnvelope],
) -> Option<Evaluated> {
    let watch = write.core.watch_writes();
    let sources = write.core.schema_sources();
    let fname = medulla_kernel::persist::sanitize(write.graph);
    let mut open = Vec::new();
    for (index, envelope) in envelopes.iter().enumerate() {
        if !carries_rdf(envelope).ok()? {
            continue;
        }
        let stored = write
            .backend
            .read_change_envelope(&fname, &envelope.envelope_id);
        if stored.await.ok()?.is_some() {
            return None;
        }
        open.push(unlowered(write, index, envelope).await.ok()?);
    }
    let policy = policy_of(write);
    if open.is_empty() || policy.is_none() {
        return None;
    }
    let rows = off_the_runtime(envelopes, || rows_of(write, envelopes, &open));
    Some(Evaluated {
        core: Arc::clone(write.core),
        watch,
        policy,
        sources,
        open,
        rows,
    })
}

/// The revision of the policy the rows of `write` are judged by. Without an authority there is
/// none that could change.
fn policy_of(write: EnvelopeRdfWrite<'_>) -> Option<u64> {
    match write.read_authority {
        Some(authority) => authority.policy_revision(),
        None => Some(0),
    }
}

/// Rewrite the RDF operations of `envelopes`, one commit in this order, as rows, and answer the
/// positions of the ones that carry such rows. They passed the row rule of the caller, and the
/// engine's own rows among them were sent by no caller (MEDULLA-IDENTITY-R760.9). An envelope
/// without RDF commits the operations its caller sent.
///
/// The first envelope commits over the graph version `current_version`, each other one over the
/// version its predecessor leaves. One that expects another version is refused when
/// `refuse_stale` is set, and left as it is otherwise, for the version check to refuse. A refusal
/// names the envelope it is for, and leaves no envelope to commit.
///
/// The envelopes are evaluated side by side over the graph as it stands. One that read something
/// an earlier one writes is evaluated again over what the earlier ones leave, so the rows are
/// those of an evaluation one after the other (MEDULLA-TYPED-PACKS-R106.13).
///
/// The caller holds the graph lock. `ahead` is what [`evaluate_envelopes`] found before that. Of
/// it stays what read no row that was written since; the rest is evaluated again here
/// (MEDULLA-TYPED-PACKS-R106.30).
pub async fn lower_envelopes(
    write: EnvelopeRdfWrite<'_>,
    envelopes: &mut [ChangeEnvelope],
    current_version: u64,
    refuse_stale: bool,
    ahead: Option<Evaluated>,
) -> Result<HashSet<usize>, (usize, String)> {
    let mut lowered = HashSet::new();
    let mut open = Vec::new();
    for (index, envelope) in envelopes.iter_mut().enumerate() {
        let refused = |error: String| (index, error);
        if !carries_rdf(envelope).map_err(refused)? {
            continue;
        }
        if reuse_committed_rows(write, envelope)
            .await
            .map_err(refused)?
        {
            lowered.insert(index);
            continue;
        }
        let version = current_version.saturating_add(index as u64);
        if envelope.mutation.version_expectation != VersionExpectation::Graph(version) {
            if refuse_stale {
                return Err(refused(format!(
                    "WRITE_CONFLICT: the envelope does not expect graph version {version}"
                )));
            }
            continue;
        }
        open.push(unlowered(write, index, envelope).await.map_err(refused)?);
    }
    let since = ahead
        .as_ref()
        .and_then(|ahead| ahead.since(write.core, policy_of(write), &open));
    let early = match (ahead, since) {
        (Some(ahead), Some(since)) => Some((ahead.rows, since)),
        _ => None,
    };
    let rows = match early {
        Some((rows, since)) if since.is_empty() => rows,
        // A refusal may have named what is there now.
        Some((Ok(rows), since)) => off_the_runtime(envelopes, || {
            one_after_the_other(write, envelopes, &open, rows, Some(since))
        }),
        _ => off_the_runtime(envelopes, || rows_of(write, envelopes, &open)),
    }?;
    let rows: Vec<GraphRowDelta> = rows
        .into_iter()
        .zip(&open)
        .map(|(mut found, one)| {
            found
                .event(RowsEvent::Write, true)
                .and(found.rows)
                .map_err(|error| (one.index, error))
        })
        .collect::<Result<_, _>>()?;
    put_rows(envelopes, &open, &rows)?;
    lowered.extend(open.iter().map(|one| one.index));
    Ok(lowered)
}

/// Whether the envelope carries RDF operations. One that carries row operations too is refused.
fn carries_rdf(envelope: &ChangeEnvelope) -> Result<bool, String> {
    let operations = &envelope.mutation.operations;
    let rdf = operations
        .iter()
        .filter(|operation| is_rdf(&operation.method))
        .count();
    if rdf != 0 && rdf != operations.len() {
        return Err(
            "INVALID_ARGUMENT: a change envelope carries RDF operations or row operations, not both"
                .to_string(),
        );
    }
    Ok(rdf != 0)
}

/// Ask the server what the evaluation of `envelope` needs.
async fn unlowered(
    write: EnvelopeRdfWrite<'_>,
    index: usize,
    envelope: &ChangeEnvelope,
) -> Result<Unlowered, String> {
    let entailments =
        medulla_server_api::icv_guard::resolve_entailments(write.state, write.core, write.graph)
            .await?;
    let agent = write
        .read_authority
        .and_then(GraphReadAuthority::actor)
        .or_else(|| batch_actor(&envelope.mutation))
        .map(str::to_string);
    let system = match agent.as_deref() {
        Some(agent) => write.state.read().await.isolation.is_system(agent),
        None => false,
    };
    let owner = if marked_row_work() == Some(MarkedRowWork::ConnectorCatalog) {
        OwnerStamp::Shared
    } else if system {
        OwnerStamp::Never
    } else {
        OwnerStamp::Always
    };
    Ok(Unlowered {
        index,
        agent,
        owner,
        system,
        entailments,
    })
}

/// An envelope evaluated by itself: the rows it loaded, what it read, and its rows.
struct Alone {
    state: RowsState,
    stage: RdfRowStage,
    read: RowsRead,
    rows: Result<GraphRowDelta, String>,
}

impl Alone {
    /// Evaluate `one` over `before`, or over the graph as it stands.
    fn found(
        state: RowsState,
        write: EnvelopeRdfWrite<'_>,
        before: Option<&RdfRowStage>,
        one: &Unlowered,
        envelopes: &[ChangeEnvelope],
    ) -> Self {
        let mut stage = RdfRowStage::default();
        let (read, rows) = stage.lower(write, before, one, &envelopes[one.index]);
        Self {
            state,
            stage,
            read,
            rows,
        }
    }

    /// Take `event` into account.
    fn event(&mut self, event: RowsEvent, read_unchanged: bool) -> Result<(), String> {
        let next = self.state.apply(event, read_unchanged);
        self.state = next.map_err(|refused| format!("INTERNAL: {refused}"))?;
        Ok(())
    }
}

/// The rows of the envelopes `open`.
fn rows_of(
    write: EnvelopeRdfWrite<'_>,
    envelopes: &[ChangeEnvelope],
    open: &[Unlowered],
) -> Result<Vec<Alone>, (usize, String)> {
    let alone = side_by_side(open, |one| {
        Alone::found(RowsState::EvaluatedEarly, write, None, one, envelopes)
    });
    one_after_the_other(write, envelopes, open, alone, None)
}

/// Put `rows` in place of the operations of the envelopes `open`.
fn put_rows(
    envelopes: &mut [ChangeEnvelope],
    open: &[Unlowered],
    rows: &[GraphRowDelta],
) -> Result<(), (usize, String)> {
    let targets: Vec<_> = envelopes
        .iter_mut()
        .map(|one| Mutex::new(&mut one.mutation))
        .collect();
    let work: Vec<_> = open.iter().zip(rows).collect();
    let replaced = side_by_side(&work, |(one, rows)| {
        let mut batch = targets[one.index].lock_or_panic("the batch of an envelope");
        replace_with_rows(
            &mut **batch,
            rows.operations().to_vec(),
            SourceDirtyBasis::RowDelta {
                operations: rows.operations(),
                replaces_existing_node: rows.replaces_existing_node(),
            },
        )
        .map_err(|error| (one.index, error))
    });
    replaced.into_iter().collect()
}

/// The rows of each envelope as an evaluation in order gives them. The result of an evaluation by
/// itself stands, also a refusal, when no earlier envelope wrote what it read. One that did read
/// such a row is evaluated again over what the envelopes before it leave, together with the later
/// ones that already have to be (MEDULLA-TYPED-PACKS-R106.19).
///
/// What counts for an envelope is the graph with the envelopes before it, and never a later one:
/// one that names what only a later one brings is refused, although both are in one commit. So is
/// the first wrong one in this order the one that is reported, whichever is evaluated first.
///
/// An evaluation loads the rows its envelope names, and not those of the envelopes before it, so
/// the time follows the size of the commit. So does the memory: the rows the envelopes so far
/// leave are held once, and they are the ones the commit names, whose number the bounds of an
/// envelope and of a request limit.
///
/// With `since`, `found` is what this function gave before, and `since` is what others wrote to
/// the graph after that. Each result then was found over the envelopes before it already: it is
/// evaluated again when it read what others wrote, or a row of an envelope before it that was
/// evaluated again itself, as it was then or as it is now.
fn one_after_the_other(
    write: EnvelopeRdfWrite<'_>,
    envelopes: &[ChangeEnvelope],
    open: &[Unlowered],
    found: Vec<Alone>,
    since: Option<RowsWritten>,
) -> Result<Vec<Alone>, (usize, String)> {
    let in_order = since.is_some();
    // What was written since the graph was as an evaluation found it, per round of evaluations.
    let mut written = vec![since.unwrap_or_default()];
    let mut waiting: VecDeque<(usize, Alone)> = found.into_iter().map(|one| (0, one)).collect();
    let mut together = RdfRowStage::default();
    let mut rows: Vec<Alone> = Vec::with_capacity(open.len());
    // How many of `rows` are in `together`.
    let mut held = 0_usize;
    let mut again = 0_usize;
    while let Some((round, mut found)) = waiting.pop_front() {
        let mut anew = round != 0;
        let position = rows.len();
        let one = &open[position];
        let refused = |error: String| (one.index, error);
        if depends(&written[round], &found) {
            for before in &rows[held..] {
                let delta = before
                    .rows
                    .as_ref()
                    .map_err(|error| refused(error.clone()))?;
                together
                    .take_in(write.core, &before.stage, delta)
                    .map_err(refused)?;
            }
            held = rows.len();
            let others: Vec<usize> = if written.len() <= ROUNDS {
                let waits = waiting.iter().enumerate();
                waits
                    .filter(|(_, (round, found))| depends(&written[*round], found))
                    .map(|(place, _)| place)
                    .collect()
            } else {
                Vec::new()
            };
            let work: Vec<&Unlowered> = std::iter::once(one)
                .chain(others.iter().map(|place| &open[position + 1 + place]))
                .collect();
            again += work.len();
            let places: Vec<usize> = others.iter().map(|place| place + 1).collect();
            waiting.push_front((round, found));
            let mut states = Vec::with_capacity(work.len());
            for place in std::iter::once(0).chain(places) {
                let (_, old) = &mut waiting[place];
                old.event(RowsEvent::Compare, false).map_err(refused)?;
                let next = old.state.apply(RowsEvent::Evaluate, false);
                states.push(next.map_err(|error| refused(format!("INTERNAL: {error}")))?);
                // The results of the first round know these rows, which may be others now.
                if let (true, Ok(old)) = (in_order, &old.rows) {
                    written[0].add(old.operations());
                }
            }
            waiting.pop_front();
            let work: Vec<_> = work.into_iter().zip(states).collect();
            let mut fresh = side_by_side(&work, |(one, state)| {
                Alone::found(*state, write, Some(&together), one, envelopes)
            })
            .into_iter();
            anew = true;
            // Nothing was written since, so the first one stands.
            found = fresh
                .next()
                .ok_or_else(|| refused("INTERNAL: an evaluation gave no result".to_string()))?;
            if !others.is_empty() {
                for (place, found) in others.into_iter().zip(fresh) {
                    waiting[place] = (written.len(), found);
                }
                written.push(RowsWritten::default());
            }
        }
        found.event(RowsEvent::Compare, true).map_err(refused)?;
        let delta = found
            .rows
            .as_ref()
            .map_err(|error| refused(error.clone()))?;
        // The results of the first round know the rows found with them.
        let known = usize::from(in_order && !anew);
        for written in &mut written[known..] {
            written.add(delta.operations());
        }
        rows.push(found);
    }
    tracing::debug!(
        graph = write.graph,
        envelopes = open.len(),
        again,
        rounds = written.len(),
        "RDF envelopes evaluated side by side"
    );
    Ok(rows)
}

/// Whether an evaluation could give other rows now that `written` was written.
fn depends(written: &RowsWritten, found: &Alone) -> bool {
    let mut own = RowsWritten::default();
    if let Ok(delta) = &found.rows {
        own.add(delta.operations());
    }
    found.read.changed_by(written) || (own.is_everything() && !written.is_empty())
}

/// Run a large evaluation without keeping a thread of the runtime from the other tasks: they move
/// to another one. It ends before this returns, so a request that is given up leaves none behind.
fn off_the_runtime<R>(envelopes: &[ChangeEnvelope], work: impl FnOnce() -> R) -> R {
    use tokio::runtime::{Handle, RuntimeFlavor};
    /// Below this many bytes of RDF the change of the thread costs more than it gives.
    const LARGE: usize = 64 * 1024;
    let size = |envelope: &ChangeEnvelope| -> usize {
        let operations = envelope.mutation.operations.iter();
        operations.map(|one| size_of_rdf(&one.method)).sum()
    };
    let workers = Handle::try_current()
        .is_ok_and(|runtime| runtime.runtime_flavor() == RuntimeFlavor::MultiThread);
    if workers && envelopes.iter().map(size).sum::<usize>() >= LARGE {
        tokio::task::block_in_place(work)
    } else {
        work()
    }
}

fn size_of_rdf(method: &Method) -> usize {
    match method {
        Method::AddTriples {
            turtle,
            ntriples,
            nquads,
            trig,
            ..
        } => turtle.len() + ntriples.len() + nquads.len() + trig.len(),
        Method::RemoveTriples { turtle, ntriples } => turtle.len() + ntriples.len(),
        _ => 0,
    }
}

/// How many threads help with evaluations now, in the whole process.
static HELPERS: AtomicUsize = AtomicUsize::new(0);

/// Threads that help with an evaluation, given back when it is dropped. All evaluations of the
/// process together have one fewer than the engine has cores; one that gets none does its work on
/// the thread that asked for it.
pub struct Helpers(usize);

impl Helpers {
    /// Take up to `wanted` of them.
    pub fn take(wanted: usize) -> Self {
        let most = medulla_server_api::api::dispatch_support::reserved_cpus() - 1;
        let mut taken = 0;
        let more = |held: usize| {
            taken = wanted.min(most.saturating_sub(held));
            Some(held + taken)
        };
        let _ = HELPERS.fetch_update(Ordering::Relaxed, Ordering::Relaxed, more);
        Self(taken)
    }

    /// How many were free.
    pub fn count(&self) -> usize {
        self.0
    }
}

impl Drop for Helpers {
    fn drop(&mut self) {
        HELPERS.fetch_sub(self.0, Ordering::Relaxed);
    }
}

/// `work` over all of `items` in their order, on this thread and on the [`Helpers`] that are free.
fn side_by_side<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let helpers = Helpers::take(items.len().saturating_sub(1));
    if helpers.count() == 0 {
        return items.iter().map(work).collect();
    }
    let next = AtomicUsize::new(0);
    let done: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    let take_all = || {
        while let Some((item, slot)) = {
            let at = next.fetch_add(1, Ordering::Relaxed);
            items.get(at).zip(done.get(at))
        } {
            let result = work(item);
            *slot.lock_or_panic("the result of an evaluation") = Some(result);
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..helpers.count() {
            scope.spawn(take_all);
        }
        take_all();
    });
    done.into_iter()
        .filter_map(|slot| slot.into_inner().unwrap_or_else(PoisonError::into_inner))
        .collect()
}

/// A retry of a committed envelope takes the rows that commit wrote: evaluated again they would
/// differ, because the graph already holds them. An envelope with the same id and other triples
/// is not a retry, and the kernel refuses it.
async fn reuse_committed_rows(
    write: EnvelopeRdfWrite<'_>,
    envelope: &mut ChangeEnvelope,
) -> Result<bool, String> {
    let fname = medulla_kernel::persist::sanitize(write.graph);
    let record = write
        .backend
        .read_change_envelope(&fname, &envelope.envelope_id)
        .await
        .map_err(|error| format!("ENGINE_UNAVAILABLE: change-envelope replay lookup: {error}"))?;
    let Some(record) = record else {
        return Ok(false);
    };
    let submitted = submitted_payload_digest(&envelope.mutation)?;
    if lowered_from(&record.envelope.mutation) != Some(submitted.as_str()) {
        return Ok(false);
    }
    replace_with_committed(&mut envelope.mutation, &record.envelope.mutation)?;
    Ok(true)
}

fn is_rdf(method: &Method) -> bool {
    matches!(
        method,
        Method::AddTriples { .. } | Method::RemoveTriples { .. }
    )
}

/// How many times the envelopes that wait are evaluated again side by side. After that each one is
/// evaluated once more at most, when it is its turn, so the work follows their number.
const ROUNDS: usize = 8;

impl RdfRowStage {
    /// The node as it stands: as this stage leaves it when it decides about it, or as in `core`.
    fn node(&self, core: &GraphCore, id: &str) -> Result<Option<Vec<u8>>, String> {
        let of = if self.staged.nodes.contains(id) {
            &self.staged.rows
        } else {
            core
        };
        of.get_node_properties_checked(id)
            .map_err(|error| format!("ENGINE_UNAVAILABLE: {error}"))
    }

    /// The edges of the pair as they stand.
    fn edges(&self, core: &GraphCore, pair: &(String, String)) -> Vec<Vec<u8>> {
        let of = if self.staged.edges.contains(pair) {
            &self.staged.rows
        } else {
            core
        };
        of.get_edge_properties(&pair.0, &pair.1)
    }

    /// The rows `envelope` writes over the graph and the rows of `before`, which the envelopes
    /// before it leave, and what was read for them.
    fn lower(
        &mut self,
        write: EnvelopeRdfWrite<'_>,
        before: Option<&RdfRowStage>,
        one: &Unlowered,
        envelope: &ChangeEnvelope,
    ) -> (RowsRead, Result<GraphRowDelta, String>) {
        // Nobody reads a record of the writes of a stage.
        self.staged.rows.keep_no_records();
        // The caller sees the rows this write touches or reads, judged one by one: its cost
        // follows the write and not the graph (MEDULLA-IDENTITY-R760.22).
        let visible = match SeenRows::of(write.read_authority, write.core, write.graph) {
            // What the envelopes before this one leave counts as stored.
            Ok(visible) => match before {
                Some(before) => visible.over(&before.staged),
                None => visible,
            },
            Err(error) => return (RowsRead::default(), Err(error)),
        };
        let writer = NodeWriter {
            principal: one.agent.as_deref(),
            tenant: envelope.mutation.identity.tenant().as_str(),
            owner: one.owner,
        };
        let rows = self.evaluate(
            write,
            before,
            &visible,
            &writer,
            one.entailments,
            &envelope.mutation.operations,
        );
        let mut read = visible.read();
        for id in &self.staged.nodes {
            read.content(id);
        }
        for (source, target) in &self.staged.edges {
            read.between(source, target);
        }
        if self.logged {
            read.all();
        }
        (read, rows)
    }

    /// Take in an evaluation over the graph alone: the rows it loaded, with the ones it wrote.
    fn take_in(
        &mut self,
        core: &GraphCore,
        other: &RdfRowStage,
        written: &GraphRowDelta,
    ) -> Result<(), String> {
        let (nodes, edges) = (&other.staged.nodes, &other.staged.edges);
        self.load_rows(core, None, nodes.iter().cloned(), edges.iter().cloned())?;
        written.apply_to(&self.staged.rows)?;
        self.decide(core, written);
        Ok(())
    }

    /// Count the nodes `written` adds and removes, and the edges a removed node took with it,
    /// among the rows this stage decides about.
    fn decide(&mut self, core: &GraphCore, written: &GraphRowDelta) {
        for method in written.operations() {
            let id = match method {
                Method::AddNode { node_id, .. } => node_id,
                Method::RemoveNode { node_id } => {
                    let pairs = &mut self.staged.edges;
                    let next = core.get_successors(node_id).unwrap_or_default();
                    pairs.extend(next.into_iter().map(|other| (node_id.clone(), other)));
                    let next = core.get_predecessors(node_id).unwrap_or_default();
                    pairs.extend(next.into_iter().map(|other| (other, node_id.clone())));
                    node_id
                }
                _ => continue,
            };
            self.staged.nodes.insert(id.clone());
        }
    }

    fn evaluate(
        &mut self,
        write: EnvelopeRdfWrite<'_>,
        before: Option<&RdfRowStage>,
        visible: &SeenRows<'_>,
        writer: &NodeWriter<'_>,
        entailments: EntailmentFreshness,
        operations: &[medulla_protocol_types::mutation_batch::MutationOperation],
    ) -> Result<GraphRowDelta, String> {
        let mut parsed = Vec::with_capacity(operations.len());
        for operation in operations {
            let next = parse(write, visible, &operation.method, &parsed)?;
            parsed.extend(next);
        }
        let operations = parsed;
        let marker = format!("__named_graph__:{}", write.graph);
        self.load(write.core, before, &marker, &operations)?;
        let log = check(write, before, visible, entailments, &operations)?;
        // The numbers of new records follow from every record the graph holds.
        self.logged |= !log.added.is_empty() || !log.dropped.is_empty();
        for id in &log.dropped {
            if self.staged.nodes.contains(id) {
                continue;
            }
            let held = match before {
                Some(before) => before.node(write.core, id)?,
                None => write.core.get_node_properties(id),
            };
            if let Some(record) = held {
                self.staged.rows.add_node_no_ledger(id.clone(), record);
            }
        }

        let before = self.staged.rows.snapshot();
        let held: HashSet<String> = before.nodes.iter().map(|(id, _)| id.clone()).collect();
        let caller = visible.caller_over(&self.staged.rows.node_ids());
        let rows = CallerRows::open(
            caller,
            AccessKeys::Held,
            write.core,
            Arc::clone(&self.staged.rows),
        )?;
        let adds = operations
            .iter()
            .any(|operation| matches!(operation, RdfOperation::Add(_)));
        if adds && !held.contains(&marker) {
            medulla_rdf::mapping::register_named_graph(rows.core(), write.graph);
        }
        for operation in operations {
            match operation {
                // An RDF graph is a set: a triple the graph holds is not written again, and a
                // second value of a predicate joins the first.
                RdfOperation::Add(triples) => {
                    medulla_rdf::update::insert_triples(rows.core(), &triples)?;
                }
                RdfOperation::Remove(triples) => {
                    medulla_rdf::update::remove_triples(rows.core(), &triples);
                }
                RdfOperation::Replaced(triples) => {
                    medulla_rdf::update::remove_replaced(rows.core(), &triples);
                }
            }
        }
        rows.settle()?;
        stamp_staged_nodes(&self.staged.rows, &held, writer)?;
        log.apply(&self.staged.rows);
        // An envelope writes rows. A ledger would tie them to the stage they were found over, and
        // the rows of two envelopes found over the same stage follow each other.
        let mut after = self.staged.rows.snapshot();
        after.ledger.clone_from(&before.ledger);
        let mut delta = GraphRowDelta::between(&before, &after)?;
        if delta.operations().is_empty() {
            // The triples change nothing. The envelope still commits its cursor and content
            // version, and a batch commits at least one row: the graph marker, as it stands.
            delta = self.marker_row(write.graph, &marker, writer)?;
        }
        Ok(delta)
    }

    /// Copy the rows `operations` can read or write.
    fn load(
        &mut self,
        core: &GraphCore,
        before: Option<&RdfRowStage>,
        marker: &str,
        operations: &[RdfOperation],
    ) -> Result<(), String> {
        let mut nodes = BTreeSet::from([marker.to_string()]);
        let mut edges = BTreeSet::new();
        for triple in operations.iter().flat_map(RdfOperation::triples) {
            let subject = subject_id(&triple.subject);
            if let Some(object) = term_node_id(&triple.object) {
                nodes.insert(object.clone());
                edges.insert((subject.clone(), object));
            }
            nodes.insert(subject);
        }
        self.load_rows(core, before, nodes, edges)
    }

    /// Copy the rows of `nodes` and `edges` that this stage does not hold yet, as `before` leaves
    /// them.
    fn load_rows(
        &mut self,
        core: &GraphCore,
        before: Option<&RdfRowStage>,
        nodes: impl IntoIterator<Item = String>,
        edges: impl IntoIterator<Item = (String, String)>,
    ) -> Result<(), String> {
        let stored = RdfRowStage::default();
        let before = before.unwrap_or(&stored);
        for id in nodes {
            if self.staged.nodes.insert(id.clone()) {
                if let Some(properties) = before.node(core, &id)? {
                    self.staged.rows.add_node_no_ledger(id, properties);
                }
            }
        }
        for pair in edges {
            if self.staged.edges.contains(&pair) {
                continue;
            }
            for properties in before.edges(core, &pair) {
                let (source, target) = pair.clone();
                self.staged
                    .rows
                    .add_edge_no_ledger(source, target, properties)?;
            }
            self.staged.edges.insert(pair);
        }
        Ok(())
    }

    /// The marker node of the graph written as it stands, or created.
    fn marker_row(
        &self,
        graph: &str,
        marker: &str,
        writer: &NodeWriter<'_>,
    ) -> Result<GraphRowDelta, String> {
        if !self.staged.rows.has_node(marker) {
            medulla_rdf::mapping::register_named_graph(&self.staged.rows, graph);
            let others = self
                .staged
                .rows
                .node_ids()
                .into_iter()
                .filter(|id| id != marker)
                .collect();
            stamp_staged_nodes(&self.staged.rows, &others, writer)?;
        }
        let after = GraphCore::new();
        if let Some(properties) = self.staged.rows.get_node_properties(marker) {
            after.add_node_no_ledger(marker.to_string(), properties);
        }
        GraphRowDelta::between(&GraphCore::new().snapshot(), &after.snapshot())
    }
}

/// Judge the net change of the envelope against the graph the envelopes before it leave,
/// before any row of it is computed.
fn check(
    write: EnvelopeRdfWrite<'_>,
    before: Option<&RdfRowStage>,
    visible: &SeenRows<'_>,
    entailments: EntailmentFreshness,
    operations: &[RdfOperation],
) -> Result<ViolationLog, String> {
    let (mut added, mut removed) = (BTreeMap::new(), BTreeMap::new());
    for operation in operations {
        for triple in operation.triples() {
            let key = triple.to_string();
            let (into, out_of) = match operation {
                RdfOperation::Add(_) => (&mut added, &mut removed),
                RdfOperation::Remove(_) | RdfOperation::Replaced(_) => (&mut removed, &mut added),
            };
            out_of.remove(&key);
            into.insert(key, triple.clone());
        }
    }
    let added: Vec<Triple> = added.into_values().collect();
    let removed: Vec<Triple> = removed.into_values().collect();
    let mut held = vec![write.core.as_ref()];
    held.extend(before.map(|before| before.staged.rows.as_ref()));
    medulla_server_api::icv_guard::check_seen_rows_logged(
        visible,
        &held,
        write.graph,
        &added,
        &removed,
        entailments,
    )
    .map_err(|rejection| guard_refusal("the change envelope", rejection))
}

/// Parse one RDF operation and run the catalog guard of an addition. A replacing addition is
/// two operations: the removal of the values it replaces, then the addition.
fn parse(
    write: EnvelopeRdfWrite<'_>,
    visible: &SeenRows<'_>,
    method: &Method,
    earlier: &[RdfOperation],
) -> Result<Vec<RdfOperation>, String> {
    match method {
        Method::AddTriples {
            turtle,
            ntriples,
            nquads,
            trig,
            replace_named,
        } => {
            let mut triples = parse_one_of(write.graph, turtle, ntriples, nquads, trig)?;
            super::catalog_guard::guard_graph_write(&mut triples, visible, write.read_authority)?;
            if !replace_named {
                return Ok(vec![RdfOperation::Add(triples)]);
            }
            // The values held by the graph, and the ones this envelope added before.
            let mut replaced = medulla_rdf::update::replaced_triples(visible, &triples)?;
            let added = earlier.iter().filter_map(|operation| match operation {
                RdfOperation::Add(added) => Some(added),
                _ => None,
            });
            for held in added.flatten() {
                let named = triples.iter().any(|triple| {
                    triple.subject == held.subject && triple.predicate == held.predicate
                });
                if named && !triples.contains(held) && !replaced.contains(held) {
                    replaced.push(held.clone());
                }
            }
            Ok(vec![
                RdfOperation::Replaced(replaced),
                RdfOperation::Add(triples),
            ])
        }
        Method::RemoveTriples { turtle, ntriples } => {
            parse_either(turtle, ntriples).map(|triples| vec![RdfOperation::Remove(triples)])
        }
        _ => Err("INVALID_ARGUMENT: the operation is not an RDF write".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-TYPED-PACKS-R106.19
    #[test]
    fn rows_found_before_the_lock_count_for_the_same_graph_only() {
        let open = |entailments| {
            vec![Unlowered {
                index: 0,
                agent: Some("host".to_string()),
                owner: OwnerStamp::Always,
                system: false,
                entailments,
            }]
        };
        let core = Arc::new(GraphCore::new());
        let ahead = Evaluated {
            core: Arc::clone(&core),
            watch: core.watch_writes(),
            sources: core.schema_sources(),
            policy: Some(7),
            open: open(EntailmentFreshness::Fresh),
            rows: Ok(Vec::new()),
        };
        let fresh = open(EntailmentFreshness::Fresh);
        let stands = |core: &Arc<GraphCore>, policy, open: &[Unlowered]| {
            ahead
                .since(core, policy, open)
                .is_some_and(|written| written.is_empty())
        };
        assert!(stands(&core, Some(7), &fresh));
        assert!(!stands(&core, Some(8), &fresh));
        assert!(!stands(&core, None, &fresh));
        assert!(!stands(&core, Some(7), &open(EntailmentFreshness::Behind)));
        assert!(!stands(&Arc::new(GraphCore::new()), Some(7), &fresh));
        core.put_node("n".to_string(), Vec::new());
        assert!(!stands(&core, Some(7), &fresh));
    }
}
