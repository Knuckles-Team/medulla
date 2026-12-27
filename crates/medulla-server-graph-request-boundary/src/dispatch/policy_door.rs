//! The door of the query policies (MEDULLA-FEDERATED-QUERY-R706.13): what goes on when a policy
//! binds the caller in a graph the request names.
//!
//! The lists name what is allowed. A method without an entry refuses, so a new one does until it
//! is shown that it keeps the policies.

use std::collections::BTreeSet;
use std::sync::Arc;

use medulla_exec_incremental::policy_doors::{stored_policies, UNSUPPORTED};
use medulla_graph_core::graph::{GraphCore, ANY_POLICY};
use medulla_isolation::isolation::{access_clock_ms, AccessLevel, AccessQuery};
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::{CarrierAuthority, GraphReadAuthority};
use tokio::sync::RwLock;

/// The reads that apply the policies of their graph themselves, or refuse.
pub const GOVERNED: [&str; 6] = [
    "KnowledgeStream",
    "NlQuery",
    "Sparql",
    "Sql",
    "UnifiedQuery",
    "Uql",
];

/// The writes that answer nothing of a row. One that replaces a stored row asks for the row.
pub const PLAIN_WRITES: [&str; 4] = ["AddEdge", "AddNode", "BatchUpdate", "CreateNodeIfAbsent"];

/// The methods that neither answer nor use the rows of a graph.
pub const WITHOUT_ROWS: [&str; 92] = [
    // The service, its clusters and its graphs as a whole.
    "Backup",
    "CancelRequest",
    "CatalogAssign",
    "CatalogList",
    "CatalogReassign",
    "CatalogRemove",
    "ClusterMembers",
    "CreateGraph",
    "DeleteGraph",
    "DescribeContract",
    "EngineCapabilities",
    "GraphLiveLimits",
    "Health",
    "IngestWorkerStatus",
    "ListGraphs",
    "ListRegisteredServers",
    "Ping",
    "PlacementAdmin",
    "PlacementRoute",
    "RaftAddLearner",
    "RaftChangeMembership",
    "RebalanceExecute",
    "RebalancePlan",
    "RegisterServer",
    "ReleaseHold",
    "Reshard",
    "ResourceStatsPage",
    "Shutdown",
    "UsageLiveLimits",
    // Identities, rights and the audit log.
    "AuditAppend",
    "AuditProveInclusion",
    "AuditVerify",
    "CheckAccess",
    "CheckResourceAccess",
    "GetIdentity",
    "Identity",
    "RbacAdmin",
    "RbacElevation",
    "RegisterIdentity",
    // Computations over what the request itself holds.
    "BatchL2Normalize",
    "NumericEvaluate",
    "ParseFile",
    "ParseFiles",
    "Solve",
    // Key-value entries, blobs, queues, streams, channels and series.
    "BindQueue",
    "BlobBegin",
    "BlobChunkGet",
    "BlobChunkPut",
    "BlobCommit",
    "BlobFetchBegin",
    "BlobFetchEnd",
    "BrokerAck",
    "BrokerAckTag",
    "BrokerConsume",
    "BrokerNackTag",
    "BrokerReject",
    "BrokerRenewTag",
    "CloseChannel",
    "CreateChannel",
    "DeclareExchange",
    "DeclareQueue",
    "DeleteExchange",
    "GetChannelMembers",
    "GetChannelMessages",
    "JoinChannel",
    "KvCas",
    "KvDeclareNamespace",
    "KvDelete",
    "KvGet",
    "KvNamespaceDeclaration",
    "KvPut",
    "KvScan",
    "LeaveChannel",
    "ListChannels",
    "Publish",
    "PublishConfirmed",
    "PublishEx",
    "PublishIdempotent",
    "SendMessage",
    "StreamCommitOffset",
    "StreamCommittedOffset",
    "StreamDeclare",
    "StreamPublish",
    "StreamRead",
    "SweepExpired",
    "TsAppend",
    "TsAsofJoin",
    "TsGapFill",
    "TsListSeries",
    "TsRange",
    "TsWindow",
    "UnbindQueue",
];

/// The rights of the pure computations over what the request holds.
pub const COMPUTATIONS: [&str; 2] = ["compute:datascience", "compute:finance"];

/// A request the door let in. Only [`Judged::of`] makes one, so a step that takes one comes after
/// the door, and none that proposes, commits or answers takes less.
/// It keeps the caller it was judged for, so no later step runs it for another.
pub struct Judged<'a> {
    req: Request,
    caller: &'a VerifiedRequestContext,
    again: Option<AskAgain>,
}

/// What the door still asks when the method has run, because a graph was not in memory before.
pub struct AskAgain {
    graph: String,
    method: Method,
}

impl<'a> Judged<'a> {
    /// Ask the door about `req`. A committed command (`replicated`) was judged by the replica that
    /// proposed it.
    pub async fn of(
        state: &Arc<RwLock<ServerState>>,
        req: Request,
        caller: &'a VerifiedRequestContext,
        replicated: bool,
    ) -> Result<Self, Box<Response>> {
        if replicated {
            return Ok(Self {
                req,
                caller,
                again: None,
            });
        }
        let graph = match &req.method {
            Method::IcvConfigure {
                graph: Some(target),
                ..
            } => target.clone(),
            _ => req.graph.clone(),
        };
        let writes = medulla_server_auth::access::requires_write(&req.method);
        let mut door = ask(state, &graph, caller, &req.method).await;
        if writes && door == Door::Unknown {
            medulla_server_api::api::reentry::ensure_graph_resident(state, &graph).await;
            door = ask(state, &graph, caller, &req.method).await;
        }
        let again = match door {
            Door::Open => None,
            Door::Refused(refusal) => return Err(Box::new(Response::err(req.id, refusal))),
            Door::Unknown if writes => {
                return Err(Box::new(Response::err(req.id, unknown(&graph))));
            }
            Door::Unknown => Some(AskAgain {
                graph,
                method: req.method.clone(),
            }),
        };
        Ok(Self { req, caller, again })
    }

    /// The request.
    pub fn request(&self) -> &Request {
        &self.req
    }

    /// The caller the request was judged for.
    pub fn caller(&self) -> &'a VerifiedRequestContext {
        self.caller
    }

    /// The same request with the envelope its draft compiles to. No other method becomes one, and
    /// a draft becomes nothing else: the door has judged what the request is.
    pub fn with_compiled_draft(mut self, envelope: Method) -> Result<Self, Box<Response>> {
        let compiles = matches!(
            (&self.req.method, &envelope),
            (
                Method::ApplyChangeEnvelopeDraft { .. },
                Method::ApplyChangeEnvelope { .. }
            ) | (
                Method::ApplyChangeEnvelopeDrafts { .. },
                Method::ApplyChangeEnvelopes { .. }
            )
        );
        if !compiles {
            return Err(Box::new(Response::err(
                self.req.id,
                "INVALID_ARGUMENT: a draft compiles to its change envelope only",
            )));
        }
        self.req.method = envelope;
        Ok(self)
    }

    /// The request, and what to ask before its answer leaves.
    pub fn into_parts(self) -> (Request, Option<AskAgain>) {
        (self.req, self.again)
    }
}

impl AskAgain {
    /// `response`, unless a policy of the graph, which has opened since, holds it back.
    pub async fn settle(
        self,
        state: &Arc<RwLock<ServerState>>,
        verified: &VerifiedRequestContext,
        response: Response,
    ) -> Response {
        match ask(state, &self.graph, verified, &self.method).await {
            Door::Refused(refusal) => Response::err(response.id, refusal),
            Door::Unknown if response.error.is_none() => {
                Response::err(response.id, unknown(&self.graph))
            }
            _ => response,
        }
    }
}

/// What the door says to one request.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Door {
    /// No policy binds the caller, or the method keeps the policies.
    Open,
    /// The refusal of the request.
    Refused(String),
    /// A graph is not completely in memory, so its policies are not known: ask again when the
    /// method has run, before its answer leaves.
    Unknown,
}

/// The refusal of a request whose policies stay unknown.
fn unknown(graph: &str) -> String {
    format!(
        "{}: the query policies of graph '{graph}' are not in memory yet; retry",
        medulla_types_contract::contract::ServerErrorCode::PartialMaterialization
    )
}

/// Whether a query policy of `graph`, or of another graph `method` names, stands against it.
async fn ask(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    verified: &VerifiedRequestContext,
    method: &Method,
) -> Door {
    let name = method.tag_name();
    if without_rows(method, &name) {
        return Door::Open;
    }
    let mut unknown = false;
    let own = bound_graph(state, graph, verified, &mut unknown).await;
    if let Some((core, authority)) = own {
        let refusal = match method {
            Method::AddNode { node_id, .. } => refused_rows(&core, graph, &authority, [node_id]),
            Method::BatchUpdate { operations_msgpack } => {
                refused_batch(&core, graph, &authority, operations_msgpack)
            }
            _ if keeps_policies(method, &name) => None,
            _ => authority.policy_refusal(&core, graph),
        };
        if let Some(refusal) = refusal {
            return Door::Refused(refusal);
        }
    }
    if !PLAIN_WRITES.contains(&name.as_str()) {
        let mut named = named_graphs(method);
        if READ_EVERY_GRAPH.contains(&name.as_str()) {
            let state = state.read().await;
            let entries = state.registry.all_entries();
            named.extend(entries.into_iter().map(|entry| entry.name.clone()));
        }
        for other in named.iter().filter(|other| *other != graph) {
            let bound = bound_graph(state, other, verified, &mut unknown).await;
            if let Some(refusal) =
                bound.and_then(|(core, authority)| authority.policy_refusal(&core, other))
            {
                return Door::Refused(refusal);
            }
        }
    }
    if unknown {
        Door::Unknown
    } else {
        Door::Open
    }
}

/// The reads over the changes of every graph in memory; they name none.
pub const READ_EVERY_GRAPH: [&str; 2] = ["CepPoll", "CepSubscribe"];

/// The computations that ask whether a series they name is a stored forecast.
pub const READS_A_SERIES: [&str; 2] = ["FinanceMarket", "FinancePositionSize"];

/// Whether `method` neither answers nor uses the rows of a graph.
fn without_rows(method: &Method, name: &str) -> bool {
    WITHOUT_ROWS.contains(&name)
        || (!READS_A_SERIES.contains(&name)
            && COMPUTATIONS.contains(&medulla_capabilities::policy(method).authz_action))
}

/// Whether `method` keeps the policies of its own graph, in the form it is asked in.
fn keeps_policies(method: &Method, name: &str) -> bool {
    #[cfg(feature = "knowledge-batch")]
    use medulla_ingestion_types::knowledge_stream::KnowledgeStreamQuery;
    match method {
        // MEDULLA-FEDERATED-QUERY-R731: it becomes a job, which reads for nobody a policy knows.
        _ if method.runs_as_job() => false,
        #[cfg(feature = "query")]
        Method::UnifiedQuery {
            code_map,
            spec_report,
            ..
        } => code_map.is_none() && spec_report.is_none(),
        #[cfg(feature = "knowledge-batch")]
        Method::KnowledgeStream { request } => matches!(
            request.query,
            KnowledgeStreamQuery::Sql { .. } | KnowledgeStreamQuery::CrossModal { .. }
        ),
        _ => {
            // The two that depend on their form are judged above, or not built in.
            let by_form = matches!(name, "KnowledgeStream" | "UnifiedQuery");
            // A statement that writes finds its rows by conditions no policy judges.
            let reads = !medulla_server_auth::access::requires_write(method);
            (GOVERNED.contains(&name) && !by_form && reads) || PLAIN_WRITES.contains(&name)
        }
    }
}

/// The graph `name` and the authority of the caller in it, when it can hold a policy and the
/// caller has a share in it; `unknown` is set when the graph is still opening. Who has none gets the answer of a stranger, not the one of a policy.
async fn bound_graph(
    state: &Arc<RwLock<ServerState>>,
    name: &str,
    verified: &VerifiedRequestContext,
    unknown: &mut bool,
) -> Option<(Arc<GraphCore>, GraphReadAuthority)> {
    let state = state.read().await;
    let core = match state.registry.get(name) {
        Some(entry) if !entry.core.names_policy() => return None,
        Some(entry) => Some(Arc::clone(&entry.core)),
        None if state.registry.unreadable(name).is_some() => return None,
        None => None,
    };
    let authority = GraphReadAuthority::from_verified(verified, &state.isolation).ok()?;
    let record = state.registry.catalog_record(name)?;
    let shares = [AccessLevel::Read, AccessLevel::Write]
        .into_iter()
        .any(|access| {
            let query = AccessQuery {
                agent_id: verified.agent_id(),
                graph_name: name,
                graph_type: record.graph_type,
                graph_owner: record.owner.as_deref(),
                access,
                now_ms: access_clock_ms(),
            };
            // A question about the policies is no use of an elevation.
            state.isolation.access_basis(&query).is_allowed()
        });
    if !shares || !authority.row_level_security_active() {
        return None;
    }
    *unknown |= core.is_none();
    Some((core?, authority))
}

/// Why the caller may not replace one of `ids`: a policy holds back a value of the stored row, or
/// the row itself. A row the caller may not read is refused by its own rule, without this word.
fn refused_rows<'a>(
    core: &GraphCore,
    graph: &str,
    authority: &GraphReadAuthority,
    ids: impl IntoIterator<Item = &'a String>,
) -> Option<String> {
    authority.policy_refusal(core, graph)?;
    let tenant = authority
        .carrier()
        .map_or(graph, CarrierAuthority::tenant_scope);
    let policies = match stored_policies(core, tenant) {
        Ok(policies) => policies?,
        Err(unreadable) => return Some(unreadable.to_string()),
    };
    let actor = authority.actor().unwrap_or_default();
    ids.into_iter()
        .filter_map(|id| core.get_node_properties(id).map(|row| (id, row)))
        .filter(|(id, _)| authority.row_readable(core, id))
        .any(|(_, row)| {
            !medulla_types::msgpack::decode_property_value(&row)
                .is_ok_and(|row| policies.may_replace(&row, actor))
        })
        .then(|| {
            format!(
                "{UNSUPPORTED}: the write replaces a row a query policy of the graph holds back"
            )
        })
}

/// [`refused_rows`] of a batch that only adds rows and edges; any other batch refuses.
fn refused_batch(
    core: &GraphCore,
    graph: &str,
    authority: &GraphReadAuthority,
    operations: &[u8],
) -> Option<String> {
    use medulla_graph_algos::algorithms::batch::{decode_batch_operations, BatchOperation};
    let refusal = authority.policy_refusal(core, graph)?;
    // A batch that does not decode is refused as such where it runs.
    let operations = decode_batch_operations(operations).ok()?;
    let mut ids = Vec::new();
    for operation in &operations {
        match operation {
            BatchOperation::AddNode { id, .. } => ids.push(id),
            BatchOperation::AddEdge { .. } => {}
            _ => return Some(refusal),
        }
    }
    refused_rows(core, graph, authority, ids)
}

/// Every text `method` holds under a key that names a graph or a repository, which is a graph.
/// Nothing is looked for while no graph of the process ever stored a policy.
fn named_graphs(method: &Method) -> BTreeSet<String> {
    if !ANY_POLICY.load(std::sync::atomic::Ordering::Acquire) {
        return BTreeSet::new();
    }
    let texts = texts_under_graph_keys(method).into_iter();
    texts.map(|(_, name)| name).collect()
}

/// Every text `method` holds under a key that names a graph or a repository, each with the keys
/// that lead to it from the parameters of the method, joined by dots.
pub(super) fn texts_under_graph_keys(method: &Method) -> Vec<(String, String)> {
    if let Method::MultiGraphBatchUpdate { batches_msgpack } = method {
        // A body that does not decode is refused as such where it runs.
        let batches: Vec<(String, serde::de::IgnoredAny)> =
            rmp_serde::from_slice(batches_msgpack).unwrap_or_default();
        let named = |(graph, _)| ("batches_msgpack".to_string(), graph);
        return batches.into_iter().map(named).collect();
    }
    #[cfg(feature = "streaming")]
    if let Method::RegisterContinuousQuery { spec_msgpack, .. } = method {
        let spec: Result<medulla_query_types::wire::ContinuousQuerySpec, _> =
            rmp_serde::from_slice(spec_msgpack);
        let named = |spec: medulla_query_types::wire::ContinuousQuerySpec| {
            ("spec_msgpack".to_string(), spec.graph)
        };
        return spec.map(named).into_iter().collect();
    }
    let mut found = Texts::default();
    let body = method.canonical_body_bytes();
    let mut reader = rmp_serde::Deserializer::from_read_ref(&body);
    // A body that cannot be walked cannot be run either.
    let _ = serde::de::DeserializeSeed::deserialize(&mut found, &mut reader);
    found.texts
}

/// Whether what stands under `key` names a graph.
pub(super) fn names_a_graph(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key.contains("graph") || key.contains("repo")
}

/// Collects texts from an encoded method; `inside` is set below a key that names graphs, and
/// `keys` leads to the place the walk is at.
#[derive(Default)]
struct Texts {
    texts: Vec<(String, String)>,
    keys: Vec<String>,
    inside: bool,
}

impl<'de> serde::de::DeserializeSeed<'de> for &mut Texts {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, from: D) -> Result<(), D::Error> {
        from.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for &mut Texts {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("an encoded method")
    }
    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_bytes<E>(self, _: &[u8]) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_none<E>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E>(self, text: &str) -> Result<(), E> {
        if self.inside {
            // The first key is the one of the parameters.
            let keys = self.keys.get(1..).unwrap_or_default();
            self.texts.push((keys.join("."), text.to_string()));
        }
        Ok(())
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut items: A) -> Result<(), A::Error> {
        while items.next_element_seed(&mut *self)?.is_some() {}
        Ok(())
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut entries: A) -> Result<(), A::Error> {
        let outer = self.inside;
        while let Some(key) = entries.next_key::<serde_json::Value>()? {
            let key = key.as_str().unwrap_or_default();
            self.inside = outer || names_a_graph(key);
            self.keys.push(key.to_string());
            entries.next_value_seed(&mut *self)?;
            self.keys.pop();
        }
        self.inside = outer;
        Ok(())
    }
}

#[cfg(test)]
mod person_fields;
#[cfg(test)]
mod tests;
