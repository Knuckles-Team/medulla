//! `Method::Stewardship`: the served stewardship store and change-request flow
//! (MEDULLA-TYPED-PACKS-R802.3).
//!
//! Assignments, change requests and certifications are graph nodes of the verified
//! tenant, written through the ordinary graph gateway (`dispatch_graph_op`), so each
//! write is ACL-checked, durable, audited and CDC-emitted. The rules are the pure
//! functions of `medulla_core::stewardship`; this module reads the stored
//! assignments, decides every refusal before the first write and commits.
//!
//! * `Assign` and `Revoke` upsert and remove one `StewardshipAssignment` node.
//! * `OpenChangeRequest` resolves the reviewers of the target from the stored
//!   assignments (`open_change_request`) and stores the request `open`.
//! * `Review` needs a resolved reviewer: it moves `open` to `approved`, or to
//!   `rejected` on a rejection, and records the verdict.
//! * `Apply` needs a resolved reviewer and an `approved` request: it moves it to
//!   `applied` and records the digests and the receipt id.
//! * `Certify` needs a steward or owner of the asset.
//!
//! Every answer carries the owners and stewards governing the target.

use std::sync::Arc;

use medulla_core::stewardship::{
    authorize_apply, authorize_review, certify, governing, open_change_request, reviewers,
    transition, ReviewRefusal, TargetScopes, CERTIFICATION_TTL_DAYS_DEFAULT,
};
use medulla_kernel::kernel::dispatch_support::{with_marked_row_work, MarkedRowWork};
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::result_contract::ingestion::{
    StewardshipApply, StewardshipAssign, StewardshipCertify, StewardshipMarkCritical,
    StewardshipOpenChangeRequest, StewardshipReview, StewardshipRevoke, StewardshipSetTrustFlag,
};
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_row_guards::authority_guard::is_data_asset;
use medulla_server_api::state::ServerState;
use medulla_types::change_request_machine::ChangeRequestState;
use medulla_types_contract::contract::ServerErrorCode;
use tokio::sync::RwLock;
use {
    medulla_catalog_source_types::glossary::CAT_GLOSSARY_TERM,
    medulla_catalog_source_types::stewardship::ChangeRequest,
    medulla_catalog_source_types::stewardship::StewardRole,
    medulla_catalog_source_types::stewardship::StewardshipAssignment,
    medulla_catalog_source_types::stewardship::StewardshipOp,
    medulla_catalog_source_types::stewardship::StewardshipReceipt,
    medulla_catalog_source_types::stewardship::StewardshipScope,
    medulla_catalog_source_types::stewardship::StewardshipTarget,
    medulla_catalog_source_types::stewardship::PACK_TARGET_PREFIX,
};

use medulla_server_graph::dispatch::graph_client::{
    encode, read_node, took_effect, write, write_batch, GraphTarget, Properties, TENANT_PROPERTY,
};
use medulla_server_graph_request_boundary::dispatch::shared::typed_response;

/// Node label of an assignment.
use medulla_catalog_source_types::stewardship::ASSIGNMENT_LABEL;
/// Node label of a change request.
pub const CHANGE_REQUEST_LABEL: &str = "cat:CatalogChangeRequest";
/// Node label of a certification.
pub const CERTIFICATION_LABEL: &str = "cat:Certification";
const PAGE: usize = 1000;

/// Serve one `Stewardship` op.
pub async fn dispatch_stewardship(
    state: &Arc<RwLock<ServerState>>,
    target: GraphTarget<'_>,
    op: StewardshipOp,
) -> Response {
    let req_id = target.req_id;
    let result = serve(state, &target, &op).await;
    match op {
        StewardshipOp::Assign { .. } => typed_response::<StewardshipAssign>(req_id, result),
        StewardshipOp::Revoke { .. } => typed_response::<StewardshipRevoke>(req_id, result),
        StewardshipOp::OpenChangeRequest { .. } => {
            typed_response::<StewardshipOpenChangeRequest>(req_id, result)
        }
        StewardshipOp::Review { .. } => typed_response::<StewardshipReview>(req_id, result),
        StewardshipOp::Apply { .. } => typed_response::<StewardshipApply>(req_id, result),
        StewardshipOp::Certify { .. } => typed_response::<StewardshipCertify>(req_id, result),
        StewardshipOp::MarkCritical { .. } => {
            typed_response::<StewardshipMarkCritical>(req_id, result)
        }
        StewardshipOp::SetTrustFlag { .. } => {
            typed_response::<StewardshipSetTrustFlag>(req_id, result)
        }
    }
}

fn invalid(detail: impl std::fmt::Display) -> String {
    format!("INVALID_ARGUMENT: {detail}")
}

fn role_missing(detail: &str) -> String {
    format!("{}: {detail}", ServerErrorCode::StewardRoleMissing.as_str())
}

fn scopes_of_assignment(assignment: &StewardshipAssignment) -> TargetScopes {
    let mut scopes = TargetScopes {
        asset: None,
        concept_scheme: None,
        domain: None,
    };
    match &assignment.scope {
        StewardshipScope::Asset(id) => scopes.asset = Some(id.clone()),
        StewardshipScope::ConceptScheme(id) => scopes.concept_scheme = Some(id.clone()),
        StewardshipScope::Domain(id) => scopes.domain = Some(id.clone()),
    }
    scopes
}

fn scope_key(scope: &StewardshipScope) -> String {
    match scope {
        StewardshipScope::Asset(id) => format!("asset:{id}"),
        StewardshipScope::ConceptScheme(id) => format!("concept_scheme:{id}"),
        StewardshipScope::Domain(id) => format!("domain:{id}"),
    }
}

fn scope_parts(scope: &StewardshipScope) -> (&'static str, &str) {
    match scope {
        StewardshipScope::Asset(id) => ("asset", id),
        StewardshipScope::ConceptScheme(id) => ("concept_scheme", id),
        StewardshipScope::Domain(id) => ("domain", id),
    }
}

fn role_key(role: StewardRole) -> &'static str {
    match role {
        StewardRole::Owner => "owner",
        StewardRole::Steward => "steward",
        StewardRole::Custodian => "custodian",
    }
}

fn assignment_id(tenant: &str, assignment: &StewardshipAssignment) -> String {
    format!(
        "stewardship:{tenant}:{}:{}:{}",
        scope_key(&assignment.scope),
        role_key(assignment.role),
        assignment.principal
    )
}

/// Every stewardship assignment of the verified tenant, read from the store.
pub async fn load_assignments(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
) -> Result<Vec<StewardshipAssignment>, String> {
    let tenant = target.verified.tenant();
    let mut found = Vec::new();
    let mut after: Option<String> = None;
    loop {
        let response = medulla_server_graph::dispatch::graph_pipeline::dispatch_graph_op(
            state,
            target.graph,
            target.req_id,
            target.caller,
            target.verified,
            Method::GetNodesByLabel {
                label: ASSIGNMENT_LABEL.to_string(),
                after: after.clone(),
                limit: PAGE,
            },
        )
        .await;
        if let Some(refusal) = response.refusal_text() {
            return Err(refusal);
        }
        let Some(ResultPayload::NodeList(nodes)) = response.result else {
            break;
        };
        let count = nodes.len();
        after = nodes.last().map(|(id, _)| id.clone());
        for (_, properties) in nodes {
            if properties
                .get(TENANT_PROPERTY)
                .and_then(serde_json::Value::as_str)
                != Some(tenant)
            {
                continue;
            }
            if let Some(assignment) = properties
                .as_object()
                .and_then(StewardshipAssignment::from_properties)
            {
                found.push(assignment);
            }
        }
        if count < PAGE {
            break;
        }
    }
    Ok(found)
}

/// Whether the verified principal is an owner or steward governing `scopes`, by the
/// stored assignments.
pub async fn holds_review_role(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    scopes: &TargetScopes,
) -> Result<bool, String> {
    let assignments = load_assignments(state, target).await?;
    let principal = target.verified.agent_id();
    Ok(reviewers(&assignments, scopes)
        .iter()
        .any(|reviewer| reviewer == principal))
}

async fn receipt(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    id: String,
    scopes: &TargetScopes,
    change_request: Option<ChangeRequest>,
    certification: Option<medulla_catalog_source_types::stewardship::Certification>,
) -> Result<StewardshipReceipt, String> {
    let assignments = load_assignments(state, target).await?;
    let (owners, stewards) = governing(&assignments, scopes);
    Ok(StewardshipReceipt {
        id,
        change_request,
        certification,
        owners,
        stewards,
    })
}

async fn serve(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    op: &StewardshipOp,
) -> Result<StewardshipReceipt, String> {
    if target.verified.tenant().trim().is_empty() {
        return Err(ServerErrorCode::TenantScopeRequired.as_str().to_string());
    }
    match op {
        StewardshipOp::Assign { assignment } => assign(state, target, assignment).await,
        StewardshipOp::Revoke { assignment } => revoke(state, target, assignment).await,
        StewardshipOp::OpenChangeRequest {
            target: asset,
            proposed_digest,
            scopes,
        } => open(state, target, asset, proposed_digest, scopes).await,
        StewardshipOp::Review {
            request_id,
            approve,
            reason,
        } => review(state, target, request_id, *approve, reason.as_deref()).await,
        StewardshipOp::Apply { request_id } => apply(state, target, request_id).await,
        StewardshipOp::Certify { asset, level } => certify_asset(state, target, asset, level).await,
        StewardshipOp::MarkCritical { element } => mark_critical(state, target, element).await,
        StewardshipOp::SetTrustFlag {
            asset,
            flag,
            reason,
        } => set_trust_flag(state, target, asset, flag, reason).await,
    }
}

async fn assign(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    assignment: &StewardshipAssignment,
) -> Result<StewardshipReceipt, String> {
    assignment.validate().map_err(invalid)?;
    let tenant = target.verified.tenant();
    let id = assignment_id(tenant, assignment);
    if assignment.role == StewardRole::Owner {
        if let StewardshipScope::Asset(asset) = &assignment.scope {
            refuse_owner_of_other_rows(state, target, asset).await?;
        }
    }
    let (scope_kind, scope_id) = scope_parts(&assignment.scope);
    let mut properties = Properties::new();
    properties.insert("type".into(), ASSIGNMENT_LABEL.into());
    properties.insert("scope_kind".into(), scope_kind.into());
    properties.insert("scope_id".into(), scope_id.into());
    properties.insert("role".into(), role_key(assignment.role).into());
    properties.insert("principal".into(), assignment.principal.clone().into());
    properties.insert(TENANT_PROPERTY.into(), tenant.into());
    write(
        state,
        target,
        Method::AddNode {
            node_id: id.clone(),
            properties_msgpack: encode(&properties)?,
        },
    )
    .await?;
    // An Owner-role assignment confers asset-owner rights (MEDULLA-IDENTITY-R760.4 owner
    // ruling): the assignment stamps the named asset's stored `_owner_id` with the assignee.
    // The assignment write above is already guarded to the asset's owner or a `kg:admin`
    // principal at the write chokepoint, and the stamp changes `_owner_id` alone under that
    // same guard.
    if assignment.role == StewardRole::Owner {
        if let StewardshipScope::Asset(asset) = &assignment.scope {
            stamp_asset_owner(state, target, asset, &assignment.principal).await?;
        }
    }
    receipt(
        state,
        target,
        id,
        &scopes_of_assignment(assignment),
        None,
        None,
    )
    .await
}

/// Refuse to name another owner on a row that is no data asset (MEDULLA-IDENTITY-R760.4), before
/// anything of the assignment is stored. The system acts from a run, a schedule, a grant or a
/// message in the name of its owner. An administrator names an owner on any row; the write
/// chokepoint judges the stamp by the same rule.
async fn refuse_owner_of_other_rows(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
) -> Result<(), String> {
    let administers = {
        let state = state.read().await;
        let agent = target.verified.agent_id();
        state.isolation.is_system(agent) || state.isolation.has_admin_capability(agent)
    };
    if administers {
        return Ok(());
    }
    for key in [asset.to_string(), format!("<{asset}>")] {
        if let Some(row) = read_node(state, target, &key).await? {
            if is_data_asset(&row) {
                return Ok(());
            }
            return Err(format!(
                "ACCESS_DENIED: node '{asset}' is no data asset: only an administrator changes its owner"
            ));
        }
    }
    Ok(())
}

/// Stamp the stored `_owner_id` of the asset an Owner-role assignment names with the
/// assignee (MEDULLA-IDENTITY-R760.4 owner ruling: an Owner assignment confers
/// asset-owner rights). The stamp is a merge-only CAS that changes `_owner_id` alone, so
/// the write chokepoint's authority guard judges it as a change of an access key by the
/// asset's owner. An asset loaded from RDF may be keyed by its bracketed IRI; the stamp
/// lands on the node that exists, and an asset with no node of its own is left alone —
/// there is no stored row to update, as the trust-flag plan leaves an asset-less flag.
async fn stamp_asset_owner(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
    principal: &str,
) -> Result<(), String> {
    for key in [asset.to_string(), format!("<{asset}>")] {
        if read_node(state, target, &key).await?.is_none() {
            continue;
        }
        let mut updates = Properties::new();
        updates.insert("_owner_id".into(), principal.into());
        let stamp = Method::CompareAndSetNodeFields {
            node_id: key,
            conditions_msgpack: encode(&Properties::new())?,
            updates_msgpack: encode(&updates)?,
        };
        // The one way in which the owner of a data asset names another one. The commit takes this
        // scope along to the task that judges the write.
        let committed =
            with_marked_row_work(MarkedRowWork::OwnerAssignment, write(state, target, stamp))
                .await?;
        if !took_effect(&committed) {
            return Err(invalid(format!(
                "asset '{asset}' changed since it was read"
            )));
        }
        return Ok(());
    }
    Ok(())
}

async fn revoke(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    assignment: &StewardshipAssignment,
) -> Result<StewardshipReceipt, String> {
    assignment.validate().map_err(invalid)?;
    let id = assignment_id(target.verified.tenant(), assignment);
    if read_node(state, target, &id).await?.is_none() {
        return Err(invalid(format!("assignment '{id}' does not exist")));
    }
    write(
        state,
        target,
        Method::RemoveNode {
            node_id: id.clone(),
        },
    )
    .await?;
    receipt(
        state,
        target,
        id,
        &scopes_of_assignment(assignment),
        None,
        None,
    )
    .await
}

pub(super) fn request_id(tenant: &str, asset: &str, digest: &str) -> String {
    format!("change_request:{tenant}:{asset}:{digest}")
}

/// The scopes `asset` belongs to by what the graph stores, for a request that names `named`
/// (MEDULLA-TYPED-PACKS-R802.9). The asset scope is the target itself and the concept scheme is
/// that of the stored term, named or not, so a more specific assignment always decides. A scope
/// that does not hold the target is refused: whoever governs it does not govern the target. A
/// pack has the asset scope alone, because only an administrator names its stewards.
async fn scopes_holding(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
    named: &StewardshipTarget,
) -> Result<TargetScopes, String> {
    let foreign = |kind: &str, id: &str| {
        Err(invalid(format!(
            "the {kind} scope '{id}' does not hold the target '{asset}'"
        )))
    };
    if let Some(other) = named.asset.as_deref().filter(|id| *id != asset) {
        return foreign("asset", other);
    }
    let scopes = scopes_now(state, target, asset, named.domain.as_deref()).await?;
    match (&named.concept_scheme, &named.domain) {
        (Some(id), _) if scopes.concept_scheme.as_ref() != Some(id) => {
            foreign("concept_scheme", id)
        }
        (_, Some(id)) if scopes.domain.is_none() => foreign("domain", id),
        _ => Ok(scopes),
    }
}

/// The scopes that hold `asset` as the graph is now; `domain` only while the asset is in it.
async fn scopes_now(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
    domain: Option<&str>,
) -> Result<TargetScopes, String> {
    let mut scopes = asset_scope(asset);
    if asset.starts_with(PACK_TARGET_PREFIX) {
        return Ok(scopes);
    }
    scopes.concept_scheme = scheme_of(state, target, asset).await?;
    if let Some(domain) = domain {
        if domain == asset || in_domain(state, target, asset, domain).await? {
            scopes.domain = Some(domain.to_string());
        }
    }
    Ok(scopes)
}

/// The scope of `asset` alone.
fn asset_scope(asset: &str) -> TargetScopes {
    TargetScopes {
        asset: Some(asset.to_string()),
        concept_scheme: None,
        domain: None,
    }
}

/// The concept scheme of `asset`: that of a stored glossary term, or the scheme itself.
async fn scheme_of(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
) -> Result<Option<String>, String> {
    let Some(row) = read_node(state, target, asset).await? else {
        return Ok(None);
    };
    let text = |key: &str| row.get(key).and_then(serde_json::Value::as_str);
    if text(TENANT_PROPERTY) != Some(target.verified.tenant()) {
        return Ok(None);
    }
    Ok(match text("type") {
        Some(CAT_GLOSSARY_TERM) => text("scheme").map(str::to_string),
        Some(super::glossary::SCHEME_CLASS) => Some(asset.to_string()),
        _ => None,
    })
}

/// Whether the graph stores that `asset` belongs to the business domain `domain`.
async fn in_domain(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
    domain: &str,
) -> Result<bool, String> {
    let response = medulla_server_graph::dispatch::graph_pipeline::dispatch_graph_op(
        state,
        target.graph,
        target.req_id,
        target.caller,
        target.verified,
        Method::GetEdgeProperties {
            source_id: asset.to_string(),
            target_id: domain.to_string(),
        },
    )
    .await;
    if let Some(refusal) = response.refusal_text() {
        return Err(refusal);
    }
    let Some(ResultPayload::Json(edges)) = response.result else {
        return Ok(false);
    };
    Ok(edges.as_array().into_iter().flatten().any(|edge| {
        edge.get("relationship")
            .and_then(serde_json::Value::as_str)
            .is_some_and(medulla_row_guards::domain_guard::is_domain_relation)
    }))
}

async fn open(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
    proposed_digest: &str,
    scopes: &StewardshipTarget,
) -> Result<StewardshipReceipt, String> {
    let scopes = scopes_holding(state, target, asset, scopes).await?;
    let assignments = load_assignments(state, target).await?;
    let request = open_change_request(asset, proposed_digest, &assignments, &scopes)
        .map_err(|error| role_missing(&error.to_string()))?;
    let governed = std::slice::from_ref(&scopes);
    let (id, request) =
        persist_request(state, target, asset, proposed_digest, request, governed).await?;
    receipt(state, target, id, &scopes, Some(request), None).await
}

/// Store `request` open under its deterministic id, or return the one already stored there.
async fn persist_request(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
    proposed_digest: &str,
    request: ChangeRequest,
    scopes: &[TargetScopes],
) -> Result<(String, ChangeRequest), String> {
    let tenant = target.verified.tenant();
    let id = request_id(tenant, asset, proposed_digest);
    if read_node(state, target, &id).await?.is_some() {
        let stored = stored_request(state, target, &id).await?;
        return Ok((id, stored.request));
    }
    let mut properties = request_properties(tenant, &id, &request, target.verified.agent_id())?;
    properties.insert("verdicts".into(), serde_json::json!([]));
    properties.insert("scopes".into(), scopes.iter().map(scopes_value).collect());
    properties.insert(
        "digest_before".into(),
        target_digest(state, target, asset).await?.into(),
    );
    let create = Method::CreateNodeIfAbsent {
        node_id: id.clone(),
        properties_msgpack: encode(&properties)?,
    };
    with_marked_row_work(MarkedRowWork::ReviewRecord, write(state, target, create)).await?;
    Ok((id, request))
}

/// Open the change request a change of `product` (a data product or a described asset) raises
/// (MEDULLA-TYPED-PACKS-R805.3, R801.7). The reviewers are the owners and stewards governing any
/// of `datasets`. A subject none of whose assets is governed raises none: `Ok(None)`.
pub async fn open_governed_change(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    product: &str,
    proposed_digest: &str,
    datasets: &[String],
) -> Result<Option<String>, String> {
    let assignments = load_assignments(state, target).await?;
    let scopes: Vec<TargetScopes> = datasets.iter().map(|id| asset_scope(id)).collect();
    let reviewers_of_datasets = reviewers_of(&assignments, &scopes);
    if reviewers_of_datasets.is_empty() {
        return Ok(None);
    }
    let request = ChangeRequest {
        target: product.to_string(),
        proposed_digest: proposed_digest.to_string(),
        state: ChangeRequestState::Open,
        reviewers: reviewers_of_datasets,
    };
    request.validate().map_err(invalid)?;
    let (id, _) =
        persist_request(state, target, product, proposed_digest, request, &scopes).await?;
    Ok(Some(id))
}

/// Everybody who governs one of `scopes`, each once.
fn reviewers_of(assignments: &[StewardshipAssignment], scopes: &[TargetScopes]) -> Vec<String> {
    let mut found: Vec<String> = scopes
        .iter()
        .flat_map(|scopes| reviewers(assignments, scopes))
        .collect();
    found.sort();
    found.dedup();
    found
}

/// The one answer to who still governs what a request was opened for (MEDULLA-TYPED-PACKS-R802.10):
/// the owners and stewards by the assignments and the memberships the graph holds now. `opened_for`
/// are the scopes the request was opened with; a request that names none is judged by its target.
async fn governing_now(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    subject: &str,
    opened_for: &[TargetScopes],
) -> Result<Vec<String>, String> {
    let assignments = load_assignments(state, target).await?;
    let mut scopes = Vec::with_capacity(opened_for.len().max(1));
    for opened in opened_for {
        scopes.push(match opened.asset.as_deref() {
            Some(asset) if asset != subject => asset_scope(asset),
            _ => scopes_now(state, target, subject, opened.domain.as_deref()).await?,
        });
    }
    if scopes.is_empty() {
        scopes.push(asset_scope(subject));
    }
    Ok(reviewers_of(&assignments, &scopes))
}

/// Refuse a caller who no longer governs what `stored` was opened for: whoever lost the role
/// decides nothing, whatever the request says of its reviewers.
pub(super) async fn require_governing(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    stored: &StoredRequest,
) -> Result<(), String> {
    let governing = governing_now(state, target, &stored.request.target, &stored.scopes).await?;
    let caller = target.verified.agent_id();
    if governing.iter().any(|reviewer| reviewer == caller) {
        return Ok(());
    }
    Err(role_missing(&ReviewRefusal::RoleMissing.to_string()))
}

/// The stored form of the scopes a request was opened for.
fn scopes_value(scopes: &TargetScopes) -> serde_json::Value {
    let mut value = Properties::new();
    let named = [
        ("asset", &scopes.asset),
        ("concept_scheme", &scopes.concept_scheme),
        ("domain", &scopes.domain),
    ];
    for (key, id) in named {
        if let Some(id) = id {
            value.insert(key.into(), id.clone().into());
        }
    }
    serde_json::Value::Object(value)
}

fn scopes_from(value: &serde_json::Value) -> TargetScopes {
    let id = |key: &str| {
        let id = value.get(key).and_then(serde_json::Value::as_str);
        id.map(str::to_string)
    };
    TargetScopes {
        asset: id("asset"),
        concept_scheme: id("concept_scheme"),
        domain: id("domain"),
    }
}

fn request_properties(
    tenant: &str,
    id: &str,
    request: &ChangeRequest,
    opened_by: &str,
) -> Result<Properties, String> {
    let mut properties = Properties::new();
    properties.insert("type".into(), CHANGE_REQUEST_LABEL.into());
    properties.insert("request_id".into(), id.into());
    properties.insert("target".into(), request.target.clone().into());
    properties.insert("state".into(), state_name(request.state).into());
    properties.insert(
        "proposed_digest".into(),
        request.proposed_digest.clone().into(),
    );
    properties.insert("opened_by".into(), opened_by.into());
    properties.insert("reviewers".into(), serde_json::json!(request.reviewers));
    properties.insert(TENANT_PROPERTY.into(), tenant.into());
    Ok(properties)
}

fn state_name(state: ChangeRequestState) -> &'static str {
    match state {
        ChangeRequestState::Open => "open",
        ChangeRequestState::Approved => "approved",
        ChangeRequestState::Rejected => "rejected",
        ChangeRequestState::Applied => "applied",
    }
}

fn state_from(name: &str) -> Option<ChangeRequestState> {
    match name {
        "open" => Some(ChangeRequestState::Open),
        "approved" => Some(ChangeRequestState::Approved),
        "rejected" => Some(ChangeRequestState::Rejected),
        "applied" => Some(ChangeRequestState::Applied),
        _ => None,
    }
}

/// A change request as stored, with the facts its review checks.
pub(super) struct StoredRequest {
    pub(super) request: ChangeRequest,
    verdicts: Vec<serde_json::Value>,
    /// The scopes the request was opened for.
    scopes: Vec<TargetScopes>,
    opened_by: String,
    /// The target's content digest when the request was opened; empty when it had none.
    pub(super) digest_before: String,
}

impl StoredRequest {
    /// Who gave the last verdict, when it approved (or did not) as `approved` says.
    fn last_verdict(&self, approved: bool) -> Option<String> {
        let last = self.verdicts.last()?;
        let agrees = last.get("approve").and_then(serde_json::Value::as_bool) == Some(approved);
        let principal = last.get("principal").and_then(serde_json::Value::as_str);
        principal.filter(|_| agrees).map(str::to_string)
    }
}

/// The content digest of `asset` now; empty when the asset has none. A pack has none: a row of
/// its name is anybody's, and the held release binds the digest (MEDULLA-TYPED-PACKS-R107.7).
async fn target_digest(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
) -> Result<String, String> {
    if asset.starts_with(PACK_TARGET_PREFIX) {
        return Ok(String::new());
    }
    Ok(read_node(state, target, asset)
        .await?
        .and_then(|properties| {
            properties
                .get("content_digest")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default())
}

pub(super) async fn stored_request(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    id: &str,
) -> Result<StoredRequest, String> {
    let properties = read_node(state, target, id)
        .await?
        .ok_or_else(|| invalid(format!("change request '{id}' does not exist")))?;
    if properties
        .get(TENANT_PROPERTY)
        .and_then(serde_json::Value::as_str)
        != Some(target.verified.tenant())
    {
        return Err(invalid(format!(
            "change request '{id}' belongs to another tenant"
        )));
    }
    let text = |key: &str| properties.get(key).and_then(serde_json::Value::as_str);
    let not_a_request = || invalid(format!("node '{id}' is not a change request"));
    if text("type") != Some(CHANGE_REQUEST_LABEL) || text("request_id") != Some(id) {
        return Err(not_a_request());
    }
    let reviewers = properties
        .get("reviewers")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(not_a_request)?
        .iter()
        .filter_map(|reviewer| reviewer.as_str().map(str::to_string))
        .collect();
    let request = ChangeRequest {
        target: text("target").ok_or_else(not_a_request)?.to_string(),
        proposed_digest: text("proposed_digest")
            .ok_or_else(not_a_request)?
            .to_string(),
        state: state_from(text("state").ok_or_else(not_a_request)?).ok_or_else(not_a_request)?,
        reviewers,
    };
    let verdicts = properties
        .get("verdicts")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let scopes = properties
        .get("scopes")
        .and_then(serde_json::Value::as_array)
        .map(|scopes| scopes.iter().map(scopes_from).collect())
        .unwrap_or_default();
    Ok(StoredRequest {
        request,
        verdicts,
        scopes,
        opened_by: text("opened_by").unwrap_or_default().to_string(),
        digest_before: text("digest_before").unwrap_or_default().to_string(),
    })
}

/// Move a stored request to `to`, recording `extra` fields, as a compare-and-set on
/// its current state.
async fn move_request(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    id: &str,
    stored: &StoredRequest,
    to: ChangeRequestState,
    extra: Properties,
) -> Result<ChangeRequest, String> {
    let next = transition(stored.request.state, to).map_err(invalid)?;
    let mut request: ChangeRequest = stored.request.clone();
    request.state = next;
    let mut conditions = Properties::new();
    conditions.insert("state".into(), state_name(stored.request.state).into());
    conditions.insert(TENANT_PROPERTY.into(), target.verified.tenant().into());
    let mut updates = extra;
    updates.insert("state".into(), state_name(next).into());
    let update = Method::CompareAndSetNodeFields {
        node_id: id.to_string(),
        conditions_msgpack: encode(&conditions)?,
        updates_msgpack: encode(&updates)?,
    };
    let committed =
        with_marked_row_work(MarkedRowWork::ReviewRecord, write(state, target, update)).await?;
    if !took_effect(&committed) {
        return Err(invalid(format!(
            "change request '{id}' changed since it was read"
        )));
    }
    Ok(request)
}

/// What the caller asks of a stored request.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Approve,
    Reject,
    Apply,
}

/// Check the verified principal against a stored request: the role, self-approval and a target
/// that moved since the request was opened (MEDULLA-TYPED-PACKS-R802.4). Applying judges the
/// approval once more.
async fn authorize(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    stored: &StoredRequest,
    step: Step,
) -> Result<(), String> {
    let (request, opened_by) = (&stored.request, stored.opened_by.as_str());
    let (principal, mut opened_at) = (target.verified.agent_id(), stored.digest_before.as_str());
    let current = target_digest(state, target, &request.target).await?;
    if request.target.starts_with(PACK_TARGET_PREFIX) {
        opened_at = "";
    }
    require_governing(state, target, stored).await?;
    let judged = if step == Step::Apply {
        let approved_by = stored.last_verdict(true);
        authorize_apply(
            request,
            opened_by,
            approved_by.as_deref(),
            principal,
            opened_at,
            &current,
        )
    } else {
        let approving = step == Step::Approve;
        authorize_review(
            request, opened_by, principal, approving, opened_at, &current,
        )
    };
    judged.map_err(|refusal| match refusal {
        ReviewRefusal::RoleMissing => role_missing(&refusal.to_string()),
        ReviewRefusal::SelfApproval => format!(
            "{}: {refusal}",
            ServerErrorCode::SelfApprovalDenied.as_str()
        ),
        ReviewRefusal::Stale { .. } => format!(
            "{}: {refusal}",
            ServerErrorCode::ChangeRequestStale.as_str()
        ),
    })
}

async fn review(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    id: &str,
    approve: bool,
    reason: Option<&str>,
) -> Result<StewardshipReceipt, String> {
    let stored = stored_request(state, target, id).await?;
    let principal = target.verified.agent_id();
    let step = if approve { Step::Approve } else { Step::Reject };
    authorize(state, target, &stored, step).await?;
    let mut verdicts = stored.verdicts.clone();
    let mut verdict = serde_json::json!({"principal": principal, "approve": approve});
    if let Some(reason) = reason {
        verdict["reason"] = reason.into();
    }
    verdicts.push(verdict);
    let mut extra = Properties::new();
    extra.insert("verdicts".into(), serde_json::Value::Array(verdicts));
    let to = if approve {
        ChangeRequestState::Approved
    } else {
        ChangeRequestState::Rejected
    };
    let request = move_request(state, target, id, &stored, to, extra).await?;
    let scopes = asset_scope(&request.target);
    receipt(state, target, id.to_string(), &scopes, Some(request), None).await
}

async fn apply(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    id: &str,
) -> Result<StewardshipReceipt, String> {
    let stored = stored_request(state, target, id).await?;
    authorize(state, target, &stored, Step::Apply).await?;
    let mut extra = Properties::new();
    extra.insert("digest_before".into(), stored.digest_before.clone().into());
    extra.insert(
        "digest_after".into(),
        stored.request.proposed_digest.clone().into(),
    );
    extra.insert("receipt_id".into(), format!("receipt:{id}").into());
    extra.insert("applied_by".into(), target.verified.agent_id().into());
    let request = move_request(
        state,
        target,
        id,
        &stored,
        ChangeRequestState::Applied,
        extra,
    )
    .await?;
    let scopes = asset_scope(&request.target);
    receipt(state, target, id.to_string(), &scopes, Some(request), None).await
}

/// A stored change request and its last verdict.
pub struct JudgedRequest {
    /// The request as it is stored.
    pub request: ChangeRequest,
    /// Who opened it.
    pub opened_by: String,
    /// Who gave the last verdict, when it led to the state the request is in.
    pub decided_by: Option<String>,
    /// The reason of the last verdict.
    pub reason: Option<String>,
}

/// Change request `id` of the verified tenant as it is stored.
pub async fn change_request(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    id: &str,
) -> Result<JudgedRequest, String> {
    let stored = stored_request(state, target, id).await?;
    let reason = stored.verdicts.last().and_then(|verdict| {
        let reason = verdict.get("reason").and_then(|reason| reason.as_str());
        reason.map(str::to_string)
    });
    let approved = stored.request.state != ChangeRequestState::Rejected;
    Ok(JudgedRequest {
        decided_by: stored.last_verdict(approved),
        opened_by: stored.opened_by,
        request: stored.request,
        reason,
    })
}

/// Whether change request `id` is no longer stored in the graph of `target`, or that graph is
/// gone. A request the caller may not read, and a graph that can not be read now, are not gone.
pub async fn request_is_gone(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    id: &str,
) -> bool {
    // The read loads the graph first when it is not in memory.
    if matches!(read_node(state, target, id).await, Ok(Some(_))) {
        return false;
    }
    let registry = &state.read().await.registry;
    match registry.loaded(target.graph) {
        Ok(Some(entry)) => matches!(entry.core.get_node_properties_checked(id), Ok(None)),
        Ok(None) => true,
        Err(_) => false,
    }
}

/// The reviewers the stored assignments name for the pack asset `pack` now.
pub async fn reviewers_of_pack(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    pack: &str,
) -> Result<Vec<String>, String> {
    governing_now(state, target, pack, &[]).await
}

/// The id under which a change request of `tenant` for `asset` and `digest` is stored.
pub fn change_request_id(tenant: &str, asset: &str, digest: &str) -> String {
    request_id(tenant, asset, digest)
}

async fn certify_asset(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
    level: &str,
) -> Result<StewardshipReceipt, String> {
    let scopes = asset_scope(asset);
    if !holds_review_role(state, target, &scopes).await? {
        return Err(role_missing(
            "certifying needs the steward or owner role of the asset",
        ));
    }
    let now_secs = medulla_kernel::kernel::dispatch_support::authoritative_now_ms() / 1000;
    let certification = certify(
        asset,
        level,
        target.verified.agent_id(),
        now_secs,
        CERTIFICATION_TTL_DAYS_DEFAULT,
    )
    .map_err(invalid)?;
    let tenant = target.verified.tenant();
    let id = format!("certification:{tenant}:{asset}");
    let mut properties = Properties::new();
    properties.insert("type".into(), CERTIFICATION_LABEL.into());
    properties.insert("asset".into(), asset.into());
    properties.insert("level".into(), level.into());
    properties.insert("by".into(), certification.by.clone().into());
    properties.insert("expires_at".into(), certification.expires_at.into());
    properties.insert(TENANT_PROPERTY.into(), tenant.into());
    let record = Method::AddNode {
            node_id: id.clone(),
            properties_msgpack: encode(&properties)?,
        };
    with_marked_row_work(MarkedRowWork::ReviewRecord, write(state, target, record)).await?;
    receipt(state, target, id, &scopes, None, Some(certification)).await
}

/// Whether the tenant holds an approved quality rule declared on `element`.
async fn has_active_quality_rule(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    element: &str,
) -> Result<bool, String> {
    use medulla_h_jobs_executor_quality::quality_rule::{
        QUALITY_RULE_LABEL, RULE_BODY_PROPERTY, RULE_STATE_PROPERTY,
    };
    let tenant = target.verified.tenant();
    let mut after: Option<String> = None;
    loop {
        let response = medulla_server_graph::dispatch::graph_pipeline::dispatch_graph_op(
            state,
            target.graph,
            target.req_id,
            target.caller,
            target.verified,
            Method::GetNodesByLabel {
                label: QUALITY_RULE_LABEL.to_string(),
                after: after.clone(),
                limit: PAGE,
            },
        )
        .await;
        if let Some(refusal) = response.refusal_text() {
            return Err(refusal);
        }
        let Some(ResultPayload::NodeList(nodes)) = response.result else {
            return Ok(false);
        };
        let count = nodes.len();
        after = nodes.last().map(|(id, _)| id.clone());
        for (_, properties) in nodes {
            let text = |key: &str| properties.get(key).and_then(serde_json::Value::as_str);
            let declared_on = text(RULE_BODY_PROPERTY)
                .and_then(|body| serde_json::from_str::<serde_json::Value>(body).ok())
                .and_then(|rule| {
                    rule.get("target")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_string)
                });
            let approved = properties
                .get(RULE_STATE_PROPERTY)
                .and_then(|state| state.get("state").and_then(serde_json::Value::as_str))
                .or_else(|| text(RULE_STATE_PROPERTY))
                == Some("approved");
            if text(TENANT_PROPERTY) == Some(tenant)
                && approved
                && declared_on.as_deref() == Some(element)
            {
                return Ok(true);
            }
        }
        if count < PAGE {
            return Ok(false);
        }
    }
}

/// Mark `element` critical and record what it misses (MEDULLA-TYPED-PACKS-R802.8). The marker
/// must be an owner or steward of the element; the stored query `catalog.critical_gaps` lists
/// every element whose `gaps` is not empty.
async fn mark_critical(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    element: &str,
) -> Result<StewardshipReceipt, String> {
    use medulla_source_types::catalog_queries::CRITICAL_ELEMENT_LABEL;
    if element.trim().is_empty() {
        return Err(invalid("a critical element names its term or column"));
    }
    let scopes = asset_scope(element);
    let assignments = load_assignments(state, target).await?;
    let principal = target.verified.agent_id();
    if !reviewers(&assignments, &scopes)
        .iter()
        .any(|r| r == principal)
    {
        return Err(role_missing(
            "marking critical needs the steward or owner role of the element",
        ));
    }
    let (owners, stewards) = governing(&assignments, &scopes);
    let mut gaps = Vec::new();
    if owners.is_empty() {
        gaps.push("owner");
    }
    if stewards.is_empty() {
        gaps.push("steward");
    }
    if !has_active_quality_rule(state, target, element).await? {
        gaps.push("quality_rule");
    }
    let tenant = target.verified.tenant();
    let id = format!("critical_element:{tenant}:{element}");
    let mut properties = Properties::new();
    properties.insert("type".into(), CRITICAL_ELEMENT_LABEL.into());
    properties.insert("element".into(), element.into());
    properties.insert("marked_by".into(), principal.into());
    properties.insert("gaps".into(), gaps.join(",").into());
    properties.insert(TENANT_PROPERTY.into(), tenant.into());
    let record = Method::AddNode {
            node_id: id.clone(),
            properties_msgpack: encode(&properties)?,
        };
    with_marked_row_work(MarkedRowWork::ReviewRecord, write(state, target, record)).await?;
    receipt(state, target, id, &scopes, None, None).await
}

/// The trust-flag node of `principal` on `asset`: one per pair, so a new flag replaces the old.
fn trust_flag_id(tenant: &str, asset: &str, principal: &str) -> String {
    format!("trust_flag:{tenant}:{asset}:{principal}")
}

/// The batch a trust flag applies (MEDULLA-TYPED-PACKS-R802.7): the flag node upsert and the
/// asset node upsert whose `flag` is the union of every principal's current flag and the flags
/// the asset already carries that are not trust flags (such as `owner_missing`).
struct TrustFlagPlan {
    id: String,
    operations: Vec<serde_json::Value>,
}

/// Plan one trust flag. `others` are the flags other principals hold on the asset; `asset_node`
/// is the asset's stored properties, absent when the asset has no node of its own yet.
fn plan_trust_flag(
    tenant: &str,
    principal: &str,
    asset: &str,
    flag: &str,
    reason: &str,
    others: &[String],
    asset_node: Option<(String, Properties)>,
) -> Result<TrustFlagPlan, String> {
    use {
        medulla_catalog_source_types::stewardship::TRUST_FLAGS,
        medulla_catalog_source_types::stewardship::TRUST_FLAG_LABEL,
    };
    if asset.trim().is_empty() {
        return Err(invalid("a trust flag names its asset"));
    }
    if !TRUST_FLAGS.contains(&flag) {
        return Err(invalid(format!(
            "trust flag '{flag}' is not one of endorsement, warning, deprecation"
        )));
    }
    if reason.trim().is_empty() {
        return Err(invalid("a trust flag carries a reason"));
    }
    let id = trust_flag_id(tenant, asset, principal);
    let mut node = Properties::new();
    node.insert("type".into(), TRUST_FLAG_LABEL.into());
    node.insert("asset".into(), asset.into());
    node.insert("principal".into(), principal.into());
    node.insert("flag".into(), flag.into());
    node.insert("reason".into(), reason.into());
    node.insert(TENANT_PROPERTY.into(), tenant.into());
    let mut operations =
        vec![serde_json::json!({"op": "upsert_node", "id": id, "properties": node})];
    if let Some((asset_key, mut properties)) = asset_node {
        let cat_flag = format!(
            "{}flag",
            medulla_catalog_source_types::catalog_relevance::CAT_NS
        );
        let mut flags: Vec<String> = Vec::new();
        for key in [cat_flag.as_str(), "flag"] {
            match properties.remove(key) {
                Some(serde_json::Value::String(one)) => flags.push(one),
                Some(serde_json::Value::Array(many)) => {
                    flags.extend(many.iter().filter_map(|v| v.as_str().map(str::to_string)))
                }
                _ => {}
            }
        }
        flags.retain(|held| !TRUST_FLAGS.contains(&held.as_str()));
        flags.extend(others.iter().cloned());
        flags.push(flag.to_string());
        flags.sort();
        flags.dedup();
        properties.insert("flag".into(), flags.into());
        operations.push(
            serde_json::json!({"op": "upsert_node", "id": asset_key, "properties": properties}),
        );
    }
    Ok(TrustFlagPlan { id, operations })
}

/// The flags every other principal of the tenant holds on `asset`.
async fn other_trust_flags(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
    principal: &str,
) -> Result<Vec<String>, String> {
    use medulla_catalog_source_types::stewardship::TRUST_FLAG_LABEL;
    let tenant = target.verified.tenant();
    let mut found = Vec::new();
    let mut after: Option<String> = None;
    loop {
        let response = medulla_server_graph::dispatch::graph_pipeline::dispatch_graph_op(
            state,
            target.graph,
            target.req_id,
            target.caller,
            target.verified,
            Method::GetNodesByLabel {
                label: TRUST_FLAG_LABEL.to_string(),
                after: after.clone(),
                limit: PAGE,
            },
        )
        .await;
        if let Some(refusal) = response.refusal_text() {
            return Err(refusal);
        }
        let Some(ResultPayload::NodeList(nodes)) = response.result else {
            break;
        };
        let count = nodes.len();
        after = nodes.last().map(|(id, _)| id.clone());
        for (_, properties) in nodes {
            let text = |key: &str| properties.get(key).and_then(serde_json::Value::as_str);
            if text(TENANT_PROPERTY) == Some(tenant)
                && text("asset") == Some(asset)
                && text("principal") != Some(principal)
            {
                found.extend(text("flag").map(str::to_string));
            }
        }
        if count < PAGE {
            break;
        }
    }
    Ok(found)
}

/// `SetTrustFlag`, plan then apply: the plan is decided from the stored state before any write,
/// and applied as one `BatchUpdate` whose compile derives the `catalog.trust_flag` outbox intent
/// of a warning or deprecation (`trust_flag_intents`), so the flag and its event commit together.
async fn set_trust_flag(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
    flag: &str,
    reason: &str,
) -> Result<StewardshipReceipt, String> {
    static FLAGS: std::sync::OnceLock<Vec<Arc<tokio::sync::Mutex<()>>>> =
        std::sync::OnceLock::new();
    use medulla_server_mutation::mutation::planned_on::{PLAN_ROUNDS, ROWS_CHANGED};
    let tenant = target.verified.tenant();
    // Two flags of one asset are planned one after the other, each on what the other stored.
    let _flags = medulla_server_api_knob_config::routed_write_coalescer::striped_lock(
        &FLAGS,
        &format!("{tenant}\u{1f}{asset}"),
    )
    .await;
    let mut stored = None;
    for _ in 0..PLAN_ROUNDS {
        stored = write_trust_flag(state, target, asset, flag, reason).await?;
        if stored.is_some() {
            break;
        }
    }
    let id = stored.ok_or_else(|| ROWS_CHANGED.to_string())?;
    let scopes = asset_scope(asset);
    receipt(state, target, id, &scopes, None, None).await
}

/// Plan one trust flag on the stored rows and write it: the id of the flag, or `None` when the
/// asset changed while the write waited.
async fn write_trust_flag(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    asset: &str,
    flag: &str,
    reason: &str,
) -> Result<Option<String>, String> {
    use medulla_server_mutation::mutation::planned_on::planned_on;
    let tenant = target.verified.tenant();
    let principal = target.verified.agent_id();
    let version = {
        let state = state.read().await;
        let entry = state.registry.get(target.graph);
        entry.map_or(0, |entry| entry.core.version())
    };
    let others = other_trust_flags(state, target, asset, principal).await?;
    // An asset loaded from RDF may be keyed by its bracketed IRI; the flag lands on the node
    // that exists.
    let mut asset_node = None;
    for key in [asset.to_string(), format!("<{asset}>")] {
        if let Some(properties) = read_node(state, target, &key).await? {
            asset_node = Some((key, properties));
            break;
        }
    }
    let plan = plan_trust_flag(tenant, principal, asset, flag, reason, &others, asset_node)?;
    // The asset is written back whole, so its owner, its sharing and every other field must
    // still be the ones that were read.
    let rows = vec![asset.to_string(), format!("<{asset}>")];
    let write = with_marked_row_work(
        MarkedRowWork::ReviewRecord,
        write_batch(state, target, &plan.operations),
    );
    match planned_on(target.graph, version, rows, write).await {
        Some(written) => written.map(|_| Some(plan.id)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod trust_flag_tests {
    use super::*;

    // spec: MEDULLA-TYPED-PACKS-R802.7
    #[test]
    fn a_flag_replaces_the_callers_and_keeps_other_flags() {
        let mut asset = Properties::new();
        asset.insert("flag".into(), vec!["owner_missing", "endorsement"].into());
        let plan = plan_trust_flag(
            "t",
            "agent-a",
            "urn:asset:1",
            "deprecation",
            "replaced by v2",
            &["warning".to_string()],
            Some(("urn:asset:1".to_string(), asset)),
        )
        .unwrap();
        assert_eq!(plan.id, "trust_flag:t:urn:asset:1:agent-a");
        assert_eq!(plan.operations.len(), 2);
        assert_eq!(plan.operations[0]["properties"]["type"], "cat:TrustFlag");
        assert_eq!(
            plan.operations[1]["properties"]["flag"],
            serde_json::json!(["deprecation", "owner_missing", "warning"])
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R802.7
    #[test]
    fn an_unknown_flag_or_a_missing_reason_is_refused() {
        let refused = |flag: &str, reason: &str| {
            plan_trust_flag("t", "a", "urn:asset:1", flag, reason, &[], None).is_err()
        };
        assert!(refused("praise", "because"));
        assert!(refused("warning", " "));
        assert!(!refused("warning", "stale"));
    }
}
