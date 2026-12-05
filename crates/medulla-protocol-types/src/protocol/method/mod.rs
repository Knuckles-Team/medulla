#[cfg(any(feature = "mining", feature = "ml-pipeline"))]
use super::support_00::default_true;
#[cfg(feature = "mining")]
use super::support_00::{
    default_arima_d, default_arima_p, default_bucket_precision, default_confidence,
    default_damping, default_decay, default_eps, default_horizon, default_hw_alpha,
    default_hw_beta, default_hw_gamma, default_k, default_lda_alpha, default_lda_beta,
    default_lof_k, default_match_threshold, default_max_hops, default_max_iter,
    default_max_subgraph_edges, default_min_pts, default_n_trees, default_nu, default_resolution,
    default_risk_tolerance, default_sample_size, default_text_iterations, default_top_n,
    default_topic_k,
};
// MEDULLA-CONTRACT-R076.3 row 8: support_01 moved down with the result
// contract; the method registry's serde defaults reach it through the edge.
use super::*;
#[cfg(feature = "graphlearn")]
use medulla_protocol_types_result_contract::support_01::default_gl_top_k;
#[cfg(feature = "mining")]
use medulla_protocol_types_result_contract::support_01::{
    default_class_epochs, default_class_lr, default_knn_k, default_n_components, default_nb_alpha,
    default_reduce_epochs, default_svc_c, default_tsne_lr, default_tsne_perplexity,
    default_umap_min_dist, default_umap_neighbors,
};
// MEDULLA-CONTRACT-R076.3 row 8: the Method variant field types below moved
// with the support types; the chunk macros expand in this module, so the
// names stay in scope here.
use medulla_protocol_types_result_contract::support_04::{ChannelType, GraphType};
// The support partitions moved down with the result contract; the chunk macros
// reference their types, so the moved names stay in scope here through the
// dependency edge (globs mirror the origin's former `pub use support_0X::*`
// re-exports, feature gate for feature).
use medulla_protocol_types_result_contract::support_01::*;
#[cfg(feature = "query")]
use medulla_protocol_types_result_contract::support_02::*;
#[cfg(feature = "epistemic")]
use medulla_protocol_types_result_contract::support_03::*;
use medulla_protocol_types_result_contract::support_04::*;

/// serde default page size of [`Method::ListWorkItemTransitions`]
/// (MEDULLA-DURABLE-KERNEL-R028.2.1). It lives here, not in the feature-gated `support_00`,
/// because the method it serves is not feature-gated.
fn default_transition_page() -> u32 {
    medulla_work_types_orchestration::work_item_read::DEFAULT_TRANSITION_PAGE
}

mod carrier;
#[cfg(test)]
pub(crate) use carrier::tests as carrier_fixtures;
mod families;
pub use carrier::{CarrierRefusal, CARRIER_REFUSAL_CODE, ENGINE_INTERNAL_CODE};
pub use families::MethodWriteFamily;
mod method_00;
mod method_01;
mod method_02;
mod method_03;
mod method_04;
mod method_05;
mod method_06;
mod method_07;
mod method_08;
mod method_09;
mod method_10;
mod method_11;
mod method_finish;
mod method_step;
mod writeback;

pub(crate) use method_00::__eg_method_chunk_0;
pub(crate) use method_01::__eg_method_chunk_1;
pub(crate) use method_02::__eg_method_chunk_2;
pub(crate) use method_03::__eg_method_chunk_3;
pub(crate) use method_04::__eg_method_chunk_4;
pub(crate) use method_05::__eg_method_chunk_5;
pub(crate) use method_06::__eg_method_chunk_6;
pub(crate) use method_07::__eg_method_chunk_7;
pub(crate) use method_08::__eg_method_chunk_8;
pub(crate) use method_09::__eg_method_chunk_9;
pub(crate) use method_10::__eg_method_chunk_10;
pub(crate) use method_11::__eg_method_chunk_11;
pub(crate) use method_finish::__eg_method_finish;
pub(crate) use method_step::__eg_method_step;

__eg_method_chunk_0!();

/// `Method`'s schema is the union of its chunk mirrors' variant schemas (see `method_step`); the
/// derive on `Method` delegates to this type, so no function holds every variant's schema.
#[cfg(feature = "contract-schema")]
pub struct MethodSchemaUnion;

#[cfg(feature = "contract-schema")]
impl schemars::JsonSchema for MethodSchemaUnion {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Method".into()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        concat!(module_path!(), "::Method").into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let mut variants: Vec<serde_json::Value> = Vec::new();
        for chunk in schema_chunks() {
            let schema = chunk(generator);
            let alternatives = ["oneOf", "anyOf"]
                .into_iter()
                .find_map(|key| schema.get(key).and_then(serde_json::Value::as_array));
            variants.extend(alternatives.into_iter().flatten().cloned());
        }
        schemars::json_schema!({
            "description": "All operations supported by the service.",
            "oneOf": variants,
        })
    }
}

/// One non-inlined schema function per chunk, so no frame holds more than one chunk's variants.
#[cfg(feature = "contract-schema")]
fn schema_chunks() -> [fn(&mut schemars::SchemaGenerator) -> schemars::Schema; 12] {
    [
        <MethodSchemaChunk0 as schemars::JsonSchema>::json_schema,
        <MethodSchemaChunk1 as schemars::JsonSchema>::json_schema,
        <MethodSchemaChunk2 as schemars::JsonSchema>::json_schema,
        <MethodSchemaChunk3 as schemars::JsonSchema>::json_schema,
        <MethodSchemaChunk4 as schemars::JsonSchema>::json_schema,
        <MethodSchemaChunk5 as schemars::JsonSchema>::json_schema,
        <MethodSchemaChunk6 as schemars::JsonSchema>::json_schema,
        <MethodSchemaChunk7 as schemars::JsonSchema>::json_schema,
        <MethodSchemaChunk8 as schemars::JsonSchema>::json_schema,
        <MethodSchemaChunk9 as schemars::JsonSchema>::json_schema,
        <MethodSchemaChunk10 as schemars::JsonSchema>::json_schema,
        <MethodSchemaChunk11 as schemars::JsonSchema>::json_schema,
    ]
}
impl Method {
    /// Every variant name compiled into this build, in declaration order. The
    /// method-policy registry is checked against this list instead of a
    /// hand-kept variant count (feature-gated variants follow the build).
    pub fn variant_names() -> &'static [&'static str] {
        <Self as strum::VariantNames>::VARIANTS
    }

    /// The wire tag name for this variant (e.g. `"Ping"`, `"AddNode"`) -- the
    /// adjacently-tagged `"method"` field serde writes
    /// (`#[serde(tag = "method", content = "params")]`). Used by the v1
    /// signed-envelope path (CONCEPT:MEDULLA-KG.security.signed-request-envelope) to bind the
    /// operation name into the signature. No variant renames itself, so the tag is the variant
    /// name, which the `IntoStaticStr` derive reads without serializing the method: serializing
    /// holds every variant's arm in one stack frame (hundreds of kilobytes at opt-level 0).
    pub fn tag_name(&self) -> String {
        let name: &'static str = self.into();
        name.to_string()
    }

    /// Deterministic byte encoding of this method (tag + params) for the v1
    /// envelope's body-hash binding (CONCEPT:MEDULLA-KG.security.signed-request-envelope). Reuses
    /// the SAME named-map MessagePack encoder the wire transport already uses
    /// (`rmp_serde::to_vec_named`) so the bytes are stable across the process
    /// (field order is the struct's declared order) without a bespoke
    /// canonicalizer. Hashing this (rather than transmitting a client-supplied
    /// hash) means the verifier NEVER trusts an attacker-stated body hash — it
    /// always recomputes it from the actual `method` that rode the wire.
    ///
    /// The encoder writes into an owned `Vec<u8>` with the named-struct
    /// configuration, which gives exactly the bytes `rmp_serde::to_vec_named`
    /// gives. That writer has the same type as the buffer the encoder uses for
    /// a sequence or map of unknown length, which lets the method-codec module
    /// share more of its two `Serialize` copies (MEDULLA-CONTRACT-R006).
    pub fn canonical_body_bytes(&self) -> Vec<u8> {
        let mut serializer = rmp_serde::Serializer::new(Vec::new()).with_struct_map();
        match serde::Serialize::serialize(self, &mut serializer) {
            Ok(()) => serializer.into_inner(),
            Err(_) => Vec::new(),
        }
    }

    /// [`Self::canonical_body_bytes`] of the `Method` one MessagePack request
    /// frame carries, decoded exactly as the transport decodes a frame
    /// (`rmp_serde::from_slice::<Request>`). A client that signs this value
    /// signs precisely what the server re-derives for the `eg2.` MAC, for every
    /// method, without restating field order, defaults, map ordering or
    /// float/byte widths. The frame's `auth_token` does not affect the result.
    pub fn canonical_body_of_request_frame(frame: &[u8]) -> Result<Vec<u8>, String> {
        let request: Request = rmp_serde::from_slice(frame).map_err(|error| {
            format!("request frame does not decode as a typed Request: {error}")
        })?;
        let body = request.method.canonical_body_bytes();
        if body.is_empty() {
            return Err("typed Method re-serialization failed".to_string());
        }
        Ok(body)
    }
}

#[cfg(test)]
mod canonical_frame_tests {
    use super::*;

    fn frame(params: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&serde_json::json!({
            "params": params,
            "method": "CancelRequest",
            "agent_id": null,
            "auth_token": "eg2.ignored",
            "graph": "g",
            "id": 1,
        }))
        .expect("a JSON frame encodes")
    }

    #[test]
    fn a_frame_yields_the_body_its_typed_method_re_serializes() {
        let expected = Method::CancelRequest { target_req_id: 7 }.canonical_body_bytes();
        let body = Method::canonical_body_of_request_frame(&frame(
            serde_json::json!({"target_req_id": 7}),
        ));
        assert_eq!(body, Ok(expected));
    }

    #[test]
    fn a_frame_the_transport_cannot_decode_is_refused() {
        let refused = Method::canonical_body_of_request_frame(&frame(
            serde_json::json!({"target_req_id": "seven"}),
        ));
        assert!(
            refused.is_err(),
            "an undecodable frame has no canonical body"
        );
    }

    /// The owned-writer encoder must give exactly the bytes of
    /// `rmp_serde::to_vec_named`, including nested maps and sequences.
    #[test]
    fn the_canonical_body_is_the_named_messagepack_encoding() {
        let methods = [
            Method::CancelRequest { target_req_id: 7 },
            Method::StoredQueryCall {
                name: "q".to_string(),
                version: Some(2),
                args: [
                    ("b".to_string(), serde_json::json!([1, "x", {"k": 1.5}])),
                    ("a".to_string(), serde_json::json!(null)),
                ]
                .into_iter()
                .collect(),
            },
        ];
        for method in methods {
            let expected = rmp_serde::to_vec_named(&method).expect("the method encodes");
            assert_eq!(method.canonical_body_bytes(), expected, "{method:?}");
        }
    }

    /// The tag name is the `"method"` field serde writes, for a unit, a struct and a
    /// boxed-request variant alike.
    #[test]
    fn the_tag_name_is_the_serialized_method_tag() {
        let methods = [
            Method::CancelRequest { target_req_id: 7 },
            Method::StoredQueryCall {
                name: "q".to_string(),
                version: None,
                args: Default::default(),
            },
        ];
        for method in methods {
            let written = serde_json::to_value(&method).expect("the method serializes");
            assert_eq!(
                Some(method.tag_name().as_str()),
                written.get("method").and_then(|m| m.as_str()),
                "{method:?}"
            );
        }
    }
}
