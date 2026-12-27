//! `Method::BranchMerge` (MEDULLA-BRANCH-MERGE-R003, R007): plan, then apply.
//!
//! `h-graph` plans the merge and never calls the router: `publish_merge`
//! answers a `MergeApplyPlan` (the target-graph mutation batch, the history
//! rows and the head move). This arm commits it with `MergeApplyPlan::commit`:
//! a stale target head is refused first, the batch goes through the one graph
//! mutation compile path as one `BatchUpdate` under the caller's verified
//! context, then the registry transaction writes the history rows, the commit
//! rows and the head move under the merge's replay key. A merge whose registry
//! write failed is retried by running it again. A merge into `main` writes the
//! base graph, and its registry half moves the changeset chain of `main` when the source carries
//! changesets `main` lacks.

use super::*;

/// The wire fields of `Method::BranchMerge`.
pub type BranchMergeFields = (
    String,
    String,
    String,
    String,
    Option<String>,
    Option<medulla_agent_types::agent_component::DecisionPolicyRef>,
);

/// The served response of a merge receipt, without the content of rows the request may not read
/// (MEDULLA-IDENTITY-R944).
#[cfg(feature = "redb")]
async fn readable_receipt(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    graphs: [&str; 2],
    mut receipt: medulla_mutation_types::branch::BranchMergeReceipt,
) -> Response {
    use medulla_h_graph::graph_ops::branch as ops;
    match ops::time_travel::withhold_conflicts(state, verified, graphs, &mut receipt).await {
        Ok(()) => ops::merge_receipt_response(req_id, receipt),
        Err(error) => Response::err(req_id, error),
    }
}

/// Serve `Method::BranchMerge`.
#[cfg(feature = "redb")]
pub async fn handle_branch_merge(
    state: &Arc<RwLock<ServerState>>,
    req: &DispatchHeader,
    verified: &VerifiedRequestContext,
    fields: BranchMergeFields,
) -> Response {
    use medulla_h_graph::graph_ops::branch as ops;
    use medulla_h_graph::graph_ops::branch::publish::MergeCommitError;
    use medulla_persistence_auxiliary_stores::branch_registry_store::HeadMoveError;
    let (tenant, graph, source, target, merge_base, policy) = fields;
    let request = ops::BranchMergeRequest {
        tenant,
        graph,
        source,
        target,
        merge_base,
        policy,
    };
    let target_graph = medulla_mutation_types::branch::branch_target_graph(
        &medulla_mutation_types::branch::BranchRef {
            tenant: request.tenant.clone(),
            graph: request.graph.clone(),
            name: request.target.clone(),
        },
    );
    let source_graph = medulla_mutation_types::branch::branch_target_graph(
        &medulla_mutation_types::branch::BranchRef {
            tenant: request.tenant.clone(),
            graph: request.graph.clone(),
            name: request.source.clone(),
        },
    );
    let graph = request.graph.clone();
    let answer = |receipt| {
        readable_receipt(
            state,
            req.id,
            verified,
            [target_graph.as_str(), graph.as_str()],
            receipt,
        )
    };
    let mut rounds = 0;
    let committed = loop {
        rounds += 1;
        // The rows of the target are replaced and removed whole, so the merge commits only on
        // the ones it was planned on, and is planned again when one of them changed.
        // The rows of `main` are the ones of the graph itself. A graph that is not there yet is
        // planned on as empty.
        let trunk = request.target == medulla_mutation_types::branch::RESERVED_BRANCH_NAME;
        let planned_at = {
            let state = state.read().await;
            let written = if trunk { &graph } else { &target_graph };
            let entry = state.registry.get(written);
            entry.map_or(0, |entry| entry.core.version())
        };
        let step = match ops::plan_branch_merge(state, req.id, verified, request.clone()).await {
            Ok(step) => step,
            Err(refusal) => return refusal,
        };
        let plan = match step {
            ops::publish::MergeStep::Done(receipt) => {
                return answer(*receipt).await;
            }
            ops::publish::MergeStep::Apply(plan) => *plan,
        };
        // MEDULLA-BRANCH-MERGE-R007: a merge into `main` that `main` also moved for joins the
        // two sides' changed files before anything commits; a row both edited refuses
        // `REQUIREMENT_EDIT_CONFLICT` (MEDULLA-SDLC-R012.6).
        let plan = match seal_trunk_merge(state, verified, plan).await {
            Ok(plan) => plan,
            Err(refusal) => return Response::err(req.id, refusal),
        };
        let effects = RouterMergeEffects {
            state,
            req,
            verified,
            source_graph: &source_graph,
            planned_at,
            rows_changed: std::sync::atomic::AtomicBool::new(false),
        };
        let committed = plan.commit(&effects).await;
        let changed = effects.rows_changed.into_inner();
        if !changed || rounds == medulla_server_mutation::mutation::planned_on::PLAN_ROUNDS {
            break committed;
        }
    };
    match committed {
        Ok(receipt) => answer(receipt).await,
        Err(MergeCommitError::Graph(refusal)) => Response::err(req.id, refusal),
        Err(MergeCommitError::Store(detail)) => Response::err(req.id, detail),
        Err(MergeCommitError::Head(HeadMoveError::Branch(refusal))) => Response::err(
            req.id,
            format!("{}: branch merge refused", refusal.code().as_str()),
        ),
        Err(MergeCommitError::Head(HeadMoveError::Stale)) => Response::err(
            req.id,
            format!(
                "{}: branch merge refused",
                medulla_types_contract::contract::ServerErrorCode::MergeTargetStale.as_str()
            ),
        ),
        Err(MergeCommitError::Head(HeadMoveError::Store(detail))) => Response::err(req.id, detail),
        Err(MergeCommitError::Finish(error)) => ops::publish_failure_response(req.id, error),
    }
}

/// Check the row edits of a merge into `main` that `main` moved for, and give its two-parent
/// commit the changeset that joins the sides: the source's net paths with every path `main` also
/// changed merged, over `main`'s first parent, so a tree read walks through it.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn seal_trunk_merge(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    plan: medulla_h_graph::graph_ops::branch::publish::MergeApplyPlan,
) -> Result<medulla_h_graph::graph_ops::branch::publish::MergeApplyPlan, String> {
    use medulla_h_ingest_served::source_changeset::{
        merge_into_trunk, AcceptContext, AcceptError, ChunkStoreBlobs,
    };
    use medulla_server_blob::blob::store::ChunkStore;
    use medulla_server_blob::blob::BlobStateExt;
    use medulla_source_types::source_changeset::{decode_changeset, ChangedPath, Changeset};
    let Some(divergence) = plan.trunk_divergence().cloned() else {
        return Ok(plan);
    };
    let changesets = |payloads: &[Vec<u8>]| -> Vec<(String, Changeset)> {
        payloads
            .iter()
            .filter_map(|bytes| decode_changeset(bytes).ok())
            .map(|changeset| (changeset.id.clone(), changeset))
            .collect()
    };
    let (source_only, main_only, common) = (
        changesets(&divergence.source_only),
        changesets(&divergence.main_only),
        changesets(&divergence.common),
    );
    // The source's net paths: the newest entry of each path.
    let mut net: Vec<ChangedPath> = Vec::new();
    for (_, changeset) in &source_only {
        for path in &changeset.changed_paths {
            if !net.iter().any(|held| held.path == path.path) {
                net.push(path.clone());
            }
        }
    }
    let store: Arc<dyn ChunkStore> = {
        let s = state.read().await;
        match s.blob_cursors() {
            Some(cursors) => Arc::clone(&cursors.store),
            None => return Err("Blob substrate disabled (no persist dir configured)".to_string()),
        }
    };
    let owner = medulla_server_api_knob_config::carrier::CarrierAuthority::from_verified(verified)
        .map(|authority| authority.owner_scope().to_string())?;
    let (main_head, source_head) = plan.merge_parents();
    let author = verified.principal().to_string();
    let created_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0);
    let repo = plan.repo().to_string();
    let sealed = medulla_kernel::kernel::dispatch_support::spawn_blocking(
        move || -> Result<Vec<u8>, String> {
            let blobs = ChunkStoreBlobs(store.as_ref(), &owner);
            let ctx = AcceptContext {
                author_principal: &author,
                created_at_ms,
                blobs: &blobs,
                merge: medulla_h_graph::graph_ops::branch::line_merge::FILE_MERGER,
                agent_identity: None,
                git_origin: None,
                symbol_edit: None,
            };
            let changed_paths = match merge_into_trunk(&net, &main_only, &common, &ctx) {
                Ok(paths) => paths,
                Err(AcceptError::Refused(refusal)) => return Err(refusal.message()),
                Err(AcceptError::Store(error)) => return Err(error),
            };
            let changeset = Changeset {
                id: String::new(),
                repo,
                parents: vec![main_head, source_head.clone()],
                author_principal: author.clone(),
                message: format!("merge {source_head} into main"),
                changed_paths,
                created_at: created_at_ms,
                trailers: Default::default(),
                agent_identity: None,
                run_trace_id: None,
                git: None,
                symbol_edit: None,
            }
            .sealed();
            rmp_serde::to_vec_named(&changeset).map_err(|error| error.to_string())
        },
    )
    .await
    .map_err(|error| error.to_string())??;
    Ok(plan.with_merge_payload(sealed))
}

/// Without the blob substrate there are no changesets to join.
#[cfg(all(feature = "redb", not(feature = "blob")))]
async fn seal_trunk_merge(
    _state: &Arc<RwLock<ServerState>>,
    _verified: &VerifiedRequestContext,
    plan: medulla_h_graph::graph_ops::branch::publish::MergeApplyPlan,
) -> Result<medulla_h_graph::graph_ops::branch::publish::MergeApplyPlan, String> {
    Ok(plan)
}

/// The graph half of a merge: one `BatchUpdate` under the caller's verified context through the
/// one graph mutation compile path. The registry half is the trait's default transaction.
#[cfg(feature = "redb")]
struct RouterMergeEffects<'a> {
    state: &'a Arc<RwLock<ServerState>>,
    req: &'a DispatchHeader,
    verified: &'a VerifiedRequestContext,
    /// The graph of the branch that is merged.
    source_graph: &'a str,
    /// The version of the target graph the merge was planned on; 0 for a new graph.
    planned_at: u64,
    /// A row of the target changed since, so the merge stored nothing.
    rows_changed: std::sync::atomic::AtomicBool,
}

#[cfg(feature = "redb")]
impl medulla_h_graph::graph_ops::branch::publish::MergeEffects for RouterMergeEffects<'_> {
    async fn apply_graph(
        &self,
        graph: &str,
        operations: &[serde_json::Value],
        edges: &std::collections::BTreeMap<
            medulla_h_graph::graph_ops::branch::basis::Place,
            String,
        >,
        create_graph: bool,
    ) -> Result<(), String> {
        if create_graph {
            super::branch_write::ensure_target_graph(self.state, self.req, self.verified, graph)
                .await
                .map_err(|refused| {
                    refused.refusal_text().unwrap_or_else(|| {
                        "branch merge target graph could not be created".to_string()
                    })
                })?;
        }
        let operations_msgpack = rmp_serde::to_vec_named(operations)
            .map_err(|_| "merge batch encoding failed".to_string())?;
        let write = medulla_protocol_types::mutation_batch::planned_from_stored_rows(
            Method::BatchUpdate { operations_msgpack },
        )?;
        // Who wrote a memory of the source graph was judged when it was written there.
        use medulla_kernel::kernel::dispatch_support::{record_writes, with_record_writes};
        let records = record_writes().with_authors(true);
        let write = dispatch_boxed(dispatch_graph_op(
            self.state,
            graph,
            self.req.id,
            self.req.agent_id.as_deref(),
            self.verified,
            write,
        ));
        let write = with_record_writes(records, write);
        use medulla_server_mutation::mutation::planned_on::{planned_on_all, ROWS_CHANGED};
        let rows = operations
            .iter()
            .filter(|operation| operation.get("source").is_none())
            .filter_map(|operation| operation.get("id")?.as_str().map(str::to_string))
            .collect();
        let edges = edges.clone();
        let edges_stand = move |core: &medulla_graph_core::graph::GraphCore| {
            let mut places = edges.iter();
            places.all(|(place, digest)| place.digest(core) == *digest)
        };
        let applied = planned_on_all(graph, self.planned_at, rows, edges_stand, write);
        let Some(applied) = applied.await else {
            self.rows_changed
                .store(true, std::sync::atomic::Ordering::Release);
            return Err(ROWS_CHANGED.to_string());
        };
        match applied.refusal_text() {
            Some(refusal) if refusal.starts_with("ACCESS_DENIED") => {
                Err(self.with_decisions(refusal, graph, operations).await)
            }
            Some(refusal) => Err(refusal),
            None => Ok(()),
        }
    }
}

/// How many records the refusal of a merge names.
#[cfg(feature = "redb")]
const NAMED_DECISIONS: usize = 20;

#[cfg(feature = "redb")]
impl RouterMergeEffects<'_> {
    /// `refusal` with the records of a decision that the merge would change, and who merges them
    /// (MEDULLA-IDENTITY-R760.32). It names only rows the caller reads.
    async fn with_decisions(
        &self,
        refusal: String,
        graph: &str,
        operations: &[serde_json::Value],
    ) -> String {
        let state = self.state.read().await;
        let core = |name: &str| {
            let entry = state.registry.get(name)?;
            Some(Arc::clone(&entry.core))
        };
        let (target, source) = (core(graph), core(self.source_graph));
        let Ok(authority) =
            medulla_server_api_knob_config::carrier::CarrierAuthority::from_verified(self.verified)
        else {
            return refusal;
        };
        let writer = medulla_server_api_knob_config::caller_rows::RowWriter {
            isolation: &state.isolation,
            agent: self.verified.agent_id(),
            principal: Some(authority.actor_scope()),
            tenant: authority.tenant_scope(),
            scopes: authority.scopes(),
            in_agent_run: authority.acting_run().is_some(),
            reader: authority.reader(),
        };
        let read = |id: &str| {
            let stored = [&target, &source].into_iter().flatten();
            let holds = stored.into_iter().find(|core| core.has_node(id));
            holds.is_some_and(|core| writer.may_be_told_of(core, id))
        };
        let mut named = medulla_row_guards::authority_guard::decisions_changed(operations, |id| {
            target.as_ref()?.get_node_properties(id)
        });
        named.retain(|id| read(id));
        if named.is_empty() {
            return refusal;
        }
        let more = if named.len() > NAMED_DECISIONS {
            ", ..."
        } else {
            ""
        };
        named.truncate(NAMED_DECISIONS);
        format!(
            "{refusal}. An administrator merges this branch, because it changes records of a \
             decision: {}{more}",
            named.join(", ")
        )
    }
}

/// `BranchMerge` needs the `redb` registry owner file.
#[cfg(not(feature = "redb"))]
pub async fn handle_branch_merge(
    _state: &Arc<RwLock<ServerState>>,
    req: &DispatchHeader,
    _verified: &VerifiedRequestContext,
    _fields: BranchMergeFields,
) -> Response {
    Response::err(req.id, "BranchMerge requires the `redb` feature")
}
