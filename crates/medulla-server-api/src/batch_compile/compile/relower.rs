//! Replace the operations of a compiled batch by the rows they write.
//!
//! An RDF operation has no row form until it meets the graph it writes, so a batch that carries
//! one is compiled before its rows are known. The holder of the graph lock computes the rows and
//! hands them here: the projection wake-up and the source-dirty wakeup are rebuilt from the rows,
//! and the envelope is minted again over the final body.

use super::finish_helpers::{source_dirty_intent, PROJECTION_TOPIC};
use super::graph_source_dirty::graph_source_dirty_input;
use super::{domain_for, method_schema_digest, surface_for, SourceDirtyBasis};
use medulla_mutation_types::mutation_scope::MutationSurface;
use medulla_protocol_types::mutation_batch::{
    batch_method_id, identity_normalized_operations, MutationBatch, MutationEnvelope,
    MutationOperation,
};
use medulla_protocol_types::protocol::Method;

/// The projection wake-up header that names the payload digest a batch had before its operations
/// were replaced by rows. A retry is compared by it, because the rows of a retry are computed
/// against a graph that already holds them.
const LOWERED_FROM_HEADER: &str = "lowered_from";

/// The canonical payload digest of `batch` as its caller submitted it.
pub fn submitted_payload_digest(batch: &MutationBatch) -> Result<String, String> {
    match &batch.envelope {
        MutationEnvelope::Operation(operation) => Ok(operation.canonical_payload_digest.to_hex()),
        MutationEnvelope::Maintenance(_) => {
            Err("INVALID_ARGUMENT: a maintenance batch carries no submitted payload".to_string())
        }
    }
}

/// The submitted payload digest a committed batch was lowered from, if it was lowered.
pub fn lowered_from(batch: &MutationBatch) -> Option<&str> {
    batch
        .outbox
        .iter()
        .find(|intent| intent.topic == PROJECTION_TOPIC)
        .and_then(|intent| intent.headers.get(LOWERED_FROM_HEADER))
        .map(String::as_str)
}

/// Replace the operations of `batch` by `rows` and mint its envelope again.
pub fn replace_with_rows(
    batch: &mut MutationBatch,
    rows: Vec<Method>,
    source_dirty: SourceDirtyBasis<'_>,
) -> Result<(), String> {
    let submitted = submitted_payload_digest(batch)?;
    let graph = batch
        .identity
        .scope()
        .graph_name()
        .map(|name| name.as_str().to_string())
        .ok_or_else(|| "INVALID_ARGUMENT: a row batch names no graph".to_string())?;
    let wakeup = graph_source_dirty_input(
        batch.identity.tenant().as_str(),
        &graph,
        &rows,
        &source_dirty,
    );
    batch.operations = rows
        .into_iter()
        .enumerate()
        .map(|(ordinal, method)| {
            let surface = surface_for(&method).unwrap_or(MutationSurface::Graph);
            MutationOperation {
                ordinal: ordinal as u32,
                surface,
                domain: domain_for(&method, surface),
                method,
            }
        })
        .collect();
    let payload = medulla_kernel::projection_wakeup::projection_payload_for_operations(
        &identity_normalized_operations(&batch.operations)?,
    )?;
    let projection = batch
        .outbox
        .iter_mut()
        .find(|intent| intent.topic == PROJECTION_TOPIC)
        .ok_or_else(|| "INVALID_ARGUMENT: the batch carries no projection wake-up".to_string())?;
    projection.payload = payload;
    projection
        .headers
        .insert(LOWERED_FROM_HEADER.to_string(), submitted);
    if let Some(input) = wakeup {
        let intent = source_dirty_intent(&batch.identity, input, &batch.batch_id)?;
        batch.outbox.push(intent);
    }
    reseal(batch)
}

/// Put `methods` in the place of the operations of `batch`, one for one, and mint its envelope
/// again. Each method is of the kind it replaces.
pub fn replace_methods(batch: &mut MutationBatch, methods: Vec<Method>) -> Result<(), String> {
    if methods.len() != batch.operations.len() {
        return Err("INVALID_ARGUMENT: the batch changed its number of operations".to_string());
    }
    for (operation, method) in batch.operations.iter_mut().zip(methods) {
        operation.method = method;
    }
    let payload = medulla_kernel::projection_wakeup::projection_payload_for_operations(
        &identity_normalized_operations(&batch.operations)?,
    )?;
    if let Some(projection) = batch
        .outbox
        .iter_mut()
        .find(|intent| intent.topic == PROJECTION_TOPIC)
    {
        projection.payload = payload;
    }
    reseal(batch)
}

/// Give `batch` the operations and the outbox `committed` was lowered to, so the kernel sees the
/// retry as the byte-identical replay it is.
pub fn replace_with_committed(
    batch: &mut MutationBatch,
    committed: &MutationBatch,
) -> Result<(), String> {
    batch.operations = committed.operations.clone();
    batch.outbox = committed.outbox.clone();
    reseal(batch)
}

fn reseal(batch: &mut MutationBatch) -> Result<(), String> {
    let method = batch_method_id(&batch.operations, false)?;
    batch.reseal_envelope(method_schema_digest(&method)?)?;
    batch.validate()
}
