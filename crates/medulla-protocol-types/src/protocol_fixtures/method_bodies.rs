//! Samples and request frames for the `eg2.` method-body vectors
//! (`contract/fixtures/method_body_vectors.json`, rendered by `gen_contract`).
//!
//! A vector pairs the request a client sends with the canonical body the server
//! re-derives from it (`Method::canonical_body_of_request_frame`). Python replays
//! every vector through its own signer, so a client that restates field order,
//! defaults or widths instead of delegating to medulla-types fails by name.

use crate::protocol::{Method, Request};

/// Typed samples beside the schema-synthesized ones: every contract-wave
/// surface, plus the methods whose request validates its own semantics while
/// decoding, which a schema-minimal sample therefore cannot satisfy.
pub fn typed_samples() -> Vec<(&'static str, Method)> {
    let mut samples = super::contract_wave::contract_wave_samples();
    samples.push(("Decide.harness_config", harness_config_sample()));
    samples.push((
        "ApplyChangeEnvelope",
        Method::ApplyChangeEnvelope {
            envelope: Box::new(super::change_envelope::minimal_envelope()),
        },
    ));
    samples.push((
        "SourceIngest",
        Method::SourceIngest {
            request: Box::new(medulla_source_types_machine::source_ingestion::fixtures::request()),
            full: true,
        },
    ));
    #[cfg(feature = "query")]
    samples.push(("SqlSourceBatch", sql_source_batch()));
    // A two-level tagged op (`family` + `op`): a schema-minimal sample
    // cannot pick a consistent pair, so the vector carries a real one.
    samples.push((
        "Identity",
        Method::Identity {
            op: medulla_identity_core_types::identity::IdentityOp::Config(
                medulla_identity_core_types::identity::ConfigOp::Get,
            ),
            stamp: None,
        },
    ));
    // The append boundary parses `status` with `AuditStatus::parse` and demands
    // a declared audit class (MEDULLA-DURABLE-KERNEL-R874.12), rules no schema
    // states: the schema-minimal sample carries "" for both and the served
    // mirror refuses it (MEDULLA-DURABLE-KERNEL-R875.6). The typed sample
    // carries the reservation word and a declared class, so the vector is a
    // request the engine itself accepts. The variant is `security`-gated, so
    // the sample and its push are gated with it: a build without the feature
    // has no `AuditAppend` to sample.
    #[cfg(feature = "security")]
    samples.push(("AuditAppend", audit_append_sample()));
    // `ApproveEntityLink` carries two `EntityRef`s whose `application` is an
    // `AttachedApplication`: the decoder validates the name (a lowercase-first
    // 1..=64 character string) while decoding, a rule no schema states, so the
    // schema-minimal sample's "" — repaired only as far as "1" — is refused at
    // the first entity reference. The typed sample carries two valid names, so
    // the vector is a request the engine itself accepts (MEDULLA-CONTRACT-R001.3).
    samples.push(("ApproveEntityLink", approve_entity_link_sample()));
    samples
}

/// The minimal `ApproveEntityLink` the approval boundary accepts: two entity
/// references whose application names are valid `AttachedApplication` names, so
/// the request survives the decode-time name rule a schema-minimal sample fails.
fn approve_entity_link_sample() -> Method {
    use medulla_catalog_source_types::entity_link_proposal::{AttachedApplication, EntityRef};
    Method::ApproveEntityLink {
        left: EntityRef {
            application: AttachedApplication::new("app-a").expect("a valid application name"),
            entity_id: "entity-1".into(),
        },
        right: EntityRef {
            application: AttachedApplication::new("app-b").expect("a valid application name"),
            entity_id: "entity-2".into(),
        },
    }
}

/// The minimal `AuditAppend` the append boundary accepts: the reservation
/// status, a declared audit class and a 64-hex parameter digest.
#[cfg(feature = "security")]
fn audit_append_sample() -> Method {
    Method::AuditAppend {
        op: "graph.nodes.write".into(),
        surface: "http".into(),
        params_sha256: "0".repeat(64),
        status: "reserved".into(),
        request_id: "request-1".into(),
        audit_class: "event".into(),
        subject_iri: None,
        policy_iri: None,
        evidence: std::collections::BTreeMap::new(),
    }
}

/// A typed harness question exercises the shared client codec's new enum value.
fn harness_config_sample() -> Method {
    use medulla_types_contract::contract::BoundedVec;
    use {
        medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind,
        medulla_decision_types::decision::statistical::TypedParam,
        medulla_decision_types::decision::statistical::TypedValue,
    };

    let mut request =
        medulla_decision_run_types::decision_fixtures::contract_statistical::decide_request();
    request.question.kind = QuestionKind::HarnessConfig;
    request.question.question_id = "harness.configuration".into();
    request.head = None;
    request.params = BoundedVec::new(vec![
        TypedParam {
            name: "expected_trajectory_tokens".into(),
            value: TypedValue::Int(2048),
        },
        TypedParam {
            name: "model_profile_ref".into(),
            value: TypedValue::Iri("eg:model/example".into()),
        },
        TypedParam {
            name: "priority".into(),
            value: TypedValue::Text("interactive".into()),
        },
        TypedParam {
            name: "task_class".into(),
            value: TypedValue::Iri("eg:task/research".into()),
        },
        TypedParam {
            name: "usable_context_budget_tokens".into(),
            value: TypedValue::Int(4096),
        },
    ])
    .expect("five harness inputs fit the parameter bound");
    Method::Decide {
        request: Box::new(request),
    }
}

#[cfg(feature = "query")]
fn sql_source_batch() -> Method {
    use super::sql_source::{batch, SqlSourceTarget};
    use medulla_protocol_types_result_contract::storage_wire::{
        SqlSourceBatchRequest, SqlSourceCell,
    };
    use medulla_types_contract::contract::Digest256;

    let target = SqlSourceTarget {
        table: "issues",
        columns: &["id", "done"],
        schema_version: 1,
        schema_digest: Digest256::from_bytes([3; 32]),
    };
    let rows = vec![vec![SqlSourceCell::Int(1), SqlSourceCell::Bool(false)]];
    Method::SqlSourceBatch {
        batch: SqlSourceBatchRequest::new(batch(&target, rows))
            .expect("the shared SQL source fixture is a valid batch"),
    }
}

/// A `{"method", "params"?}` JSON request as the MessagePack a client sends.
pub fn json_request_bytes(request: &serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(request).expect("a JSON request encodes")
}

/// The request frame for a `{"method", "params"?}` JSON request.
pub fn json_request_frame(request: &serde_json::Value) -> Vec<u8> {
    let mut frame = request
        .as_object()
        .cloned()
        .expect("a method request is a JSON object");
    // The frame fields the transport decodes beside the flattened `Method`.
    let fields = [
        ("id", serde_json::json!(0)),
        ("graph", serde_json::json!("")),
        ("auth_token", serde_json::json!("")),
        ("agent_id", serde_json::Value::Null),
    ];
    for (field, value) in fields {
        frame.insert(field.to_string(), value);
    }
    json_request_bytes(&serde_json::Value::Object(frame))
}

/// The request frame for a typed method.
pub fn typed_request_frame(method: Method) -> Vec<u8> {
    let request = Request {
        id: 0,
        graph: String::new(),
        auth_token: String::new(),
        agent_id: None,
        method,
        trace_id: None,
    };
    rmp_serde::to_vec_named(&request).expect("a typed request frame encodes")
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R874.12, MEDULLA-DURABLE-KERNEL-R875.6
    #[cfg(feature = "security")]
    #[test]
    fn the_audit_append_sample_satisfies_the_append_boundary() {
        let Method::AuditAppend {
            status,
            audit_class,
            params_sha256,
            ..
        } = audit_append_sample()
        else {
            panic!("the sample is an append");
        };
        // The boundary parses the status word and demands a declared class.
        assert_eq!(status, "reserved");
        assert_eq!(audit_class, "event");
        assert_eq!(params_sha256.len(), 64);
        assert!(params_sha256.bytes().all(|b| b.is_ascii_hexdigit()));
        // The sample serializes back to the same words: the vector the wire
        // gate round-trips carries them.
        let value = serde_json::to_value(audit_append_sample()).expect("it serializes");
        assert_eq!(value["params"]["status"], "reserved");
        assert_eq!(value["params"]["audit_class"], "event");
    }
}
