//! The status answer in the form of release 3.3.5 (MEDULLA-CONTRACT-R081.5).
//!
//! The client of that release refuses a field and a warning code it does not know, and a
//! connector reads the status before every ingest. Each struct names exactly the fields of that
//! release, so a field added later never reaches it.

use serde::Serialize;

use super::{
    ConnectorPackStatus, McpCatalogSnapshotBinding, PackDispositionCounts, PackHeadView,
    PackImportReceipt, PackMemberCounts, PackProjectionState, PackWarning, PackWarningCode,
};
use medulla_method_contract::contract::{Digest256, ResourceId};

/// One connector's pack state, as release 3.3.5 answers it.
#[derive(Debug, Serialize)]
pub struct StatusForm335<'a> {
    schema_version: u16,
    tenant_id: &'a str,
    connector: &'a ResourceId,
    head: Option<HeadForm335<'a>>,
    members: PackMemberCounts,
    last_receipt: Option<ReceiptForm335<'a>>,
    warnings: Vec<&'a PackWarning>,
    importer: Option<&'a str>,
    projection: &'a PackProjectionState,
}

#[derive(Debug, Serialize)]
struct HeadForm335<'a> {
    binding_revision: u64,
    pack_digest: Digest256,
    catalog: &'a McpCatalogSnapshotBinding,
    server_contract_version: Option<&'a str>,
    server_package_version: &'a str,
    record_id: &'a str,
    visible_record_id: Option<&'a str>,
    committed_at_ms: u64,
}

#[derive(Debug, Serialize)]
struct ReceiptForm335<'a> {
    schema_version: u16,
    tenant_id: &'a str,
    connector: &'a ResourceId,
    binding_revision: u64,
    pack_digest: Digest256,
    catalog: &'a McpCatalogSnapshotBinding,
    previous_pack_digest: Option<Digest256>,
    record_id: &'a str,
    batch_id: &'a str,
    committed_version: u64,
    counts: &'a PackDispositionCounts,
    warnings: Vec<&'a PackWarning>,
    projection: &'a PackProjectionState,
}

impl<'a> From<&'a ConnectorPackStatus> for StatusForm335<'a> {
    fn from(status: &'a ConnectorPackStatus) -> Self {
        Self {
            schema_version: status.schema_version,
            tenant_id: &status.tenant_id,
            connector: &status.connector,
            head: status.head.as_ref().map(HeadForm335::from),
            members: status.members,
            last_receipt: status.last_receipt.as_ref().map(ReceiptForm335::from),
            warnings: known_warnings(status.warnings.as_slice()),
            importer: status.importer.as_deref(),
            projection: &status.projection,
        }
    }
}

impl<'a> From<&'a PackHeadView> for HeadForm335<'a> {
    fn from(head: &'a PackHeadView) -> Self {
        Self {
            binding_revision: head.binding_revision,
            pack_digest: head.pack_digest,
            catalog: &head.catalog,
            server_contract_version: head.server_contract_version.as_deref(),
            server_package_version: &head.server_package_version,
            record_id: &head.record_id,
            visible_record_id: head.visible_record_id.as_deref(),
            committed_at_ms: head.committed_at_ms,
        }
    }
}

impl<'a> From<&'a PackImportReceipt> for ReceiptForm335<'a> {
    fn from(receipt: &'a PackImportReceipt) -> Self {
        Self {
            schema_version: receipt.schema_version,
            tenant_id: &receipt.tenant_id,
            connector: &receipt.connector,
            binding_revision: receipt.binding_revision,
            pack_digest: receipt.pack_digest,
            catalog: &receipt.catalog,
            previous_pack_digest: receipt.previous_pack_digest,
            record_id: &receipt.record_id,
            batch_id: &receipt.batch_id,
            committed_version: receipt.committed_version,
            counts: &receipt.counts,
            warnings: known_warnings(receipt.warnings.as_slice()),
            projection: &receipt.projection,
        }
    }
}

fn known_warnings(warnings: &[PackWarning]) -> Vec<&PackWarning> {
    warnings.iter().filter(|row| known(row.code)).collect()
}

/// Whether release 3.3.5 has the warning code. A new code is named here before it compiles.
fn known(code: PackWarningCode) -> bool {
    match code {
        PackWarningCode::EmptyDescription
        | PackWarningCode::UnresolvedCapabilityIri
        | PackWarningCode::DuplicateShapeIri
        | PackWarningCode::UndecodableRecordReplaced => true,
        PackWarningCode::ExternalTermUnmapped
        | PackWarningCode::ProofDigestMismatch
        | PackWarningCode::ProofNotProven
        | PackWarningCode::ProverUnavailable
        | PackWarningCode::ProverBudgetExceeded
        | PackWarningCode::PromptNameMissing
        | PackWarningCode::TemplateNotDerived
        | PackWarningCode::TemplateBlocked
        | PackWarningCode::TemplateTightened => false,
    }
}
