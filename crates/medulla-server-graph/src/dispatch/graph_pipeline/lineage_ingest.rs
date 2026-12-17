//! The graph-scoped route of `LineageIngest` (MEDULLA-UNIFIED-DATA-PLANE-R702.3).
//!
//! It arrives after graph ACL, tenant binding, lazy-open and placement lookup,
//! lowers one drained batch with `medulla_h_ingest_served::lineage` and commits it
//! through the existing ChangeEnvelope authority, exactly like
//! `EnrichDocument`.

use super::repository_index::commit_labelled_write_set;
use super::*;

/// Drain, lower and commit one served batch of lineage events.
pub async fn route_lineage_ingest(
    ctx: GraphOpRouting<'_>,
    events: Vec<medulla_catalog_source_types::lineage::LineageEvent>,
) -> Response {
    use medulla_h_ingest_served::lineage;
    let core = ctx.core;
    let known_edge = |source: &str, target: &str| core.has_edge(source, target);
    let lowered = lower(&ctx, events, &known_edge).await;
    let (write_set, receipt) = match lowered {
        Ok(lowered) => lowered,
        Err(error) => return Response::err(ctx.req_id, error),
    };
    if write_set.methods.is_empty() {
        return respond(ctx.req_id, receipt);
    }
    let (placement_epoch, fencing_token) = match source_ingestion_route_fence(&ctx).await {
        Ok(fence) => fence,
        Err(response) => return *response,
    };
    let committed = commit_labelled_write_set(
        ctx,
        write_set,
        &lineage::LABELS,
        placement_epoch,
        fencing_token,
    )
    .await;
    match committed.refusal_text() {
        Some(refusal) => Response::err(committed.id, refusal),
        None => respond(committed.id, receipt),
    }
}

fn respond(
    req_id: u64,
    receipt: medulla_catalog_source_types::lineage::LineageIngestReceipt,
) -> Response {
    Response::ok(
        req_id,
        ResultPayload::of::<
            medulla_protocol_types_result_contract::result_contract::ingestion::LineageIngest,
        >(receipt),
    )
}

/// Lower the batch, resolving the column lineage of every event that carries SQL against the
/// caller's own held catalog of the event's `catalog_source` (MEDULLA-UNIFIED-DATA-PLANE-R763.3).
async fn lower(
    ctx: &GraphOpRouting<'_>,
    events: Vec<medulla_catalog_source_types::lineage::LineageEvent>,
    known_edge: &(dyn Fn(&str, &str) -> bool + Sync),
) -> Result<
    (
        medulla_h_ingest_repository::repository_index::IndexWriteSet,
        medulla_catalog_source_types::lineage::LineageIngestReceipt,
    ),
    String,
> {
    use medulla_h_ingest_served::lineage::{self, ColumnDeriveFailure, ColumnLineageSeam};
    #[cfg(feature = "federation")]
    use medulla_server_ops::api::query_txn::ForeignStateExt;
    let core = ctx.core;
    let known_column_edge = |source: &str, target: &str, digest: &str| {
        core.get_edge_properties(&format!("col:{target}"), &format!("col:{source}"))
            .iter()
            .filter_map(|bytes| rmp_serde::from_slice::<serde_json::Value>(bytes).ok())
            .any(|props| props.get("query_digest").and_then(|d| d.as_str()) == Some(digest))
    };
    if !events.iter().any(|event| event.sql_text.is_some()) {
        let none = ColumnLineageSeam {
            derive: &|_, _, _, _| {
                Ok(medulla_catalog_source_types::lineage::LineageResult::default())
            },
            known_column_edge: &known_column_edge,
        };
        return lineage::handle_lineage_ingest(events, known_edge, &none);
    }
    // A build without attached catalogs holds no catalog to resolve a statement against: every
    // batch that carries SQL is refused, so it needs neither the query seam nor the caller.
    #[cfg(not(feature = "federation"))]
    let derive = |_: &str,
                  _: medulla_catalog_source_types::lineage::LineageDialect,
                  _: &str,
                  _: &str| {
        Err::<medulla_catalog_source_types::lineage::LineageResult, _>(
            ColumnDeriveFailure::Refused(
                "LINEAGE_CATALOG_MISSING: this build holds no attached catalogs".to_string(),
            ),
        )
    };
    #[cfg(feature = "federation")]
    let seam = medulla_server_ops::api::query_txn::query_seam(ctx.state).await;
    #[cfg(feature = "federation")]
    let state = ctx.state.read().await;
    #[cfg(feature = "federation")]
    let carrier = ctx
        .read_authority
        .as_ref()
        .and_then(|authority| authority.carrier());
    #[cfg(feature = "federation")]
    let derive = |sql: &str, dialect, source: &str, target: &str| {
        let seam = seam.as_ref().ok_or_else(|| {
            ColumnDeriveFailure::Refused("ENGINE_UNAVAILABLE: no query seam installed".to_string())
        })?;
        let carrier = carrier.ok_or_else(|| {
            ColumnDeriveFailure::Refused(
                "ACCESS_DENIED: column lineage needs a verified caller".to_string(),
            )
        })?;
        let catalog = state
            .foreign_sources()
            .catalog_read(carrier, source)
            .map_err(|refusal| {
                if refusal.starts_with("SCHEMA_DRIFT") {
                    ColumnDeriveFailure::Refused(refusal)
                } else {
                    ColumnDeriveFailure::Refused(format!("LINEAGE_CATALOG_MISSING: {refusal}"))
                }
            })?;
        seam.derive_column_lineage(sql, dialect, &catalog, target)
            .map_err(|error| match error {
                medulla_catalog_source_types::lineage::LineageError::Parse(ref detail)
                    if detail.starts_with("ENGINE_UNAVAILABLE") =>
                {
                    ColumnDeriveFailure::Refused(detail.clone())
                }
                other => ColumnDeriveFailure::Statement(other),
            })
    };
    let seam = ColumnLineageSeam {
        derive: &derive,
        known_column_edge: &known_column_edge,
    };
    lineage::handle_lineage_ingest(events, known_edge, &seam)
}
