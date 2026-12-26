use crate::dispatch::request_boundary::*;
use crate::dispatch::shared::MAX_NESTED_MSGPACK_BYTES;
use crate::dispatch::shared::MAX_NESTED_MSGPACK_ITEMS;

/// Item ceiling no request limit may exceed.
pub const HARD_MAX_MSGPACK_ITEMS: usize = 4_000_000;
/// Nesting ceiling for every embedded MessagePack payload.
pub const MAX_MSGPACK_NESTING_DEPTH: usize = 64;

/// Run the same allocation-free structural preflight over MessagePack embedded
/// inside a request's binary field. The outer frame scanner deliberately treats
/// `bin` as opaque bytes, so handlers must call this before nested deserialization.
pub fn validate_nested_msgpack(
    input: &[u8],
    max_bytes: usize,
    max_items: usize,
) -> Result<(), &'static str> {
    // A refusal of the request's own payload is a declared code, never an uncoded text the
    // wire reports as INTERNAL; a payload above the byte bound is told apart from a malformed one.
    if input.len() > max_bytes {
        return Err("INVALID_ARGUMENT: a nested MessagePack payload is above the byte limit");
    }
    medulla_types::msgpack::validate_single_value(
        input,
        medulla_types::msgpack::MsgpackLimits::new(
            max_bytes,
            max_items.min(HARD_MAX_MSGPACK_ITEMS),
            MAX_MSGPACK_NESTING_DEPTH,
        ),
    )
    .map_err(|_| "INVALID_ARGUMENT: invalid or over-complex nested MessagePack payload")
}

fn preflight_nested_msgpack(bytes: &[u8]) -> Result<(), &'static str> {
    validate_nested_msgpack(bytes, MAX_NESTED_MSGPACK_BYTES, MAX_NESTED_MSGPACK_ITEMS)
}

/// The properties of a row, its changes and its conditions are a property map, whoever calls
/// (MEDULLA-UNIFIED-DATA-PLANE-R798.4). The store judges every row again as it is written.
fn preflight_property_map(bytes: &[u8]) -> Result<(), &'static str> {
    preflight_nested_msgpack(bytes)?;
    medulla_types::msgpack::decode_property_object(bytes)
        .map(|_| ())
        .map_err(|_| "INVALID_ARGUMENT: the properties are not a property map")
}

fn preflight_optional_nested_msgpack(bytes: &[u8]) -> Result<(), &'static str> {
    if bytes.is_empty() {
        Ok(())
    } else {
        preflight_nested_msgpack(bytes)
    }
}

/// Node/edge property blobs on the graph-write surface.
///
/// Each group below returns `None` for a method it does not own, so the caller
/// can chain them; the method variants are disjoint, so the split cannot change
/// which blob is validated or in what order.
fn preflight_graph_write_msgpack(method: &Method) -> Option<Result<(), &'static str>> {
    match method {
        Method::AddNode {
            properties_msgpack, ..
        }
        | Method::CreateNodeIfAbsent {
            properties_msgpack, ..
        }
        | Method::AddEdge {
            properties_msgpack, ..
        }
        | Method::SupersedeEdge {
            properties_msgpack, ..
        }
        | Method::TxnAddNode {
            properties_msgpack, ..
        }
        | Method::TxnAddEdge {
            properties_msgpack, ..
        } => Some(preflight_property_map(properties_msgpack)),
        Method::CompareAndSetNodeFields {
            conditions_msgpack,
            updates_msgpack,
            ..
        }
        | Method::TxnCas {
            conditions_msgpack,
            updates_msgpack,
            ..
        } => Some(
            preflight_property_map(conditions_msgpack)
                .and_then(|()| preflight_property_map(updates_msgpack)),
        ),
        Method::ClaimNext {
            updates_msgpack, ..
        } => Some(preflight_property_map(updates_msgpack)),
        // MEDULLA-DURABLE-KERNEL-R871: every blob of every inner operation, in order.
        Method::Batch { operations } => Some(operations.iter().try_for_each(|operation| {
            use medulla_query_types::wire::BatchOperation;
            match operation {
                BatchOperation::CreateNodeIfAbsent {
                    properties_msgpack, ..
                } => preflight_property_map(properties_msgpack),
                BatchOperation::CompareAndSetNodeFields {
                    conditions_msgpack,
                    updates_msgpack,
                    ..
                } => preflight_property_map(conditions_msgpack)
                    .and_then(|()| preflight_property_map(updates_msgpack)),
                BatchOperation::ClaimNext {
                    updates_msgpack, ..
                } => preflight_property_map(updates_msgpack),
                BatchOperation::Reinforce { .. } | BatchOperation::GetNodeProperties { .. } => {
                    Ok(())
                }
            }
        })),
        _ => None,
    }
}

/// Agent-memory, scene and trajectory blobs.
fn preflight_memory_msgpack(method: &Method) -> Option<Result<(), &'static str>> {
    match method {
        Method::CreateSummaryNode { props_msgpack, .. }
        | Method::StartTrajectory { props_msgpack } => Some(preflight_property_map(props_msgpack)),
        Method::Consolidate {
            semantic_props_msgpack,
            ..
        } => Some(preflight_property_map(semantic_props_msgpack)),
        Method::AddSceneObject { pose_msgpack, .. } | Method::SetPose { pose_msgpack, .. } => {
            Some(preflight_nested_msgpack(pose_msgpack))
        }
        Method::AppendStep { action_msgpack, .. } => Some(preflight_nested_msgpack(action_msgpack)),
        Method::ObserveScreen { obs_msgpack } => Some(preflight_nested_msgpack(obs_msgpack)),
        _ => None,
    }
}

/// Batch, ingestion, SQL and time-series blobs.
/// A typed SQL source batch is already bounded by construction; re-derive its
/// canonical bytes so an over-bound value can never reach the SQL owner.
fn preflight_sql_source_msgpack(method: &Method) -> Option<Result<(), &'static str>> {
    #[cfg(feature = "query")]
    if let Method::SqlSourceBatch { batch } = method {
        return Some(
            batch
                .canonical_bytes()
                .map(|_| ())
                .map_err(|_| "SQL source batch exceeds its canonical byte bound"),
        );
    }
    #[cfg(not(feature = "query"))]
    let _ = method;
    None
}

fn preflight_batch_msgpack(method: &Method) -> Option<Result<(), &'static str>> {
    match method {
        Method::BatchUpdate { operations_msgpack } => {
            Some(preflight_nested_msgpack(operations_msgpack))
        }
        Method::MultiGraphBatchUpdate { batches_msgpack } => {
            Some(preflight_nested_msgpack(batches_msgpack))
        }
        Method::FromMsgpack { msgpack } | Method::Reconcile { msgpack, .. } => {
            Some(preflight_nested_msgpack(msgpack))
        }
        Method::ParseFiles { files_msgpack } | Method::IndexRepository { files_msgpack, .. } => {
            Some(preflight_nested_msgpack(files_msgpack))
        }
        Method::Sql { params_msgpack, .. } => {
            Some(preflight_optional_nested_msgpack(params_msgpack))
        }
        Method::TxnAddMeasurement { points, .. } => Some(preflight_nested_msgpack(points)),
        Method::TsAppend { points_msgpack, .. } => Some(preflight_nested_msgpack(points_msgpack)),
        Method::TsAsofJoin {
            left_ts_msgpack, ..
        } => Some(preflight_nested_msgpack(left_ts_msgpack)),
        _ => None,
    }
}

/// A served-modality ingest carries the bundle blob directly; the stream form
/// bounds its cardinality FIRST, then validates every bundle in order.
#[cfg(feature = "modality-serving")]
fn preflight_served_modality_msgpack(
    op: &medulla_method_contract::modality::ServedModalityOp,
) -> Result<(), &'static str> {
    match op {
        medulla_method_contract::modality::ServedModalityOp::Ingest { bundle_msgpack, .. } => {
            preflight_nested_msgpack(bundle_msgpack)
        }
        medulla_method_contract::modality::ServedModalityOp::IngestStream { items, .. } => {
            if !(2..=64).contains(&items.len()) {
                return Err("served modality ingest stream cardinality is outside bounds");
            }
            for item in items {
                preflight_nested_msgpack(&item.bundle_msgpack)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Feature-gated surfaces plus the change-envelope cardinality bound.
fn preflight_feature_surface_msgpack(method: &Method) -> Option<Result<(), &'static str>> {
    match method {
        #[cfg(feature = "streaming")]
        Method::RegisterContinuousQuery { spec_msgpack, .. } => {
            Some(preflight_nested_msgpack(spec_msgpack))
        }
        #[cfg(feature = "streaming")]
        Method::RegisterTrigger { action_msgpack, .. } => {
            Some(preflight_optional_nested_msgpack(action_msgpack))
        }
        #[cfg(feature = "streaming")]
        Method::CepSubscribe {
            pattern_msgpack, ..
        } => Some(preflight_nested_msgpack(pattern_msgpack)),
        #[cfg(feature = "knowledge-batch")]
        Method::KnowledgeStream { request } => Some(match &request.query {
            medulla_ingestion_types::knowledge_stream::KnowledgeStreamQuery::Sql {
                params_msgpack,
                ..
            } => preflight_optional_nested_msgpack(params_msgpack),
            _ => Ok(()),
        }),
        #[cfg(feature = "modality-serving")]
        Method::ServedModality { op } => Some(preflight_served_modality_msgpack(op)),
        // ChangeEnvelope validates every feature/evidence/outbox/mutation blob
        // with the shared medulla-types preflight as part of its schema validation.
        Method::ApplyChangeEnvelope { envelope } => Some(
            preflight_caller_material(std::iter::once(envelope.as_ref()))
                .and_then(|()| preflight_envelope_rows(envelope)),
        ),
        Method::BranchWrite { mutation, .. } => {
            preflight_graph_write_msgpack(mutation).or_else(|| preflight_batch_msgpack(mutation))
        }
        // The batch bounds its cardinality up front (the per-envelope nested-blob
        // validation stays each envelope's own `validate()` responsibility).
        Method::ApplyChangeEnvelopes { envelopes } => Some(
            if envelopes.len() > medulla_protocol_types::change_envelope::MAX_ENVELOPES_PER_BATCH {
                Err("change envelope batch exceeds the resource limit")
            } else {
                preflight_caller_material(envelopes.iter())
                    .and_then(|()| envelopes.iter().try_for_each(preflight_envelope_rows))
            },
        ),
        _ => None,
    }
}

/// The rows of an envelope have the form of the rows of a plain write.
fn preflight_envelope_rows(
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
) -> Result<(), &'static str> {
    envelope
        .mutation
        .operations
        .iter()
        .try_for_each(|operation| {
            preflight_graph_write_msgpack(&operation.method).unwrap_or(Ok(()))
        })
}

/// EH-280 — repository-snapshot material is lowered only by the
/// engine's own repository indexer, which commits it through the envelope
/// authority directly. A caller of the public envelope methods cannot claim
/// that class to reach the repository-content screening rule.
fn preflight_caller_material<'a>(
    mut envelopes: impl Iterator<Item = &'a medulla_protocol_types::change_envelope::ChangeEnvelope>,
) -> Result<(), &'static str> {
    if envelopes.all(|envelope| envelope.material_class.is_attested()) {
        return Ok(());
    }
    Err("ACCESS_DENIED: repository-snapshot material is engine-attested only")
}

fn preflight_source_ingestion_msgpack(method: &Method) -> Option<Result<(), &'static str>> {
    let Method::SourceIngest { request, .. } = method else {
        return None;
    };
    Some(
        request
            .canonical_bytes()
            .map(|_| ())
            .map_err(|_| "source ingestion batch exceeds its canonical byte bound"),
    )
}

/// Validate every MessagePack-typed binary field reachable from a request before
/// routing. Raw source/blob/KV/broker/WASM bytes are intentionally excluded: they
/// are opaque binary, not nested MessagePack. Operation handlers still enforce
/// their narrower schema/count limits after this allocation-safety gate.
pub fn preflight_request_msgpack(method: &Method) -> Result<(), &'static str> {
    preflight_graph_write_msgpack(method)
        .or_else(|| preflight_memory_msgpack(method))
        .or_else(|| preflight_batch_msgpack(method))
        .or_else(|| preflight_sql_source_msgpack(method))
        .or_else(|| preflight_source_ingestion_msgpack(method))
        .or_else(|| preflight_feature_surface_msgpack(method))
        .unwrap_or(Ok(()))
}

/// Refuse an inline RDF body over its bound before anything parses it
/// (MEDULLA-FEDERATED-QUERY-R747.4): `AddTriples`, a `ShaclValidate` with inline data and an
/// `ApplyMutation` graph write each name the limit in bytes and their alternative.
pub fn preflight_rdf_body_bound(method: &Method) -> Result<(), String> {
    use medulla_server_api::rdf_body_bound::{
        check_inline_body, STAGE_ALTERNATIVE, STORED_ALTERNATIVE,
    };
    match method {
        #[cfg(feature = "rdf")]
        Method::AddTriples {
            turtle,
            ntriples,
            nquads,
            trig,
            ..
        } => check_inline_body(
            "AddTriples",
            turtle.len() + ntriples.len() + nquads.len() + trig.len(),
            STAGE_ALTERNATIVE,
        ),
        Method::ShaclValidate {
            shapes, data_graph, ..
        } => check_inline_body(
            "ShaclValidate",
            data_graph.len() + shapes.as_ref().map_or(0, String::len),
            STORED_ALTERNATIVE,
        ),
        Method::ApplyMutation {
            event_type, query, ..
        } if event_type == medulla_server_api::api::dispatch_support::RDF_GRAPH_WRITE_EVENT => {
            check_inline_body("ApplyMutation", query.len(), STAGE_ALTERNATIVE)
        }
        _ => Ok(()),
    }
}

// AST ingestion is intentionally content-based: callers send bounded source bytes
// identified by portable repository-relative names.  The engine never resolves a
// caller-provided host path.  These limits also keep a small, well-formed request
// from declaring enormous MessagePack collections and exhausting the process before
// the ordinary transport-frame cap can help.
#[cfg(feature = "ast")]
const DEFAULT_AST_MAX_FILES: usize = 4_096;
#[cfg(feature = "ast")]
const HARD_AST_MAX_FILES: usize = 100_000;
#[cfg(feature = "ast")]
const DEFAULT_AST_MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;
#[cfg(feature = "ast")]
const HARD_AST_MAX_SOURCE_BYTES: usize = 64 * 1024 * 1024;
#[cfg(feature = "ast")]
const DEFAULT_AST_MAX_TOTAL_BYTES: usize = 32 * 1024 * 1024;
#[cfg(feature = "ast")]
const HARD_AST_MAX_TOTAL_BYTES: usize = 256 * 1024 * 1024;
#[cfg(feature = "ast")]
const MAX_AST_LOGICAL_PATH_BYTES: usize = 4_096;

/// The bounds an AST source collection is decoded under.
#[cfg(feature = "ast")]
#[derive(Clone, Copy, Debug)]
pub struct AstInputLimits {
    /// The most source files one collection may hold.
    pub max_files: usize,
    /// The largest single source file, in bytes.
    pub max_source_bytes: usize,
    /// The most source bytes one collection may hold in total.
    pub max_total_bytes: usize,
}

#[cfg(feature = "ast")]
fn bounded_ast_limit(name: &str, default: usize, hard: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(default)
        .min(hard)
}

/// The AST input bounds of this process, read once from the knobs and clamped to the hard limits.
#[cfg(feature = "ast")]
pub fn ast_input_limits() -> AstInputLimits {
    static LIMITS: OnceLock<AstInputLimits> = OnceLock::new();
    *LIMITS.get_or_init(|| AstInputLimits {
        max_files: bounded_ast_limit(
            "MEDULLA_AST_MAX_FILES",
            DEFAULT_AST_MAX_FILES,
            HARD_AST_MAX_FILES,
        ),
        max_source_bytes: bounded_ast_limit(
            "MEDULLA_AST_MAX_SOURCE_BYTES",
            DEFAULT_AST_MAX_SOURCE_BYTES,
            HARD_AST_MAX_SOURCE_BYTES,
        ),
        max_total_bytes: bounded_ast_limit(
            "MEDULLA_AST_MAX_TOTAL_BYTES",
            DEFAULT_AST_MAX_TOTAL_BYTES,
            HARD_AST_MAX_TOTAL_BYTES,
        ),
    })
}

/// Accept only a canonical relative source path: no host path, traversal, or empty or dot segment.
#[cfg(feature = "ast")]
pub fn validate_ast_logical_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > MAX_AST_LOGICAL_PATH_BYTES {
        return Err("AST_INPUT_INVALID: source name must be a bounded logical path".to_string());
    }
    if path.starts_with('/')
        || path.starts_with('~')
        || path.contains('\\')
        || path.contains(':')
        || path.chars().any(|ch| ch.is_control())
    {
        return Err(
            "AST_INPUT_INVALID: source names must be portable repository-relative paths"
                .to_string(),
        );
    }
    if path
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(
            "AST_INPUT_INVALID: source names must not contain empty or traversal segments"
                .to_string(),
        );
    }
    Ok(())
}

#[cfg(feature = "ast")]
fn read_msgpack_u8(input: &[u8], cursor: &mut usize) -> Result<u8, String> {
    let value = input
        .get(*cursor)
        .copied()
        .ok_or_else(|| "AST_INPUT_INVALID: truncated source collection".to_string())?;
    *cursor += 1;
    Ok(value)
}

#[cfg(feature = "ast")]
fn read_msgpack_len_bytes(input: &[u8], cursor: &mut usize, width: usize) -> Result<usize, String> {
    let end = cursor
        .checked_add(width)
        .filter(|end| *end <= input.len())
        .ok_or_else(|| "AST_INPUT_INVALID: truncated source collection".to_string())?;
    let value = match width {
        1 => input[*cursor] as usize,
        2 => u16::from_be_bytes([input[*cursor], input[*cursor + 1]]) as usize,
        4 => u32::from_be_bytes([
            input[*cursor],
            input[*cursor + 1],
            input[*cursor + 2],
            input[*cursor + 3],
        ]) as usize,
        _ => unreachable!("MessagePack length widths are fixed"),
    };
    *cursor = end;
    Ok(value)
}

#[cfg(feature = "ast")]
fn read_msgpack_array_len(input: &[u8], cursor: &mut usize) -> Result<usize, String> {
    let marker = read_msgpack_u8(input, cursor)?;
    match marker {
        0x90..=0x9f => Ok((marker & 0x0f) as usize),
        0xdc => read_msgpack_len_bytes(input, cursor, 2),
        0xdd => read_msgpack_len_bytes(input, cursor, 4),
        _ => Err("AST_INPUT_INVALID: expected a source collection array".to_string()),
    }
}

#[cfg(feature = "ast")]
fn read_msgpack_str_len(input: &[u8], cursor: &mut usize) -> Result<usize, String> {
    let marker = read_msgpack_u8(input, cursor)?;
    match marker {
        0xa0..=0xbf => Ok((marker & 0x1f) as usize),
        0xd9 => read_msgpack_len_bytes(input, cursor, 1),
        0xda => read_msgpack_len_bytes(input, cursor, 2),
        0xdb => read_msgpack_len_bytes(input, cursor, 4),
        _ => Err("AST_INPUT_INVALID: source name must be a string".to_string()),
    }
}

#[cfg(feature = "ast")]
fn read_msgpack_bin_len(input: &[u8], cursor: &mut usize) -> Result<usize, String> {
    match read_msgpack_u8(input, cursor)? {
        0xc4 => read_msgpack_len_bytes(input, cursor, 1),
        0xc5 => read_msgpack_len_bytes(input, cursor, 2),
        0xc6 => read_msgpack_len_bytes(input, cursor, 4),
        _ => Err("AST_INPUT_INVALID: source content must be MessagePack binary".to_string()),
    }
}

#[cfg(feature = "ast")]
fn take_msgpack_slice<'a>(
    input: &'a [u8],
    cursor: &mut usize,
    len: usize,
) -> Result<&'a [u8], String> {
    let end = cursor
        .checked_add(len)
        .filter(|end| *end <= input.len())
        .ok_or_else(|| "AST_INPUT_INVALID: truncated source collection".to_string())?;
    let value = &input[*cursor..end];
    *cursor = end;
    Ok(value)
}

/// Decode exactly `[(logical_path, source_bytes), ...]` with every logical path
/// unique: a path-keyed parse (ParseFiles, an unscoped IndexRepository) cannot
/// tell two sources under one name apart.
#[cfg(feature = "ast")]
pub fn decode_ast_files(
    input: &[u8],
    limits: AstInputLimits,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let files = decode_ast_sources(input, limits)?;
    let mut names = std::collections::HashSet::with_capacity(files.len());
    if files.iter().all(|(name, _)| names.insert(name.as_str())) {
        Ok(files)
    } else {
        Err("AST_INPUT_INVALID: duplicate source name".to_string())
    }
}

/// Decode exactly `[(logical_path, source_bytes), ...]` without trusting container
/// length hints to preallocate unbounded memory.  This deliberately accepts only
/// the canonical wire shape emitted by the clients.
///
/// A logical path may repeat: a branch-aware (scoped) IndexRepository keys each
/// entry on its content digest and names it by one of the paths it occurs at, so
/// two blobs of one path that differ across refs share a name legitimately. The
/// scoped route checks each `(path, digest)` against the scope's memberships.
#[cfg(feature = "ast")]
pub fn decode_ast_sources(
    input: &[u8],
    limits: AstInputLimits,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut cursor = 0usize;
    let count = read_msgpack_array_len(input, &mut cursor)?;
    if count > limits.max_files {
        return Err(format!(
            "AST_INPUT_LIMIT: source collection exceeds {} files",
            limits.max_files
        ));
    }

    let mut files = Vec::with_capacity(count);
    let mut total_bytes = 0usize;
    for _ in 0..count {
        if read_msgpack_array_len(input, &mut cursor)? != 2 {
            return Err(
                "AST_INPUT_INVALID: each source entry must contain name and bytes".to_string(),
            );
        }
        let name_len = read_msgpack_str_len(input, &mut cursor)?;
        if name_len > MAX_AST_LOGICAL_PATH_BYTES {
            return Err("AST_INPUT_LIMIT: source name is too long".to_string());
        }
        let name_bytes = take_msgpack_slice(input, &mut cursor, name_len)?;
        let name = std::str::from_utf8(name_bytes)
            .map_err(|_| "AST_INPUT_INVALID: source name must be UTF-8".to_string())?;
        validate_ast_logical_path(name)?;

        let source_len = read_msgpack_bin_len(input, &mut cursor)?;
        if source_len > limits.max_source_bytes {
            return Err(format!(
                "AST_INPUT_LIMIT: one source exceeds {} bytes",
                limits.max_source_bytes
            ));
        }
        total_bytes = total_bytes
            .checked_add(source_len)
            .filter(|total| *total <= limits.max_total_bytes)
            .ok_or_else(|| {
                format!(
                    "AST_INPUT_LIMIT: source collection exceeds {} bytes",
                    limits.max_total_bytes
                )
            })?;
        let source = take_msgpack_slice(input, &mut cursor, source_len)?.to_vec();
        files.push((name.to_string(), source));
    }
    if cursor != input.len() {
        return Err("AST_INPUT_INVALID: trailing data after source collection".to_string());
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_preflight_scans_binary_fields_but_not_opaque_payloads() {
        let bomb = vec![0xdd, 0xff, 0xff, 0xff, 0xff];
        assert!(preflight_request_msgpack(&Method::AddNode {
            node_id: "node".to_string(),
            properties_msgpack: bomb,
        })
        .is_err());
        assert!(preflight_request_msgpack(&Method::Sql {
            query: "SELECT 1".to_string(),
            params_msgpack: Vec::new(),
        })
        .is_ok());
    }

    /// What a branch write carries is bounded like the same write outside a branch.
    // spec: MEDULLA-BRANCH-MERGE-R002.2
    #[test]
    fn a_write_inside_a_branch_meets_the_same_bounds() {
        let bomb = vec![0xdd, 0xff, 0xff, 0xff, 0xff];
        let inside = |mutation: Method| {
            preflight_request_msgpack(&Method::BranchWrite {
                tenant: "tenant-a".into(),
                graph: "graph-a".into(),
                branch: "work".into(),
                mutation: Box::new(mutation),
            })
        };
        assert!(inside(Method::BatchUpdate {
            operations_msgpack: bomb.clone(),
        })
        .is_err());
        assert!(inside(Method::AddNode {
            node_id: "node".into(),
            properties_msgpack: bomb,
        })
        .is_err());
        assert!(inside(Method::BatchUpdate {
            operations_msgpack: vec![0x90],
        })
        .is_ok());
    }
}
#[cfg(all(test, feature = "ast"))]
mod ast_input_hardening_tests {
    use super::*;

    fn limits() -> AstInputLimits {
        AstInputLimits {
            max_files: 2,
            max_source_bytes: 8,
            max_total_bytes: 12,
        }
    }

    fn pack(files: Vec<(String, serde_bytes::ByteBuf)>) -> Vec<u8> {
        rmp_serde::to_vec(&files).expect("encode AST source fixture")
    }

    #[test]
    fn accepts_canonical_bounded_relative_sources() {
        let encoded = pack(vec![(
            "src/lib.rs".to_string(),
            serde_bytes::ByteBuf::from(b"fn x(){}".to_vec()),
        )]);
        let decoded = decode_ast_files(&encoded, limits()).expect("valid source collection");
        assert_eq!(
            decoded,
            vec![("src/lib.rs".to_string(), b"fn x(){}".to_vec())]
        );
    }

    #[test]
    fn rejects_host_paths_traversal_duplicates_and_declared_bombs() {
        for name in [
            "/private/source.rs",
            "../source.rs",
            "C:\\source.rs",
            "a/./b.rs",
        ] {
            let encoded = pack(vec![(
                name.to_string(),
                serde_bytes::ByteBuf::from(vec![1]),
            )]);
            assert!(
                decode_ast_files(&encoded, limits()).is_err(),
                "accepted {name}"
            );
        }

        let duplicate = pack(vec![
            ("a.rs".to_string(), serde_bytes::ByteBuf::from(vec![1])),
            ("a.rs".to_string(), serde_bytes::ByteBuf::from(vec![2])),
        ]);
        assert!(decode_ast_files(&duplicate, limits()).is_err());
        // Content-keyed (scoped) decoding keeps both entries in order.
        let sources = decode_ast_sources(&duplicate, limits()).expect("content-keyed sources");
        assert_eq!(
            sources,
            vec![("a.rs".to_string(), vec![1]), ("a.rs".to_string(), vec![2])]
        );

        // array32 with a huge declared count and no entries: rejection happens
        // before allocation or element decoding.
        let declared_bomb = [0xdd, 0xff, 0xff, 0xff, 0xff];
        assert!(decode_ast_files(&declared_bomb, limits()).is_err());
    }

    #[test]
    fn rejects_per_source_and_aggregate_overflow() {
        let one_too_large = pack(vec![(
            "a.rs".to_string(),
            serde_bytes::ByteBuf::from(vec![0; 9]),
        )]);
        assert!(decode_ast_files(&one_too_large, limits()).is_err());

        let aggregate = pack(vec![
            ("a.rs".to_string(), serde_bytes::ByteBuf::from(vec![0; 7])),
            ("b.rs".to_string(), serde_bytes::ByteBuf::from(vec![0; 7])),
        ]);
        assert!(decode_ast_files(&aggregate, limits()).is_err());
    }
}
