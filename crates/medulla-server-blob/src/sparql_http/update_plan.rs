//! Detached SPARQL UPDATE planning shared by the HTTP adapter and dispatch.

#[cfg(feature = "shacl")]
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;

use medulla_rdf::sparql::Projection;
use medulla_rdf_update::update::store::GraphStore;
use tokio::sync::RwLock;

use medulla_graph_core::graph::GraphCore;
use medulla_server_api::state::ServerState;
use medulla_server_request_context::caller_rows::StatementWriter;

/// A snapshot of the caller-authorized graphs at plan time: each entry's
/// `(type, core, owner)` if the graph already exists live in the registry, or `None`
/// for a graph the update may create.
#[cfg(feature = "shacl")]
type LiveGraphSnapshot = Vec<(
    String,
    Option<(
        medulla_protocol_contracts::support_04::GraphType,
        Arc<GraphCore>,
        Option<String>,
    )>,
)>;

/// One graph of an update while it is planned.
#[cfg(feature = "shacl")]
struct StagedGraph<'a> {
    before_msgpack: Vec<u8>,
    before_ids: std::collections::HashSet<String>,
    rows: medulla_server_request_context::caller_rows::CallerRows<'a>,
    existed_before: bool,
    graph_type: medulla_protocol_contracts::support_04::GraphType,
    base_version: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedGraphUpdate {
    pub graph: String,
    pub graph_type: medulla_protocol_contracts::support_04::GraphType,
    pub existed_before: bool,
    /// The graph version the update was planned on (`core.version()` at staging; 0 for a graph
    /// the update creates). The commit refuses `SPARQL_UPDATE_BASE_STALE` when the graph moved
    /// (MEDULLA-FEDERATED-QUERY-R749.1).
    #[serde(default)]
    pub base_version: u64,
    pub before_msgpack: Vec<u8>,
    pub after_msgpack: Vec<u8>,
}

/// Return the complete graph set an update may address. Lifecycle creation stays
/// in dispatch so it uses the verified caller and durable graph coordinator.
pub fn update_graphs(update_text: &str, default_graph: &str) -> Result<Vec<String>, String> {
    let parsed = medulla_rdf_update::update::parse::parse_update(update_text)?;
    let mut graphs = medulla_rdf_update::update::parse::referenced_named_graphs(&parsed);
    graphs.push(default_graph.to_string());
    graphs.sort();
    graphs.dedup();
    Ok(graphs)
}

pub fn update_uses_variable_graph(update_text: &str) -> bool {
    let tokens = update_text.split_whitespace().collect::<Vec<_>>();
    tokens.windows(2).any(|pair| {
        pair[0].eq_ignore_ascii_case("graph")
            && (pair[1].starts_with('?') || pair[1].starts_with('$'))
    })
}

/// Plan a SPARQL UPDATE entirely on detached graph images. The returned before/
/// after images are consumed by dispatch's per-graph MutationBatch coordinator;
/// this function never exposes or mutates a live registry core.
pub async fn plan_update(
    state: &Arc<RwLock<ServerState>>,
    writer: &StatementWriter,
    update_text: &str,
    default_graph: &str,
    authorized_graphs: &[String],
) -> Result<
    (
        Vec<PlannedGraphUpdate>,
        medulla_query_types::rdf_report::UpdateReport,
    ),
    String,
> {
    #[cfg(not(feature = "shacl"))]
    let _ = writer;
    #[cfg(not(feature = "shacl"))]
    return Err("SPARQL UPDATE requires the shacl integrity-guard feature".to_string());

    #[cfg(feature = "shacl")]
    {
        let live = snapshot_authorized_graphs(state, authorized_graphs, writer).await?;
        // The freshness of each touched graph's entailments, read where the status lives
        // (MEDULLA-UNIFIED-DATA-PLANE-R796.1); the guard never assumes it.
        let mut entailments = HashMap::new();
        for (name, existing) in &live {
            if let Some((_, core, _)) = existing {
                let fresh =
                    medulla_server_batch_compile::icv_guard::resolve_entailments(state, core, name)
                        .await?;
                entailments.insert(name.clone(), fresh);
            }
        }
        if let Some(fresh) = entailments.get(default_graph).copied() {
            entailments.insert(String::new(), fresh);
        }
        let update_text = update_text.to_owned();
        let default_graph = default_graph.to_owned();
        let writer = writer.clone();
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            plan_detached_update(&update_text, live, &default_graph, &entailments, &writer)
        })
        .await
        .map_err(|error| format!("compute task failed: {error}"))?
    }
}

#[cfg(feature = "shacl")]
async fn snapshot_authorized_graphs(
    state: &Arc<RwLock<ServerState>>,
    authorized_graphs: &[String],
    writer: &StatementWriter,
) -> Result<LiveGraphSnapshot, String> {
    let s = state.read().await;
    authorized_graphs
        .iter()
        .map(|name| {
            let entry = s.registry.loaded(name)?;
            // MEDULLA-FEDERATED-QUERY-R706.13: an update applies no query policy of its graphs.
            let refusal =
                entry.and_then(|entry| writer.authority.policy_refusal(&entry.core, name));
            if let Some(refusal) = refusal {
                return Err(refusal);
            }
            Ok((
                name.clone(),
                entry.map(|entry| (entry.graph_type, entry.core.clone(), entry.owner.clone())),
            ))
        })
        .collect()
}

#[cfg(feature = "shacl")]
fn plan_detached_update(
    update_text: &str,
    live: LiveGraphSnapshot,
    default_graph: &str,
    entailments: &HashMap<String, medulla_server_batch_compile::icv_guard::EntailmentFreshness>,
    writer: &StatementWriter,
) -> Result<
    (
        Vec<PlannedGraphUpdate>,
        medulla_query_types::rdf_report::UpdateReport,
    ),
    String,
> {
    let parsed = medulla_rdf_update::update::parse::parse_update(update_text)?;
    let mut staged = BTreeMap::new();
    for (name, existing) in &live {
        let graph = stage_graph(name, existing.as_ref(), writer)?;
        if medulla_rdf_update::update::parse::clears_graph(&parsed, Some(name))
            || (name == default_graph
                && medulla_rdf_update::update::parse::clears_graph(&parsed, None))
        {
            graph.rows.admit_clear()?;
        }
        staged.insert(name.clone(), graph);
    }
    let mut graphs: HashMap<String, Arc<GraphCore>> = staged
        .iter()
        .map(|(name, graph)| (name.clone(), Arc::clone(graph.rows.core())))
        .collect();
    let default = graphs
        .get(default_graph)
        .cloned()
        .ok_or_else(|| format!("Graph '{default_graph}' not found"))?;
    graphs.insert(String::new(), default);
    let store = EndpointStore { graphs };
    let mut guard = medulla_server_batch_compile::icv_guard::CoreIcvGuard::routed(&store.graphs);
    for (graph, fresh) in entailments {
        guard = guard.with_entailments(Some(graph), *fresh);
    }
    let counts =
        medulla_rdf_update::update::engine::execute(&parsed, &store, &Projection::raw(), &guard)
            .map_err(medulla_server_batch_compile::icv_guard::update_refusal)?;
    let mut planned = Vec::new();
    for (name, graph) in staged {
        planned.extend(settle_graph(name, graph, writer)?);
    }
    Ok((planned, counts))
}

/// Stage one graph: its complete image, and the rows of it the writer sees.
#[cfg(feature = "shacl")]
fn stage_graph<'a>(
    name: &'a str,
    existing: Option<&'a (
        medulla_protocol_contracts::support_04::GraphType,
        Arc<GraphCore>,
        Option<String>,
    )>,
    writer: &'a StatementWriter,
) -> Result<StagedGraph<'a>, String> {
    use medulla_server_request_context::caller_rows::{AccessKeys, CallerRows};
    let owner = existing.and_then(|(_, _, owner)| owner.as_deref());
    let (graph_type, core) = match existing {
        Some((graph_type, core, _)) => (*graph_type, Arc::clone(core)),
        None => (
            medulla_protocol_contracts::support_04::GraphType::Global,
            Arc::new(GraphCore::new()),
        ),
    };
    let caller = writer.caller(&core, name, owner)?;
    // The version is read BEFORE the image, so a write landing between the two leaves a
    // base older than the image and the commit refuses; it never accepts a newer image on
    // an older base the other way round.
    let base_version = existing.map_or(0, |(_, core, _)| core.version());
    let image = Arc::new(GraphCore::from_snapshot(core.snapshot(), core.version())?);
    Ok(StagedGraph {
        before_msgpack: image.to_msgpack()?,
        before_ids: image.node_ids().into_iter().collect(),
        rows: CallerRows::open(caller, AccessKeys::Held, &image, Arc::clone(&image))?,
        existed_before: existing.is_some(),
        graph_type,
        base_version,
    })
}

/// The planned change of one graph, `None` when the update leaves it as it is. A node the
/// update creates carries the stamps of its writer (MEDULLA-IDENTITY-R760.6).
#[cfg(feature = "shacl")]
fn settle_graph(
    graph: String,
    staged: StagedGraph<'_>,
    writer: &StatementWriter,
) -> Result<Option<PlannedGraphUpdate>, String> {
    use medulla_server_request_context::mutation_batch::node_stamp::{
        stamp_staged_nodes, NodeWriter, OwnerStamp,
    };
    let StagedGraph {
        before_msgpack,
        before_ids,
        rows,
        existed_before,
        graph_type,
        base_version,
    } = staged;
    let image = rows.settle()?;
    let carrier = writer
        .authority
        .carrier()
        .ok_or_else(|| "ACCESS_DENIED: an update requires a verified caller".to_string())?;
    stamp_staged_nodes(
        &image,
        &before_ids,
        &NodeWriter {
            principal: Some(carrier.agent_id()),
            tenant: carrier.tenant_scope(),
            owner: if writer.system {
                OwnerStamp::Never
            } else {
                OwnerStamp::Always
            },
        },
    )?;
    let after_msgpack = image.to_msgpack()?;
    if existed_before && before_msgpack == after_msgpack {
        return Ok(None);
    }
    Ok(Some(PlannedGraphUpdate {
        graph,
        graph_type,
        existed_before,
        base_version,
        before_msgpack,
        after_msgpack,
    }))
}

/// Registry-backed graph store used only against detached planner images.
struct EndpointStore {
    /// `"" ⇒ default graph`, else the named-graph IRI → its staged core.
    graphs: HashMap<String, Arc<GraphCore>>,
}

impl GraphStore for EndpointStore {
    fn core(&self, graph: Option<&str>) -> Option<Arc<GraphCore>> {
        self.graphs.get(graph.unwrap_or("")).cloned()
    }

    fn named(&self) -> Vec<(String, Arc<GraphCore>)> {
        self.graphs
            .iter()
            .filter(|(k, _)| !k.is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    fn clear(&self, graph: Option<&str>) -> Result<(), String> {
        if let Some(c) = self.core(graph) {
            c.clear();
        }
        Ok(())
    }

    // DROP keeps the registry entry addressable (clears content) — matches the
    // engine's `DropNamedGraph` op rather than a registry eviction.
    fn drop_graph(&self, graph: Option<&str>) -> Result<(), String> {
        self.clear(graph)
    }
}
