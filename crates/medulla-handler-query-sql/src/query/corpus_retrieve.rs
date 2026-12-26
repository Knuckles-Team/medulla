//! `Method::CorpusRetrieve` (MEDULLA-FEDERATED-QUERY-R653.3): grep, entity,
//! session and lineage reads over the caller's row-projected core.
//!
//! The handler only builds a `CoreView` over the projected core and calls
//! `medulla_plan::corpus_retrieval::dispatch`; every mode lives there once, and the view
//! lives in `medulla_plan::corpus_core_view`. Rows the caller cannot read are not in the
//! projected core, so no mode reaches them. Nothing here writes.

use super::*;
use medulla_method_contract::corpus_retrieval::CorpusRequest;
use medulla_method_contract::corpus_retrieval::CorpusRequestError;
use medulla_plan::corpus_core_view::{CoreView, DocumentReader, QueryEmbedder, WalkParams};
use medulla_plan::corpus_retrieval::{dispatch, CorpusError};
use medulla_protocol_types::result_contract::query::CorpusRetrieve;
use medulla_server_blob::blob::BlobStateExt;

fn refusal(error: CorpusError) -> String {
    match error {
        CorpusError::Request(CorpusRequestError::LimitOutOfRange(limit)) => {
            format!("INVALID_ARGUMENT: limit {limit} is outside [1, 500]")
        }
        CorpusError::Request(CorpusRequestError::PassageLimitOutOfRange(limit)) => {
            format!("INVALID_ARGUMENT: passage_limit {limit} is outside [0, 100]")
        }
        CorpusError::Request(CorpusRequestError::PatternTooLong(len)) => {
            format!("CORPUS_REGEX_TOO_COMPLEX: pattern is {len} bytes; the limit is 1024")
        }
        CorpusError::MissingArgument(field) => {
            format!("INVALID_ARGUMENT: this mode needs `{field}`")
        }
        CorpusError::RegexTooComplex(detail) => format!("CORPUS_REGEX_TOO_COMPLEX: {detail}"),
        CorpusError::ScopeDenied(what) => {
            format!("CORPUS_SCOPE_DENIED: {what} is not readable by the caller")
        }
        CorpusError::DocumentUnreadable {
            document_id,
            reason,
        } => {
            format!("CORPUS_DOCUMENT_UNREADABLE: document `{document_id}` cannot be read: {reason}")
        }
        CorpusError::LineageTooDeep { depth } => {
            format!("CORPUS_LINEAGE_TOO_DEEP: sources remain past the {depth}-hop limit")
        }
    }
}

/// Documents stored as blobs, read whole through the chunk store of the server.
struct BlobDocuments(Arc<dyn medulla_server_blob::blob::ChunkStore>);

impl DocumentReader for BlobDocuments {
    fn read(&self, blob_ref: &str) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        medulla_server_blob::blob::stream::stream_blob_get(self.0.as_ref(), blob_ref, &mut bytes)?;
        Ok(bytes)
    }
}

/// The row-level projection every corpus mode reads through: the handler's
/// core is the caller's projected core, so the evidence names that projection.
const VISIBILITY_FILTER: &str = "caller-row-projection";

/// Serve one `CorpusRetrieve`.
pub async fn handle_corpus_retrieve(ctx: &QueryHandlerCtx<'_>, request: CorpusRequest) -> Response {
    let req_id = ctx.req_id;
    let core = Arc::clone(ctx.core);
    let depth =
        u32::try_from(medulla_server_request_context::knob_config::knobs().retrieval_lineage_depth)
            .unwrap_or(u32::MAX);
    let knobs = medulla_server_request_context::knob_config::knobs();
    let walk = WalkParams {
        fanout: usize::try_from(knobs.discover_hop_fanout).unwrap_or(usize::MAX),
        decay: knobs.discover_hop_decay,
    };
    // The document store and the embedder `Discover` binds are read here, before the walk
    // leaves the reactor.
    let documents: Option<Arc<dyn DocumentReader>> =
        ctx.state.read().await.blob_cursors().map(|cursors| {
            Arc::new(BlobDocuments(cursors.store.clone())) as Arc<dyn DocumentReader>
        });
    let embedder: Option<QueryEmbedder> =
        medulla_server_ops::api::query_txn::query_support::uql_text_embedder()
            .map(|bound| Arc::new(move |text: &str| bound.embed(text)) as QueryEmbedder);
    let outcome = compute_off_lock(req_id, move || {
        let view = CoreView::new(&core, walk)
            .with_documents(documents)
            .with_embedder(embedder);
        dispatch(&request, &view, depth)
    })
    .await;
    match outcome {
        Err(response) => response,
        Ok(Err(error)) => Response::err(req_id, refusal(error)),
        Ok(Ok(mut result)) => {
            if let Some(evidence) = result.evidence.as_mut() {
                evidence.visibility_filter = VISIBILITY_FILTER.to_string();
            }
            served_response::<CorpusRetrieve>(
                req_id,
                Ok(Ok(result)),
                "CorpusRetrieve",
                #[cfg(feature = "result-cache")]
                ctx.core,
                #[cfg(feature = "result-cache")]
                None,
            )
        }
    }
}
