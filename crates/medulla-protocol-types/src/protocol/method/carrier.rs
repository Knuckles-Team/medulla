//! Which methods a caller may name, directly or inside a carrier.
//!
//! Some methods are engine-internal: the engine dispatches them to itself
//! after its own admission (EH-346's `PolicyEvolutionStore` is the kernel write
//! behind `PolicyEvolution`). A caller may never name one, neither as the
//! request method nor as an operation inside a carrier -- a `ChangeEnvelope`'s
//! `MutationBatch` is the one wire shape that nests whole `Method`s.
//!
//! A carrier additionally commits its operations through the generic graph-row
//! applier, which holds no native authority. A method that commits through a
//! dedicated native kernel (WorkItem submission/lease/resource, capacity
//! leases, control leases) is therefore refused inside a carrier as well: the
//! carrier would either bypass that kernel's rules or silently do nothing.

use super::{Method, MethodWriteFamily};

/// Why a carrier may not dispatch an inner method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CarrierRefusal {
    /// The contract classifies the method as engine-internal.
    EngineInternal,
    /// The method commits only through a dedicated native kernel.
    NativeAuthority,
}

impl CarrierRefusal {
    fn reason(self) -> &'static str {
        match self {
            Self::EngineInternal => "engine-internal",
            Self::NativeAuthority => "native-authority",
        }
    }
}

/// The typed error prefix of every carrier refusal.
pub const CARRIER_REFUSAL_CODE: &str = "CARRIER_INNER_METHOD_REFUSED";
/// The typed error prefix of a caller naming an engine-internal method.
pub const ENGINE_INTERNAL_CODE: &str = "ENGINE_INTERNAL_METHOD";

impl Method {
    /// Whether a caller may name this method at all. Engine-internal methods
    /// are dispatched only by the engine itself.
    pub fn is_wire_callable(&self) -> bool {
        !matches!(
            self,
            Self::PolicyEvolutionStore { .. } | Self::SyncMemorySnapshotStore { .. }
        )
    }

    /// Why a carrier must refuse this method as an inner operation, if it must.
    pub fn carrier_refusal(&self) -> Option<CarrierRefusal> {
        if !self.is_wire_callable() {
            return Some(CarrierRefusal::EngineInternal);
        }
        match self.write_family() {
            Some(
                MethodWriteFamily::WorkItemSubmission
                | MethodWriteFamily::WorkItemLease
                | MethodWriteFamily::WorkItemResource
                | MethodWriteFamily::CapacityLease,
            ) => Some(CarrierRefusal::NativeAuthority),
            Some(
                MethodWriteFamily::GraphElement
                | MethodWriteFamily::MemoryScene
                | MethodWriteFamily::Broker,
            )
            | None => None,
        }
    }

    /// The typed refusal a carrier answers for this inner method, if any.
    pub fn carrier_refusal_message(&self) -> Option<String> {
        let name = self.tag_name();
        self.carrier_refusal()
            .map(|refusal| format!("{CARRIER_REFUSAL_CODE}: {name} ({})", refusal.reason()))
    }

    /// The typed refusal for a caller naming an engine-internal method.
    pub fn engine_internal_message(&self) -> Option<String> {
        let name = self.tag_name();
        (!self.is_wire_callable()).then(|| format!("{ENGINE_INTERNAL_CODE}: {name}"))
    }
}

/// The served method one `Batch` operation stands for (MEDULLA-DURABLE-KERNEL-R871): its
/// policy supplies the scope the caller must hold for that operation.
impl From<&medulla_query_types::wire::BatchOperation> for Method {
    fn from(operation: &medulla_query_types::wire::BatchOperation) -> Self {
        use medulla_query_types::wire::BatchOperation;
        match operation {
            BatchOperation::CreateNodeIfAbsent {
                node_id,
                properties_msgpack,
            } => Self::CreateNodeIfAbsent {
                node_id: node_id.clone(),
                properties_msgpack: properties_msgpack.clone(),
            },
            BatchOperation::CompareAndSetNodeFields {
                node_id,
                conditions_msgpack,
                updates_msgpack,
            } => Self::CompareAndSetNodeFields {
                node_id: node_id.clone(),
                conditions_msgpack: conditions_msgpack.clone(),
                updates_msgpack: updates_msgpack.clone(),
            },
            BatchOperation::ClaimNext {
                label,
                updates_msgpack,
            } => Self::ClaimNext {
                label: label.clone(),
                updates_msgpack: updates_msgpack.clone(),
            },
            BatchOperation::Reinforce {
                node_id,
                now_ms,
                weight,
            } => Self::Reinforce {
                node_id: node_id.clone(),
                now_ms: *now_ms,
                weight: *weight,
            },
            BatchOperation::GetNodeProperties { node_id } => Self::GetNodeProperties {
                node_id: node_id.clone(),
            },
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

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
        let request =
            medulla_work_types_orchestration::host_start::fixtures::host_start_request("t");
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
}
