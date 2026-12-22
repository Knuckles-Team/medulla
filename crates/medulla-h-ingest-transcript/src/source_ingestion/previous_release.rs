//! The `SourceIngest` answer in the form of release 3.3.5 (MEDULLA-CONTRACT-R081.5).

use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_persistence_catalog_ledgers::connector_pack::{
    pack_tenant_key, ConnectorPackCatalogExt,
};
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_source_types_machine::source_document::SourceIngestionOutcome;
use medulla_source_types_machine::source_ingestion::previous_release::ReceiptForm335;
use medulla_source_types_machine::source_ingestion::SourceIngestionReceipt;
use medulla_types_contract::contract::{Digest256, ResourceId, ServerErrorCode};

/// `response` as a client of release 3.3.5 reads it: the plain receipt of an accepted batch. That
/// release has no answer for a quarantined batch, so it gets a refusal.
pub async fn answer(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    connector: &ResourceId,
    response: Response,
) -> Response {
    if response.error.is_some() {
        return response;
    }
    let Some(ResultPayload::Raw(bytes)) = &response.result else {
        return response;
    };
    let outcome = match rmp_serde::from_slice::<SourceIngestionOutcome>(bytes) {
        Ok(outcome) => outcome,
        Err(error) => return Response::err(response.id, format!("INTERNAL: {error}")),
    };
    let receipt = match outcome {
        SourceIngestionOutcome::Accepted(receipt) => receipt,
        SourceIngestionOutcome::Quarantined(quarantine) => {
            return Response::err(
                response.id,
                format!(
                    "{}: the batch is stored in quarantine by rule {}; do not send it again \
                     before the source is repaired",
                    ServerErrorCode::SourceBatchQuarantined.as_str(),
                    quarantine.rule_id
                ),
            )
        }
    };
    let payload = match pack_digest(state, verified, connector, &receipt).await {
        Ok(digest) => ResultPayload::raw(&ReceiptForm335::new(&receipt, digest)),
        Err(refusal) => Err(refusal),
    };
    match payload {
        Ok(payload) => Response::ok(response.id, payload),
        Err(refusal) => Response::err(response.id, refusal),
    }
}

/// The digest of the connector's current pack. It is read after the commit: when another import
/// lands in between, the connector sees a digest it does not expect and reads the status again.
async fn pack_digest(
    state: &Arc<RwLock<ServerState>>,
    verified: &VerifiedRequestContext,
    connector: &ResourceId,
    receipt: &SourceIngestionReceipt,
) -> Result<Digest256, String> {
    if receipt.mappings.as_slice().is_empty() {
        // Only a mapping carries the digest.
        return Ok(receipt.receipt_digest);
    }
    let library = state.read().await.agent_library().ok_or_else(|| {
        "SOURCE_INGESTION_UNAVAILABLE: Agent Library is not configured".to_string()
    })?;
    let (tenant, connector) = (pack_tenant_key(verified).to_string(), connector.clone());
    let status = medulla_server_api::api::dispatch_support::blocking_task(
        "connector pack head",
        move || library.connector_pack_status(&tenant, &connector),
    )
    .await?;
    status.head.map(|head| head.pack_digest).ok_or_else(|| {
        "SOURCE_INGESTION_UNAVAILABLE: the connector has no current pack".to_string()
    })
}
