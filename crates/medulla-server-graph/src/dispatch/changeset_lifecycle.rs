//! The served side of the lifecycle derivation of an accepted changeset
//! (MEDULLA-SDLC-R001.3): plan the changeset node, derive the edges through
//! `accept_changeset_edges`, and apply both as ONE `BatchUpdate` through the ordinary graph
//! gateway, the node ahead of its edges. The write is ACL-checked, sealed and durable before
//! the receipt returns. A repository graph that is not resident has no lifecycle to keep.
//!
//! Both routes run it: `SubmitChangeset` for the changeset it accepted, and the
//! `IndexRepository` route for each changeset of the branch chain it follows. The code graph
//! view reads `test_calls`, `releases` and `culprits` from the graph, so both routes see the
//! same view. A trailer edge whose record is not ingested yet waits in a bucket node
//! (`unresolved:<record node id>`) and becomes the edge when the record is ingested
//! ([`resolve_waiting`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::dispatch::graph_client::write_attempt_purpose;
use crate::dispatch::graph_pipeline::dispatch_graph_op;
use medulla_core_lifecycle::lifecycle::accept::{
    accept_changeset_edges, changed_span, unresolved_node_id, ChangesetWrites, UnresolvedReference,
    AWAITS, UNRESOLVED_TYPE,
};
use medulla_core_lifecycle::lifecycle::derive::{
    CodeGraphView, Culprit, DerivedEdge, ReleaseHead, Span, SymbolFact, TestCall,
};
use medulla_core_lifecycle::lifecycle::store::LifecycleStore;
use medulla_graph_core::graph::GraphCore;
use medulla_h_ingest::source_ingestion::spec_projection::{parse_test_bindings, test_file_node_id};
use medulla_h_ingest_served::source_changeset::{BlobIo, ChunkStoreBlobs};
use medulla_mutation_types::branch::{BranchRef, RESERVED_BRANCH_NAME};
use medulla_persistence_auxiliary_stores::branch_registry_store::BranchRegistry;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_blob::blob::store::ChunkStore;
use medulla_server_graph_request_boundary::dispatch::shared::authorized_graph_read;
use medulla_source_types::lifecycle::{
    plan_changeset_node, ChangesetNodeWrite, LifecycleKind, StoredChangesetNode,
};
use medulla_source_types::source_changeset::{commit_node_id, decode_changeset, Changeset, PathOp};
use serde_json::{json, Map, Value};
use tokio::sync::RwLock;

/// The lifecycle kind a stored node stands for, by its `type` (or, for a run trace, `kind`).
fn kind_of(node: &Value) -> Option<LifecycleKind> {
    let name = node
        .get("type")
        .or_else(|| node.get("kind"))
        .and_then(Value::as_str)?;
    LifecycleKind::from_node_type(name)
}

/// The caller's reading of one stored node: its decoded properties, absent when the node does
/// not exist or the caller may not see it.
fn visible(core: &GraphCore, authority: &GraphReadAuthority, id: &str) -> Option<Value> {
    let blob = core.get_node_properties(id)?;
    if !authority.can_see_node(&blob, core.is_schema_node(id)) {
        return None;
    }
    medulla_types::msgpack::decode_property_value(&blob).ok()
}

fn number(node: &Value, key: &str) -> Option<u32> {
    match node.get(key)? {
        Value::String(text) => text.parse().ok(),
        Value::Number(number) => number.as_u64().and_then(|n| u32::try_from(n).ok()),
        _ => None,
    }
}

fn number64(node: &Value, key: &str) -> Option<u64> {
    match node.get(key)? {
        Value::String(text) => text.parse().ok(),
        Value::Number(number) => number.as_u64(),
        _ => None,
    }
}

/// The branch the changeset chain is read from: its registry and reference.
#[derive(Clone)]
pub struct BranchChain {
    registry: Arc<BranchRegistry>,
    reference: BranchRef,
}

impl BranchChain {
    pub fn new(registry: Arc<BranchRegistry>, reference: BranchRef) -> Self {
        Self {
            registry,
            reference,
        }
    }

    /// The ids of the changesets on the branch chain, oldest first (blocking).
    pub fn changeset_ids(&self) -> Result<Vec<String>, String> {
        let mut ids = Vec::new();
        for commit in self.registry.chain(&self.reference)? {
            let Some(bytes) = self.registry.commit_payload(&self.reference, &commit.id)? else {
                continue;
            };
            if let Ok(changeset) = decode_changeset(&bytes) {
                ids.push(changeset.id);
            }
        }
        ids.reverse();
        Ok(ids)
    }
}

/// The files of the changeset: the old and the new bytes of each changed path.
struct ChangedFile {
    path: String,
    old: Vec<u8>,
    new: Option<Vec<u8>>,
}

fn read_files(
    store: &dyn ChunkStore,
    owner: &str,
    changeset: &Changeset,
) -> Result<Vec<ChangedFile>, String> {
    let blobs = ChunkStoreBlobs(store, owner);
    changeset
        .changed_paths
        .iter()
        .map(|changed| {
            let old = match &changed.old_blob {
                Some(digest) => blobs.read(digest)?,
                None => Vec::new(),
            };
            let new = match (&changed.op, &changed.new_blob) {
                (PathOp::Delete, _) | (_, None) => None,
                (_, Some(digest)) => Some(blobs.read(digest)?),
            };
            Ok(ChangedFile {
                path: changed.path.clone(),
                old,
                new,
            })
        })
        .collect()
}

/// The code graph as `changeset` sees it: the symbols of its changed files with their byte
/// spans, the changed spans, and the test bindings its changed files declare whose
/// requirement and test the graph holds.
fn code_graph_view(
    core: &GraphCore,
    authority: &GraphReadAuthority,
    changeset: &Changeset,
    branch: &str,
    files: &[ChangedFile],
) -> CodeGraphView {
    let mut view = CodeGraphView {
        on_default_branch: branch == RESERVED_BRANCH_NAME,
        chain: vec![changeset.id.clone()],
        ..CodeGraphView::default()
    };
    let mut changed_spans: BTreeMap<String, Vec<Span>> = BTreeMap::new();
    for file in files {
        if let Some(new) = &file.new {
            if let Some(span) = changed_span(&file.old, new) {
                changed_spans
                    .entry(file.path.clone())
                    .or_default()
                    .push(span);
            }
        }
        for id in core
            .nodes_by_property("file_path", &file.path)
            .unwrap_or_default()
        {
            let Some(node) = visible(core, authority, &id) else {
                continue;
            };
            if node.get("type").and_then(Value::as_str) != Some("SYMBOL") {
                continue;
            }
            if let (Some(start), Some(end)) =
                (number(&node, "start_byte"), number(&node, "end_byte"))
            {
                view.symbols
                    .entry(file.path.clone())
                    .or_default()
                    .push(SymbolFact {
                        id,
                        path: file.path.clone(),
                        span: Span { start, end },
                    });
            }
        }
    }
    view.changed_spans = changed_spans;
    let tree: Vec<(String, Vec<u8>)> = files
        .iter()
        .filter_map(|file| Some((file.path.clone(), file.new.clone()?)))
        .collect();
    // A bound test is the `testfile:<repo>:<path>` node of its file.
    view.test_bindings = parse_test_bindings(&tree)
        .into_iter()
        .filter_map(|mut binding| {
            let requirement = format!("requirement:{}:{}", changeset.repo, binding.requirement);
            let test = test_file_node_id(&changeset.repo, &binding.test);
            if visible(core, authority, &requirement).is_none()
                || visible(core, authority, &test).is_none()
            {
                return None;
            }
            binding.test = test;
            Some(binding)
        })
        .collect();
    view.test_calls = test_calls(core, authority, changeset, &view);
    view.releases = releases(core, authority, &changeset.repo);
    view.culprits = culprits(core, authority, changeset);
    view
}

/// The calls from the bound test files to code symbols, read from the stored `calls` edges of
/// the symbols each test file defines.
fn test_calls(
    core: &GraphCore,
    authority: &GraphReadAuthority,
    changeset: &Changeset,
    view: &CodeGraphView,
) -> Vec<TestCall> {
    let mut calls = std::collections::BTreeSet::new();
    for binding in &view.test_bindings {
        let prefix = test_file_node_id(&changeset.repo, "");
        let Some(path) = binding.test.strip_prefix(&prefix) else {
            continue;
        };
        for caller in view.symbols.get(path).into_iter().flatten() {
            for callee in core.get_successors(&caller.id).unwrap_or_default() {
                let called = core
                    .typed_edges_between(&caller.id, &callee)
                    .iter()
                    .any(|(relation, _)| relation == "calls");
                let symbol = visible(core, authority, &callee)
                    .is_some_and(|node| node.get("type").and_then(Value::as_str) == Some("SYMBOL"));
                if called && symbol {
                    calls.insert((binding.test.clone(), callee));
                }
            }
        }
    }
    calls
        .into_iter()
        .map(|(test, symbol)| TestCall { test, symbol })
        .collect()
}

/// The release heads of the repository, each with the head of the release before it by
/// publication time.
fn releases(core: &GraphCore, authority: &GraphReadAuthority, repo: &str) -> Vec<ReleaseHead> {
    let mut found: Vec<(u64, String, String)> = core
        .nodes_by_property("repo", repo)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|id| {
            let node = visible(core, authority, &id)?;
            if node.get("type").and_then(Value::as_str) != Some("Release") {
                return None;
            }
            let head = node.get("changeset_head")?.as_str()?.to_owned();
            Some((number64(&node, "published_at").unwrap_or(0), id, head))
        })
        .collect();
    found.sort();
    let mut previous: Option<String> = None;
    found
        .into_iter()
        .map(|(_, release, head)| {
            let entry = ReleaseHead {
                release,
                head: head.clone(),
                previous_head: previous.take(),
            };
            previous = Some(head);
            entry
        })
        .collect()
}

/// The defects whose bisect culprit record names this changeset: a `Defect` node of the
/// repository holding `culprit_changeset`.
fn culprits(
    core: &GraphCore,
    authority: &GraphReadAuthority,
    changeset: &Changeset,
) -> Vec<Culprit> {
    let prefix = format!("defect:{}/", changeset.repo);
    core.nodes_by_property("culprit_changeset", &changeset.id)
        .unwrap_or_default()
        .into_iter()
        .filter(|id| {
            visible(core, authority, id)
                .is_some_and(|node| node.get("type").and_then(Value::as_str) == Some("Defect"))
        })
        .filter_map(|id| {
            Some(Culprit {
                defect: id.strip_prefix(&prefix)?.to_owned(),
                changeset: changeset.id.clone(),
            })
        })
        .collect()
}

fn stored_node(node: &Value) -> StoredChangesetNode {
    let text = |key: &str| {
        node.get(key).map(|value| match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
    };
    StoredChangesetNode {
        changeset_id: text("changeset_id"),
        seq: text("seq"),
    }
}

/// The operations of one write set: the node, then each derived edge. The node is stamped with
/// its owner only when no node of that id exists, so the owner of an indexed commit stays.
fn operations(
    writes: &ChangesetWrites,
    verified: &VerifiedRequestContext,
    node_exists: bool,
    waited_in: &dyn Fn(&str) -> bool,
) -> Vec<Value> {
    let node: &ChangesetNodeWrite = &writes.node;
    let mut properties: Map<String, Value> = node
        .properties()
        .into_iter()
        .map(|(key, value)| (key, Value::String(value)))
        .collect();
    if !node_exists {
        properties.insert("tenant_id".into(), verified.tenant().into());
        properties.insert("_owner".into(), verified.agent_id().into());
    }
    let mut operations =
        vec![json!({"op": "upsert_node", "id": node.node_id, "properties": properties})];
    operations.extend(
        writes
            .edges
            .iter()
            .map(|edge| edge_operation(edge, verified)),
    );
    // A reference whose record is not ingested yet waits in its bucket. A bucket that others
    // wait in stays as it is: the changeset waits beside theirs.
    for reference in &writes.unresolved {
        let bucket = reference.bucket_id();
        if !waited_in(&bucket) {
            operations.push(json!({
                "op": "upsert_node",
                "id": bucket,
                "properties": {
                    "type": UNRESOLVED_TYPE,
                    "target": reference.missing,
                    "tenant_id": verified.tenant(),
                    "_owner": verified.agent_id(),
                },
            }));
        }
        let mut properties: Map<String, Value> = reference
            .waiting_properties()
            .into_iter()
            .map(|(key, value)| (key.to_owned(), Value::String(value)))
            .collect();
        properties.insert("tenant_id".into(), verified.tenant().into());
        properties.insert("_owner".into(), verified.agent_id().into());
        operations.push(json!({
            "op": "upsert_edge",
            "source": node.node_id,
            "target": bucket,
            "properties": properties,
        }));
    }
    operations
}

/// The `upsert_edge` operation of one derived edge between graph node ids. It is written
/// through [`typed_edge_operations`] (see `apply`), so it replaces only the edge of its own
/// relationship and leaves any other edge of the pair, such as the `boundTest` the index
/// wrote between a row and its test file.
fn edge_operation(edge: &DerivedEdge, verified: &VerifiedRequestContext) -> Value {
    let mut properties = Map::new();
    properties.insert("relationship".into(), edge.kind.name().into());
    properties.insert("rule".into(), edge.rule.clone().into());
    properties.insert("rule_version".into(), edge.rule_version.to_string().into());
    properties.insert("input_digests".into(), edge.input_digests.join(",").into());
    properties.insert("tenant_id".into(), verified.tenant().into());
    properties.insert("_owner".into(), verified.agent_id().into());
    json!({
        "op": "upsert_edge",
        "source": edge.from,
        "target": edge.to,
        "properties": properties,
    })
}

async fn apply(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    req_id: u64,
    repo: &str,
    operations: Vec<Value>,
) -> Result<(), String> {
    let operations_msgpack = rmp_serde::to_vec_named(
        &medulla_source_types::lifecycle::typed_edge_operations(operations),
    )
    .map_err(|_| "lifecycle batch encoding failed".to_string())?;
    let method = Method::BatchUpdate { operations_msgpack };
    // MEDULLA-TYPED-PACKS-R822: this lifecycle batch is one engine-issued
    // commit of the served call, after its registry append (and, on the
    // SubmitChangeset route, after the code-graph re-index). The durable
    // ledger refuses a second commit under one nonce, so the write runs under
    // its own derived attempt — the caller's context under the write's own
    // content purpose — never as a duplicated attempt of the caller's. A
    // re-presented call re-derives the same identities.
    let derived = verified.with_derived_attempt(&write_attempt_purpose(&method));
    let response = Box::pin(dispatch_graph_op(
        state,
        repo,
        req_id,
        Some(verified.agent_id()),
        &derived,
        method,
    ))
    .await;
    match response.refusal_text() {
        Some(refusal) => Err(refusal),
        None => Ok(()),
    }
}

/// Resolve the references that wait on the records `records` (graph node ids) now that they
/// are ingested. Each waiting changeset is released by itself and only while the rights of who
/// submitted it still hold: its waiting edges whose two endpoints exist are written as their
/// derived edges. One that cannot be released keeps waiting and stops no other. A bucket nothing
/// waits in any more is removed. `Ok(())` when there is no such graph or nothing waits.
pub async fn resolve_waiting(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    req_id: u64,
    repo: &str,
    records: &[String],
) -> Result<(), String> {
    let _open =
        medulla_server_api::api::reentry::open_graphs(state, vec![repo.to_string()]).await?;
    let resolved = {
        let current = state.read().await;
        authorized_graph_read(&current, repo, verified, "GRAPH_NOT_FOUND")
    };
    let Ok((core, authority)) = resolved else {
        return Ok(());
    };
    for record in records {
        let bucket = unresolved_node_id(record);
        if visible(&core, &authority, &bucket).is_none()
            || visible(&core, &authority, record).is_none()
        {
            continue;
        }
        let mut drained = true;
        for waiter in core.get_predecessors(&bucket).unwrap_or_default() {
            let waiting = waiting_edges(&core, verified.tenant(), &waiter, &bucket);
            if waiting.is_empty() {
                continue;
            }
            let ready = waiting.iter().all(|edge| {
                [&edge.from, &edge.to]
                    .iter()
                    .all(|id| visible(&core, &authority, id).is_some())
            });
            if !ready || !submitter_may_link(state, verified, repo, &core, &waiter, &waiting).await
            {
                drained = false;
                continue;
            }
            let mut operations: Vec<Value> = waiting
                .iter()
                .map(|edge| edge_operation(edge, verified))
                .collect();
            operations.push(json!({
                "op": "remove_edge", "source": waiter, "target": bucket, "relationship": AWAITS,
            }));
            if let Err(refusal) = release(state, verified, req_id, repo, operations).await {
                tracing::warn!(
                    target: "medulla::lifecycle",
                    %refusal,
                    "a changeset keeps waiting for its record"
                );
                drained = false;
            }
        }
        if drained {
            let emptied = vec![json!({"op": "remove_node", "id": bucket})];
            release(state, verified, req_id, repo, emptied).await?;
        }
    }
    Ok(())
}

/// [`apply`] of one step of a resolution.
async fn release(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    req_id: u64,
    repo: &str,
    operations: Vec<Value>,
) -> Result<(), String> {
    use medulla_kernel::kernel::dispatch_support::{with_marked_row_work, MarkedRowWork};
    let step = apply(state, verified, req_id, repo, operations);
    with_marked_row_work(MarkedRowWork::ReleasedChangeset, step).await
}

/// The derived edges `waiter` keeps in `bucket` for the verified tenant.
fn waiting_edges(core: &GraphCore, tenant: &str, waiter: &str, bucket: &str) -> Vec<DerivedEdge> {
    core.get_edge_properties(waiter, bucket)
        .iter()
        .filter_map(|blob| medulla_types::msgpack::decode_property_value(blob).ok())
        .filter_map(|properties| {
            let get = |key: &str| {
                properties
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            };
            (get("relationship").as_deref() == Some(AWAITS)
                && get("tenant_id").as_deref() == Some(tenant))
            .then(|| UnresolvedReference::resolve(&get))
            .flatten()
        })
        .collect()
}

/// Whether the owner of the changeset `waiter` may still set `edges` itself: it writes to the
/// graph, changes the row each edge starts at and reads the row it ends at. Without `security`
/// everybody is the owner of the installation.
async fn submitter_may_link(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    repo: &str,
    core: &GraphCore,
    waiter: &str,
    edges: &[DerivedEdge],
) -> bool {
    let Some(row) = core.get_node_properties(waiter) else {
        return false;
    };
    let Some(owner) = medulla_graph_core::rls::row_visibility(&row).owner else {
        return true;
    };
    if owner == verified.agent_id() {
        return true;
    }
    let state = state.read().await;
    let Ok(Some(entry)) = state.registry.loaded(repo) else {
        return false;
    };
    let writes_the_graph = state.isolation.check_access(
        &owner,
        repo,
        entry.graph_type,
        entry.owner.as_deref(),
        medulla_isolation::isolation::AccessLevel::Write,
    );
    let stored = |id: &str| core.get_node_properties(id);
    writes_the_graph
        && edges.iter().all(|edge| {
            stored(&edge.from)
                .is_some_and(|row| state.isolation.changes_open_row(&owner, &edge.from, &row))
                && stored(&edge.to)
                    .is_some_and(|row| state.isolation.reads_open_row(&owner, &edge.to, &row))
        })
}

/// An accepted changeset with where it sits: carried at `seq` of its chain on `branch`.
pub struct AcceptedChangeset<'a> {
    pub changeset: &'a Changeset,
    pub branch: &'a str,
    pub seq: u64,
    pub chain: BranchChain,
}

/// Derive and write the lifecycle edges of the accepted `changeset`, carried at `seq` of its
/// chain on `branch`. `Ok(())` when there is no repository graph. A refusal
/// (`CHANGESET_NODE_CONFLICT`, `LIFECYCLE_ENDPOINT_UNKNOWN`) is returned as its coded text and
/// writes nothing; the write is idempotent, so a replay of the submission runs it again.
pub async fn accept_edges(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    req_id: u64,
    store: Arc<dyn ChunkStore>,
    owner: String,
    accepted: AcceptedChangeset<'_>,
) -> Result<(), String> {
    let AcceptedChangeset {
        changeset,
        branch,
        seq,
        chain,
    } = accepted;
    let repo = changeset.repo.clone();
    let _open = medulla_server_api::api::reentry::open_graphs(state, vec![repo.clone()]).await?;
    let resolved = {
        let current = state.read().await;
        authorized_graph_read(&current, &repo, verified, "GRAPH_NOT_FOUND")
    };
    let Ok((core, authority)) = resolved else {
        return Ok(());
    };
    let files = {
        let (changeset, owner) = (changeset.clone(), owner);
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            read_files(store.as_ref(), &owner, &changeset)
        })
        .await
        .map_err(|error| error.to_string())??
    };
    let node_id = commit_node_id(&changeset.id);
    let existing = visible(&core, &authority, &node_id);
    let stored = existing.as_ref().map(stored_node);
    let node =
        plan_changeset_node(changeset, seq, stored.as_ref(), true).map_err(|e| e.to_string())?;
    let mut view = code_graph_view(&core, &authority, changeset, branch, &files);
    // A release range is read from the whole chain, so it is walked only when the graph holds
    // a release.
    if !view.releases.is_empty() {
        view.chain =
            medulla_kernel::kernel::dispatch_support::spawn_blocking(move || chain.changeset_ids())
                .await
                .map_err(|error| error.to_string())??;
    }
    let known = |id: &str| visible(&core, &authority, id).as_ref().and_then(kind_of);
    let writes = accept_changeset_edges(
        &mut LifecycleStore::default(),
        changeset,
        &view,
        node,
        &known,
    )
    .map_err(|e| e.to_string())?;
    let waited_in = |bucket: &str| {
        let row = visible(&core, &authority, bucket);
        row.is_some_and(|row| {
            row.get("type").and_then(Value::as_str) == Some(UNRESOLVED_TYPE)
                && row.get("tenant_id").and_then(Value::as_str) == Some(verified.tenant())
        })
    };
    let operations = operations(&writes, verified, existing.is_some(), &waited_in);
    apply(state, verified, req_id, &repo, operations).await
}
