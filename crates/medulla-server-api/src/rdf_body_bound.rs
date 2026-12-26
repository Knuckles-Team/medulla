//! The bound one inline RDF body may hold and the one message every entry refuses with
//! (MEDULLA-FEDERATED-QUERY-R747.4).
//!
//! `AddTriples`, a `ShaclValidate` with inline data, an `ApplyMutation` graph write and the
//! graph-store write take their body inline. A body over [`inline_body_limit_bytes`] refuses
//! `RDF_BODY_TOO_LARGE` before it is parsed, naming the limit in bytes, the request kind and
//! the alternative: staged chunks for a write, stored graph names for a validation.

/// The alternative a refused write names.
pub const STAGE_ALTERNATIVE: &str = "use RdfStageChunk";

/// The alternative a refused validation names.
pub const STORED_ALTERNATIVE: &str = "use stored graph names";

/// The most bytes one inline RDF body may hold: the bytes of one stage chunk
/// (knob `rdf_stage_chunk_max_bytes`).
pub fn inline_body_limit_bytes() -> u64 {
    medulla_server_request_context::knob_config::knobs().rdf_stage_chunk_max_bytes
}

/// The refusal of `kind`'s body of `bytes` bytes: the one builder the four entries share.
pub fn oversized_body_refusal(kind: &str, bytes: usize, limit: u64, alternative: &str) -> String {
    format!(
        "{}: the {kind} body holds {bytes} bytes and the limit is {limit} bytes \
         (knob rdf_stage_chunk_max_bytes); {alternative}",
        medulla_method_contract::contract::ServerErrorCode::RdfBodyTooLarge.as_str()
    )
}

/// Refuse `kind`'s inline body when it passes the bound.
pub fn check_inline_body(kind: &str, bytes: usize, alternative: &str) -> Result<(), String> {
    let limit = inline_body_limit_bytes();
    if bytes as u64 > limit {
        return Err(oversized_body_refusal(kind, bytes, limit, alternative));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R747.4
    #[test]
    fn the_message_names_the_code_the_limit_the_kind_and_the_alternative() {
        let limit = inline_body_limit_bytes();
        let over = usize::try_from(limit).unwrap() + 1;
        let message = check_inline_body("AddTriples", over, STAGE_ALTERNATIVE).unwrap_err();
        assert!(message.starts_with("RDF_BODY_TOO_LARGE"), "{message}");
        assert!(message.contains(&limit.to_string()), "{message}");
        assert!(message.contains("AddTriples"), "{message}");
        assert!(message.contains("use RdfStageChunk"), "{message}");
        assert!(check_inline_body("ShaclValidate", over, STORED_ALTERNATIVE)
            .unwrap_err()
            .contains("use stored graph names"));
        assert!(check_inline_body("AddTriples", over - 1, STAGE_ALTERNATIVE).is_ok());
    }
}
