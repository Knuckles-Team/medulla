use medulla_protocol_types::change_envelope::validate_msgpack_privacy_for_test as validate_msgpack_privacy;
use medulla_protocol_types::change_envelope::*;
use medulla_protocol_types::protocol_fixtures::change_envelope::minimal_envelope;
use medulla_protocol_types_result_contract::change_envelope::{
    BlobReference, ChangeCursor, ContentVersionPosition, CursorPosition, EvidenceRecord,
    FeatureRecord, LineageRecord,
};
// Items moved to the result-contract child with the code; tests re-point there.
use medulla_protocol_types_result_contract::change_envelope::{
    compare_cursor_positions, MaterialOperation,
};

#[test]
fn cursor_never_lexically_orders_opaque_values() {
    let previous = CursorPosition::Opaque {
        cursor_type: "page_token_v2".into(),
        value: "cursor-9".into(),
    };
    let next = CursorPosition::Opaque {
        cursor_type: "page_token_v2".into(),
        value: "cursor-10".into(),
    };
    assert_eq!(compare_cursor_positions(&next, &previous), None);
    assert!(next.advances(&previous));
}

#[test]
fn privacy_scan_rejects_machine_paths() {
    let bytes = rmp_serde::to_vec_named(&serde_json::json!({"path": "/home/person/file"})).unwrap();
    assert!(validate_msgpack_privacy(&bytes).is_err());
}

#[test]
fn privacy_scan_rejects_declared_messagepack_allocation_bombs() {
    assert!(validate_msgpack_privacy(&[0xdd, 0xff, 0xff, 0xff, 0xff]).is_err());
}

/// The operation envelope of the fixture batch, on its own graph scope.
/// Re-mint the fixture's envelope over its CURRENT body.
///
/// These cases change the batch's operations or outbox to plant a privacy
/// violation, which is what a PRODUCER compiling that content would have
/// produced -- so the envelope has to describe it, exactly as
/// `finish_batch` would. Without this they would fail on the envelope
/// coverage check and never reach the privacy scanner they exist to test.
fn reseal(envelope: &mut ChangeEnvelope) {
    envelope
        .mutation
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .expect("a fixture batch reseals its envelope over its final body");
}

/// `envelope` with its one operation replaced by `method`, resealed.
fn carrying(method: medulla_protocol_types::protocol::Method) -> ChangeEnvelope {
    let mut envelope = minimal_envelope();
    envelope.mutation.operations[0].method = method;
    reseal(&mut envelope);
    envelope
}

#[test]
fn an_envelope_refuses_internal_and_native_kernel_inner_methods() {
    use crate::carrier_tests::{control_lease_issue, policy_store};
    let refused = carrying(policy_store()).validate().unwrap_err();
    assert!(
        refused.starts_with("CARRIER_INNER_METHOD_REFUSED: operation 0: PolicyEvolutionStore"),
        "{refused}"
    );
    let refused = carrying(control_lease_issue()).validate().unwrap_err();
    assert!(
        refused.starts_with("CARRIER_INNER_METHOD_REFUSED: operation 0: IssueControlLease"),
        "{refused}"
    );
    // A normal wire graph write still rides the carrier.
    minimal_envelope().validate().unwrap();
}

#[test]
fn commit_seq_defaults_absent_and_is_valid() {
    let envelope = minimal_envelope();
    envelope.validate().unwrap();
    assert!(envelope.commit_seq.is_none());
    assert!(envelope.commit_descriptor_ref.is_none());
    // Additive field: an encoding predating GOC-03 (no key present at all)
    // still decodes because of `#[serde(default)]`.
    let mut json = serde_json::to_value(&envelope).unwrap();
    let obj = json.as_object_mut().unwrap();
    assert!(
        !obj.contains_key("commit_seq"),
        "an absent commit_seq must not be serialized (skip_serializing_if)"
    );
    obj.remove("commit_seq");
    obj.remove("commit_descriptor_ref");
    let decoded: ChangeEnvelope = serde_json::from_value(json).unwrap();
    assert_eq!(decoded.commit_seq, None);
}

#[test]
fn commit_seq_and_descriptor_ref_must_be_set_together() {
    let mut only_seq = minimal_envelope();
    only_seq.commit_seq = Some(5);
    only_seq.commit_descriptor_ref = None;
    assert!(only_seq.validate().unwrap_err().contains("set together"));

    let mut only_ref = minimal_envelope();
    only_ref.commit_seq = None;
    only_ref.commit_descriptor_ref = Some("commit-1".into());
    assert!(only_ref.validate().unwrap_err().contains("set together"));

    let mut zero_seq = minimal_envelope();
    zero_seq.commit_seq = Some(0);
    zero_seq.commit_descriptor_ref = Some("commit-1".into());
    assert!(zero_seq.validate().unwrap_err().contains("non-zero"));

    let mut both = minimal_envelope();
    both.commit_seq = Some(5);
    both.commit_descriptor_ref = Some("commit-1".into());
    both.validate().unwrap();
}

// CXA-MEDULLA-03 characterization: `validate()` (CCN 90) pins every branch group
// below against the UNMODIFIED function ahead of decomposing it into named
// helpers. `minimal_envelope()` is a valid baseline, so each test mutates
// exactly one field/collection to trip exactly one Err branch, proving the
// assertion actually depends on that branch (each was confirmed to FAIL
// against a deliberately broken helper during the refactor step, not just
// shown green here).

#[test]
fn schema_version_mismatch_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.schema_version = CHANGE_ENVELOPE_VERSION + 1;
    let err = envelope.validate().unwrap_err();
    assert!(
        err.contains("unsupported ChangeEnvelope version"),
        "got: {err}"
    );
}

#[test]
fn empty_envelope_id_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.envelope_id = String::new();
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("envelope_id must not be empty"), "got: {err}");
}

// v0 built a `ChangeEnvelope` with a free-form `mutation.tenant: String`
// set to unsafe text and asserted `validate()` rejected it via
// `validate_safe_text`'s persistence-privacy scan. In v1 the tenant lives
// inside `MutationScopeIdentity`, whose `ScopeTenantId` is a validated newtype
// constructible only through `ScopeTenantId::new`, which returns `Result` and
// is called by both the constructor and `impl_validated_deserialize!` --
// an unsafe tenant can no longer reach a constructed `ChangeEnvelope` to
// be rejected "after the fact" by `validate()`. Per the migration
// contract, this proves the CONSTRUCTOR itself rejects unsafe text now,
// keeping the original test's intent (unsafe text in a core mutation
// identity field is rejected, not silently accepted).
//
// NOTE: `ScopeTenantId::new` enforces `validate_identifier` (non-empty, no
// control chars, no boundary whitespace, and no path semantics: `.`,
// `..`, `/`, `\`) -- a narrower rule set than `validate_safe_text`'s
// privacy scan (which also rejects `@` and embedded `/home/`, `/users/`,
// `/mnt/`, `file://` substrings). The original fixture value
// "person@example.invalid" contains no path separator, so it would
// actually be ACCEPTED by `ScopeTenantId::new` -- it is `validate_safe_text`,
// not the tenant newtype, that used to reject it, and that scan no
// longer runs over the tenant field (see `validate_core_text_fields`).
// That is a real behavioral narrowing worth flagging upstream, not
// something this lane's mechanical migration may silently paper over by
// asserting a false rejection. This test instead uses a machine-path
// value ("/home/person", the same reserved placeholder username as
// `feature_with_privacy_violating_value_is_rejected` below), which both
// the old privacy scan and the new `ScopeTenantId` path-semantics check
// reject, so the assertion is true under v1 as written.
#[test]
fn unsafe_text_in_core_mutation_field_is_rejected() {
    let err = medulla_mutation_types::mutation_scope::ScopeTenantId::new("/home/person")
        .expect_err("tenant identity must reject unsafe machine-path text");
    assert!(err.contains("path semantics"), "got: {err}");
}

// NOTE (CXA-MEDULLA-03 finding, not a test): `ChangeEnvelope::validate`'s own
// principal/digest re-check (the `strip_prefix("principal:sha256:")` +
// `validate_digest` pair right after `self.mutation.validate()?`) is
// unreachable in practice. `self.mutation.validate()?` runs FIRST and
// already enforces `principal:sha256:` + exactly 64 LOWERCASE hex chars
// (`crates/medulla-types/src/mutation_batch.rs:243` validate, principal check
// ~line 255) -- a strictly narrower acceptance set than this function's
// own `is_ascii_hexdigit()`-based recheck (which also accepts uppercase
// A-F). Any principal that clears the first gate therefore always clears
// the second; no input can trigger this function's own principal Err
// branches. Confirmed by attempting exactly that: both
// `principal:sha256:` missing and a too-short digest are caught by
// `mutation.validate()` first (error text "mutation principal authority
// must be an opaque digest"), never by this function's own
// "durable mutation principal must be an opaque sha256 id" /
// "content digest must be 64 hexadecimal characters" branches. See
// BUGS FOUND in the lane report. Verbatim-moved during the refactor
// below, not deleted (not "genuinely dead" per the 5-evidence-check bar,
// and behaviour-preservation forbids touching it in this lane anyway).

/// The privacy property the deleted `unsafe_optional_context_field_is_rejected`
/// case asserted, proved structurally instead of by scanning.
///
/// That test set `context.purpose` to `/home/person/notes` and expected the
/// text scanner to refuse it. Under `MutationEnvelope` the field is gone:
/// the purpose is a closed `PurposeKind` token plus a `purpose_resource`
/// that `AuthorityContext::validate` forces to EQUAL the authority scope's
/// own id. A caller-chosen path can therefore never reach a durable row --
/// not because a scanner rejects it, but because there is nowhere to put it.
#[test]
fn a_context_purpose_cannot_be_free_form_text() {
    let envelope = minimal_envelope();
    let operation = envelope.mutation.envelope.operation().unwrap();
    assert_eq!(operation.authority.purpose_kind.as_str(), "graph_write");
    assert_eq!(
        operation
            .authority
            .purpose_resource
            .as_ref()
            .map(|r| r.as_str()),
        Some(operation.authority.authority_scope.scope_id.as_str())
    );

    // Planted known-bad input: a purpose resource that is NOT the scope id
    // fails closed, whatever it spells.
    let mut forged = operation.clone();
    forged.authority.purpose_resource =
        Some(medulla_types_contract::contract::ResourceId::new("/home/person/notes").unwrap());
    let err = forged.validate().unwrap_err();
    assert!(
        err.contains("purpose resource differs from scope target"),
        "got: {err}"
    );
}

#[test]
fn outbox_intent_unsafe_topic_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.mutation.outbox.push(
        medulla_mutation_types::mutation_scope::MutationOutboxIntent {
            topic: "topic@bad".into(),
            key: "key-1".into(),
            payload: rmp_serde::to_vec_named(&serde_json::json!({"a": 1})).unwrap(),
            headers: Default::default(),
        },
    );
    reseal(&mut envelope);
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("persistence privacy policy"), "got: {err}");
}

#[test]
fn outbox_intent_privacy_violating_payload_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.mutation.outbox.push(
        medulla_mutation_types::mutation_scope::MutationOutboxIntent {
            topic: "topic-1".into(),
            key: "key-1".into(),
            payload: rmp_serde::to_vec_named(&serde_json::json!({"path": "/home/person/x"}))
                .unwrap(),
            headers: Default::default(),
        },
    );
    reseal(&mut envelope);
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("persistence privacy policy"), "got: {err}");
}

#[test]
fn empty_content_object_id_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.content_version.object_id = String::new();
    let err = envelope.validate().unwrap_err();
    assert!(
        err.contains("content object_id must not be empty"),
        "got: {err}"
    );
}

#[test]
fn malformed_content_digest_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.content_version.digest = "not-hex".into();
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("64 hexadecimal"), "got: {err}");
}

#[test]
fn content_version_cannot_replace_itself() {
    let mut envelope = minimal_envelope();
    let digest = envelope.content_version.digest.clone();
    envelope.content_version.previous_digest = Some(digest);
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("cannot replace itself"), "got: {err}");
}

#[test]
fn empty_privacy_versions_are_rejected() {
    let mut envelope = minimal_envelope();
    envelope.privacy.policy_version = String::new();
    let err = envelope.validate().unwrap_err();
    assert!(
        err.contains("privacy policy and sanitizer versions are required"),
        "got: {err}"
    );
}

#[test]
fn malformed_privacy_digest_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.privacy.sanitized_payload_digest = "short".into();
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("64 hexadecimal"), "got: {err}");
}

#[test]
fn cursor_with_empty_source_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.cursor = Some(ChangeCursor {
        source: String::new(),
        partition: "p0".into(),
        position: CursorPosition::Sequence(1),
        expected_previous: None,
    });
    let err = envelope.validate().unwrap_err();
    assert!(
        err.contains("cursor source must not be empty"),
        "got: {err}"
    );
}

#[test]
fn cursor_opaque_unsafe_text_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.cursor = Some(ChangeCursor {
        source: "src-1".into(),
        partition: "p0".into(),
        position: CursorPosition::Opaque {
            cursor_type: "page_token".into(),
            value: "cursor@bad".into(),
        },
        expected_previous: None,
    });
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("persistence privacy policy"), "got: {err}");
}

#[test]
fn source_version_opaque_unsafe_text_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.content_version.source_version = ContentVersionPosition::Opaque {
        version_type: "vtype@bad".into(),
        value: "v1".into(),
    };
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("persistence privacy policy"), "got: {err}");
}

#[test]
fn policy_tenant_mismatch_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.policies[0].tenant = "other-tenant".into();
    let err = envelope.validate().unwrap_err();
    assert!(
        err.contains("policy tenant does not match mutation tenant"),
        "got: {err}"
    );
}

#[test]
fn policy_missing_required_fields_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.policies[0].classification = String::new();
    let err = envelope.validate().unwrap_err();
    assert!(
        err.contains("policy object, classification, and policy version are required"),
        "got: {err}"
    );
}

#[test]
fn blob_missing_identity_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.blobs.push(BlobReference {
        blob_id: String::new(),
        operation: MaterialOperation::Upsert,
        digest_algorithm: "sha256".into(),
        digest: "a".repeat(64),
        media_type: "application/octet-stream".into(),
        length: 0,
    });
    let err = envelope.validate().unwrap_err();
    assert!(
        err.contains("blob identity and media type are required"),
        "got: {err}"
    );
}

#[test]
fn evidence_without_matching_policy_is_rejected_for_missing_governance() {
    let mut envelope = minimal_envelope();
    envelope.evidence.push(EvidenceRecord {
        evidence_id: "ev-1".into(),
        operation: MaterialOperation::Upsert,
        object_id: "ungoverned-object".into(),
        modality: "text".into(),
        locus_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"a": 1})).unwrap(),
        content_digest: "d".repeat(64),
    });
    let err = envelope.validate().unwrap_err();
    assert!(
        err.contains("no policy proof for material object"),
        "got: {err}"
    );
}

#[test]
fn feature_with_privacy_violating_value_is_rejected() {
    let mut envelope = minimal_envelope();
    // Governed by the fixture's existing policy (object-1) so the failure
    // observed is the privacy scan, not the governance-proof check.
    //
    // The path uses "person" -- the same documented placeholder username
    // already used a few tests up in `privacy_scan_rejects_machine_paths`
    // (and reserved by scripts/check_tracked_privacy.py's
    // `_RESERVED_HOME_USERS`) -- rather than an arbitrary one like the
    // former "x": `validate_safe_text` rejects on the bare "/home/"
    // substring regardless of which user follows it, so the placeholder
    // still proves rejection, but an unreserved username tripped the
    // tracked-privacy gate's own "machine-specific home path in runtime
    // source" scan on this literal (guardrail-tracked-privacy, MAX=0).
    envelope.features.push(FeatureRecord {
        feature_id: "feat-1".into(),
        operation: MaterialOperation::Upsert,
        object_id: "object-1".into(),
        kind: "embedding".into(),
        value_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"path": "/home/person"}))
            .unwrap(),
        model_version: "v1".into(),
    });
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("persistence privacy policy"), "got: {err}");
}

#[test]
fn lineage_with_malformed_parent_digest_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.lineage.push(LineageRecord {
        lineage_id: "lin-1".into(),
        operation: MaterialOperation::Upsert,
        object_id: "object-1".into(),
        source_artifact_digest: "a".repeat(64),
        transform_name: "transform".into(),
        transform_version: "v1".into(),
        parent_content_digests: vec!["not-hex".into()],
    });
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("64 hexadecimal"), "got: {err}");
}

#[test]
fn operation_addnode_unsafe_node_id_is_rejected() {
    let mut envelope = minimal_envelope();
    envelope.mutation.operations[0].method = medulla_protocol_types::protocol::Method::AddNode {
        node_id: "node@bad".into(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"value": 1})).unwrap(),
    };
    reseal(&mut envelope);
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("persistence privacy policy"), "got: {err}");
}

#[test]
fn operation_addnode_privacy_violating_properties_is_rejected() {
    let mut envelope = minimal_envelope();
    // "person" is the same reserved placeholder username used above in
    // `feature_with_privacy_violating_value_is_rejected` -- see that
    // test's comment for why an unreserved username (formerly "x")
    // cannot be used here without tripping guardrail-tracked-privacy.
    envelope.mutation.operations[0].method = medulla_protocol_types::protocol::Method::AddNode {
        node_id: "n1".into(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"path": "/home/person"}))
            .unwrap(),
    };
    reseal(&mut envelope);
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("persistence privacy policy"), "got: {err}");
}

#[test]
fn operation_removeedge_unsafe_ids_are_rejected() {
    let mut envelope = minimal_envelope();
    envelope.mutation.operations[0].method = medulla_protocol_types::protocol::Method::RemoveEdge {
        source_id: "s@bad".into(),
        target_id: "t1".into(),
        relationship: None,
    };
    reseal(&mut envelope);
    let err = envelope.validate().unwrap_err();
    assert!(err.contains("persistence privacy policy"), "got: {err}");
}
