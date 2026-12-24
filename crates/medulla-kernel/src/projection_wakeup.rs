//! Feature-independent encoding of the mutation projection wake-up.
//!
//! The redb retry ledger and the socket batch producer must derive identical
//! outbox bytes even when either `redb` or `server` is compiled alone. Keep
//! this pure module above both feature-gated owners.

use std::borrow::Cow;

use crate::mutation_batch::{without_node_transaction_time, MutationOperation};
use crate::protocol::Method;
use medulla_mutation_types::mutation_scope::{DurabilityDomain, MutationSurface};
use medulla_protocol_types_result_contract::canonical_msgpack::canonical_msgpack;
use sha2::{Digest, Sha256};

/// The bytes `operations_sha256` covers: the operations as MessagePack of their canonical value
/// (every object sorted at every depth, also in the `serde_json::Value` fields the methods
/// embed). The one encoding of both wake-up shapes.
///
/// The engine-assigned `tx_from` of a written node is left out (MEDULLA-DURABLE-KERNEL-R078.1):
/// the notice rides the batch's payload digest, so it is the same on every attempt, and a
/// consumer that checks it against the committed operations finds the same bytes.
pub fn canonical_operations_bytes(operations: &[MutationOperation]) -> Result<Vec<u8>, String> {
    /// A [`MutationOperation`] whose method is borrowed where nothing is left out.
    #[derive(serde::Serialize)]
    struct Operation<'a> {
        ordinal: u32,
        surface: &'a MutationSurface,
        domain: &'a DurabilityDomain,
        method: Cow<'a, Method>,
    }
    let content = operations
        .iter()
        .map(|operation| {
            Ok(Operation {
                ordinal: operation.ordinal,
                surface: &operation.surface,
                domain: &operation.domain,
                method: without_node_transaction_time(&operation.method)?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    canonical_msgpack(&content)
}

/// Encode the ordinary digest-only projection notice.
pub fn projection_summary_for_operations(
    operations: &[MutationOperation],
) -> Result<Vec<u8>, String> {
    let encoded_operations = canonical_operations_bytes(operations)?;
    rmp_serde::to_vec_named(&serde_json::json!({
        "schema": "epistemic.mutation.projection.v1",
        "operations": operations.len(),
        "operations_sha256": hex::encode(Sha256::digest(&encoded_operations)),
    }))
    .map_err(|e| e.to_string())
}

/// Encode the exact feature-aware payload used in both outbox production and
/// native retry comparison. The typed wake-up stays behind its own feature.
pub fn projection_payload_for_operations(
    operations: &[MutationOperation],
) -> Result<Vec<u8>, String> {
    #[cfg(feature = "epistemic-tms")]
    {
        let encoded_operations = canonical_operations_bytes(operations)?;
        let methods = operations
            .iter()
            .map(|operation| operation.method.clone())
            .collect::<Vec<_>>();
        let wakeup = medulla_epistemic::ReasoningProjectionWakeup::bounded(
            operations.len(),
            hex::encode(Sha256::digest(encoded_operations)),
            medulla_epistemic::ReasoningProjectionWakeup::events_for_methods(&methods),
        )?;
        rmp_serde::to_vec_named(&wakeup).map_err(|error| error.to_string())
    }

    #[cfg(not(feature = "epistemic-tms"))]
    {
        projection_summary_for_operations(operations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The producer digests an attempt's operations; the consumer digests the committed ones.
    // spec: MEDULLA-DURABLE-KERNEL-R078.1
    #[test]
    fn the_engine_transaction_time_of_a_node_is_not_in_the_notice() {
        let write = |properties: serde_json::Value| {
            vec![MutationOperation {
                ordinal: 0,
                surface: medulla_mutation_types::mutation_scope::MutationSurface::Graph,
                domain: medulla_mutation_types::mutation_scope::DurabilityDomain::GraphRows,
                method: crate::protocol::Method::AddNode {
                    node_id: "n".into(),
                    properties_msgpack: rmp_serde::to_vec_named(&properties).unwrap(),
                },
            }]
        };
        let first = write(serde_json::json!({"type": "Doc", "tx_from": 1}));
        let retry = write(serde_json::json!({"type": "Doc", "tx_from": 2}));
        let other = write(serde_json::json!({"type": "Note", "tx_from": 1}));
        let bytes = |operations: &[MutationOperation]| canonical_operations_bytes(operations);
        assert_eq!(bytes(&first).unwrap(), bytes(&retry).unwrap());
        assert_ne!(bytes(&first).unwrap(), bytes(&other).unwrap());
    }

    /// A store holds notices whose digest covers the encoded value tree of the operations.
    // spec: MEDULLA-DURABLE-KERNEL-R070
    #[test]
    fn the_operation_bytes_equal_the_encoded_value_tree() {
        let blob = |value: serde_json::Value| rmp_serde::to_vec_named(&value).unwrap();
        let nested = blob(serde_json::json!({
            "z": {"y": [-1, 127, 128, 300, -40_000, 1.5, null], "a": "\u{e9}"},
            "b": true,
        }));
        let methods = [
            Method::AddNode {
                node_id: "n".into(),
                properties_msgpack: nested.clone(),
            },
            Method::AddEdge {
                source_id: "n".into(),
                target_id: "m".into(),
                properties_msgpack: (0..=255).collect(),
            },
            Method::CompareAndSetNodeFields {
                node_id: "n".into(),
                conditions_msgpack: blob(serde_json::json!({})),
                updates_msgpack: nested,
            },
            Method::ApplyMutation {
                event_type: "sparql_update".into(),
                query: "INSERT DATA { }".into(),
                idempotency_key: Some("k".into()),
            },
        ];
        let operations: Vec<_> = (126..)
            .zip(methods)
            .map(|(ordinal, method)| MutationOperation {
                ordinal,
                surface: MutationSurface::Graph,
                domain: DurabilityDomain::GraphRows,
                method,
            })
            .collect();
        let tree = medulla_types_contract::contract::canonical_value_of(&operations).unwrap();
        assert_eq!(
            canonical_operations_bytes(&operations).unwrap(),
            rmp_serde::to_vec_named(&tree).unwrap()
        );
    }

    #[test]
    fn empty_operations_have_the_same_feature_selected_projection_contract() {
        let operations = Vec::<MutationOperation>::new();
        let encoded = canonical_operations_bytes(&operations).unwrap();
        let expected_digest = hex::encode(Sha256::digest(&encoded));
        let payload = projection_payload_for_operations(&operations).unwrap();
        #[cfg(feature = "epistemic-tms")]
        {
            let notice: medulla_epistemic::ReasoningProjectionWakeup =
                rmp_serde::from_slice(&payload).unwrap();
            assert_eq!(notice.operation_count, 0);
            assert_eq!(notice.operations_sha256, expected_digest);
            assert!(notice.events.is_empty());
        }
        #[cfg(not(feature = "epistemic-tms"))]
        {
            let notice: serde_json::Value = rmp_serde::from_slice(&payload).unwrap();
            assert_eq!(notice["schema"], "epistemic.mutation.projection.v1");
            assert_eq!(notice["operations"], 0);
            assert_eq!(notice["operations_sha256"], expected_digest);
        }
    }
}
