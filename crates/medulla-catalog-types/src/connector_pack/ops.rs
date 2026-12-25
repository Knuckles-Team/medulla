//! The `Method::ConnectorPack` operation set.
//!
//! Six reads (`status`, `catalog_authority_status`, `catalog_reconciliation_receipt`, `catalog_owner_principal`,
//! `catalog_binding_status`, `catalog_request_owner_principal`), one bulk import, one
//! admitted source-approval operation, and administrative operations, including
//! the two catalog-authority writes
//! (`reconcile_catalog` for a mounted child, `attest_self_served_catalog` for a
//! producer serving its own catalog).
//! The read/write split and the authorization action both live on the op, so
//! the capability ledger and `medulla_server::access::requires_write` cannot drift
//! apart about an operation.

use serde::{Deserialize, Serialize};

use super::catalog_authority::{
    McpCatalogAuthorityStatusRequest, McpCatalogReconcileRequest,
    McpCatalogReconciliationReceiptRequest,
};
use super::describe::ConnectorPackDescribeRequest;
use super::index::ConnectorPackIndex;
use super::self_served_catalog::McpSelfServedCatalogAttestRequest;
use medulla_agent_types::agent_library::AgentLibraryMutationContext;
use medulla_types_contract::contract::{Digest256, ResourceId};

/// The head a caller believes is current, for a compare-and-set import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PackHeadRef {
    pub binding_revision: u64,
    pub pack_digest: Digest256,
}

/// Read one connector's pack state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackStatusRequest {
    pub tenant_id: String,
    pub connector: ResourceId,
    /// Whether the answer has every field this release knows. Without it the answer has the
    /// form of release 3.3.5, whose client refuses a field it does not know.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
}

/// Read one connector's current conformance evidence (MEDULLA-TYPED-PACKS-R807).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackConformanceEvidenceRequest {
    pub tenant_id: String,
    pub connector: ResourceId,
}

/// Revoke one connector's current conformance evidence (MEDULLA-TYPED-PACKS-R807).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackRevokeEvidenceRequest {
    pub context: AgentLibraryMutationContext,
    pub connector: ResourceId,
}

/// Import one pack atomically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackImportRequest {
    pub context: AgentLibraryMutationContext,
    pub index: ConnectorPackIndex,
    /// Compare-and-set against the head the caller last saw.
    #[serde(default)]
    pub expected_head: Option<PackHeadRef>,
    /// An import that withdraws most of a connector's surface is usually a
    /// broken build, not an intention, so it needs a second, administrative
    /// grant rather than the ordinary pack-control one.
    #[serde(default)]
    pub allow_mass_withdrawal: bool,
}

/// A class whose declaration makes the engine read a graph for the importer
/// (MEDULLA-IDENTITY-R779.3). A pack that declares it is refused before anything is written when
/// the importer has no right to that graph; no other pack asks.
#[derive(Debug, Clone)]
pub struct ClassOfGraph {
    /// The class.
    pub class: &'static str,
    /// The graph the engine reads.
    pub graph: String,
    /// The importer.
    pub agent: String,
}

/// Approve one held source declaration from the current connector-pack head.
///
/// The request carries only the selector and compare-and-set proof. The source
/// declaration itself is resolved from the current member row; a caller cannot
/// smuggle a second mapping or approval bit across this boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackSourceApprovalRequest {
    pub context: AgentLibraryMutationContext,
    pub connector: ResourceId,
    pub contract_iri: String,
    pub resource_uri: String,
    pub expected_head: PackHeadRef,
    pub contract_digest: Digest256,
}

/// Bind a connector to the importer allowed to publish its packs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackBindRequest {
    pub context: AgentLibraryMutationContext,
    pub connector: ResourceId,
    pub importer: String,
}

/// Remove a connector's importer binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackUnbindRequest {
    pub context: AgentLibraryMutationContext,
    pub connector: ResourceId,
}

/// Permanently retire named entries of a connector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackRetireRequest {
    pub context: AgentLibraryMutationContext,
    pub connector: ResourceId,
    /// The URIs to retire as ordered pages (MEDULLA-TYPED-PACKS-R023.1).
    pub uri_pages: Vec<super::PackUriPage>,
}

/// Re-project the current head into the graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackReprojectRequest {
    pub context: AgentLibraryMutationContext,
    pub connector: ResourceId,
}

/// Sweep engine-owned bodies no revision holds any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ConnectorPackReconcileRequest {
    pub context: AgentLibraryMutationContext,
}

/// Every connector-pack operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ConnectorPackOp {
    Status {
        request: ConnectorPackStatusRequest,
    },
    /// Boxed: an import carries a whole pack index and would otherwise set the
    /// size of every `Method`.
    Import {
        request: Box<ConnectorPackImportRequest>,
    },
    /// Approve a held source declaration after Arbora's admitted read-only
    /// policy has selected it. Uses the ordinary pack-control authority.
    ApproveSource {
        request: ConnectorPackSourceApprovalRequest,
    },
    Bind {
        request: ConnectorPackBindRequest,
    },
    Unbind {
        request: ConnectorPackUnbindRequest,
    },
    Retire {
        request: ConnectorPackRetireRequest,
    },
    Reproject {
        request: ConnectorPackReprojectRequest,
    },
    ReconcileBodies {
        request: ConnectorPackReconcileRequest,
    },
    ReconcileCatalog {
        /// Keep catalog reconciliation from setting the size of every pack operation.
        request: Box<McpCatalogReconcileRequest>,
    },
    /// Issue the binding for a catalog the verified attester serves itself,
    /// pinned to the exact server entry of the connector's next pack. Needs
    /// `connector:catalog-attest` as well as this op's action.
    AttestSelfServedCatalog {
        request: Box<McpSelfServedCatalogAttestRequest>,
    },
    CatalogAuthorityStatus {
        request: McpCatalogAuthorityStatusRequest,
    },
    /// Read the live owner principal only after proving this caller's scoped
    /// mounted-child authority row exists for the requested tenant/server.
    CatalogOwnerPrincipal {
        request: McpCatalogAuthorityStatusRequest,
    },
    /// Read the current tenant/server/scope binding as a pack-control service.
    /// Unlike attester status, this does not confer catalog reconciliation.
    CatalogBindingStatus {
        request: McpCatalogAuthorityStatusRequest,
    },
    /// Return EG's actual AgentLibrary mutation owner to a verified
    /// pack-control request identity for an existing scoped catalog row.
    CatalogRequestOwnerPrincipal {
        request: McpCatalogAuthorityStatusRequest,
    },
    /// Read the tenant-wide catalog reconciliation receipt: one answer over
    /// every scoped catalog row of the tenant, or none when no reconcile was
    /// accepted. A foreign or absent tenant answers none (no existence oracle).
    CatalogReconciliationReceipt {
        request: McpCatalogReconciliationReceiptRequest,
    },
    /// Read the connector's current conformance evidence, or refuse
    /// `CONFORMANCE_EVIDENCE_ABSENT` (MEDULLA-TYPED-PACKS-R807). Arbora's
    /// `require_current_evidence` is the caller; the import writes the record.
    ConformanceEvidence {
        request: ConnectorPackConformanceEvidenceRequest,
    },
    /// Revoke the connector's current conformance evidence.
    RevokeConformanceEvidence {
        request: ConnectorPackRevokeEvidenceRequest,
    },
    /// State what the packs of some connectors cannot know, so that the engine can derive
    /// their catalog (MEDULLA-TYPED-PACKS-R106.10).
    Describe {
        request: Box<ConnectorPackDescribeRequest>,
    },
    /// What the engine holds of every connector of the tenant (MEDULLA-TYPED-PACKS-R106.11).
    Overview {
        request: super::overview::ConnectorPackOverviewRequest,
    },
}

impl ConnectorPackOp {
    /// Whether this operation commits durable state.
    pub fn is_mutation(&self) -> bool {
        !matches!(
            self,
            Self::Status { .. }
                | Self::Overview { .. }
                | Self::CatalogAuthorityStatus { .. }
                | Self::CatalogOwnerPrincipal { .. }
                | Self::CatalogBindingStatus { .. }
                | Self::CatalogRequestOwnerPrincipal { .. }
                | Self::CatalogReconciliationReceipt { .. }
                | Self::ConformanceEvidence { .. }
        )
    }

    /// The authorization action this operation needs.
    ///
    /// Three actions, not one. Reading a connector's surface is ordinary;
    /// publishing a pack is the connector's own privilege; and binding,
    /// retiring, re-projecting or withdrawing at scale changes what the
    /// connector IS ALLOWED to publish, which is an operator decision.
    pub fn authz_action(&self) -> &'static str {
        match self {
            Self::Status { .. } | Self::Overview { .. } | Self::ConformanceEvidence { .. } => {
                "agent:pack-read"
            }
            Self::Import { request } if !request.allow_mass_withdrawal => "agent:pack-control",
            Self::ApproveSource { .. } | Self::Describe { .. } => "agent:pack-control",
            Self::Import { .. }
            | Self::Bind { .. }
            | Self::Unbind { .. }
            | Self::Retire { .. }
            | Self::Reproject { .. }
            | Self::RevokeConformanceEvidence { .. }
            | Self::ReconcileBodies { .. } => "admin:connector-pack",
            Self::ReconcileCatalog { .. } | Self::AttestSelfServedCatalog { .. } => {
                "admin:connector-pack"
            }
            Self::CatalogAuthorityStatus { .. } => "connector:catalog-attest",
            Self::CatalogOwnerPrincipal { .. } => "agent:pack-control",
            Self::CatalogBindingStatus { .. } => "agent:pack-control",
            Self::CatalogRequestOwnerPrincipal { .. } => "agent:pack-control",
            Self::CatalogReconciliationReceipt { .. } => "agent:pack-control",
        }
    }

    /// The tenant this operation names, compared against the verified request
    /// tenant in the handler.
    pub fn tenant_id(&self) -> &str {
        match self {
            Self::Status { request } => &request.tenant_id,
            Self::Import { request } => &request.context.tenant_id,
            Self::ApproveSource { request } => &request.context.tenant_id,
            Self::Bind { request } => &request.context.tenant_id,
            Self::Unbind { request } => &request.context.tenant_id,
            Self::Retire { request } => &request.context.tenant_id,
            Self::Reproject { request } => &request.context.tenant_id,
            Self::ReconcileBodies { request } => &request.context.tenant_id,
            Self::ReconcileCatalog { request } => &request.context.tenant_id,
            Self::AttestSelfServedCatalog { request } => &request.context.tenant_id,
            Self::CatalogAuthorityStatus { request } => &request.tenant_id,
            Self::CatalogOwnerPrincipal { request } => &request.tenant_id,
            Self::CatalogBindingStatus { request } => &request.tenant_id,
            Self::CatalogRequestOwnerPrincipal { request } => &request.tenant_id,
            Self::CatalogReconciliationReceipt { request } => &request.tenant_id,
            Self::ConformanceEvidence { request } => &request.tenant_id,
            Self::RevokeConformanceEvidence { request } => &request.context.tenant_id,
            Self::Describe { request } => &request.context.tenant_id,
            Self::Overview { request } => &request.tenant_id,
        }
    }

    /// The connector this operation names, or `None` for the tenant-wide
    /// body reconciliation sweep.
    pub fn connector(&self) -> Option<&ResourceId> {
        match self {
            Self::Status { request } => Some(&request.connector),
            Self::Import { request } => Some(&request.index.connector),
            Self::ApproveSource { request } => Some(&request.connector),
            Self::Bind { request } => Some(&request.connector),
            Self::Unbind { request } => Some(&request.connector),
            Self::Retire { request } => Some(&request.connector),
            Self::Reproject { request } => Some(&request.connector),
            Self::ReconcileBodies { .. } => None,
            Self::ReconcileCatalog { .. } => None,
            Self::AttestSelfServedCatalog { request } => Some(&request.connector),
            Self::CatalogAuthorityStatus { .. } => None,
            Self::CatalogOwnerPrincipal { .. } => None,
            Self::CatalogBindingStatus { .. } => None,
            Self::CatalogRequestOwnerPrincipal { .. } => None,
            Self::CatalogReconciliationReceipt { .. } => None,
            Self::ConformanceEvidence { request } => Some(&request.connector),
            Self::RevokeConformanceEvidence { request } => Some(&request.connector),
            Self::Describe { .. } | Self::Overview { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ConnectorPackOp;

    #[test]
    fn source_approval_is_a_mutating_pack_control_operation() {
        let (_, op) = crate::catalog_fixtures::contract_pack::ops()
            .into_iter()
            .find(|(label, _)| *label == "ConnectorPack.approve_source")
            .expect("contract-wave samples carry source approval");
        assert!(op.is_mutation());
        assert_eq!(op.authz_action(), "agent:pack-control");
        assert_eq!(op.tenant_id(), "tenant-a");
        assert!(op.connector().is_some());
    }

    /// The committed operation descriptors: wire tag, whether it commits
    /// durable state, and the authorization action it needs.
    const DESCRIPTORS: [(&str, bool, &str); 19] = [
        ("approve_source", true, "agent:pack-control"),
        ("attest_self_served_catalog", true, "admin:connector-pack"),
        ("bind", true, "admin:connector-pack"),
        (
            "catalog_authority_status",
            false,
            "connector:catalog-attest",
        ),
        ("catalog_binding_status", false, "agent:pack-control"),
        ("catalog_owner_principal", false, "agent:pack-control"),
        (
            "catalog_reconciliation_receipt",
            false,
            "agent:pack-control",
        ),
        (
            "catalog_request_owner_principal",
            false,
            "agent:pack-control",
        ),
        ("conformance_evidence", false, "agent:pack-read"),
        ("describe", true, "agent:pack-control"),
        ("import", true, "agent:pack-control"),
        ("overview", false, "agent:pack-read"),
        ("reconcile_bodies", true, "admin:connector-pack"),
        ("reconcile_catalog", true, "admin:connector-pack"),
        ("reproject", true, "admin:connector-pack"),
        ("retire", true, "admin:connector-pack"),
        ("revoke_conformance_evidence", true, "admin:connector-pack"),
        ("status", false, "agent:pack-read"),
        ("unbind", true, "admin:connector-pack"),
    ];

    // spec: MEDULLA-TYPED-PACKS-R001.3
    #[test]
    fn operation_and_result_shapes_are_stable() {
        let mut observed = Vec::new();
        for (label, op) in crate::catalog_fixtures::contract_pack::ops() {
            let wire = serde_json::to_value(&op).unwrap();
            let tag = wire["op"]
                .as_str()
                .expect("every op carries its tag")
                .to_string();
            assert_eq!(label, format!("ConnectorPack.{tag}"));
            assert_eq!(serde_json::from_value::<ConnectorPackOp>(wire).unwrap(), op);
            let packed = rmp_serde::to_vec_named(&op).unwrap();
            assert_eq!(
                rmp_serde::from_slice::<ConnectorPackOp>(&packed).unwrap(),
                op
            );
            observed.push((tag, op.is_mutation(), op.authz_action().to_string()));
        }
        observed.sort();
        let committed: Vec<_> = DESCRIPTORS
            .iter()
            .map(|(tag, mutation, action)| (tag.to_string(), *mutation, action.to_string()))
            .collect();
        assert_eq!(
            observed, committed,
            "an operation was added, removed or reshaped"
        );

        use crate::connector_pack::{PackDisposition, PackViolationCode, PackWarningCode};
        for code in crate::catalog_fixtures::contract_pack::every_violation_code() {
            let wire = serde_json::to_value(code).unwrap();
            assert_eq!(
                serde_json::from_value::<PackViolationCode>(wire).unwrap(),
                code
            );
        }
        for code in crate::catalog_fixtures::contract_pack::every_warning_code() {
            let wire = serde_json::to_value(code).unwrap();
            assert_eq!(
                serde_json::from_value::<PackWarningCode>(wire).unwrap(),
                code
            );
        }
        for disposition in crate::catalog_fixtures::contract_pack::every_disposition() {
            let wire = serde_json::to_value(disposition).unwrap();
            assert_eq!(
                serde_json::from_value::<PackDisposition>(wire).unwrap(),
                disposition
            );
        }
        assert!(
            serde_json::from_value::<PackViolationCode>(serde_json::json!("NOT_A_CODE")).is_err()
        );
    }

    /// R010: pack admission is a single atomic `Import`, not a staged
    /// prepare/commit/abort protocol -- there is no such wire variant to
    /// even reach a handler, because `ConnectorPackOp` is `#[serde(tag =
    /// "op", rename_all = "snake_case", deny_unknown_fields)]` and lists no
    /// `Prepare`/`Commit`/`Abort` case. A request naming one of those `op`
    /// values is refused at deserialization, before any admission logic runs.
    // spec: MEDULLA-TYPED-PACKS-R010
    #[test]
    fn pack_admission_exposes_only_import_with_no_staged_protocol_variant() {
        for staged_op in ["prepare", "commit", "abort"] {
            let wire = serde_json::json!({ "op": staged_op, "request": {} });
            let error = serde_json::from_value::<ConnectorPackOp>(wire)
                .expect_err("no Prepare/Commit/Abort variant exists for pack admission");
            assert!(
                error.to_string().contains("unknown variant"),
                "op {staged_op:?} must be refused as an unknown variant, got: {error}"
            );
        }
        // "import" at least names a real variant (its request shape is
        // covered by the served admission tests, not by this wire check).
        let unknown_but_real = serde_json::json!({ "op": "import", "request": {} });
        let error = serde_json::from_value::<ConnectorPackOp>(unknown_but_real)
            .expect_err("an empty request body is still missing required fields");
        assert!(
            !error.to_string().contains("unknown variant"),
            "import IS a real pack-admission variant, got: {error}"
        );
    }

    /// R018: body bytes are read through `AgentComponent.Content` alone --
    /// `ConnectorPackOp` lists no body-read case, so a request naming one is
    /// refused at deserialization, before any handler runs.
    // spec: MEDULLA-TYPED-PACKS-R018
    #[test]
    fn pack_op_exposes_no_body_read_variant() {
        for body_read_op in ["body_read", "read_body"] {
            let wire = serde_json::json!({ "op": body_read_op, "request": {} });
            let error = serde_json::from_value::<ConnectorPackOp>(wire)
                .expect_err("no body-read variant exists for pack operations");
            assert!(
                error.to_string().contains("unknown variant"),
                "op {body_read_op:?} must be refused as an unknown variant, got: {error}"
            );
        }
    }
}
