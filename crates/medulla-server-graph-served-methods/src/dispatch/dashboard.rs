//! `Method::DashboardAsset`: the served dashboard catalog asset (MEDULLA-TYPED-PACKS-R109.3).
//!
//! A dashboard is the node `dashboard:<id>` (label `DashboardAsset`) with one history node
//! `dashboard_revision:<id>:<n>` per save, written through the ordinary graph gateway
//! (`dispatch_graph_op`) so each write is ACL-checked, durable, audited and CDC-emitted. The rules
//! are the pure functions of `medulla_core_lifecycle::dashboard`; this module reads the stored asset, checks
//! the caller's grant, decides every refusal before the first write and commits one batch.
//!
//! * `Save` stores the body as the next revision, writes the history node and rebuilds the
//!   lineage links (`cat:lineageTo` from each panel's data source, with its `cat:LineageEdge`
//!   node) and the term links (`definesAsset`) in the same batch. A source or term with no node
//!   in the graph gets no link.
//! * `Grant` and `Revoke` change one grantee's grant and leave the others as stored. They commit
//!   as a compare-and-set on the stored grants and re-decide on a lost race, so two callers
//!   changing different grantees both land and no caller has to read-modify-write the list.
//! * The dashboard, its revisions and its lineage nodes are private rows of its owner that name the
//!   granted persons (MEDULLA-IDENTITY-R963); each change of the grants changes all of them in its
//!   own commit. A grant to a group counts here only: this module reads and writes the rows for the
//!   member after the check of the grant.
//! * `Share` replaces the grants, `Delete` soft-deletes, `Restore` brings a deleted dashboard back
//!   inside its retention; each needs the owner.
//! * `Get` checks the grant, counts the view and answers the body.
//!
//! The asset leaves search on delete (its ranking text is emptied) and re-enters on save and
//! restore. Reads of many dashboards are UQL over the asset nodes. The purge of a body after its
//! retention runs from the executor's schedule tick, not from here.

use std::sync::Arc;

use medulla_core_lifecycle::dashboard::{
    access_of, delete, grant, named_readers, node_properties, restore, retention_ends_ms, revoke,
    save, share, state_from_properties, view, Caller, DashboardRefusal, DashboardState,
};
use medulla_kernel::kernel::dispatch_support::{
    with_judged_dashboard, with_marked_row_work, JudgedDashboard, MarkedRowWork,
    JUDGED_RECORD_CHANGED,
};
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::result_contract::ingestion::{
    DashboardAssetDelete, DashboardAssetGet, DashboardAssetGrant, DashboardAssetRestore,
    DashboardAssetRevoke, DashboardAssetSave, DashboardAssetShare,
};
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_query_types::wire::BatchOperation;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_api_knob_config::row_sight::RowSight;
use medulla_types::tenant_identity::{tenant_scope_of, NODE_TENANT_PROPERTY};
use medulla_types_contract::contract::ServerErrorCode;
use medulla_types_contract::dashboard::{
    dashboard_node_id, dashboard_retention_days, dashboard_revision_node_id, DashboardAssetOp,
    DashboardGrant, DashboardReceipt, DASHBOARD_REVISION_LABEL,
};
use serde_json::{json, Value};
use tokio::sync::RwLock;

use medulla_server_graph::dispatch::graph_client::{
    encode, read_node, write, write_batch, GraphTarget, Properties, TENANT_PROPERTY,
};
use medulla_server_graph_request_boundary::dispatch::shared::typed_response;

const CAT_LINEAGE_TO: &str = "https://knuckles-team.github.io/ontology/catalog#lineageTo";
const LINEAGE_EDGE_LABEL: &str = "cat:LineageEdge";
/// The hop type of a lineage edge from a panel's data source to the dashboard.
const HOP_RESOURCE: &str = "resource";
const LINK_SOURCES: &str = "link_sources";
const LINK_TERMS: &str = "link_terms";

/// Serve one `DashboardAsset` op.
pub async fn dispatch_dashboard(
    state: &Arc<RwLock<ServerState>>,
    target: GraphTarget<'_>,
    op: DashboardAssetOp,
) -> Response {
    let req_id = target.req_id;
    let result = serve(state, &target, &op).await;
    match op {
        DashboardAssetOp::Save { .. } => typed_response::<DashboardAssetSave>(req_id, result),
        DashboardAssetOp::Share { .. } => typed_response::<DashboardAssetShare>(req_id, result),
        DashboardAssetOp::Grant { .. } => typed_response::<DashboardAssetGrant>(req_id, result),
        DashboardAssetOp::Revoke { .. } => typed_response::<DashboardAssetRevoke>(req_id, result),
        DashboardAssetOp::Delete { .. } => typed_response::<DashboardAssetDelete>(req_id, result),
        DashboardAssetOp::Restore { .. } => typed_response::<DashboardAssetRestore>(req_id, result),
        DashboardAssetOp::Get { .. } => typed_response::<DashboardAssetGet>(req_id, result),
    }
}

fn invalid(detail: impl std::fmt::Display) -> String {
    format!("INVALID_ARGUMENT: {detail}")
}

fn refused(refusal: DashboardRefusal) -> String {
    refusal.to_string()
}

fn receipt(state: &DashboardState) -> DashboardReceipt {
    DashboardReceipt {
        id: state.asset.id.clone(),
        revision: state.asset.revision,
        owner: state.asset.owner.clone(),
        grants: state.asset.grants.clone(),
        body: (!state.purged).then(|| state.asset.body.clone()),
        removed_at_ms: state.removed_at_ms,
        usage_count: state.usage_count,
        last_viewed_ms: state.last_viewed_ms,
    }
}

fn body_text(state: &DashboardState) -> Result<String, String> {
    serde_json::to_string(&state.asset.body)
        .map_err(|error| invalid(format!("the stored body does not encode: {error}")))
}

fn text_list(properties: &Properties, key: &str) -> Vec<String> {
    properties
        .get(key)
        .and_then(Value::as_str)
        .and_then(|raw| serde_json::from_str::<Vec<String>>(raw).ok())
        .unwrap_or_default()
}

/// The keys that say whose a row is and who reads it.
const OWNER_KEY: &str = "_owner_id";
const SCOPE_KEY: &str = "_shared_scope";
const READERS_KEY: &str = "_grants";

/// The rows of one dashboard, for the writes made after its grants were checked.
fn rows_of(dashboard: &DashboardState) -> JudgedDashboard {
    let id = &dashboard.asset.id;
    JudgedDashboard {
        asset_node: dashboard_node_id(id),
        revision_prefix: format!("dashboard_revision:{id}:"),
        owner: dashboard.asset.owner.clone(),
    }
}

/// `properties` as a private row of the owner that names the readers of the dashboard.
fn private(mut properties: Properties, dashboard: &DashboardState) -> Properties {
    properties.insert(OWNER_KEY.into(), dashboard.asset.owner.clone().into());
    properties.insert(SCOPE_KEY.into(), "private".into());
    properties.insert(READERS_KEY.into(), named_readers(dashboard).into());
    properties
}

/// The ids of the revisions and of the lineage nodes of a stored dashboard.
fn dependent_rows(dashboard: &DashboardState, properties: &Properties) -> Vec<String> {
    let id = &dashboard.asset.id;
    let sources = text_list(properties, LINK_SOURCES);
    (1..=dashboard.asset.revision)
        .map(|revision| dashboard_revision_node_id(id, revision))
        .chain(
            sources
                .iter()
                .map(|source| lineage_edge_id(source, &dashboard_node_id(id))),
        )
        .collect()
}

/// The stored row of the dashboard node `id`, for the check of its grants, and whether the caller
/// reads it itself. The caller reads the
/// graph, but it need not read the row: a group it belongs to may be the one with the grant. What
/// is not decided by a share still counts, the markings of the row above all.
async fn stored_row(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    id: &str,
) -> Result<Option<(Properties, bool)>, String> {
    let node = dashboard_node_id(id);
    // The served read checks the access to the graph and loads it.
    let seen = read_node(state, target, &node).await?;
    let (core, isolation) = {
        let guard = state.read().await;
        let Some(entry) = guard.registry.get(target.graph) else {
            return Ok(None);
        };
        (Arc::clone(&entry.core), guard.isolation.clone())
    };
    let Some(stored) = core.get_node_properties(&node) else {
        return Ok(None);
    };
    let malformed = |_| "INVALID_ARGUMENT: the node properties are malformed".to_string();
    let properties = medulla_types::msgpack::decode_property_object(&stored).map_err(malformed)?;
    let mut open = properties.clone();
    open.remove(READERS_KEY);
    open.insert(SCOPE_KEY.into(), "org".into());
    let authority = GraphReadAuthority::from_verified(target.verified, &isolation)?;
    let sight = authority.row_sight(&core, &node, &encode(&open)?);
    // A row somebody wrote under this id without the operation is no dashboard of the owner it
    // names, so it is never written for that owner.
    let owner = properties.get("owner").and_then(Value::as_str);
    let own = cfg!(not(feature = "security"))
        || owner.is_some() && owner == properties.get(OWNER_KEY).and_then(Value::as_str);
    if sight == RowSight::Full && own {
        return Ok(Some((properties, seen.is_some())));
    }
    match seen {
        Some(_) => Err(invalid(format!("node '{node}' is not a dashboard asset"))),
        None => Err(refused(DashboardRefusal::NotGranted)),
    }
}

/// The stored dashboard and its raw properties; `None` when no such node exists. A node of
/// another tenant is refused as not granted, never answered. Every caller of this checks the grant
/// of the request before it answers or writes anything.
async fn load(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    id: &str,
) -> Result<Option<(DashboardState, Properties)>, String> {
    if id.trim().is_empty() || id.len() > 512 {
        return Err(invalid("a dashboard id is 1 to 512 bytes"));
    }
    let Some((properties, seen)) = stored_row(state, target, id).await? else {
        return Ok(None);
    };
    if properties.get(TENANT_PROPERTY).and_then(Value::as_str) != Some(target.verified.tenant()) {
        return Err(refused(DashboardRefusal::NotGranted));
    }
    let Some(stored) = state_from_properties(&properties) else {
        return Err(invalid(format!(
            "node '{}' is not a dashboard asset",
            dashboard_node_id(id)
        )));
    };
    if !seen {
        // The row names persons only. A group of the request may have the grant.
        let caller = Caller {
            principal: target.verified.agent_id(),
            groups: target.verified.roles(),
        };
        if access_of(&stored.asset, &caller).is_none() {
            return Err(refused(DashboardRefusal::NotGranted));
        }
        audit_group_read(state, target, id).await?;
    }
    Ok(Some((stored, properties)))
}

/// Record that the engine reads the dashboard `id` for the person of the request, whom only a
/// group admits. What cannot be recorded is not read.
#[cfg(all(feature = "redb", feature = "security"))]
async fn audit_group_read(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    id: &str,
) -> Result<(), String> {
    use medulla_store::redb_store::{audit_machine, read_audit_chain_scope, OperationAuditEvent};
    use sha2::{Digest, Sha256};
    let unavailable = || {
        let code = ServerErrorCode::AuditUnavailable.as_str();
        format!("{code}: the reading of the dashboard for a group cannot be audited")
    };
    // A deployment without durable persistence holds no audit chain, for any read.
    let Some(persistence) = state.read().await.persistence.clone() else {
        return Ok(());
    };
    if medulla_persistence::AsRedb::as_redb(&*persistence).is_none() {
        return Err(unavailable());
    }
    let digest = |text: &str| format!("{:x}", Sha256::digest(text.as_bytes()));
    let attempt = format!("{}\0{}", target.req_id, target.verified.idempotency_key());
    let event = OperationAuditEvent {
        tenant: target.verified.tenant().to_string(),
        principal: target.verified.principal_persistence_id(),
        op: "dashboard.read_for_group".to_string(),
        surface: "dispatch".to_string(),
        params_sha256: digest(&dashboard_node_id(id)),
        status: audit_machine::AUDIT_MACHINE.initial,
        request_id: format!("dashboard-{}", digest(&attempt)),
        audit_class: "event".to_string(),
        subject_iri: None,
        policy_iri: None,
        evidence: Default::default(),
    };
    event.named().validate().map_err(|_| unavailable())?;
    let chain = read_audit_chain_scope(
        &event.tenant,
        &medulla_kernel::persist::sanitize(target.graph),
    );
    let outcome = audit_machine::AuditEvent::Succeed;
    medulla_persistence::redb_backend::queue_audit(&persistence, chain, &event, outcome)
        .map_err(|_| unavailable())
}

/// A build without the store or the row rules hides no row from a group.
#[cfg(not(all(feature = "redb", feature = "security")))]
async fn audit_group_read(
    _state: &Arc<RwLock<ServerState>>,
    _target: &GraphTarget<'_>,
    _id: &str,
) -> Result<(), String> {
    Ok(())
}

fn operation(id: &str, properties: Properties) -> Value {
    json!({"op": "upsert_node", "id": id, "properties": properties})
}

async fn serve(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    op: &DashboardAssetOp,
) -> Result<DashboardReceipt, String> {
    let tenant = target.verified.tenant();
    if tenant.trim().is_empty() {
        return Err(ServerErrorCode::TenantScopeRequired.as_str().to_string());
    }
    let groups: Vec<String> = target.verified.roles().to_vec();
    let caller = Caller {
        principal: target.verified.agent_id(),
        groups: &groups,
    };
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let _turn = turn_of(target.graph, op).lock().await;
    match op {
        DashboardAssetOp::Save { id, body, revision } => {
            save_dashboard(state, target, &caller, id, body.clone(), *revision, now_ms).await
        }
        DashboardAssetOp::Share { id, grants } => {
            change_grants(state, target, &caller, id, now_ms, |stored| {
                share(stored, grants.clone(), &caller)
            })
            .await
        }
        DashboardAssetOp::Grant { id, grant: one } => {
            change_grants(state, target, &caller, id, now_ms, |stored| {
                grant(stored, one.clone(), &caller)
            })
            .await
        }
        DashboardAssetOp::Revoke {
            id,
            principal_or_group,
        } => {
            change_grants(state, target, &caller, id, now_ms, |stored| {
                revoke(stored, principal_or_group, &caller)
            })
            .await
        }
        DashboardAssetOp::Delete {
            id,
            expected_revision,
        } => {
            let (stored, held) = required(load(state, target, id).await?, id)?;
            let removed = delete(&stored, &caller, now_ms, *expected_revision).map_err(refused)?;
            let mut next = stored.clone();
            next.removed_at_ms = Some(removed);
            let mut properties = node_properties(&next, Some(&body_text(&next)?), tenant);
            properties.insert(
                "retention_ends_ms".into(),
                retention_ends_ms(removed, dashboard_retention_days()).into(),
            );
            properties.insert("removed_by".into(), caller.principal.into());
            let operations = with_dependents(&next, &held, properties);
            commit(state, target, &next, operations).await?;
            Ok(receipt(&next))
        }
        DashboardAssetOp::Restore { id } => {
            let (stored, held) = required(load(state, target, id).await?, id)?;
            restore(&stored, &caller, now_ms, dashboard_retention_days()).map_err(refused)?;
            let mut next = stored.clone();
            next.removed_at_ms = None;
            let mut properties = node_properties(&next, Some(&body_text(&next)?), tenant);
            properties.insert("retention_ends_ms".into(), Value::Null);
            properties.insert("removed_by".into(), Value::Null);
            let operations = with_dependents(&next, &held, properties);
            commit(state, target, &next, operations).await?;
            Ok(receipt(&next))
        }
        DashboardAssetOp::Get { id } => {
            let (stored, _) = required(load(state, target, id).await?, id)?;
            let (usage_count, viewed_ms) = view(&stored, &caller, now_ms).map_err(refused)?;
            let mut properties = Properties::new();
            // MEDULLA-IDENTITY-R760.4/R760.6: the Get upsert names the row's tenant in the
            // writer's canonical scope spelling, so the compile-time stamp treats the op as
            // tenant-named and injects no owner; the merge stays a no-op on the access keys.
            properties.insert(
                NODE_TENANT_PROPERTY.into(),
                Value::String(tenant_scope_of(tenant)),
            );
            properties.insert("usage_count".into(), usage_count.into());
            properties.insert("last_viewed_ms".into(), viewed_ms.into());
            let operations = vec![operation(&dashboard_node_id(id), properties)];
            commit(state, target, &stored, operations).await?;
            let mut next = stored;
            next.usage_count = usage_count;
            next.last_viewed_ms = Some(viewed_ms);
            Ok(receipt(&next))
        }
    }
}

/// The write of the dashboard node with `properties`, and of the readers on all its other rows.
fn with_dependents(
    dashboard: &DashboardState,
    held: &Properties,
    properties: Properties,
) -> Vec<Value> {
    let asset = operation(
        &dashboard_node_id(&dashboard.asset.id),
        private(properties, dashboard),
    );
    let others = dependent_rows(dashboard, held)
        .into_iter()
        .map(|row| operation(&row, private(Properties::new(), dashboard)));
    std::iter::once(asset).chain(others).collect()
}

/// One change of a dashboard at a time: a save writes the readers it read, so a grant taken back
/// meanwhile would come back with it.
fn turn_of(graph: &str, op: &DashboardAssetOp) -> &'static tokio::sync::Mutex<()> {
    use std::hash::{Hash, Hasher};
    static TURNS: std::sync::LazyLock<Vec<tokio::sync::Mutex<()>>> =
        std::sync::LazyLock::new(|| (0..64).map(|_| Default::default()).collect());
    let id = match op {
        DashboardAssetOp::Save { id, .. }
        | DashboardAssetOp::Share { id, .. }
        | DashboardAssetOp::Grant { id, .. }
        | DashboardAssetOp::Revoke { id, .. }
        | DashboardAssetOp::Delete { id, .. }
        | DashboardAssetOp::Restore { id }
        | DashboardAssetOp::Get { id } => id,
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (graph, id).hash(&mut hasher);
    &TURNS[hasher.finish() as usize % TURNS.len()]
}

/// How many times a `Grant` or `Revoke` re-reads and re-decides after losing the compare-and-set
/// to a concurrent change of the same dashboard's grants.
const MAX_GRANT_ATTEMPTS: usize = 8;

/// Change the grants of one dashboard by `decide`, a pure function of the stored state. The
/// write is a compare-and-set on the `grants` and `removed_at_ms` the decision was made from: a
/// concurrent change makes it lose, and the call reads again and decides again. A decision that
/// leaves the grants as stored writes nothing.
async fn change_grants(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    caller: &Caller<'_>,
    id: &str,
    now_ms: u64,
    decide: impl Fn(&DashboardState) -> Result<Vec<DashboardGrant>, DashboardRefusal>,
) -> Result<DashboardReceipt, String> {
    for _ in 0..MAX_GRANT_ATTEMPTS {
        let (stored, properties) = required(load(state, target, id).await?, id)?;
        let grants = decide(&stored).map_err(refused)?;
        if grants == stored.asset.grants {
            return Ok(receipt(&stored));
        }
        let mut conditions = Properties::new();
        conditions.insert(TENANT_PROPERTY.into(), target.verified.tenant().into());
        for key in ["grants", "removed_at_ms"] {
            conditions.insert(
                key.into(),
                properties.get(key).cloned().unwrap_or(Value::Null),
            );
        }
        let mut next = stored;
        next.asset.grants = grants;
        let mut updates = private(Properties::new(), &next);
        updates.insert(
            "grants".into(),
            serde_json::to_string(&next.asset.grants)
                .map_err(invalid)?
                .into(),
        );
        updates.insert("grants_by".into(), caller.principal.into());
        updates.insert("grants_at_ms".into(), now_ms.into());
        let mut operations = vec![BatchOperation::CompareAndSetNodeFields {
            node_id: dashboard_node_id(id),
            conditions_msgpack: encode(&conditions)?,
            updates_msgpack: encode(&updates)?,
        }];
        for node_id in dependent_rows(&next, &properties) {
            operations.push(BatchOperation::CompareAndSetNodeFields {
                node_id,
                conditions_msgpack: encode(&Properties::new())?,
                updates_msgpack: encode(&private(Properties::new(), &next))?,
            });
        }
        let change = write(state, target, Method::Batch { operations });
        match judged(&next, change).await {
            Ok(_) => return Ok(receipt(&next)),
            Err(refusal) if refusal.contains(JUDGED_RECORD_CHANGED) => {}
            Err(refusal) => return Err(refusal),
        }
    }
    Err(invalid(format!(
        "the grants of '{id}' kept changing; retry the call"
    )))
}

/// An unknown dashboard reads as no grant: the caller learns nothing about ids it cannot read.
fn required(
    found: Option<(DashboardState, Properties)>,
    _id: &str,
) -> Result<(DashboardState, Properties), String> {
    found.ok_or_else(|| refused(DashboardRefusal::NotGranted))
}

/// Run a write of rows of `dashboard` alone, whose grants admitted the caller.
async fn judged<F: std::future::Future>(dashboard: &DashboardState, write: F) -> F::Output {
    let write = with_marked_row_work(MarkedRowWork::JudgedRecord, write);
    with_judged_dashboard(rows_of(dashboard), write).await
}

async fn commit(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    dashboard: &DashboardState,
    operations: Vec<Value>,
) -> Result<(), String> {
    judged(dashboard, write_batch(state, target, &operations)).await
}

async fn save_dashboard(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    caller: &Caller<'_>,
    id: &str,
    body: medulla_types_contract::dashboard::DashboardBody,
    read_revision: u64,
    now_ms: u64,
) -> Result<DashboardReceipt, String> {
    use sha2::{Digest, Sha256};
    let tenant = target.verified.tenant();
    let current = load(state, target, id).await?;
    let plan = save(
        current.as_ref().map(|(stored, _)| stored),
        id,
        body,
        read_revision,
        caller,
        now_ms,
    )
    .map_err(refused)?;
    let asset_node = dashboard_node_id(id);
    let next = DashboardState {
        asset: plan.asset.clone(),
        removed_at_ms: None,
        usage_count: current.as_ref().map_or(0, |(stored, _)| stored.usage_count),
        last_viewed_ms: current
            .as_ref()
            .and_then(|(stored, _)| stored.last_viewed_ms),
        purged: false,
    };

    // The links this save rebuilds: only the sources and terms the graph holds as nodes.
    let (old_sources, old_terms) = current
        .as_ref()
        .map_or((Vec::new(), Vec::new()), |(_, props)| {
            (text_list(props, LINK_SOURCES), text_list(props, LINK_TERMS))
        });
    let mut linked_sources = Vec::new();
    for source in &plan.links.sources {
        if read_node(state, target, source).await?.is_some() {
            linked_sources.push(source.clone());
        }
    }
    let mut linked_terms = Vec::new();
    let mut term_edges = Vec::new();
    for term in &plan.links.terms {
        if let Ok(Some((stored_term, _))) = super::glossary::stored_term(state, target, term).await
        {
            if let Ok(link) =
                medulla_core_vocabulary::glossary::bind(term, &stored_term, &asset_node)
            {
                linked_terms.push(term.clone());
                term_edges.push((link.term, link.predicate));
            }
        }
    }

    let mut operations = Vec::new();
    for source in old_sources.iter().filter(|s| !linked_sources.contains(s)) {
        operations.push(json!({"op": "remove_edge", "source": source, "target": asset_node}));
        operations.push(json!({"op": "remove_node", "id": lineage_edge_id(source, &asset_node)}));
    }
    for term in old_terms.iter().filter(|t| !linked_terms.contains(t)) {
        operations.push(json!({"op": "remove_edge", "source": term, "target": asset_node}));
    }

    let mut asset = node_properties(&next, Some(&plan.body_json), tenant);
    asset.insert(
        LINK_SOURCES.into(),
        serde_json::to_string(&linked_sources)
            .map_err(invalid)?
            .into(),
    );
    asset.insert(
        LINK_TERMS.into(),
        serde_json::to_string(&linked_terms)
            .map_err(invalid)?
            .into(),
    );
    asset.insert("saved_by".into(), plan.saved_by.clone().into());
    asset.insert("saved_at_ms".into(), plan.saved_at_ms.into());
    operations.push(operation(&asset_node, private(asset, &next)));

    let mut revision = Properties::new();
    revision.insert("type".into(), DASHBOARD_REVISION_LABEL.into());
    revision.insert(TENANT_PROPERTY.into(), tenant.into());
    revision.insert("dashboard".into(), id.into());
    revision.insert("revision".into(), plan.asset.revision.into());
    revision.insert("prior_revision".into(), plan.prior_revision.into());
    revision.insert(
        "body_sha256".into(),
        format!("sha256:{:x}", Sha256::digest(plan.body_json.as_bytes())).into(),
    );
    revision.insert("saved_by".into(), plan.saved_by.clone().into());
    revision.insert("saved_at_ms".into(), plan.saved_at_ms.into());
    revision.insert("body".into(), plan.body_json.clone().into());
    operations.push(operation(
        &dashboard_revision_node_id(id, plan.asset.revision),
        private(revision, &next),
    ));

    for source in &linked_sources {
        let mut edge = Properties::new();
        edge.insert("relationship".into(), CAT_LINEAGE_TO.into());
        edge.insert(TENANT_PROPERTY.into(), tenant.into());
        operations.push(json!({
            "op": "upsert_edge", "source": source, "target": asset_node, "properties": edge,
        }));
        let mut hop = Properties::new();
        hop.insert("type".into(), LINEAGE_EDGE_LABEL.into());
        hop.insert(TENANT_PROPERTY.into(), tenant.into());
        hop.insert("from".into(), source.clone().into());
        hop.insert("to".into(), asset_node.clone().into());
        hop.insert("hop".into(), HOP_RESOURCE.into());
        operations.push(operation(
            &lineage_edge_id(source, &asset_node),
            private(hop, &next),
        ));
    }
    for (term, predicate) in &term_edges {
        let mut edge = Properties::new();
        edge.insert("relationship".into(), (*predicate).into());
        edge.insert("predicate".into(), (*predicate).into());
        edge.insert(TENANT_PROPERTY.into(), tenant.into());
        operations.push(json!({
            "op": "upsert_edge", "source": term, "target": asset_node, "properties": edge,
        }));
    }
    commit(state, target, &next, operations).await?;
    Ok(receipt(&next))
}

fn lineage_edge_id(source: &str, asset_node: &str) -> String {
    format!("lineage_edge:{source}>{asset_node}")
}
