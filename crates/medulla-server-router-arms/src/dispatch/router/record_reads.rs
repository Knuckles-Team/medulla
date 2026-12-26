//! Reads of stored explanation and design records (MEDULLA-MEDIA-VOCAB-R001.103, R001.104).
//!
//! The records are graph nodes of an ontology class that a writer committed through
//! `SourceIngest`. Each handler reads the caller's projected core once, keeps the visible nodes of
//! the classes it needs as text properties, and hands them to the pure reads of `medulla-handler-retrieve`.
//! A node the caller cannot see is never passed in, so it reads as absent.

use super::*;

use std::collections::BTreeMap;
use std::sync::Arc;

use medulla_handler_retrieve::design_read::Props;
use medulla_server_api::state::ServerState;
use medulla_server_graph_request_boundary::dispatch::shared::{
    authorized_graph_read, ensure_graph_resident, timed_read, typed_response,
};
use medulla_server_request_context::carrier::CarrierAuthority;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;
use tokio::sync::RwLock;

/// One node property as text: strings as they are, everything else in its JSON form.
fn as_text(value: &serde_json::Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_string)
}

/// What a handler read of the caller's projected graph: the visible records of its classes and
/// the visibility of any other node.
struct Visible {
    classes: BTreeMap<&'static str, Vec<Props>>,
    core: Arc<medulla_graph_core::graph::GraphCore>,
    read: medulla_server_request_context::carrier::GraphReadAuthority,
}

impl Visible {
    fn can_see(&self, id: &str) -> bool {
        self.core
            .get_node_properties(id)
            .is_some_and(|blob| self.read.can_see_node(&blob, self.core.is_schema_node(id)))
    }

    fn of(&self, class: &str) -> &[Props] {
        self.classes.get(class).map_or(&[], Vec::as_slice)
    }
}

async fn visible_records(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    verified: &VerifiedRequestContext,
    classes: &[&'static str],
) -> Result<Visible, String> {
    let authority = CarrierAuthority::from_verified(verified)?;
    if !authority.can_read() {
        return Err("ACCESS_DENIED: this read requires kg:read".to_string());
    }
    ensure_graph_resident(state, graph).await;
    let (core, read) = {
        let current = timed_read(state).await;
        authorized_graph_read(
            &current,
            graph,
            verified,
            &format!("GRAPH_NOT_FOUND: {graph}"),
        )?
    };
    let mut held = BTreeMap::new();
    for class in classes {
        let mut records = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let page = core.get_nodes_by_label_page(class, after.as_deref(), 1024);
            let full = page.len() == 1024;
            after = page.last().map(|(id, _)| id.clone());
            for (id, _) in page {
                let Some(blob) = core.get_node_properties(&id) else {
                    continue;
                };
                if !read.can_see_node(&blob, core.is_schema_node(&id)) {
                    continue;
                }
                if let Ok(decoded) = medulla_types::msgpack::decode_property_object(&blob) {
                    records.push(
                        decoded
                            .iter()
                            .map(|(k, v)| (k.clone(), as_text(v)))
                            .collect(),
                    );
                }
            }
            if !full {
                break;
            }
        }
        held.insert(*class, records);
    }
    Ok(Visible {
        classes: held,
        core,
        read,
    })
}

/// Serve `CodeExplanationRead`.
pub async fn handle_code_explanation_read(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_types::code_explanation::CodeExplanationReadRequest,
) -> Response {
    use medulla_types::code_explanation::{CODE_EXPLANATION_CLASS, CODE_EXPLANATION_NOTE_CLASS};
    let result = async {
        let held = visible_records(
            state,
            graph,
            verified,
            &[CODE_EXPLANATION_CLASS, CODE_EXPLANATION_NOTE_CLASS],
        )
        .await?;
        medulla_handler_retrieve::code_explanation::read_explanation(
            &request,
            held.of(CODE_EXPLANATION_CLASS),
            held.of(CODE_EXPLANATION_NOTE_CLASS),
            &|file| held.can_see(file),
        )
    }
    .await;
    typed_response::<medulla_protocol_types::result_contract::query::CodeExplanationRead>(
        req_id, result,
    )
}

/// Serve `CodeExplanationNotes`.
pub async fn handle_code_explanation_notes(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_types::code_explanation::CodeExplanationNotesRequest,
) -> Response {
    use medulla_types::code_explanation::{CODE_EXPLANATION_CLASS, CODE_EXPLANATION_NOTE_CLASS};
    let result = async {
        let held = visible_records(
            state,
            graph,
            verified,
            &[CODE_EXPLANATION_CLASS, CODE_EXPLANATION_NOTE_CLASS],
        )
        .await?;
        medulla_handler_retrieve::code_explanation::read_notes(
            &request,
            held.of(CODE_EXPLANATION_CLASS),
            held.of(CODE_EXPLANATION_NOTE_CLASS),
        )
    }
    .await;
    typed_response::<medulla_protocol_types::result_contract::query::CodeExplanationNotes>(
        req_id, result,
    )
}

/// Serve `DesignSkillSequenceRead`.
pub async fn handle_design_skill_sequence_read(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_types::design_read::DesignSkillSequenceReadRequest,
) -> Response {
    use medulla_types::design_read::SKILL_SEQUENCE_CLASS;
    let result = async {
        let held = visible_records(state, graph, verified, &[SKILL_SEQUENCE_CLASS]).await?;
        medulla_handler_retrieve::design_read::read_sequence(
            &request,
            held.of(SKILL_SEQUENCE_CLASS),
        )
    }
    .await;
    typed_response::<medulla_protocol_types::result_contract::query::DesignSkillSequenceRead>(
        req_id, result,
    )
}

/// Serve `DesignArtifactRead`.
pub async fn handle_design_artifact_read(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_types::design_read::DesignArtifactReadRequest,
) -> Response {
    use medulla_types::design_read::DESIGN_ARTIFACT_CLASS;
    let result = async {
        let held = visible_records(state, graph, verified, &[DESIGN_ARTIFACT_CLASS]).await?;
        medulla_handler_retrieve::design_read::read_artifact(
            &request,
            held.of(DESIGN_ARTIFACT_CLASS),
        )
    }
    .await;
    typed_response::<medulla_protocol_types::result_contract::query::DesignArtifactRead>(
        req_id, result,
    )
}
