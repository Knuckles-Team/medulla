use medulla_protocol_types::protocol::{
    CarrierRefusal, Method, CARRIER_REFUSAL_CODE, ENGINE_INTERNAL_CODE,
};

fn from_json(value: serde_json::Value) -> Method {
    serde_json::from_value(value).expect("fixture method decodes")
}

pub(crate) fn policy_store() -> Method {
    let record = serde_json::json!({
        "kind": "model_policy_version",
        "record": {"checkpoint_digest": "11".repeat(32), "tokenizer_digest": "22".repeat(32),
                   "artifact_ref": "artifacts:base", "origin": {"origin": "base"}},
    });
    from_json(
        serde_json::json!({"method": "PolicyEvolutionStore", "params": {"request": {
            "record_id": "polver:x", "tenant_id": "tenant-a", "recorded_by": "p",
            "recorded_at_ms": 1, "record": record,
        }}}),
    )
}

pub(crate) fn control_lease_issue() -> Method {
    from_json(
        serde_json::json!({"method": "IssueControlLease", "params": {"request": {
            "tenant": "tenant-a", "lease_id": "lease-1", "kind": "browser.control",
            "grant": {}, "issued_at_ms": 1, "expires_at_ms": 2, "hard_expires_at_ms": 3,
            "idempotency_key": "k",
        }}}),
    )
}

#[test]
fn host_start_cannot_be_hidden_inside_a_generic_carrier() {
    let request = medulla_work_types_orchestration::host_start::fixtures::host_start_request("t");
    let host = from_json(serde_json::json!({
        "method": "IssueHostStartGrant", "params": {"request": request}
    }));
    assert_eq!(
        host.carrier_refusal(),
        Some(CarrierRefusal::NativeAuthority)
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R085.2
#[test]
fn approve_source_query_cannot_be_hidden_inside_a_generic_carrier() {
    use medulla_catalog_types::connector_pack::{
        ConnectorPackSourceApprovalResult, PackHeadRef, PackSourceApproval, PackSourceKind,
        PackSourceRegistration, CONNECTOR_PACK_SCHEMA_VERSION,
    };
    use medulla_result_types::source_query::{
        SourceQueryDialect, SourceQueryLimits, SourceQueryRequest,
    };
    use medulla_types_contract::contract::{Digest256, ResourceId};
    let connector = ResourceId::new("connector").expect("connector id");
    let approval = ConnectorPackSourceApprovalResult {
        schema_version: CONNECTOR_PACK_SCHEMA_VERSION,
        tenant_id: "t".into(),
        connector: connector.clone(),
        head: PackHeadRef {
            binding_revision: 1,
            pack_digest: Digest256::sha256(b"head"),
        },
        registration: PackSourceRegistration {
            connector,
            contract_iri: "ac:contract".into(),
            resource_uri: "mcp://connector/read".into(),
            source_kind: PackSourceKind::McpTool,
            approval: PackSourceApproval::Approved,
            class_iri: "ac:Issue".into(),
            source_id: "connector.issue.read".into(),
            operation: "read".into(),
            entity: "issue".into(),
            key_field: "id".into(),
        },
        contract_digest: Digest256::sha256(b"contract"),
        batch_id: "batch".into(),
        committed_version: 1,
    };
    let query = SourceQueryRequest {
        schema_version: 1,
        source_ref: "src".into(),
        source_revision: "1".into(),
        schema_digest: "d".into(),
        snapshot_ref: "s".into(),
        dialect: SourceQueryDialect::Postgres,
        sql: "SELECT 1".into(),
        parameters: Vec::new(),
        limits: SourceQueryLimits {
            max_rows: 1,
            max_bytes: 1_024,
            chunk_rows: 1,
            chunk_bytes: 1_024,
            queue_depth: 1,
            queue_bytes: 1_024,
            deadline_ms: 1_000,
            max_resident_bytes: 1_048_576,
        },
        requested_expires_at_ms: 2,
        idempotency_key: "k".into(),
    };
    let method = from_json(serde_json::json!({
        "method": "ApproveSourceQuery",
        "params": {
            "request": {"tenant": "t", "query": query},
            "source_approval": approval,
        }
    }));
    assert_eq!(
        method.carrier_refusal(),
        Some(CarrierRefusal::NativeAuthority)
    );
}

#[test]
fn carriers_refuse_internal_and_native_kernel_methods_and_pass_graph_writes() {
    assert!(
        medulla_protocol_types_result_contract::error_registry::declared_error_code(
            ENGINE_INTERNAL_CODE
        )
    );
    assert!(
        medulla_protocol_types_result_contract::error_registry::declared_error_code(
            CARRIER_REFUSAL_CODE
        )
    );
    assert!(!policy_store().is_wire_callable());
    assert_eq!(
        policy_store().carrier_refusal(),
        Some(CarrierRefusal::EngineInternal)
    );
    assert!(policy_store()
        .engine_internal_message()
        .unwrap()
        .starts_with(ENGINE_INTERNAL_CODE));
    let lease = control_lease_issue();
    assert!(lease.is_wire_callable());
    assert_eq!(
        lease.carrier_refusal(),
        Some(CarrierRefusal::NativeAuthority)
    );
    assert!(lease
        .carrier_refusal_message()
        .unwrap()
        .starts_with("CARRIER_INNER_METHOD_REFUSED: IssueControlLease"));
    let node = Method::AddNode {
        node_id: "n1".into(),
        properties_msgpack: Vec::new(),
    };
    assert!(node.is_wire_callable() && node.carrier_refusal().is_none());
}
