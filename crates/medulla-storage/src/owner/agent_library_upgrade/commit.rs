//! The one durable write of an inspected Agent Library, SemanticIndex, Rbac or
//! Kv layout.

use super::{
    successor, validate_census, validate_descriptor, validate_predecessor, AgentLibrarySource,
    JobsSource, UpgradeTarget, ValidatedOwnerLayoutUpgrade,
};
use crate::owner::registry::{
    predecessor_evidence, AGENT_COMPONENT_HEADS, AGENT_COMPONENT_KINDS, AGENT_COMPONENT_REVISIONS,
    CAPABILITY_REWARD, CONCEPT_IDS, CONCEPT_LINEAGE_EDGES, CONNECTOR_PACK_RELEASES,
    DECISION_RETRY_ALLOWANCES, KV_COLD, MCP_CATALOG_CONFIGS, MCP_CATALOG_SCOPES, RBAC_DATA_PRODUCT,
    RBAC_PROFILE_USE_GRANT, SEMANTIC_EMBEDDING_VERSION_TAGS, SEMANTIC_MODALITY_CHECKS,
    SEMANTIC_PROMOTION_VERDICTS, SEMANTIC_STAGE_RECEIPTS, TASK_DEAD_LETTERS, TASK_QUEUE_OLDEST,
    TASK_QUEUE_TOTALS,
};
use crate::owner::sql_checkpoint_upgrade::{
    begin_immediate_upgrade_write, read_upgrade_write_manifest, stage_upgrade_manifest,
};
use crate::owner::{validate_declared_tables_write, validate_manifest_write};
use crate::physical::manifest::OwnerManifest;
use crate::physical::root::{store_handle, validate_handle_write};
use crate::recovery::evidence::HashSnapshot;
use redb::{Database, WriteTransaction};
use std::fs::File;

pub(super) fn commit_upgrade(
    database: &Database,
    token: &ValidatedOwnerLayoutUpgrade,
    file: &File,
    target: UpgradeTarget,
) -> Result<OwnerManifest, String> {
    let write = begin_immediate_upgrade_write(database)?;
    validate_descriptor(token, file)?;
    validate_handle_write(&store_handle(token.source.incarnation.clone()), &write)?;
    validate_census(
        &token.source.manifest,
        target,
        write.list_tables().map_err(|error| error.to_string())?,
        write
            .list_multimap_tables()
            .map_err(|error| error.to_string())?,
    )?;
    let old = read_upgrade_write_manifest(&write)?;
    validate_predecessor(&old, target)?;
    if old != token.source.manifest
        || predecessor_evidence(
            HashSnapshot::Write(&write),
            target.layout(),
            target.predecessor().owner_tables,
        )? != token.source.evidence
    {
        return Err("owner predecessor changed before atomic upgrade".into());
    }
    let current = successor(&old, target)?;
    retire_predecessor_tables(&write, target)?;
    open_successor_tables(&write, target)?;
    stage_upgrade_manifest(&write, &current, "upgraded owner manifest")?;
    validate_manifest_write(&write, &current.physical_identity, target.layout())?;
    validate_declared_tables_write(&write, target.layout())?;
    validate_descriptor(token, file)?;
    write.commit().map_err(|error| error.to_string())?;
    Ok(current)
}

/// Delete, with its rows, every table the predecessor had and the current layout retired.
fn retire_predecessor_tables(
    write: &WriteTransaction,
    target: UpgradeTarget,
) -> Result<(), String> {
    if target == UpgradeTarget::Kv {
        write
            .delete_table(KV_COLD)
            .map_err(|error| error.to_string())?;
    }
    // The jobs successor stores every record in its machine shape under the new table name, so
    // the retired table is converted and then deleted (MEDULLA-CQ-ORCH-R811.4).
    if target == UpgradeTarget::Jobs(JobsSource::LegacyJobs) {
        crate::owner::jobs_upgrade::convert_job_rows(write)?;
    }
    Ok(())
}

fn open_successor_tables(write: &WriteTransaction, target: UpgradeTarget) -> Result<(), String> {
    match target {
        UpgradeTarget::AgentLibrary(source) => open_agent_library_tables(write, source)?,
        UpgradeTarget::SemanticIndex => open_promotion_tables(write)?,
        // Every Rbac generation ends at the current layout, so the grant table
        // (MEDULLA-DECISION-ENGINE-R036.106) and the data product table
        // (MEDULLA-TYPED-PACKS-R805.3) are created empty where the generation lacks them.
        UpgradeTarget::Rbac(_) => {
            write
                .open_table(RBAC_PROFILE_USE_GRANT)
                .map_err(|error| error.to_string())?;
            write
                .open_table(RBAC_DATA_PRODUCT)
                .map_err(|error| error.to_string())?;
        }
        // The Kv successor adds no table: the retired table is deleted above.
        UpgradeTarget::Kv => {}
        // Every Jobs generation ends at the current layout, so the two task-queue tables
        // (MEDULLA-INGEST-WORKER-R001.4.1) and the dead-letter table (R001.9) are created empty
        // for all of them. The record table of the job-machine generation is created by the
        // conversion above.
        UpgradeTarget::Jobs(_) => {
            write
                .open_table(TASK_QUEUE_TOTALS)
                .map_err(|error| error.to_string())?;
            write
                .open_table(TASK_QUEUE_OLDEST)
                .map_err(|error| error.to_string())?;
            write
                .open_table(TASK_DEAD_LETTERS)
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

/// Create, empty, the learned capability reward table.
fn open_capability_reward_table(write: &WriteTransaction) -> Result<(), String> {
    write
        .open_table(CAPABILITY_REWARD)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Create, empty, the known concept id and lineage edge tables.
fn open_concept_lineage_tables(write: &WriteTransaction) -> Result<(), String> {
    write
        .open_table(CONCEPT_IDS)
        .map_err(|error| error.to_string())?;
    write
        .open_table(CONCEPT_LINEAGE_EDGES)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Create, empty, every table the current Agent Library has that `source`
/// lacked. Every upgrade ends at the current layout, so the retry-allowance
/// table is created for all of them; each earlier table only for the
/// generations that predate it.
fn open_agent_library_tables(
    write: &WriteTransaction,
    source: AgentLibrarySource,
) -> Result<(), String> {
    if source == AgentLibrarySource::McpCatalog {
        write
            .open_table(MCP_CATALOG_CONFIGS)
            .map_err(|error| error.to_string())?;
        write
            .open_table(MCP_CATALOG_SCOPES)
            .map_err(|error| error.to_string())?;
    }
    if matches!(
        source,
        AgentLibrarySource::McpCatalog | AgentLibrarySource::ConceptLineage
    ) {
        open_concept_lineage_tables(write)?;
    }
    if source != AgentLibrarySource::RetryAllowances {
        open_capability_reward_table(write)?;
    }
    write
        .open_table(CONNECTOR_PACK_RELEASES)
        .map_err(|error| error.to_string())?;
    write
        .open_table(DECISION_RETRY_ALLOWANCES)
        .map_err(|error| error.to_string())?;
    // The index of the heads by kind is part of the library: it is filled here, from the heads
    // the file holds, and never served empty beside them.
    medulla_storage_recovery::row_upgrade::component_kinds::fill(
        write,
        AGENT_COMPONENT_HEADS,
        AGENT_COMPONENT_REVISIONS,
        AGENT_COMPONENT_KINDS,
    )
}

/// Create, empty, the four promotion-gate tables of the semantic index
/// (MEDULLA-UNIFIED-DATA-PLANE-R040.3).
fn open_promotion_tables(write: &WriteTransaction) -> Result<(), String> {
    write
        .open_table(SEMANTIC_MODALITY_CHECKS)
        .map_err(|error| error.to_string())?;
    write
        .open_table(SEMANTIC_STAGE_RECEIPTS)
        .map_err(|error| error.to_string())?;
    write
        .open_table(SEMANTIC_PROMOTION_VERDICTS)
        .map_err(|error| error.to_string())?;
    write
        .open_table(SEMANTIC_EMBEDDING_VERSION_TAGS)
        .map(|_| ())
        .map_err(|error| error.to_string())
}
