//! Valid sample values for the connector pack surface.

use crate::connector_pack::describe::{
    AdmissionReceiptHead, ConnectorPackDescribeRequest, ConnectorStatement, StatedEffect,
    ToolDifference,
};
use crate::connector_pack::{
    ConnectorPackBindRequest, ConnectorPackConformanceEvidenceRequest, ConnectorPackImportRequest,
    ConnectorPackIndex, ConnectorPackOp, ConnectorPackReconcileRequest,
    ConnectorPackReprojectRequest, ConnectorPackRetireRequest, ConnectorPackRevokeEvidenceRequest,
    ConnectorPackSourceApprovalRequest, ConnectorPackStatusRequest, ConnectorPackUnbindRequest,
    McpCatalogAuthorityStatusRequest, McpCatalogReconcileRequest,
    McpCatalogReconciliationReceiptRequest, McpCatalogSnapshotBinding,
    McpSelfServedCatalogAttestRequest, PackAnnotations, PackArchiveRef, PackCost, PackDisposition,
    PackEntry, PackEntryKind, PackHeadRef, PackModelFacts, PackProducer, PackRef, PackSection,
    PackToolMode, PackViolationCode, PackWarningCode, CONNECTOR_PACK_SCHEMA_VERSION,
};
use medulla_agent_types::agent_component::DeclaredLatency;
use medulla_method_contract::{contract::Digest256, contract::ResourceId};

use medulla_agent_graph_types::agent_fixtures::agent_library::mutation_context;
use medulla_method_contract::{test_support::wave::bounded, test_support::wave::raw_digest};

/// The connector every sample names.
pub fn connector() -> ResourceId {
    ResourceId::new("connector-a").expect("sample connector id is canonical")
}

fn section(offset: u64, byte: u8) -> PackSection {
    PackSection {
        offset,
        length: 128,
        sha256: raw_digest(byte),
        chunks: Vec::new(),
    }
}

/// Fully-populated annotations, so no optional field is left unexercised.
pub fn annotations() -> PackAnnotations {
    PackAnnotations {
        provides: bounded(vec!["eg:capability/retrieval".to_string()]),
        requires_capabilities: bounded(vec!["eg:capability/action".to_string()]),
        modalities_in: bounded(vec!["eg:modality/text".to_string()]),
        modalities_out: bounded(vec!["eg:modality/text".to_string()]),
        required_scopes: bounded(vec!["kg:read".to_string()]),
        read_only_hint: Some(true),
        destructive_hint: Some(false),
        idempotent_hint: None,
        open_world_hint: Some(true),
        contract_version: Some("1.4.0".to_string()),
        origin: None,
        cost: Some(PackCost {
            currency: "USD".to_string(),
            per_call_micros: Some(2_500),
            input_per_mtok_micros: Some(300_000),
            output_per_mtok_micros: None,
        }),
        latency_declared: Some(DeclaredLatency {
            p50_ms: 120,
            p95_ms: 900,
        }),
        model: Some(PackModelFacts {
            provider: "vendor".to_string(),
            model_identity: "vendor/model-1".to_string(),
            context_window_tokens: 128_000,
            max_output_tokens: 8_192,
            supports_tools: Some(true),
            supports_structured_output: Some(true),
            supports_vision: Some(false),
            input_capabilities: None,
            reasoning_controls: None,
            shell_proficiency: None,
            stopping_behaviour: None,
        }),
        sdk_contract_pin: Some("sdk-d18-1".to_string()),
        tool_mode: Some(PackToolMode::Condensed),
        // Absent so the frozen contract-wave vectors keep their digests
        // (MEDULLA-TYPED-PACKS-R045.3).
        side_effects: None,
        declared_by: None,
        schema_tokens: None,
        // Absent so the frozen contract-wave vectors keep their digests: the digest frames
        // `prompt_role` only when it is present.
        prompt_role: None,
    }
}

/// One entry of `kind`, with both schema sections and one reference.
pub fn entry(kind: PackEntryKind, name: &str) -> PackEntry {
    PackEntry {
        kind,
        uri: format!("mcp://connector-a/{name}"),
        name: name.to_string(),
        media_type: "application/json".to_string(),
        body: section(0, 0xc1),
        input_schema: Some(section(128, 0xc2)),
        output_schema: Some(section(256, 0xc3)),
        annotations: annotations(),
        references: bounded(vec![PackRef {
            uri: "mcp://connector-a/server".to_string(),
            kind: PackEntryKind::McpServer,
        }]),
    }
}

/// One pack index carrying one entry of every kind.
pub fn index() -> ConnectorPackIndex {
    let kinds = [
        PackEntryKind::Tool,
        PackEntryKind::Skill,
        PackEntryKind::Prompt,
        PackEntryKind::Resource,
        PackEntryKind::ResourceTemplate,
        PackEntryKind::Ontology,
        PackEntryKind::Shapes,
        PackEntryKind::ModelProfile,
        PackEntryKind::A2aCard,
        PackEntryKind::SkillFile,
        PackEntryKind::Crosswalk,
        PackEntryKind::ConceptPath,
        PackEntryKind::ExternalSchema,
        PackEntryKind::SeedPart,
    ];
    ConnectorPackIndex {
        schema_version: CONNECTOR_PACK_SCHEMA_VERSION,
        connector: connector(),
        server: entry(PackEntryKind::McpServer, "server"),
        server_package_version: "2.3.1".to_string(),
        archive: PackArchiveRef {
            blob_digest: medulla_method_contract::test_support::wave::digest_text(0xc4),
            length: 4_096,
            sha256: raw_digest(0xc5),
        },
        pages: crate::connector_pack::paginate(
            kinds
                .into_iter()
                .enumerate()
                .map(|(position, kind)| entry(kind, &format!("entry-{position}")))
                .collect(),
        )
        .expect("the fixture entries fit their pages"),
        producer: PackProducer {
            name: "agent-packages".to_string(),
            version: "0.9.0".to_string(),
        },
        target_vocabulary: Vec::new(),
        catalog: McpCatalogSnapshotBinding {
            configuration_revision: 7,
            catalog_generation: 11,
            snapshot_digest: raw_digest(0xc8),
            child_connection_generation: 3,
            authorization_scope_digest: raw_digest(0xc9),
        },
        pack_digest: raw_digest(0xc6),
    }
}

fn head_ref() -> PackHeadRef {
    PackHeadRef {
        binding_revision: 3,
        pack_digest: raw_digest(0xc7),
    }
}

/// Every connector-pack operation, labelled by its wire op tag.
pub fn ops() -> Vec<(&'static str, ConnectorPackOp)> {
    vec![
        (
            "ConnectorPack.status",
            ConnectorPackOp::Status {
                request: ConnectorPackStatusRequest {
                    tenant_id: "tenant-a".to_string(),
                    connector: connector(),
                    full: true,
                },
            },
        ),
        (
            "ConnectorPack.overview",
            ConnectorPackOp::Overview {
                request: crate::connector_pack::overview::ConnectorPackOverviewRequest {
                    tenant_id: "tenant-a".to_string(),
                    after: Some(connector()),
                    limit: Some(100),
                },
            },
        ),
        (
            "ConnectorPack.import",
            ConnectorPackOp::Import {
                request: Box::new(ConnectorPackImportRequest {
                    context: mutation_context(),
                    index: index(),
                    expected_head: Some(head_ref()),
                    allow_mass_withdrawal: false,
                }),
            },
        ),
        (
            "ConnectorPack.approve_source",
            ConnectorPackOp::ApproveSource {
                request: ConnectorPackSourceApprovalRequest {
                    context: mutation_context(),
                    connector: connector(),
                    contract_iri: "urn:source-contract".to_string(),
                    resource_uri: "urn:ontology".to_string(),
                    expected_head: head_ref(),
                    contract_digest: raw_digest(0xc8),
                },
            },
        ),
        (
            "ConnectorPack.bind",
            ConnectorPackOp::Bind {
                request: ConnectorPackBindRequest {
                    context: mutation_context(),
                    connector: connector(),
                    importer: "importer-a".to_string(),
                },
            },
        ),
        (
            "ConnectorPack.unbind",
            ConnectorPackOp::Unbind {
                request: ConnectorPackUnbindRequest {
                    context: mutation_context(),
                    connector: connector(),
                },
            },
        ),
        (
            "ConnectorPack.retire",
            ConnectorPackOp::Retire {
                request: ConnectorPackRetireRequest {
                    context: mutation_context(),
                    connector: connector(),
                    uri_pages: crate::connector_pack::paginate(vec![
                        "mcp://connector-a/entry-0".to_string()
                    ])
                    .expect("one URI fits a page"),
                },
            },
        ),
        (
            "ConnectorPack.reproject",
            ConnectorPackOp::Reproject {
                request: ConnectorPackReprojectRequest {
                    context: mutation_context(),
                    connector: connector(),
                },
            },
        ),
        (
            "ConnectorPack.reconcile_bodies",
            ConnectorPackOp::ReconcileBodies {
                request: ConnectorPackReconcileRequest {
                    context: mutation_context(),
                },
            },
        ),
        (
            "ConnectorPack.reconcile_catalog",
            ConnectorPackOp::ReconcileCatalog {
                request: Box::new(McpCatalogReconcileRequest {
                    context: mutation_context(),
                    server_name: "connector-a".to_string(),
                    component_id: "mcp:connector-a/mcp_server/connector-a".to_string(),
                    component_revision: 7,
                    component_digest: raw_digest(0xc1),
                    registry_revision: 11,
                    registry_digest: raw_digest(0xc4),
                    registration_config_digest: raw_digest(0xc2),
                    four_family_digest: raw_digest(0xc3),
                    child_id: "child-1".to_string(),
                    discovery_tenant: "tenant-a".to_string(),
                    local_catalog_epoch: 3,
                    child_connection_generation: 5,
                    expected_catalog_generation: Some(4),
                }),
            },
        ),
        (
            "ConnectorPack.attest_self_served_catalog",
            ConnectorPackOp::AttestSelfServedCatalog {
                request: Box::new(McpSelfServedCatalogAttestRequest {
                    context: mutation_context(),
                    connector: connector(),
                    server_name: "connector-a".to_string(),
                    server_entry_digest: raw_digest(0xc5),
                    registry_revision: 11,
                    registry_digest: raw_digest(0xc4),
                    registration_config_digest: raw_digest(0xc2),
                    four_family_digest: raw_digest(0xc3),
                    expected_catalog_generation: Some(4),
                }),
            },
        ),
        (
            "ConnectorPack.describe",
            ConnectorPackOp::Describe {
                request: Box::new(ConnectorPackDescribeRequest {
                    context: mutation_context(),
                    graph: "tenant-a".to_string(),
                    statements: vec![ConnectorStatement {
                        connector: connector(),
                        pack_digest: raw_digest(0xc6),
                        server_version: "1.2.3".to_string(),
                        owner: Some("team-a".to_string()),
                        receipt: AdmissionReceiptHead {
                            receipt_id: "receipt-1".to_string(),
                            evidence_digest: raw_digest(0xc7),
                            admitted_at_ms: 1_700_000_000_000,
                        },
                        differences: vec![ToolDifference {
                            tool: "remove_board".to_string(),
                            served: true,
                            effect: Some(StatedEffect::Destroy),
                        }],
                    }],
                }),
            },
        ),
        (
            "ConnectorPack.catalog_authority_status",
            ConnectorPackOp::CatalogAuthorityStatus {
                request: McpCatalogAuthorityStatusRequest {
                    tenant_id: "tenant-a".to_string(),
                    server_name: "connector-a".to_string(),
                },
            },
        ),
        (
            "ConnectorPack.catalog_owner_principal",
            ConnectorPackOp::CatalogOwnerPrincipal {
                request: McpCatalogAuthorityStatusRequest {
                    tenant_id: "tenant-a".to_string(),
                    server_name: "connector-a".to_string(),
                },
            },
        ),
        (
            "ConnectorPack.catalog_binding_status",
            ConnectorPackOp::CatalogBindingStatus {
                request: McpCatalogAuthorityStatusRequest {
                    tenant_id: "tenant-a".to_string(),
                    server_name: "connector-a".to_string(),
                },
            },
        ),
        (
            "ConnectorPack.catalog_request_owner_principal",
            ConnectorPackOp::CatalogRequestOwnerPrincipal {
                request: McpCatalogAuthorityStatusRequest {
                    tenant_id: "tenant-a".to_string(),
                    server_name: "connector-a".to_string(),
                },
            },
        ),
        (
            "ConnectorPack.catalog_reconciliation_receipt",
            ConnectorPackOp::CatalogReconciliationReceipt {
                request: McpCatalogReconciliationReceiptRequest {
                    tenant_id: "tenant-a".to_string(),
                },
            },
        ),
        (
            "ConnectorPack.conformance_evidence",
            ConnectorPackOp::ConformanceEvidence {
                request: ConnectorPackConformanceEvidenceRequest {
                    tenant_id: "tenant-a".to_string(),
                    connector: ResourceId::new("connector-a").expect("connector id"),
                },
            },
        ),
        (
            "ConnectorPack.revoke_conformance_evidence",
            ConnectorPackOp::RevokeConformanceEvidence {
                request: ConnectorPackRevokeEvidenceRequest {
                    context: mutation_context(),
                    connector: ResourceId::new("connector-a").expect("connector id"),
                },
            },
        ),
    ]
}

/// The mass-withdrawal import, which needs the administrative grant.
pub fn mass_withdrawal_import() -> ConnectorPackOp {
    ConnectorPackOp::Import {
        request: Box::new(ConnectorPackImportRequest {
            context: mutation_context(),
            index: index(),
            expected_head: None,
            allow_mass_withdrawal: true,
        }),
    }
}

/// Every rejection code the importer can report.
pub fn every_violation_code() -> Vec<PackViolationCode> {
    vec![
        PackViolationCode::MalformedIndex,
        PackViolationCode::UnknownEntryKind,
        PackViolationCode::PackTooLarge,
        PackViolationCode::ArchiveMissing,
        PackViolationCode::ArchiveDigestMismatch,
        PackViolationCode::MalformedSections,
        PackViolationCode::PackDigestMismatch,
        PackViolationCode::DuplicateComponentId,
        PackViolationCode::ForbiddenEntryKind,
        PackViolationCode::MalformedBody,
        PackViolationCode::MissingToolSchema,
        PackViolationCode::UnknownCapabilityIri,
        PackViolationCode::InvalidAnnotation,
        PackViolationCode::InvalidFacts,
        PackViolationCode::OntologyInvalid,
        PackViolationCode::ShapesInvalid,
        PackViolationCode::OntologyInconsistent,
        PackViolationCode::ValidationBudgetExceeded,
        PackViolationCode::ShaclViolation,
        PackViolationCode::UnresolvedReference,
        PackViolationCode::ReferenceCycle,
        PackViolationCode::InvalidComponent,
        PackViolationCode::ImporterMismatch,
        PackViolationCode::PackMassWithdrawal,
        PackViolationCode::RetiredEntryReturned,
        PackViolationCode::OntologyOrphan,
        PackViolationCode::OntologyPackImportsCore,
        PackViolationCode::SkillGraphLayerIriMismatch,
        PackViolationCode::SkillGraphLayerWithoutGraph,
        PackViolationCode::CrosswalkSourceUnknown,
        PackViolationCode::CrosswalkSourceOutOfScope,
        PackViolationCode::CrosswalkTargetUnknown,
        PackViolationCode::CrosswalkConflict,
        PackViolationCode::CrosswalkCategoryConflict,
        PackViolationCode::CrosswalkLimitExceeded,
        PackViolationCode::CrosswalkRevisionMismatch,
        PackViolationCode::CrosswalkEvidenceInvalid,
        PackViolationCode::ConceptPathMalformed,
        PackViolationCode::ConceptPathDuplicateAlias,
        PackViolationCode::ConceptPathParentConflict,
        PackViolationCode::ConceptPathIriConflict,
        PackViolationCode::ConceptPathStaleRevision,
        PackViolationCode::NutrientIdUnmapped,
        PackViolationCode::ContractShaclViolation,
        PackViolationCode::OntologyCoreConflict,
        PackViolationCode::PromptBlueprintInvalid,
        PackViolationCode::ExternalKindUnsupported,
        PackViolationCode::ExternalTermDuplicate,
        PackViolationCode::ExternalKindMismatch,
        PackViolationCode::ExternalMappingStale,
        PackViolationCode::ExternalSourceOutOfScope,
        PackViolationCode::ExternalReportForged,
        PackViolationCode::ContractBreakPending,
        PackViolationCode::ContractBreakRejected,
        PackViolationCode::ClassInUse,
        PackViolationCode::PackSchemaIncompatible,
        PackViolationCode::PackPlanStale,
        PackViolationCode::ObjectModelInvalid,
        PackViolationCode::InterfaceUnimplemented,
        PackViolationCode::SeedTooLarge,
        PackViolationCode::SeedBulkData,
        PackViolationCode::SeedShaclViolation,
        PackViolationCode::SeedDigestMismatch,
        PackViolationCode::SeedInvalid,
    ]
}

/// Every warning code.
pub fn every_warning_code() -> Vec<PackWarningCode> {
    vec![
        PackWarningCode::EmptyDescription,
        PackWarningCode::UnresolvedCapabilityIri,
        PackWarningCode::DuplicateShapeIri,
        PackWarningCode::UndecodableRecordReplaced,
        PackWarningCode::ExternalTermUnmapped,
    ]
}

/// Every disposition an imported entry can be given.
pub fn every_disposition() -> Vec<PackDisposition> {
    vec![
        PackDisposition::Published,
        PackDisposition::Revised,
        PackDisposition::Unchanged,
        PackDisposition::Withdrawn,
        PackDisposition::Republished,
    ]
}

/// The digest shape nested inside the framed pack digests.
pub fn sample_digest() -> Digest256 {
    raw_digest(0xc8)
}
