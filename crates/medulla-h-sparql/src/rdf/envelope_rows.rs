//! The RDF operations of a change envelope as the rows they write (MEDULLA-ORCH-VOCAB-R003.6.1).
//!
//! The envelope kernel commits rows and a change cursor in one transaction; it does not read
//! RDF. `AddTriples` and `RemoveTriples` are therefore evaluated here, under the graph lock the
//! commit holds, against a copy of only the nodes and edges they name, and the envelope goes on
//! with the row difference. The guards are the ones of the direct RDF write: the parse, the
//! catalog guard, the integrity guard over the net change, the rows the caller may see and
//! change (MEDULLA-IDENTITY-R760.9), and the writer's stamps.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_kernel::graph_delta::GraphRowDelta;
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
use medulla_server_api_knob_config::caller_rows::{
    seen_rows, AccessKeys, CallerRows, StatementCaller,
};
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_api_knob_config::mutation_batch::node_stamp::{
    stamp_staged_nodes, NodeWriter, OwnerStamp,
};
use medulla_server_api_knob_config::violation_rows::ViolationLog;
use tokio::sync::RwLock;

use super::triples::{guard_refusal, parse_either, parse_one_of};

/// The graph an envelope writes and the authority it writes under. The caller holds the graph
/// lock.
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

/// The rows of one lowered envelope.
struct LoweredRows {
    operations: Vec<Method>,
    replaces_existing_node: bool,
}

/// The nodes and edges the envelopes of one commit touched so far. The envelopes of one batch
/// share it, so each is lowered against the rows its predecessors leave.
#[derive(Default)]
pub struct RdfRowStage {
    rows: Arc<GraphCore>,
    /// The rows of the serving graph the caller sees, read once per commit.
    visible: Option<Arc<GraphCore>>,
    nodes: HashSet<String>,
    edges: HashSet<(String, String)>,
    added: BTreeMap<String, Triple>,
    removed: BTreeMap<String, Triple>,
}

/// What the lowering made of one envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvelopeLowering {
    /// It carries no RDF, so it commits the operations its caller sent.
    Sent,
    /// It carries the rows the lowering wrote. They passed the row rule of the caller, and the
    /// engine's own rows among them were sent by no caller (MEDULLA-IDENTITY-R760.9).
    Rows,
    /// It expects another graph version and is left as it is.
    Stale,
}

/// Rewrite the RDF operations of `envelope` as rows. `current_version` is the graph version the
/// envelope will commit over; an envelope that expects another one is left as it is, for the
/// version check to refuse.
pub async fn lower_envelope(
    write: EnvelopeRdfWrite<'_>,
    stage: &mut RdfRowStage,
    envelope: &mut ChangeEnvelope,
    current_version: u64,
) -> Result<EnvelopeLowering, String> {
    let rdf = envelope
        .mutation
        .operations
        .iter()
        .filter(|operation| is_rdf(&operation.method))
        .count();
    if rdf == 0 {
        return Ok(EnvelopeLowering::Sent);
    }
    if rdf != envelope.mutation.operations.len() {
        return Err(
            "INVALID_ARGUMENT: a change envelope carries RDF operations or row operations, not both"
                .to_string(),
        );
    }
    if reuse_committed_rows(write, envelope).await? {
        return Ok(EnvelopeLowering::Rows);
    }
    if envelope.mutation.version_expectation != VersionExpectation::Graph(current_version) {
        return Ok(EnvelopeLowering::Stale);
    }
    let entailments =
        medulla_server_api::icv_guard::resolve_entailments(write.state, write.core, write.graph)
            .await?;
    // The rows carry the agent the row rules read; only a store without row security has none.
    let agent = write
        .read_authority
        .and_then(GraphReadAuthority::actor)
        .or_else(|| batch_actor(&envelope.mutation))
        .map(str::to_string);
    let system = match agent.as_deref() {
        Some(agent) => write.state.read().await.isolation.is_system(agent),
        None => false,
    };
    let writer = NodeWriter {
        principal: agent.as_deref(),
        tenant: envelope.mutation.identity.tenant().as_str(),
        owner: if system {
            OwnerStamp::Never
        } else {
            OwnerStamp::WithTenant
        },
    };
    let rows = stage.lower(write, &writer, entailments, &envelope.mutation.operations)?;
    replace_with_rows(
        &mut envelope.mutation,
        rows.operations.clone(),
        SourceDirtyBasis::RowDelta {
            operations: &rows.operations,
            replaces_existing_node: rows.replaces_existing_node,
        },
    )?;
    Ok(EnvelopeLowering::Rows)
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

impl RdfRowStage {
    fn lower(
        &mut self,
        write: EnvelopeRdfWrite<'_>,
        writer: &NodeWriter<'_>,
        entailments: EntailmentFreshness,
        operations: &[medulla_protocol_types::mutation_batch::MutationOperation],
    ) -> Result<LoweredRows, String> {
        let caller = StatementCaller::of(write.read_authority, write.core, write.graph, None)?;
        let visible = match self.visible.as_ref() {
            Some(visible) => Arc::clone(visible),
            None => {
                let visible = seen_rows(caller, write.core)?;
                self.visible = Some(Arc::clone(&visible));
                visible
            }
        };
        let mut parsed = Vec::with_capacity(operations.len());
        for operation in operations {
            let next = parse(write, &visible, &operation.method, &parsed, &self.added)?;
            parsed.extend(next);
        }
        let operations = parsed;
        let marker = format!("__named_graph__:{}", write.graph);
        self.load(write.core, &marker, &operations)?;
        let log = self.check(write, &visible, entailments, &operations)?;
        for id in &log.dropped {
            if let Some(record) = write.core.get_node_properties(id) {
                self.rows.add_node_no_ledger(id.clone(), record);
            }
        }

        let before = self.rows.snapshot();
        let held: HashSet<String> = before.nodes.iter().map(|(id, _)| id.clone()).collect();
        let rows = CallerRows::open(caller, AccessKeys::Held, write.core, Arc::clone(&self.rows))?;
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
        stamp_staged_nodes(&self.rows, &held, writer)?;
        log.apply(&self.rows);
        let mut delta = GraphRowDelta::between(&before, &self.rows.snapshot())?;
        if delta.operations().is_empty() {
            // The triples change nothing. The envelope still commits its cursor and content
            // version, and a batch commits at least one row: the graph marker, as it stands.
            delta = self.marker_row(write.graph, &marker, writer)?;
        }
        Ok(LoweredRows {
            replaces_existing_node: delta.replaces_existing_node(),
            operations: delta.operations().to_vec(),
        })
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
        for id in nodes {
            if self.nodes.insert(id.clone()) {
                let held = core
                    .get_node_properties_checked(&id)
                    .map_err(|error| format!("ENGINE_UNAVAILABLE: {error}"))?;
                if let Some(properties) = held {
                    self.rows.add_node_no_ledger(id, properties);
                }
            }
        }
        for (source, target) in edges {
            if self.edges.insert((source.clone(), target.clone())) {
                for properties in core.get_edge_properties(&source, &target) {
                    self.rows
                        .add_edge_no_ledger(source.clone(), target.clone(), properties)?;
                }
            }
        }
        Ok(())
    }

    /// Judge the net change of the commit so far against the serving graph, before any row of
    /// it is computed.
    fn check(
        &mut self,
        write: EnvelopeRdfWrite<'_>,
        visible: &Arc<GraphCore>,
        entailments: EntailmentFreshness,
        operations: &[RdfOperation],
    ) -> Result<ViolationLog, String> {
        for operation in operations {
            for triple in operation.triples() {
                let key = triple.to_string();
                let (into, out_of) = match operation {
                    RdfOperation::Add(_) => (&mut self.added, &mut self.removed),
                    RdfOperation::Remove(_) | RdfOperation::Replaced(_) => {
                        (&mut self.removed, &mut self.added)
                    }
                };
                out_of.remove(&key);
                into.insert(key, triple.clone());
            }
        }
        let added: Vec<Triple> = self.added.values().cloned().collect();
        let removed: Vec<Triple> = self.removed.values().cloned().collect();
        medulla_server_api::icv_guard::check_before_write_logged(
            visible,
            &[write.core.as_ref(), self.rows.as_ref()],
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
        if !self.rows.has_node(marker) {
            medulla_rdf::mapping::register_named_graph(&self.rows, graph);
            let others = self
                .rows
                .node_ids()
                .into_iter()
                .filter(|id| id != marker)
                .collect();
            stamp_staged_nodes(&self.rows, &others, writer)?;
        }
        let after = GraphCore::new();
        if let Some(properties) = self.rows.get_node_properties(marker) {
            after.add_node_no_ledger(marker.to_string(), properties);
        }
        GraphRowDelta::between(&GraphCore::new().snapshot(), &after.snapshot())
    }
}

/// Parse one RDF operation and run the catalog guard of an addition. A replacing addition is
/// two operations: the removal of the values it replaces, then the addition.
fn parse(
    write: EnvelopeRdfWrite<'_>,
    visible: &GraphCore,
    method: &Method,
    earlier: &[RdfOperation],
    pending: &BTreeMap<String, Triple>,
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
            // The values held by the serving graph, and the ones this commit added before.
            let mut replaced = medulla_rdf::update::replaced_triples(visible, &triples)?;
            let added = earlier.iter().filter_map(|operation| match operation {
                RdfOperation::Add(added) => Some(added),
                _ => None,
            });
            for held in pending.values().chain(added.flatten()) {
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
