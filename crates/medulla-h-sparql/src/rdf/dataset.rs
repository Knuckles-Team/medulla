//! The dataset of one served SPARQL query (MEDULLA-FEDERATED-QUERY-R746.2).
//!
//! A request that names graphs, by `default_graph_uris`, `named_graph_uris`, `FROM`,
//! `FROM NAMED` or a `GRAPH <iri>` pattern, evaluates over exactly those registry graphs.
//! The names are resolved against the caller's graph access in ONE step: every graph is
//! checked for read access and read at one registry state, or the whole query is refused.

use std::future::Future;
use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_rdf::sparql::{query_graph_names, QueryGraphNames};
use medulla_server_api::state::ServerState;
use tokio::sync::RwLock;

#[cfg(feature = "security")]
use medulla_exec_incremental::{policy_doors::UNSUPPORTED, policy_mask::QUERY_POLICY_LABEL};

/// How many times the snapshot of a dataset is retaken when a graph commits while it is read.
const SNAPSHOT_ATTEMPTS: usize = 16;

/// The dataset parameters of the request.
pub(super) struct DatasetUris<'a> {
    /// The verified tenant of the caller; empty for a caller without one.
    pub(super) tenant: &'a str,
    pub(super) default: &'a [String],
    pub(super) named: &'a [String],
}

/// The graph names of a dataset, sorted into the default set and the named set.
///
/// The default set is `default_graph_uris` and the query's `FROM` clauses; the named set is
/// `named_graph_uris`, the query's `FROM NAMED` clauses and the constants of its
/// `GRAPH <iri>` patterns (so `GRAPH <iri>` finds the graph it names). A name keeps its first
/// position and appears once per set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct DatasetNames {
    pub(super) default: Vec<String>,
    pub(super) named: Vec<String>,
}

impl DatasetNames {
    pub(super) fn of(uris: &DatasetUris<'_>, clauses: &QueryGraphNames) -> Self {
        let mut names = Self::default();
        for name in uris.default.iter().chain(&clauses.from) {
            push_once(&mut names.default, name);
        }
        for name in uris
            .named
            .iter()
            .chain(&clauses.from_named)
            .chain(&clauses.graph_constants)
        {
            push_once(&mut names.named, name);
        }
        names
    }

    /// True when the request names no graph: it keeps the behavior of a request without a
    /// dataset, byte for byte.
    pub(super) fn is_empty(&self) -> bool {
        self.default.is_empty() && self.named.is_empty()
    }

    /// Every distinct graph name of both sets, default set first.
    pub(super) fn distinct(&self) -> Vec<String> {
        let mut all = self.default.clone();
        for name in &self.named {
            push_once(&mut all, name);
        }
        all
    }
}

fn push_once(into: &mut Vec<String>, name: &str) {
    if !into.iter().any(|seen| seen == name) {
        into.push(name.to_string());
    }
}

/// The graphs a dataset reads: its names and what the caller may see of each distinct graph.
pub(super) struct ResolvedDataset<G> {
    pub(super) names: DatasetNames,
    pub(super) graphs: Vec<(String, G)>,
}

/// The refusal for a graph the caller may not read and for a graph that does not exist: one
/// text for both, naming no graph.
fn denied() -> String {
    "ACCESS_DENIED: the dataset names a graph the caller cannot read".to_string()
}

/// Resolve the dataset of `query` and `uris` for `caller`.
///
/// Refuses `SPARQL_DATASET_LIMIT_EXCEEDED` when the distinct graph count passes the knob
/// `sparql_dataset_max_graphs`. Under one registry read lock it checks each graph at
/// `AccessLevel::Read` and notes its version. `read` then gives the view of the caller of each
/// graph, a kept one where it still stands; the views are accepted only when no graph
/// committed meanwhile, so every graph is read at one registry state. A denied graph and an
/// unknown graph refuse alike (`ACCESS_DENIED`), and the whole query is refused. `Ok(None)` is
/// a request that names no graph.
pub(super) async fn resolve_dataset<F, V, G>(
    state: &Arc<RwLock<ServerState>>,
    caller: &str,
    uris: &DatasetUris<'_>,
    query: &str,
    read: F,
) -> Result<Option<ResolvedDataset<G>>, String>
where
    F: Fn(Vec<(String, Arc<GraphCore>)>) -> V + Sync,
    V: Future<Output = Result<Vec<G>, String>> + Send,
{
    let once = &|| {};
    resolve_dataset_with(state, caller, uris, query, read, SNAPSHOT_ATTEMPTS, once).await
}

/// [`resolve_dataset`] with the retry bound and a hook run after each collect of snapshots
/// and before its stability check (a test commits there to force an unstable collect).
async fn resolve_dataset_with<F, V, G>(
    state: &Arc<RwLock<ServerState>>,
    caller: &str,
    uris: &DatasetUris<'_>,
    query: &str,
    read: F,
    attempts: usize,
    between_collects: &(dyn Fn() + Sync),
) -> Result<Option<ResolvedDataset<G>>, String>
where
    F: Fn(Vec<(String, Arc<GraphCore>)>) -> V + Sync,
    V: Future<Output = Result<Vec<G>, String>> + Send,
{
    if uris.default.is_empty() && uris.named.is_empty() && !mentions_dataset(query) {
        return Ok(None);
    }
    let clauses = query_graph_names(query)
        .map_err(|error| format!("INVALID_ARGUMENT: SPARQL error: {error}"))?;
    let names = DatasetNames::of(uris, &clauses);
    if names.is_empty() {
        return Ok(None);
    }
    let all = names.distinct();
    let limit = medulla_server_api_knob_config::knob_config::knobs().sparql_dataset_max_graphs;
    if u64::try_from(all.len()).unwrap_or(u64::MAX) > limit {
        return Err(format!(
            "{}: the dataset names {} graphs and sparql.dataset_max_graphs allows {limit}; name fewer \
             graphs in one query",
            medulla_types_contract::contract::ServerErrorCode::SparqlDatasetLimitExceeded.as_str(),
            all.len()
        ));
    }
    // MEDULLA-IDENTITY-R779.3: the right comes before a graph is opened.
    #[cfg(feature = "security")]
    {
        let current = state.read().await;
        let read = medulla_isolation::isolation::AccessLevel::Read;
        let refused = |graph: &String| {
            medulla_server_auth::access::graph_right_refusal(&current, Some(caller), graph, read)
        };
        if all.iter().any(|graph| refused(graph).is_some()) {
            return Err(denied());
        }
    }
    let _open =
        medulla_server_api::api::reentry::open_graphs_to_read(state, uris.tenant, all.clone())
            .await?;
    for _ in 0..attempts {
        if let Some(graphs) = read_once(state, caller, &all, &read, between_collects).await? {
            return Ok(Some(ResolvedDataset { names, graphs }));
        }
    }
    // Never answer from mixed graph versions: refuse with a typed, retryable code.
    Err(format!(
        "{}: the graphs of the dataset kept committing while they were read; retry",
        medulla_types_contract::contract::ServerErrorCode::SparqlDatasetSnapshotUnstable.as_str()
    ))
}

/// A query that can name a graph needs its text parsed; a plain query is not parsed here. A
/// codepoint escape can spell either word, so a text with a backslash is parsed as well.
fn mentions_dataset(query: &str) -> bool {
    let upper = query.to_ascii_uppercase();
    upper.contains("FROM") || upper.contains("GRAPH") || query.contains('\\')
}

/// One attempt: check every graph and note its version under one read lock, then read them.
/// `Ok(None)` when a graph committed after its version was noted.
async fn read_once<F, V, G>(
    state: &Arc<RwLock<ServerState>>,
    caller: &str,
    names: &[String],
    read: &F,
    between_collects: &(dyn Fn() + Sync),
) -> Result<Option<Vec<(String, G)>>, String>
where
    F: Fn(Vec<(String, Arc<GraphCore>)>) -> V + Sync,
    V: Future<Output = Result<Vec<G>, String>> + Send,
{
    #[cfg(not(feature = "security"))]
    let _ = caller;
    let registry = state.read().await;
    let mut cores = Vec::with_capacity(names.len());
    for name in names {
        let Some(entry) = registry.registry.loaded(name)? else {
            return Err(denied());
        };
        #[cfg(feature = "security")]
        medulla_server_auth::access::check_graph_access(
            &registry.isolation,
            Some(caller),
            name,
            entry.graph_type,
            entry.owner.as_deref(),
            entry.importing.as_deref(),
            medulla_isolation::isolation::AccessLevel::Read,
        )
        .map_err(|_| denied())?;
        // MEDULLA-FEDERATED-QUERY-R706.13: only the policies of the request graph are applied.
        #[cfg(feature = "security")]
        if entry.core.names_policy()
            && !registry.isolation.is_system(caller)
            && !entry
                .core
                .get_nodes_by_label(QUERY_POLICY_LABEL, 1)
                .is_empty()
        {
            return Err(format!(
                "{UNSUPPORTED}: a graph of the dataset holds query policies"
            ));
        }
        cores.push((name.clone(), entry.core.clone(), entry.core.version()));
    }
    // The graphs are read without the lock of the server: their versions say whether they moved.
    drop(registry);
    let views = read(
        cores
            .iter()
            .map(|(name, core, _)| (name.clone(), Arc::clone(core)))
            .collect(),
    )
    .await?;
    between_collects();
    let stable = cores
        .iter()
        .all(|(_, core, version)| core.version() == *version);
    let names = cores.into_iter().map(|(name, ..)| name);
    Ok(stable.then(|| names.zip(views).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "security")]
    use medulla_graph_core::graph::GraphView;

    fn uris<'a>(default: &'a [String], named: &'a [String]) -> DatasetUris<'a> {
        DatasetUris {
            tenant: "",
            default,
            named,
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R746.2
    #[test]
    fn default_and_named_sets_union_the_parameters_and_the_clauses() {
        let clauses = query_graph_names(
            "SELECT * FROM <http://ex/a> FROM NAMED <http://ex/b> WHERE { GRAPH <http://ex/c> { ?s ?p ?o } }",
        )
        .expect("parses");
        let default = vec!["http://ex/p".to_string(), "http://ex/a".to_string()];
        let named = vec!["http://ex/b".to_string()];
        let names = DatasetNames::of(&uris(&default, &named), &clauses);
        assert_eq!(names.default, ["http://ex/p", "http://ex/a"]);
        assert_eq!(names.named, ["http://ex/b", "http://ex/c"]);
        assert_eq!(
            names.distinct(),
            ["http://ex/p", "http://ex/a", "http://ex/b", "http://ex/c"]
        );
        assert!(DatasetNames::of(&uris(&[], &[]), &QueryGraphNames::default()).is_empty());
    }

    #[cfg(feature = "security")]
    fn served() -> Arc<RwLock<ServerState>> {
        use medulla_identity_core_types::acl::{
            AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector, Role,
        };
        use medulla_protocol_types_result_contract::support_04::GraphType;
        let mut isolation = medulla_isolation::isolation::IsolationLayer::new();
        // The graph ACL admits only a provisioned reader: each agent holds a role granting
        // Read on its own graphs, so a graph it does not own stays denied.
        for (agent, graphs) in [
            ("reader", ["mine", "mine-too"].as_slice()),
            ("other", ["theirs"].as_slice()),
        ] {
            let role = format!("{agent}-dataset-reader");
            isolation.add_role(Role::new(role.clone()));
            for graph in graphs {
                isolation.add_grant(Grant {
                    role: role.clone(),
                    resource: ResourceSelector::Graph((*graph).to_string()),
                    action: RbacAction::Read,
                    effect: GrantEffect::Allow,
                });
            }
            isolation.register_agent(AgentIdentity {
                agent_id: agent.to_string(),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles: vec![role],
            });
        }
        let mut state =
            medulla_server::seams_install::new_state_for_test("dataset-secret", isolation); // sanitizer:ignore
        for (name, owner) in [
            ("mine", "reader"),
            ("mine-too", "reader"),
            ("theirs", "other"),
        ] {
            state
                .registry
                .create_graph(name, GraphType::Agent, Some(owner.to_string()))
                .expect("graph created");
        }
        Arc::new(RwLock::new(state))
    }

    /// The views without a filter: who may read a graph at all is what these tests ask.
    #[cfg(feature = "security")]
    async fn whole(cores: Vec<(String, Arc<GraphCore>)>) -> Result<Vec<Arc<GraphView>>, String> {
        let view = |(_, core): &(String, Arc<GraphCore>)| Arc::new(core.analysis_snapshot());
        Ok(cores.iter().map(view).collect())
    }

    // spec: MEDULLA-FEDERATED-QUERY-R746.2
    #[cfg(feature = "security")]
    #[tokio::test]
    async fn a_denied_graph_and_an_unknown_graph_refuse_identically() {
        let state = served();
        let resolve = |default: Vec<String>| {
            let state = state.clone();
            async move {
                resolve_dataset(
                    &state,
                    "reader",
                    &DatasetUris {
                        tenant: "",
                        default: &default,
                        named: &[],
                    },
                    "SELECT * WHERE { ?s ?p ?o }",
                    whole,
                )
                .await
            }
        };
        let denied = resolve(vec!["mine".into(), "theirs".into()])
            .await
            .err()
            .expect("a graph the caller cannot read refuses the whole query");
        let unknown = resolve(vec!["mine".into(), "nowhere".into()])
            .await
            .err()
            .expect("a graph that does not exist refuses the whole query");
        assert_eq!(denied, unknown, "no existence oracle");
        assert!(denied.starts_with("ACCESS_DENIED"), "{denied}");
        assert!(
            !denied.contains("theirs") && !denied.contains("nowhere"),
            "{denied}"
        );

        let readable = resolve(vec!["mine".into(), "mine-too".into()])
            .await
            .expect("readable graphs resolve")
            .expect("a dataset");
        assert_eq!(readable.graphs.len(), 2);
        assert!(resolve(Vec::new()).await.expect("no names").is_none());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R746.1
    #[cfg(feature = "security")]
    #[tokio::test]
    async fn a_dataset_past_the_knob_refuses_before_any_graph_is_read() {
        let state = served();
        let limit = medulla_server_api_knob_config::knob_config::knobs().sparql_dataset_max_graphs;
        let many: Vec<String> = (0..=limit).map(|n| format!("http://ex/g{n}")).collect();
        let refused = resolve_dataset(
            &state,
            "reader",
            &DatasetUris {
                tenant: "",
                default: &[],
                named: &many,
            },
            "SELECT * WHERE { ?s ?p ?o }",
            whole,
        )
        .await
        .err()
        .expect("a dataset past the limit refuses");
        assert!(
            refused.starts_with("SPARQL_DATASET_LIMIT_EXCEEDED"),
            "{refused}"
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R746.2
    #[cfg(feature = "security")]
    #[tokio::test]
    async fn an_unstable_dataset_refuses_retryable_and_never_answers_mixed_versions() {
        let state = served();
        let core = state
            .read()
            .await
            .registry
            .get("mine")
            .expect("graph")
            .core
            .clone();
        let default = vec!["mine".to_string(), "mine-too".to_string()];
        let uris = DatasetUris {
            tenant: "",
            default: &default,
            named: &[],
        };
        let mut n = 0_u32;
        // A commit lands between every collect and its check: no attempt is stable.
        let bump = std::sync::atomic::AtomicU32::new(0);
        let refused = resolve_dataset_with(
            &state,
            "reader",
            &uris,
            "SELECT * WHERE { ?s ?p ?o }",
            whole,
            3,
            &|| {
                let attempt = bump.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                core.put_node(
                    format!("n{attempt}"),
                    rmp_serde::to_vec_named(&serde_json::json!({"type": "T"})).expect("encodes"),
                );
            },
        )
        .await
        .err()
        .expect("an unstable dataset refuses");
        n += bump.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(n, 3, "one collect per attempt, then the bound");
        assert!(
            refused.starts_with("SPARQL_DATASET_SNAPSHOT_UNSTABLE"),
            "{refused}"
        );
        // With no commit in between, the same dataset resolves.
        let ok = resolve_dataset_with(
            &state,
            "reader",
            &uris,
            "SELECT * WHERE { ?s ?p ?o }",
            whole,
            3,
            &|| {},
        )
        .await;
        assert!(ok.expect("resolves").is_some());
    }
}
