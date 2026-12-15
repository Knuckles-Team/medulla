//! The shared MessagePack boundary of the agent hierarchy.
//!
//! The four agent layers -- component (L1), library entry (L2), graph (L3) and
//! template -- are published into the same owner file, with the same row
//! shape, under the same resource policy. Each of them had written that policy
//! out again: a private `MAX_AGENT_<LAYER>_ROW_BYTES`/`_ROW_ITEMS` pair and a
//! `medulla_types::msgpack::MsgpackLimits::new(..)` literal per decode site, twelve
//! sites in all, every one of them the same three numbers.
//!
//! Twelve copies of a bound are twelve places for it to drift, and a bound
//! that drifts silently is the interesting failure: a layer whose row limit
//! was quietly raised accepts a row its siblings would refuse, in the file
//! they share. So the bound lives here, once, and the layers ask for it.
//!
//! The committed DOMAIN RESULT is the same story in the write direction:
//! three of the four layers store one, and each had written out the same four
//! steps -- encode bounded, wrap as `RecordBytes`, take its digest, carry it
//! under the layer's own schema id.
//!
//! # What does NOT live here
//!
//! The per-layer `decode_*` readers stay with their record types. What each
//! layer adds over this function is the part that genuinely differs -- which
//! type is being decoded, what it is called in a refusal, and its own
//! `validate()` -- and that belongs beside the type, not in a module that
//! knows nothing about any of them.

/// Most bytes one agent-hierarchy row may occupy.
///
/// Sized for the largest legal row rather than the typical one: a graph shape
/// carries up to `MAX_NODES` nodes, each with its own pinned contracts, and a
/// template carries a complete base agent draft.
const MAX_AGENT_ROW_BYTES: usize = 16 * 1024 * 1024;
/// Most MessagePack items one agent-hierarchy row may contain.
const MAX_AGENT_ROW_ITEMS: usize = 200_000;

/// Most bytes one connector-pack row may occupy. A pack has no entry cap (MEDULLA-TYPED-PACKS-R023.1:
/// the craft-suite connector serves 9,852 tools), so its head, which carries the pack's whole
/// index, is read under a bound sized for the largest legal pack, not for an agent row.
const MAX_PACK_ROW_BYTES: usize = 256 * 1024 * 1024;
/// Most MessagePack items one connector-pack row may contain.
const MAX_PACK_ROW_ITEMS: usize = 16_000_000;

/// The decode policy every connector-pack row is read under (MEDULLA-TYPED-PACKS-R023.1).
const PACK_ROW_LIMITS: medulla_types::msgpack::MsgpackLimits =
    medulla_types::msgpack::MsgpackLimits::new(
        MAX_PACK_ROW_BYTES,
        MAX_PACK_ROW_ITEMS,
        medulla_types::msgpack::DEFAULT_MAX_DEPTH,
    );

/// The one decode policy every agent-hierarchy row is read under.
const AGENT_ROW_LIMITS: medulla_types::msgpack::MsgpackLimits =
    medulla_types::msgpack::MsgpackLimits::new(
        MAX_AGENT_ROW_BYTES,
        MAX_AGENT_ROW_ITEMS,
        medulla_types::msgpack::DEFAULT_MAX_DEPTH,
    );

/// Decode one agent-hierarchy row, bounded.
///
/// `what` names the row in the refusal -- "agent template row", "Agent Library
/// outbox event" -- because the decode error is deliberately opaque
/// (`MsgpackValidationError` reflects no parser internals), so the only thing
/// a caller can say about a bad row is which row it was.
///
/// Structural validation is NOT performed here: it is the decoded type's own
/// `validate()`, and which sub-record to validate differs per type (a
/// committed result validates the entry it carries, not itself). The layer
/// that names the type is the one that knows.
pub(super) fn decode<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    what: &str,
) -> Result<T, String> {
    medulla_types::msgpack::decode_bounded::<T>(bytes, AGENT_ROW_LIMITS)
        .map_err(|_| format!("{what} is invalid or exceeds resource limits"))
}

/// The longest decode reason a refusal carries.
const MAX_DECODE_REASON_BYTES: usize = 256;

/// Decode one agent-hierarchy row, bounded, keeping why it failed.
///
/// For a refusal that must say what changed shape (a removed field, an
/// unknown variant): the reason is the decoder's message, cut to
/// [`MAX_DECODE_REASON_BYTES`] on a character boundary.
pub(super) fn decode_with_reason<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
) -> Result<T, String> {
    decode_with_reason_under(bytes, AGENT_ROW_LIMITS)
}

/// [`decode_with_reason`] for a connector-pack row, under the pack bound (R023.1).
pub(super) fn decode_pack_with_reason<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
) -> Result<T, String> {
    decode_with_reason_under(bytes, PACK_ROW_LIMITS)
}

fn decode_with_reason_under<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
    limits: medulla_types::msgpack::MsgpackLimits,
) -> Result<T, String> {
    medulla_types::msgpack::validate_single_value(bytes, limits)
        .map_err(|_| "row is not one MessagePack value within its resource limits".to_string())?;
    rmp_serde::from_slice(bytes).map_err(|error| bounded_reason(&error.to_string()))
}

fn bounded_reason(reason: &str) -> String {
    let mut end = reason.len().min(MAX_DECODE_REASON_BYTES);
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    reason[..end].to_string()
}

/// Decode one agent-hierarchy row, bounded, surrendering the decode error.
///
/// For the one caller that must distinguish "this row is not a `T`" from "this
/// row is unreadable": `record_result` falls back to a v6 row shape when the
/// current one does not parse, and a `String` refusal there would discard the
/// distinction the fallback turns on.
pub fn try_decode<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
) -> Result<T, medulla_types::msgpack::MsgpackValidationError> {
    medulla_types::msgpack::decode_bounded::<T>(bytes, AGENT_ROW_LIMITS)
}

/// [`try_decode`] for a connector-pack row, under the pack bound (MEDULLA-TYPED-PACKS-R023.1).
pub fn try_decode_pack<T: serde::de::DeserializeOwned>(
    bytes: &[u8],
) -> Result<T, medulla_types::msgpack::MsgpackValidationError> {
    medulla_types::msgpack::decode_bounded::<T>(bytes, PACK_ROW_LIMITS)
}

/// Wrap one layer's committed result as the `MutationResult` its receipt
/// carries.
///
/// Identical in every layer that stores one, because a domain result is the
/// same thing at each: the committed result encoded under
/// [`medulla_storage_recovery::codec::encode_bounded`], carried by the layer's own schema id with
/// its own payload digest beside it. Only `schema_id` and the label differ,
/// and the label only so a refusal names the layer.
pub(super) fn domain_result<T: serde::Serialize>(
    result: &T,
    schema_id: &str,
    what: &str,
) -> Result<medulla_mutation_types::mutation::MutationResult, String> {
    let payload = medulla_storage_recovery::codec::encode_bounded(
        result,
        &format!("{what} domain result payload"),
    )?;
    let payload = medulla_types_contract::contract::RecordBytes::new(payload)?;
    Ok(
        medulla_mutation_types::mutation::MutationResult::DomainResult {
            schema_id: medulla_types_contract::contract::SchemaId::new(schema_id)?,
            payload_digest: payload.digest()?,
            payload,
        },
    )
}

#[cfg(test)]
mod pack_row_bound_tests {
    use super::*;

    // spec: MEDULLA-TYPED-PACKS-R023.1
    #[test]
    fn a_pack_row_past_the_agent_row_item_bound_decodes_under_the_pack_bound() {
        // A pack has no entry cap: a head carrying a ten-thousand-entry index holds more
        // MessagePack items than any agent row may.
        let items: Vec<u32> = (0..(MAX_AGENT_ROW_ITEMS as u32 + 1_000)).collect();
        let bytes = rmp_serde::to_vec(&items).expect("encode");
        assert!(decode_with_reason::<Vec<u32>>(&bytes).is_err());
        assert_eq!(
            decode_pack_with_reason::<Vec<u32>>(&bytes).expect("pack bound"),
            items
        );
        assert!(try_decode_pack::<Vec<u32>>(&bytes).is_ok());
    }
}
