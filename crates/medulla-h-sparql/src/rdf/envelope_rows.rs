//! The RDF operations of a change envelope as the rows they write (MEDULLA-ORCH-VOCAB-R003.6.1).
//!
//! The envelope kernel commits rows and a change cursor in one transaction; it does not read
//! RDF. `AddTriples` and `RemoveTriples` are therefore evaluated here, against a copy of only the
//! nodes and edges they name, and the envelope goes on with the row difference. The evaluation
//! runs before the graph lock is taken; under it the result counts only when the graph is still
//! the one it read, and is made again otherwise (MEDULLA-TYPED-PACKS-R106.19). The guards are
//! the ones of the direct RDF write: the parse, the catalog guard, the integrity guard over the
//! net change, the rows the caller may see and change (MEDULLA-IDENTITY-R760.9), and the writer's
//! stamps.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use medulla_graph_core::graph::GraphCore;
use medulla_kernel::graph_delta::GraphRowDelta;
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
    /// Whether that agent is a `System` identity, which owns no row.
    system: bool,
    entailments: EntailmentFreshness,
}

/// The nodes and edges the envelopes of one commit touched so far. Envelopes that depend on each
/// other share it, so each is lowered against the rows its predecessors leave.
#[derive(Default)]
struct RdfRowStage {
    staged: StagedRows,
    /// Whether an evaluation wrote to the violation log.
    logged: bool,
}

/// The rows of the envelopes of one commit, evaluated before the graph lock was taken.
pub struct Evaluated {
    core: Arc<GraphCore>,
    /// The version of the graph before any row of it was read.
    version: u64,
    open: Vec<Unlowered>,
    rows: Result<Vec<GraphRowDelta>, (usize, String)>,
}

impl Evaluated {
    /// Whether an evaluation of `open` over `core`, which nobody writes now, would give the same.
    fn stands(&self, core: &Arc<GraphCore>, open: &[Unlowered]) -> bool {
        Arc::ptr_eq(&self.core, core) && self.version == core.version() && self.open == open
    }
}

/// Evaluate the RDF operations of `envelopes` without the graph lock, for [`lower_envelopes`] to
/// take under it. `None` when there is nothing to gain: no envelope carries RDF, or one of them
/// is a retry, expects another version or is malformed, which is judged under the lock.
///
/// `version` is that of the graph at a moment at which nobody wrote it: a writer that is at work
/// may have counted its version already and not all of its rows.
pub async fn evaluate_envelopes(
    write: EnvelopeRdfWrite<'_>,
    envelopes: &[ChangeEnvelope],
    version: u64,
) -> Option<Evaluated> {
    let fname = medulla_kernel::persist::sanitize(write.graph);
    let mut open = Vec::new();
    for (index, envelope) in envelopes.iter().enumerate() {
        if !carries_rdf(envelope).ok()? {
            continue;
        }
        let expected = VersionExpectation::Graph(version.saturating_add(index as u64));
        let stored = write
            .backend
            .read_change_envelope(&fname, &envelope.envelope_id);
        if envelope.mutation.version_expectation != expected || stored.await.ok()?.is_some() {
            return None;
        }
        open.push(unlowered(write, index, envelope).await.ok()?);
    }
    if open.is_empty() {
        return None;
    }
    let rows = rows_of(write, envelopes, &open);
    Some(Evaluated {
        core: Arc::clone(write.core),
        version,
        open,
        rows,
    })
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
/// The caller holds the graph lock. `ahead` is what [`evaluate_envelopes`] found before that.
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
    let rows = match ahead {
        Some(ahead) if ahead.stands(write.core, &open) => ahead.rows,
        _ => rows_of(write, envelopes, &open),
    }?;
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
    Ok(Unlowered {
        index,
        agent,
        system,
        entailments,
    })
}

/// An envelope evaluated by itself: the rows it loaded, what it read, and its rows.
type Alone = (RdfRowStage, RowsRead, Result<GraphRowDelta, String>);

/// The rows of the envelopes `open`.
fn rows_of(
    write: EnvelopeRdfWrite<'_>,
    envelopes: &[ChangeEnvelope],
    open: &[Unlowered],
) -> Result<Vec<GraphRowDelta>, (usize, String)> {
    let alone = side_by_side(open, |one| {
        let mut stage = RdfRowStage::default();
        let (read, rows) = stage.lower(write, one, &envelopes[one.index]);
        (stage, read, rows)
    });
    one_after_the_other(write, envelopes, open, alone)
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
/// itself stands, also a refusal, when no earlier envelope wrote what it read. The ones that did
/// read such a row are evaluated again, side by side when they are several, over what the
/// envelopes before the first of them leave (MEDULLA-TYPED-PACKS-R106.19).
fn one_after_the_other(
    write: EnvelopeRdfWrite<'_>,
    envelopes: &[ChangeEnvelope],
    open: &[Unlowered],
    alone: Vec<Alone>,
) -> Result<Vec<GraphRowDelta>, (usize, String)> {
    // What was written since the graph was as an evaluation found it, per round of evaluations.
    let mut written = vec![RowsWritten::default()];
    let mut waiting: VecDeque<(usize, Alone)> = alone.into_iter().map(|one| (0, one)).collect();
    let mut together = RdfRowStage::default();
    let mut rows: Vec<GraphRowDelta> = Vec::with_capacity(open.len());
    // The evaluations whose rows `together` does not hold yet, by position in `rows`.
    let mut apart: Vec<(usize, RdfRowStage)> = Vec::new();
    let mut again = 0_usize;
    while let Some((round, (stage, read, result))) = waiting.pop_front() {
        let position = rows.len();
        let one = &open[position];
        let refused = |error: String| (one.index, error);
        let depends = |round: usize, read: &RowsRead, result: &Result<GraphRowDelta, String>| {
            let mut own = RowsWritten::default();
            if let Ok(delta) = result {
                own.add(delta.operations());
            }
            read.changed_by(&written[round]) || (own.is_everything() && !written[round].is_empty())
        };
        let delta = if depends(round, &read, &result) {
            for (position, stage) in apart.drain(..) {
                together
                    .take_in(write.core, stage, &rows[position])
                    .map_err(refused)?;
            }
            // The others that already have to be evaluated again.
            let more: Vec<usize> = waiting
                .iter()
                .enumerate()
                .filter(|(_, (round, (_, read, result)))| depends(*round, read, result))
                .map(|(place, _)| place)
                .collect();
            if !more.is_empty() && together.staged.nodes.len() <= ROWS_TO_COPY {
                let places: Vec<usize> = more.iter().map(|place| position + 1 + place).collect();
                let work: Vec<&Unlowered> = std::iter::once(one)
                    .chain(places.iter().map(|at| &open[*at]))
                    .collect();
                again += work.len();
                let mut fresh = side_by_side(&work, |one| {
                    let mut stage = together.copy()?;
                    let (read, rows) = stage.lower(write, one, &envelopes[one.index]);
                    Ok((stage, read, rows))
                })
                .into_iter()
                .collect::<Result<VecDeque<Alone>, String>>()
                .map_err(refused)?;
                let round = written.len();
                written.push(RowsWritten::default());
                let first = fresh.pop_front();
                for (place, one) in more.into_iter().zip(fresh) {
                    waiting[place] = (round, one);
                }
                // Nothing was written since, so the first one stands.
                waiting.extend(first.map(|one| (round, one)));
                waiting.rotate_right(1);
                continue;
            }
            again += 1;
            let delta = together
                .lower(write, one, &envelopes[one.index])
                .1
                .map_err(refused)?;
            together.decide(write.core, &delta);
            delta
        } else {
            apart.push((position, stage));
            result.map_err(refused)?
        };
        for written in &mut written {
            written.add(delta.operations());
        }
        rows.push(delta);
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

/// `work` over all of `items`, on as many threads as the engine has cores, in their order.
fn side_by_side<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let width = items
        .len()
        .min(medulla_server_api::api::dispatch_support::reserved_cpus());
    if width < 2 {
        return items.iter().map(work).collect();
    }
    let next = AtomicUsize::new(0);
    let done: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..width {
            scope.spawn(|| {
                while let Some((item, slot)) = {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    items.get(at).zip(done.get(at))
                } {
                    let result = work(item);
                    *slot.lock_or_panic("the result of an evaluation") = Some(result);
                }
            });
        }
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

/// How many rows the envelopes written so far may have touched for each of the next ones to get a
/// copy of them. Above it the next ones are evaluated one after the other over the rows as they
/// are.
const ROWS_TO_COPY: usize = 20_000;

impl RdfRowStage {
    /// The same rows, of which a change stays with the copy.
    fn copy(&self) -> Result<Self, String> {
        let rows =
            GraphCore::from_snapshot(self.staged.rows.snapshot(), self.staged.rows.version())?;
        Ok(Self {
            staged: StagedRows {
                rows: Arc::new(rows),
                nodes: self.staged.nodes.clone(),
                edges: self.staged.edges.clone(),
            },
            logged: self.logged,
        })
    }

    /// The rows `envelope` writes over the graph and the rows this stage holds, and what was read
    /// of the graph for them.
    fn lower(
        &mut self,
        write: EnvelopeRdfWrite<'_>,
        one: &Unlowered,
        envelope: &ChangeEnvelope,
    ) -> (RowsRead, Result<GraphRowDelta, String>) {
        // Nobody reads a record of the writes of a stage.
        self.staged.rows.keep_no_records();
        // The caller sees the rows this write touches or reads, judged one by one: its cost
        // follows the write and not the graph (MEDULLA-IDENTITY-R760.22).
        let visible = match SeenRows::of(write.read_authority, write.core, write.graph) {
            // What the envelopes before this one leave counts as stored.
            Ok(visible) if self.staged.nodes.is_empty() => visible,
            Ok(visible) => visible.over(self.staged.clone()),
            Err(error) => return (RowsRead::default(), Err(error)),
        };
        let writer = NodeWriter {
            principal: one.agent.as_deref(),
            tenant: envelope.mutation.identity.tenant().as_str(),
            owner: if one.system {
                OwnerStamp::Never
            } else {
                OwnerStamp::Always
            },
        };
        let rows = self.evaluate(
            write,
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
        other: RdfRowStage,
        written: &GraphRowDelta,
    ) -> Result<(), String> {
        self.load_rows(core, other.staged.nodes, other.staged.edges)?;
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
        self.load(write.core, &marker, &operations)?;
        let log = self.check(write, visible, entailments, &operations)?;
        // The numbers of new records follow from every record the graph holds.
        self.logged |= !log.added.is_empty() || !log.dropped.is_empty();
        for id in &log.dropped {
            if self.staged.nodes.contains(id) {
                continue;
            }
            if let Some(record) = write.core.get_node_properties(id) {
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

    /// Copy the rows `operations` can read or write, once per commit.
    fn load(
        &mut self,
        core: &GraphCore,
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
        self.load_rows(core, nodes, edges)
    }

    /// Copy the rows of `nodes` and `edges` that this stage does not hold yet.
    fn load_rows(
        &mut self,
        core: &GraphCore,
        nodes: impl IntoIterator<Item = String>,
        edges: impl IntoIterator<Item = (String, String)>,
    ) -> Result<(), String> {
        for id in nodes {
            if self.staged.nodes.insert(id.clone()) {
                let held = core
                    .get_node_properties_checked(&id)
                    .map_err(|error| format!("ENGINE_UNAVAILABLE: {error}"))?;
                if let Some(properties) = held {
                    self.staged.rows.add_node_no_ledger(id, properties);
                }
            }
        }
        for (source, target) in edges {
            if self.staged.edges.insert((source.clone(), target.clone())) {
                for properties in core.get_edge_properties(&source, &target) {
                    self.staged.rows.add_edge_no_ledger(
                        source.clone(),
                        target.clone(),
                        properties,
                    )?;
                }
            }
        }
        Ok(())
    }

    /// Judge the net change of the envelope against the graph the envelopes before it leave,
    /// before any row of it is computed.
    fn check(
        &self,
        write: EnvelopeRdfWrite<'_>,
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
                    RdfOperation::Remove(_) | RdfOperation::Replaced(_) => {
                        (&mut removed, &mut added)
                    }
                };
                out_of.remove(&key);
                into.insert(key, triple.clone());
            }
        }
        let added: Vec<Triple> = added.into_values().collect();
        let removed: Vec<Triple> = removed.into_values().collect();
        medulla_server_api::icv_guard::check_seen_rows_logged(
            visible,
            &[write.core.as_ref(), self.staged.rows.as_ref()],
            write.graph,
            &added,
            &removed,
            entailments,
        )
        .map_err(|rejection| guard_refusal("the change envelope", rejection))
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
                system: false,
                entailments,
            }]
        };
        let core = Arc::new(GraphCore::new());
        let ahead = Evaluated {
            core: Arc::clone(&core),
            version: core.version(),
            open: open(EntailmentFreshness::Fresh),
            rows: Ok(Vec::new()),
        };
        let fresh = open(EntailmentFreshness::Fresh);
        assert!(ahead.stands(&core, &fresh));
        assert!(!ahead.stands(&core, &open(EntailmentFreshness::Behind)));
        assert!(!ahead.stands(&Arc::new(GraphCore::new()), &fresh));
        core.put_node("n".to_string(), Vec::new());
        assert!(!ahead.stands(&core, &fresh));
    }
}
