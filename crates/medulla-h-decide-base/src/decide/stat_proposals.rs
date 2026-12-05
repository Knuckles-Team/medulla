//! `Method::RevisionProposalList` (MEDULLA-DECISION-ENGINE-R817): the verified
//! tenant's revision rows, paged in creation order, read from the governed
//! pointer store's owner. The request carries no tenant. The engine writes a
//! row where a revision changes stage ([`record_revision`]); no caller writes
//! one.

use super::SharedState;
use medulla_decision_outcome_types::decision::promotion::{RevisionEvent, RevisionStage};
use medulla_decision_outcome_types::decision::revision_list::{
    cursor_of, evidence_of, key_after_cursor, RevisionKeys, RevisionProposalListRequest,
    RevisionProposalPage, RevisionProposalRow, RevisionRow, RunEvidence, REVISION_KEY_PREFIX,
    REVISION_PROPOSAL_PAGE_SCHEMA_VERSION,
};
#[cfg(feature = "redb")]
#[cfg(feature = "decide")]
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::decision_jobs::{decode_artifact, encode_artifact};
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

/// Most revision rows one tenant's relation lists when retiring a superseded
/// champion.
const MAX_REVISIONS: usize = 65_536;

/// Page the verified tenant's revision rows. `graph` is the request graph whose run traces,
/// as the caller may read them, are the evidence of a row that names a measurement.
#[cfg(feature = "decide")]
pub async fn handle_revision_proposal_list(
    state: &SharedState,
    req_id: u64,
    graph: &str,
    verified: &VerifiedRequestContext,
    request: RevisionProposalListRequest,
) -> Response {
    let outcome = async {
        let store = state.write().await.ensure_agent_library()?;
        let page = list_page(&store, verified.tenant(), &request)?;
        with_evidence(state, graph, verified, page).await
    }
    .await;
    match outcome {
        Ok(page) => Response::ok(
            req_id,
            medulla_protocol_types_result_contract::support_04::ResultPayload::of_ref::<
                medulla_protocol_types::result_contract::storage::RevisionProposalList,
            >(&page),
        ),
        Err(error) => Response::err(req_id, error),
    }
}

/// A build without the Decide layer refuses by name.
#[cfg(not(feature = "decide"))]
pub async fn handle_revision_proposal_list(
    _state: &SharedState,
    req_id: u64,
    _graph: &str,
    _verified: &VerifiedRequestContext,
    _request: RevisionProposalListRequest,
) -> Response {
    Response::err(req_id, "RevisionProposalList requires the `decide` feature")
}

/// A page of stored rows with their keys, before any run evidence is joined.
struct StoredPage {
    rows: Vec<(RevisionRow, RevisionKeys)>,
    next_cursor: Option<String>,
}

fn list_page(
    store: &AgentLibraryStore,
    tenant: &str,
    request: &RevisionProposalListRequest,
) -> Result<StoredPage, String> {
    let after = match request.cursor.as_deref() {
        None => None,
        Some(cursor) => Some(key_after_cursor(cursor).ok_or_else(|| {
            "PROPOSAL_CURSOR_INVALID: the cursor is not a revision page cursor".to_string()
        })?),
    };
    let ceiling = medulla_server_api_knob_config::knob_config::knobs().revision_proposals_page_limit;
    let limit = request
        .limit
        .map_or(ceiling, |asked| u64::from(asked).clamp(1, ceiling)) as usize;
    let mut stored =
        store.decision_artifacts_page(tenant, REVISION_KEY_PREFIX, after.as_deref(), limit + 1)?;
    let more = stored.len() > limit;
    stored.truncate(limit);
    let mut rows = Vec::with_capacity(stored.len());
    for (_, bytes) in &stored {
        let row = decode_artifact::<RevisionRow>(bytes, "revision row")?;
        let keys = match store.decision_artifact(tenant, &RevisionKeys::key_of(&row.id))? {
            Some(bytes) => decode_artifact::<RevisionKeys>(&bytes, "revision keys")?,
            None => RevisionKeys::default(),
        };
        rows.push((row, keys));
    }
    let next_cursor = if more {
        rows.last().map(|(row, _)| cursor_of(row))
    } else {
        None
    };
    Ok(StoredPage { rows, next_cursor })
}

/// Join the run evidence a row names. The caller's filtered view of the request graph is
/// opened only when a row on the page names a measurement, so a run the caller may not read
/// is never named and never counted.
async fn with_evidence(
    state: &SharedState,
    graph: &str,
    verified: &VerifiedRequestContext,
    page: StoredPage,
) -> Result<RevisionProposalPage, String> {
    let view = if page.rows.iter().any(|(_, keys)| keys.names_a_measurement()) {
        Some(super::stat_support::filtered_view(state, verified.agent_id(), graph).await?)
    } else {
        None
    };
    let rows = page
        .rows
        .into_iter()
        .map(|(row, keys)| {
            let runs = view
                .as_ref()
                .map(|view| readable_runs(view, &keys))
                .unwrap_or_default();
            let evidence = evidence_of(&keys, row.evaluation_receipt_id.is_some(), runs);
            RevisionProposalRow::of(row, keys, evidence)
        })
        .collect();
    Ok(RevisionProposalPage {
        schema_version: REVISION_PROPOSAL_PAGE_SCHEMA_VERSION,
        rows,
        next_cursor: page.next_cursor,
    })
}

/// The `:RunTrace` nodes of the caller's view whose technique, arm and configuration digest
/// match `keys` (the filters `RunMetrics` applies).
fn readable_runs(
    view: &medulla_graph_core::graph::GraphView,
    keys: &RevisionKeys,
) -> Vec<RunEvidence> {
    let text = |props: &serde_json::Map<String, serde_json::Value>, key: &str| {
        props
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let millis = |props: &serde_json::Map<String, serde_json::Value>, key: &str| {
        props.get(key).and_then(serde_json::Value::as_u64)
    };
    view.node_map
        .keys()
        .filter_map(|id| {
            let props = view.node_row_object(id)?;
            let node_type = ["node_type", "type", "label"]
                .iter()
                .find_map(|key| props.get(*key).and_then(serde_json::Value::as_str));
            if node_type != Some("RunTrace") {
                return None;
            }
            keys.matches(
                &text(&props, "techniqueId"),
                &text(&props, "armId"),
                &text(&props, "configDigest"),
            )
            .then(|| RunEvidence {
                run_id: id.clone(),
                trace_digest: medulla_types::harness_session::run_trace_digest(&props),
                started_ms: millis(&props, "startedAtMs"),
                ended_ms: millis(&props, "completedAtMs"),
            })
        })
        .collect()
}

/// Record the measurement keys of revision `id` beside its row (MEDULLA-DECISION-ENGINE-R817.1).
/// A repeat of the same keys is a replay; other keys replace them, because a measurement is
/// re-planned until the revision is evaluated.
pub fn record_revision_keys(
    store: &AgentLibraryStore,
    tenant: &str,
    id: &str,
    keys: &RevisionKeys,
) -> Result<(), String> {
    let key = RevisionKeys::key_of(id);
    let held = store.decision_artifact(tenant, &key)?;
    let bytes = encode_artifact(keys)?;
    if held.as_deref() == Some(bytes.as_slice()) {
        return Ok(());
    }
    store.swap_decision_artifact(tenant, &key, held, bytes)
}

/// Record that `row` exists at its stage. A repeat of the same row is a
/// replay. Where a new champion takes a subject, the subject's previous
/// champion rows retire through `RevisionStage::apply`.
pub fn record_revision(
    store: &AgentLibraryStore,
    tenant: &str,
    row: &RevisionRow,
) -> Result<(), String> {
    if row.stage == RevisionStage::Champion {
        retire_champions(store, tenant, row)?;
    }
    let held = store.decision_artifact(tenant, &row.key())?;
    record_revision_over(store, tenant, row, held, &[])
}

/// Store `row` over the `held` bytes it was read as (`None` = absent), together with
/// the `companions` that must be absent (a review's receipt): the row and every
/// companion land in one owner write or not at all, and a row that moved since it was
/// read refuses.
pub fn record_revision_over(
    store: &AgentLibraryStore,
    tenant: &str,
    row: &RevisionRow,
    held: Option<Vec<u8>>,
    companions: &[(String, Vec<u8>)],
) -> Result<(), String> {
    let bytes = encode_artifact(row)?;
    if held.as_deref() == Some(bytes.as_slice()) && companions.is_empty() {
        return Ok(());
    }
    let mut swaps = vec![(row.key(), held, bytes)];
    swaps.extend(
        companions
            .iter()
            .map(|(key, bytes)| (key.clone(), None, bytes.clone())),
    );
    store.swap_decision_artifacts(tenant, &swaps)
}

fn retire_champions(
    store: &AgentLibraryStore,
    tenant: &str,
    taking: &RevisionRow,
) -> Result<(), String> {
    for (key, bytes) in
        store.decision_artifacts_with_prefix(tenant, REVISION_KEY_PREFIX, MAX_REVISIONS)?
    {
        let mut held: RevisionRow = decode_artifact(&bytes, "revision row")?;
        let same_subject =
            held.subject_kind == taking.subject_kind && held.subject_ref == taking.subject_ref;
        if !same_subject || held.stage != RevisionStage::Champion || held.id == taking.id {
            continue;
        }
        held.transition(RevisionEvent::Retire)
            .map_err(|refused| format!("REVISION_TRANSITION_REFUSED: {refused:?}"))?;
        store.swap_decision_artifact(tenant, &key, Some(bytes), encode_artifact(&held)?)?;
    }
    Ok(())
}
