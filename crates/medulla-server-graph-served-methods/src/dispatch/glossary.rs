//! `Method::Glossary`: the served business glossary (MEDULLA-TYPED-PACKS-R801.3).
//!
//! Terms are `cat:CatalogGlossaryTerm` graph nodes in SKOS concept schemes. The
//! handler reads the verified tenant and principal from the request carrier
//! (never from the body), decides every refusal before its first write, and
//! commits through the ordinary graph gateway (`dispatch_graph_op`). Six ops:
//!
//! * `PutScheme` validates the batch (`medulla_core_vocabulary::glossary::PutScheme`) and
//!   upserts the scheme node and every term node as one batch.
//! * `PutTerm` upserts one term. A new term starts in `draft` and a stored term keeps its stored
//!   status, except that an approved term whose content changes goes back to `in_review`
//!   (MEDULLA-TYPED-PACKS-R801.9).
//! * `Transition` applies one `GlossaryTermMachine` event to the stored term as a
//!   compare-and-set, recording the verified principal and the change request. An approval holds
//!   for the content the request was opened on.
//! * `Bind` links a term to an asset through `:definesAsset`
//!   (`medulla_core_vocabulary::glossary::bind`, which refuses a deprecated term).
//!
//! * `ProposeDescription` stores a `cat:DescriptionProposal` node (typed properties) and opens a
//!   change request for the target, reviewed by the stewards governing it.
//! * `ReviewDescription` moves a proposal to `approved` or `rejected`; approving needs the
//!   change request approved and writes the text as the target's `description`
//!   (MEDULLA-TYPED-PACKS-R801.7).
//!
//! Reads are UQL, SPARQL and search over the same nodes; no read op exists.

use std::sync::Arc;

use medulla_core_vocabulary::glossary::{
    bind, check_broader_acyclic_over, check_label_free, require_review, GlossaryError, PutScheme,
};
use medulla_kernel::kernel::dispatch_support::{with_marked_row_work, MarkedRowWork};
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::result_contract::ingestion::{
    GlossaryBind, GlossaryProposeDescription, GlossaryPutScheme, GlossaryPutTerm,
    GlossaryReviewDescription, GlossaryTransition,
};
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::state::ServerState;
use medulla_types::glossary_term_machine::GlossaryTermStatus;
use tokio::sync::RwLock;
use {
    medulla_catalog_source_types::glossary::DescriptionProposal,
    medulla_catalog_source_types::glossary::DescriptionState,
    medulla_catalog_source_types::glossary::GlossaryOp,
    medulla_catalog_source_types::glossary::GlossaryReceipt,
    medulla_catalog_source_types::glossary::GlossaryTerm,
    medulla_catalog_source_types::glossary::GlossaryTermEntry,
    medulla_catalog_source_types::glossary::CAT_GLOSSARY_TERM,
    medulla_catalog_source_types::glossary::SKOS_IN_SCHEME,
};

use super::stewardship::{require_governing, stored_request};
use medulla_server_graph::dispatch::graph_client::{
    encode, read_node, took_effect, write, write_batch, GraphTarget, Properties, TENANT_PROPERTY,
};
use medulla_server_graph_request_boundary::dispatch::shared::typed_response;
use medulla_server_mutation::mutation::planned_on::{planned_on, ROWS_CHANGED};

/// The class of a concept scheme node.
pub(super) const SCHEME_CLASS: &str = "http://www.w3.org/2004/02/skos/core#ConceptScheme";
/// The property holding the serialized term.
const RECORD_PROPERTY: &str = "record";
/// Node label of one status move of a term: the supersession chain a term's history reads from.
pub const STATUS_MOVE_LABEL: &str = "cat:GlossaryStatusMove";
const PAGE: usize = 1000;

/// Serve one `Glossary` op.
pub async fn dispatch_glossary(
    state: &Arc<RwLock<ServerState>>,
    target: GraphTarget<'_>,
    op: GlossaryOp,
) -> Response {
    let req_id = target.req_id;
    let result = serve(state, &target, &op).await;
    match op {
        GlossaryOp::PutScheme { .. } => typed_response::<GlossaryPutScheme>(req_id, result),
        GlossaryOp::PutTerm { .. } => typed_response::<GlossaryPutTerm>(req_id, result),
        GlossaryOp::Transition { .. } => typed_response::<GlossaryTransition>(req_id, result),
        GlossaryOp::Bind { .. } => typed_response::<GlossaryBind>(req_id, result),
        GlossaryOp::ProposeDescription { .. } => {
            typed_response::<GlossaryProposeDescription>(req_id, result)
        }
        GlossaryOp::ReviewDescription { .. } => {
            typed_response::<GlossaryReviewDescription>(req_id, result)
        }
    }
}

fn invalid(detail: impl std::fmt::Display) -> String {
    format!("INVALID_ARGUMENT: {detail}")
}

/// A rule's refusal under its registered code, or `INVALID_ARGUMENT` when it has none
/// (MEDULLA-TYPED-PACKS-R801.4).
fn glossary_refusal(error: GlossaryError) -> String {
    match error.code() {
        Some(code) => format!("{}: {error}", code.as_str()),
        None => invalid(error),
    }
}

async fn serve(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    op: &GlossaryOp,
) -> Result<GlossaryReceipt, String> {
    let tenant = target.verified.tenant();
    if tenant.trim().is_empty() {
        return Err(
            medulla_types_contract::contract::ServerErrorCode::TenantScopeRequired
                .as_str()
                .to_string(),
        );
    }
    match op {
        GlossaryOp::PutScheme { scheme, terms } => put_scheme(state, target, scheme, terms).await,
        GlossaryOp::PutTerm { iri, term } => put_term(state, target, iri, term).await,
        GlossaryOp::Transition {
            iri,
            event,
            change_request,
        } => transition(state, target, iri, *event, change_request.as_deref()).await,
        GlossaryOp::Bind { term, asset } => bind_term(state, target, term, asset).await,
        GlossaryOp::ProposeDescription { proposal } => {
            propose_description(state, target, proposal).await
        }
        GlossaryOp::ReviewDescription { proposal, approve } => {
            review_description(state, target, proposal, *approve).await
        }
    }
}

/// The stored term of `iri` in the caller's tenant, with its node properties.
pub(super) async fn stored_term(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    iri: &str,
) -> Result<Option<(GlossaryTerm, Properties)>, String> {
    let Some(properties) = read_node(state, target, iri).await? else {
        return Ok(None);
    };
    if properties
        .get(TENANT_PROPERTY)
        .and_then(serde_json::Value::as_str)
        != Some(target.verified.tenant())
    {
        return Err(invalid(format!("term '{iri}' belongs to another tenant")));
    }
    let Some(body) = properties
        .get(RECORD_PROPERTY)
        .and_then(serde_json::Value::as_str)
    else {
        return Err(invalid(format!("node '{iri}' is not a glossary term")));
    };
    let term: GlossaryTerm = serde_json::from_str(body)
        .map_err(|error| invalid(format!("the stored term '{iri}' is malformed: {error}")))?;
    Ok(Some((term, properties)))
}

/// Every stored term of `scheme` in the verified tenant, with its IRI.
async fn scheme_terms(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    scheme: &str,
) -> Result<Vec<(String, GlossaryTerm)>, String> {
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
                label: CAT_GLOSSARY_TERM.to_string(),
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
        for (id, properties) in nodes {
            let text = |key: &str| properties.get(key).and_then(serde_json::Value::as_str);
            if text(TENANT_PROPERTY) != Some(tenant) || text("scheme") != Some(scheme) {
                continue;
            }
            let Some(term) = text(RECORD_PROPERTY)
                .and_then(|body| serde_json::from_str::<GlossaryTerm>(body).ok())
            else {
                continue;
            };
            found.push((id, term));
        }
        if count < PAGE {
            break;
        }
    }
    Ok(found)
}

/// The review a subject needs before it is approved: an approved change request naming it
/// (MEDULLA-TYPED-PACKS-R801.4), opened on its content as it is now when that has a digest
/// (MEDULLA-TYPED-PACKS-R801.9).
async fn review_gate(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    iri: &str,
    content: Option<&str>,
    change_request: Option<&str>,
) -> Result<(), String> {
    let stored = match change_request {
        Some(id) => stored_request(state, target, id).await.ok(),
        None => None,
    };
    let reviewed = stored
        .filter(|stored| content.is_none_or(|digest| stored.digest_before == digest))
        .map(|stored| stored.request);
    require_review(iri, reviewed.as_ref()).map_err(glossary_refusal)
}

/// The review a term needs before it is approved, and a preferred label no other approved term
/// of the scheme carries (MEDULLA-TYPED-PACKS-R801.4).
async fn approval_gate(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    iri: &str,
    term: &GlossaryTerm,
    change_request: Option<&str>,
) -> Result<(), String> {
    let content = content_digest(term);
    review_gate(state, target, iri, Some(&content), change_request).await?;
    let stored = scheme_terms(state, target, &term.scheme).await?;
    check_label_free(&stored, iri, term).map_err(glossary_refusal)
}

/// What a status move addresses: a glossary term, or an article, which has no term record
/// (MEDULLA-TYPED-PACKS-R108.13).
enum Subject {
    Term(GlossaryTerm, Properties),
    Article {
        status: GlossaryTermStatus,
        status_key: String,
        properties: Properties,
    },
}

const ARTICLE_STATUS_LOCAL: &str = "articleStatus";

/// The text of a stored literal: a plain string, or the `value` of the typed cell an RDF
/// write stores.
fn literal_text(cell: &serde_json::Value) -> Option<&str> {
    cell.get("value").unwrap_or(cell).as_str()
}

/// Replace the text of a stored literal and keep the datatype it was written with.
fn set_literal_text(cell: &mut serde_json::Value, text: &str) {
    let slot = match cell.get("value") {
        Some(_) => &mut cell["value"],
        None => cell,
    };
    *slot = text.into();
}

/// The stored subject of `iri` in the caller's tenant.
async fn stored_subject(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    iri: &str,
) -> Result<Option<Subject>, String> {
    let Some(properties) = read_node(state, target, iri).await? else {
        return Ok(None);
    };
    let is_article = properties
        .get("type")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|label| label == "ArticleAsset" || label.ends_with("#ArticleAsset"));
    if !is_article {
        return Ok(stored_term(state, target, iri)
            .await
            .map_err(|refusal| {
                if refusal.contains("is not a glossary term") {
                    invalid(format!("node '{iri}' is not a glossary term or article"))
                } else {
                    refusal
                }
            })?
            .map(|(term, properties)| Subject::Term(term, properties)));
    }
    // An article written through `AddTriples` carries no tenant property of its own; one that
    // does carry it must name the caller's tenant.
    if properties
        .get(TENANT_PROPERTY)
        .and_then(serde_json::Value::as_str)
        .is_some_and(|tenant| tenant != target.verified.tenant())
    {
        return Err(invalid(format!(
            "article '{iri}' belongs to another tenant"
        )));
    }
    let status_key = properties
        .keys()
        .find(|key| *key == ARTICLE_STATUS_LOCAL || key.ends_with("#articleStatus"))
        .cloned()
        .ok_or_else(|| invalid(format!("article '{iri}' has no status")))?;
    let name = properties
        .get(&status_key)
        .and_then(literal_text)
        .unwrap_or_default();
    let status: GlossaryTermStatus =
        serde_json::from_value(serde_json::Value::String(name.to_string()))
            .map_err(|_| invalid(format!("article '{iri}' has the unknown status '{name}'")))?;
    Ok(Some(Subject::Article {
        status,
        status_key,
        properties,
    }))
}

/// The digest of what a review of `term` approves: its scheme, labels, definition and relations.
/// Neither the status nor the replacement is part of it.
fn content_digest(term: &GlossaryTerm) -> String {
    let content = serde_json::json!([
        term.scheme,
        term.pref_label,
        term.alt_labels,
        term.definition,
        term.broader,
        term.related,
    ]);
    proposal_digest(&content.to_string())
}

/// The row of `term` over `properties`, the row as it is stored: what is not of the term, such as
/// its description and its last move, stays.
fn term_properties(
    tenant: &str,
    iri: &str,
    term: &GlossaryTerm,
    mut properties: Properties,
) -> Result<Properties, String> {
    use serde_json::json;
    let record = serde_json::to_string(term)
        .map_err(|error| invalid(format!("term encoding failed: {error}")))?;
    properties.remove("replaced_by");
    properties.insert("content_digest".into(), content_digest(term).into());
    properties.insert("type".into(), CAT_GLOSSARY_TERM.into());
    properties.insert("iri".into(), iri.into());
    properties.insert(SKOS_IN_SCHEME.into(), term.scheme.clone().into());
    properties.insert("scheme".into(), term.scheme.clone().into());
    properties.insert("pref_label".into(), term.pref_label.clone().into());
    properties.insert("alt_labels".into(), json!(term.alt_labels));
    properties.insert("definition".into(), term.definition.clone().into());
    properties.insert("broader".into(), json!(term.broader));
    properties.insert("related".into(), json!(term.related));
    properties.insert("status".into(), status_name(term.status).into());
    if let Some(replacement) = &term.replaced_by {
        properties.insert("replaced_by".into(), replacement.clone().into());
    }
    properties.insert(RECORD_PROPERTY.into(), record.into());
    properties.insert(TENANT_PROPERTY.into(), tenant.into());
    Ok(properties)
}

fn status_name(status: GlossaryTermStatus) -> &'static str {
    use medulla_types_contract::transition_refused::MachineState;
    status.stored()
}

/// One term of a put, planned: its row, and the record of its move when the put sends an approved
/// term back to review.
struct PutPlan {
    status: GlossaryTermStatus,
    operations: Vec<serde_json::Value>,
}

/// Plan the put of `term`: a new one must start in `draft`, and a stored one keeps its status, so
/// a put never skips the review. An approved term whose content changes applies `Revise`
/// (MEDULLA-TYPED-PACKS-R801.9).
async fn plan_put(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    iri: &str,
    term: &GlossaryTerm,
) -> Result<PutPlan, String> {
    let tenant = target.verified.tenant();
    let mut term = term.clone();
    let Some((stored, properties)) = stored_term(state, target, iri).await? else {
        if term.status != GlossaryTermStatus::Draft {
            return Err(invalid(format!(
                "term '{iri}' must start in draft; only a transition moves its status"
            )));
        }
        let row = term_properties(tenant, iri, &term, Properties::new())?;
        return Ok(PutPlan {
            status: term.status,
            operations: vec![upsert(iri, row)],
        });
    };
    let revised = stored.status == GlossaryTermStatus::Approved
        && content_digest(&stored) != content_digest(&term);
    term.replaced_by = stored.replaced_by;
    term.status = if revised {
        let event = medulla_types::glossary_term_machine::GlossaryTermEvent::Revise;
        let next = stored.status.apply(event);
        next.map_err(|refused| invalid(format!("'{iri}': {refused:?}")))?
    } else {
        stored.status
    };
    let mut row = term_properties(tenant, iri, &term, properties)?;
    let mut operations = Vec::new();
    if revised {
        let revisions = revisions_of(&row) + 1;
        row.insert(REVISIONS_PROPERTY.into(), revisions.into());
        let step = (stored.status, term.status);
        operations.push(record_move(target, iri, "term", step, None, &mut row));
    }
    operations.insert(0, upsert(iri, row));
    Ok(PutPlan {
        status: term.status,
        operations,
    })
}

fn upsert(id: &str, properties: Properties) -> serde_json::Value {
    serde_json::json!({"op": "upsert_node", "id": id, "properties": properties})
}

/// Write what was planned on the rows `ids` as they were at `version`, as the glossary: nobody
/// else changes what a term says or its history (MEDULLA-TYPED-PACKS-R801.9). A row that changed
/// in between refuses the whole.
async fn write_planned(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    version: u64,
    ids: Vec<String>,
    operations: &[serde_json::Value],
) -> Result<(), String> {
    let write = with_marked_row_work(
        MarkedRowWork::ReviewRecord,
        write_batch(state, target, operations),
    );
    match planned_on(target.graph, version, ids, write).await {
        Some(written) => written.map(|_| ()),
        None => Err(ROWS_CHANGED.to_string()),
    }
}

/// The version of the graph a plan begins at.
async fn planning_version(state: &Arc<RwLock<ServerState>>, target: &GraphTarget<'_>) -> u64 {
    let state = state.read().await;
    let entry = state.registry.get(target.graph);
    entry.map_or(0, |entry| entry.core.version())
}

async fn put_scheme(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    scheme: &str,
    entries: &[GlossaryTermEntry],
) -> Result<GlossaryReceipt, String> {
    let batch = PutScheme {
        scheme: scheme.to_string(),
        terms: entries
            .iter()
            .map(|entry| (entry.iri.clone(), entry.term.clone()))
            .collect(),
    };
    batch.validate().map_err(glossary_refusal)?;
    let version = planning_version(state, target).await;
    let stored = scheme_terms(state, target, scheme).await?;
    check_broader_acyclic_over(stored, &batch.terms).map_err(glossary_refusal)?;
    let tenant = target.verified.tenant();
    let mut scheme_properties = Properties::new();
    scheme_properties.insert("type".into(), SCHEME_CLASS.into());
    scheme_properties.insert("iri".into(), scheme.into());
    scheme_properties.insert(TENANT_PROPERTY.into(), tenant.into());
    let mut operations = vec![upsert(scheme, scheme_properties)];
    for entry in entries {
        let plan = plan_put(state, target, &entry.iri, &entry.term).await?;
        operations.extend(plan.operations);
    }
    let written = operations.len() as u64;
    let ids = entries.iter().map(|entry| entry.iri.clone()).collect();
    write_planned(state, target, version, ids, &operations).await?;
    Ok(GlossaryReceipt {
        iri: scheme.to_string(),
        status: None,
        written,
    })
}

async fn put_term(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    iri: &str,
    term: &GlossaryTerm,
) -> Result<GlossaryReceipt, String> {
    let single = PutScheme {
        scheme: term.scheme.clone(),
        terms: vec![(iri.to_string(), term.clone())],
    };
    single.validate().map_err(glossary_refusal)?;
    let version = planning_version(state, target).await;
    let stored = scheme_terms(state, target, &term.scheme).await?;
    check_broader_acyclic_over(stored, &single.terms).map_err(glossary_refusal)?;
    let plan = plan_put(state, target, iri, term).await?;
    write_planned(
        state,
        target,
        version,
        vec![iri.to_string()],
        &plan.operations,
    )
    .await?;
    Ok(GlossaryReceipt {
        iri: iri.to_string(),
        status: Some(plan.status),
        written: plan.operations.len() as u64,
    })
}

async fn transition(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    iri: &str,
    event: medulla_catalog_source_types::glossary::GlossaryTransition,
    change_request: Option<&str>,
) -> Result<GlossaryReceipt, String> {
    let version = planning_version(state, target).await;
    let subject = stored_subject(state, target, iri)
        .await?
        .ok_or_else(|| invalid(format!("'{iri}' does not exist")))?;
    let from = match &subject {
        Subject::Term(term, _) => term.status,
        Subject::Article { status, .. } => *status,
    };
    let to = from
        .apply(event.event())
        .map_err(|refused| invalid(format!("'{iri}': {refused:?}")))?;
    if event == medulla_catalog_source_types::glossary::GlossaryTransition::Approve {
        match &subject {
            Subject::Term(term, _) => {
                approval_gate(state, target, iri, term, change_request).await?
            }
            Subject::Article { .. } => {
                review_gate(state, target, iri, None, change_request).await?
            }
        }
    }
    // The subject and its move record commit as one batch: the subject carries the latest actor
    // and request, and each move is one `cat:GlossaryStatusMove` node chained to the move into
    // the state it left through `supersedes`, so the history reads by UQL (R801.5). An article
    // node changes only its status, actor and request; every other stored property is kept.
    let (mut properties, kind) = match subject {
        Subject::Term(term, stored) => {
            let mut term: GlossaryTerm = term;
            term.status = to;
            let tenant = target.verified.tenant();
            (term_properties(tenant, iri, &term, stored)?, "term")
        }
        Subject::Article {
            status_key,
            mut properties,
            ..
        } => {
            set_literal_text(
                properties
                    .entry(status_key)
                    .or_insert(serde_json::Value::Null),
                status_name(to),
            );
            (properties, "article")
        }
    };
    let moved = record_move(
        target,
        iri,
        kind,
        (from, to),
        change_request,
        &mut properties,
    );
    let operations = [upsert(iri, properties), moved];
    write_planned(state, target, version, vec![iri.to_string()], &operations).await?;
    Ok(GlossaryReceipt {
        iri: iri.to_string(),
        status: Some(to),
        written: 2,
    })
}

/// How often the content of an approved term changed.
const REVISIONS_PROPERTY: &str = "revisions";
/// The record of the last move of a term.
const LAST_MOVE_PROPERTY: &str = "status_move";

fn revisions_of(row: &Properties) -> u64 {
    let count = row.get(REVISIONS_PROPERTY);
    count.and_then(serde_json::Value::as_u64).unwrap_or(0)
}

/// The record of the move `step` of `iri`, and what `row`, the row of the subject, says of it.
fn record_move(
    target: &GraphTarget<'_>,
    iri: &str,
    kind: &str,
    step: (GlossaryTermStatus, GlossaryTermStatus),
    change_request: Option<&str>,
    row: &mut Properties,
) -> serde_json::Value {
    let (from, to) = step;
    let (tenant, actor) = (target.verified.tenant(), target.verified.agent_id());
    let id = move_id(tenant, iri, status_name(to), revisions_of(row));
    let mut record = Properties::new();
    record.insert("type".into(), STATUS_MOVE_LABEL.into());
    record.insert("subject".into(), iri.into());
    record.insert("subject_kind".into(), kind.into());
    record.insert("from".into(), status_name(from).into());
    record.insert("to".into(), status_name(to).into());
    record.insert("actor".into(), actor.into());
    row.insert("status_actor".into(), actor.into());
    if let Some(request) = change_request {
        record.insert("change_request".into(), request.into());
        row.insert("status_change_request".into(), request.into());
    }
    if from != GlossaryTermStatus::Draft {
        let last = row.get(LAST_MOVE_PROPERTY).cloned();
        let last = last.unwrap_or_else(|| move_id(tenant, iri, status_name(from), 0).into());
        record.insert("supersedes".into(), last);
    }
    record.insert(TENANT_PROPERTY.into(), tenant.into());
    row.insert(LAST_MOVE_PROPERTY.into(), id.clone().into());
    upsert(&id, record)
}

/// The id of the move record of `iri` into `status`, in the round of review that follows its
/// `revisions`th revision.
fn move_id(tenant: &str, iri: &str, status: &str, revisions: u64) -> String {
    match revisions {
        0 => format!("glossary_move:{tenant}:{iri}:{status}"),
        round => format!("glossary_move:{tenant}:{iri}:{status}:{round}"),
    }
}

async fn bind_term(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    iri: &str,
    asset: &str,
) -> Result<GlossaryReceipt, String> {
    let (term, _) = stored_term(state, target, iri)
        .await?
        .ok_or_else(|| invalid(format!("term '{iri}' does not exist")))?;
    let link = bind(iri, &term, asset).map_err(glossary_refusal)?;
    let mut properties = Properties::new();
    properties.insert("predicate".into(), link.predicate.into());
    properties.insert(TENANT_PROPERTY.into(), target.verified.tenant().into());
    write(
        state,
        target,
        Method::AddEdge {
            source_id: link.term,
            target_id: link.asset,
            properties_msgpack: encode(&properties)?,
        },
    )
    .await?;
    Ok(GlossaryReceipt {
        iri: iri.to_string(),
        status: Some(term.status),
        written: 1,
    })
}

/// Node label of a description proposal.
pub const DESCRIPTION_PROPOSAL_LABEL: &str = "cat:DescriptionProposal";

fn proposal_digest(text: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("sha256:{:x}", Sha256::digest(text.as_bytes()))
}

fn proposal_id(tenant: &str, target: &str, digest: &str) -> String {
    format!("description_proposal:{tenant}:{target}:{digest}")
}

async fn propose_description(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    proposal: &DescriptionProposal,
) -> Result<GlossaryReceipt, String> {
    use medulla_types_contract::contract::ServerErrorCode;
    if proposal.inputs.is_empty() {
        return Err(format!(
            "{}: a proposed description names at least one input",
            ServerErrorCode::ProposalInputsMissing.as_str()
        ));
    }
    if proposal.state != DescriptionState::Proposed {
        return Err(invalid("a new proposal is in the proposed state"));
    }
    if proposal.text.trim().is_empty() || proposal.target.trim().is_empty() {
        return Err(invalid("a proposal names its target and its text"));
    }
    if read_node(state, target, &proposal.target).await?.is_none() {
        return Err(invalid(format!(
            "target '{}' does not exist",
            proposal.target
        )));
    }
    let tenant = target.verified.tenant();
    let digest = proposal_digest(&proposal.text);
    let id = proposal_id(tenant, &proposal.target, &digest);
    if read_node(state, target, &id).await?.is_some() {
        return Ok(GlossaryReceipt {
            iri: id,
            status: None,
            written: 0,
        });
    }
    // The change request is opened first: a target nobody governs has no reviewer, so its
    // proposal could never be approved.
    let request = super::stewardship::open_governed_change(
        state,
        target,
        &proposal.target,
        &digest,
        std::slice::from_ref(&proposal.target),
    )
    .await?
    .ok_or_else(|| {
        format!(
            "{}: no owner or steward governs '{}'; assign an owner first",
            medulla_types_contract::contract::ServerErrorCode::StewardRoleMissing.as_str(),
            proposal.target
        )
    })?;
    let mut properties = Properties::new();
    properties.insert("type".into(), DESCRIPTION_PROPOSAL_LABEL.into());
    properties.insert("target".into(), proposal.target.clone().into());
    properties.insert("text".into(), proposal.text.clone().into());
    properties.insert("text_digest".into(), digest.into());
    if let Some(samples) = &proposal.inputs.samples_digest {
        properties.insert("samples_digest".into(), samples.clone().into());
    }
    properties.insert(
        "lineage_refs".into(),
        serde_json::json!(proposal.inputs.lineage_refs),
    );
    properties.insert(
        "usage_refs".into(),
        serde_json::json!(proposal.inputs.usage_refs),
    );
    properties.insert(
        "similar_refs".into(),
        serde_json::json!(proposal.inputs.similar_refs),
    );
    properties.insert("state".into(), DescriptionState::Proposed.as_str().into());
    properties.insert("proposed_by".into(), target.verified.agent_id().into());
    properties.insert("change_request".into(), request.into());
    properties.insert(TENANT_PROPERTY.into(), tenant.into());
    let record = Method::CreateNodeIfAbsent {
        node_id: id.clone(),
        properties_msgpack: encode(&properties)?,
    };
    with_marked_row_work(MarkedRowWork::ReviewRecord, write(state, target, record)).await?;
    Ok(GlossaryReceipt {
        iri: id,
        status: None,
        written: 1,
    })
}

async fn review_description(
    state: &Arc<RwLock<ServerState>>,
    target: &GraphTarget<'_>,
    id: &str,
    approve: bool,
) -> Result<GlossaryReceipt, String> {
    use medulla_types_contract::contract::ServerErrorCode;
    let properties = read_node(state, target, id)
        .await?
        .ok_or_else(|| invalid(format!("proposal '{id}' does not exist")))?;
    let text = |key: &str| properties.get(key).and_then(serde_json::Value::as_str);
    if text(TENANT_PROPERTY) != Some(target.verified.tenant())
        || text("type") != Some(DESCRIPTION_PROPOSAL_LABEL)
    {
        return Err(invalid(format!("'{id}' is not a proposal of this tenant")));
    }
    if text("state") != Some(DescriptionState::Proposed.as_str()) {
        return Err(invalid(format!("proposal '{id}' is already decided")));
    }
    let subject = text("target").ok_or_else(|| invalid("the stored proposal has no target"))?;
    let description = text("text").ok_or_else(|| invalid("the stored proposal has no text"))?;
    let request_id = text("change_request")
        .ok_or_else(|| invalid("the stored proposal has no change request"))?;
    let stored = stored_request(state, target, request_id).await?;
    if !stored
        .request
        .reviewers
        .iter()
        .any(|reviewer| reviewer == target.verified.agent_id())
    {
        return Err(format!(
            "{}: the caller is not a reviewer of '{subject}'",
            ServerErrorCode::StewardRoleMissing.as_str()
        ));
    }
    require_governing(state, target, &stored).await?;
    if approve {
        require_review(subject, Some(&stored.request)).map_err(glossary_refusal)?;
        // The reviewers approved this text, not another one for the same subject.
        if stored.request.proposed_digest != proposal_digest(description) {
            return Err(invalid(format!(
                "proposal '{id}' has another text than its change request"
            )));
        }
    }
    let state_after = if approve {
        DescriptionState::Approved
    } else {
        DescriptionState::Rejected
    };
    let mut conditions = Properties::new();
    conditions.insert("state".into(), DescriptionState::Proposed.as_str().into());
    let mut updates = Properties::new();
    updates.insert("state".into(), state_after.as_str().into());
    updates.insert("reviewed_by".into(), target.verified.agent_id().into());
    let decision = Method::CompareAndSetNodeFields {
        node_id: id.to_string(),
        conditions_msgpack: encode(&conditions)?,
        updates_msgpack: encode(&updates)?,
    };
    let committed = with_marked_row_work(
        MarkedRowWork::ReviewDecision,
        write(state, target, decision),
    )
    .await?;
    if !took_effect(&committed) {
        return Err(invalid(format!(
            "proposal '{id}' changed since it was read"
        )));
    }
    let mut written = 1;
    if approve {
        // What else the row says, and what changes beside it, stays. The next synchronisation of
        // a source reads from the mark that this text is approved.
        use medulla_row_guards::ingest_rows::{APPROVED_DESCRIPTION, SOURCE_DESCRIPTION};
        let mut updates = Properties::new();
        updates.insert("description".into(), description.into());
        updates.insert(APPROVED_DESCRIPTION.into(), description.into());
        let before = read_node(state, target, subject).await?.unwrap_or_default();
        if !before.contains_key(APPROVED_DESCRIPTION) {
            if let Some(said) = before.get("description") {
                updates.insert(SOURCE_DESCRIPTION.into(), said.clone());
            }
        }
        let approved = Method::CompareAndSetNodeFields {
            node_id: subject.to_string(),
            conditions_msgpack: encode(&Properties::new())?,
            updates_msgpack: encode(&updates)?,
        };
        let described = with_marked_row_work(
            MarkedRowWork::ReviewDecision,
            write(state, target, approved),
        )
        .await?;
        if !took_effect(&described) {
            return Err(invalid(format!("target '{subject}' no longer exists")));
        }
        written += 1;
    }
    Ok(GlossaryReceipt {
        iri: id.to_string(),
        status: None,
        written,
    })
}

#[cfg(test)]
mod tests {
    use super::{literal_text, set_literal_text};
    use serde_json::json;

    // spec: MEDULLA-TYPED-PACKS-R108.13
    #[test]
    fn an_article_status_moves_in_the_form_it_was_stored_in() {
        let datatype = "http://www.w3.org/2001/XMLSchema#string";
        let mut typed = json!({"value": "draft", "datatype": datatype});
        assert_eq!(literal_text(&typed), Some("draft"));
        set_literal_text(&mut typed, "in_review");
        assert_eq!(typed, json!({"value": "in_review", "datatype": datatype}));
        let mut plain = json!("draft");
        assert_eq!(literal_text(&plain), Some("draft"));
        set_literal_text(&mut plain, "in_review");
        assert_eq!(plain, json!("in_review"));
    }
}
