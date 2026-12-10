//! Schema migration records (CONCEPT:MEDULLA-KG.query.register-each-user-table): the
//! per-table and catalog-wide schema versions, the ordered migration chains, replay
//! and OCC checks, and the validation a migration passes before it is applied.

use redb::ReadableTable;
use std::collections::HashSet;

use medulla_tables::migration::MigrationOutcome;
use medulla_tables::migration::SchemaMigration;
use medulla_tables::migration::SchemaMigrationApply;
use medulla_tables::migration::SchemaMigrationOperation;
use medulla_tables::migration::SchemaMigrationRecord;
use medulla_tables::migration::SecondaryIndexPolicy;
use medulla_tables::schema::Cell;
use medulla_tables::schema::TableConstraint;
use medulla_tables::schema::TableSchema;

use crate::ann_plan::AnnIndexPlan;
use crate::entries::get_schema_in;
use crate::entries::list_tables_in;
use crate::layout::decode_stored;
use crate::layout::map_err;
use crate::layout::SqlWrite;
use crate::layout::ANN_INDEXES;
use crate::layout::ROWS;
use crate::layout::SCHEMA_CATALOG_ORDER;
use crate::layout::SCHEMA_CATALOG_VERSIONS;
use crate::layout::SCHEMA_MIGRATIONS;
use crate::layout::SCHEMA_MIGRATION_ORDER;
use crate::layout::SCHEMA_VERSIONS;

/// Read a table's migration version through the current write transaction.  A
/// missing row is the compatibility value for a pre-migration store.
pub fn schema_version_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
) -> Result<u64, String> {
    let versions = wtx.open_table(SCHEMA_VERSIONS)?;
    let found = versions.get((tenant_scope, table)).map_err(map_err)?;
    Ok(found.map(|value| value.value()).unwrap_or(0))
}

fn schema_catalog_version_in(wtx: &SqlWrite<'_>, tenant_scope: &str) -> Result<u64, String> {
    let versions = wtx.open_table(SCHEMA_CATALOG_VERSIONS)?;
    let found = versions.get(tenant_scope).map_err(map_err)?;
    Ok(found.map(|value| value.value()).unwrap_or(0))
}

fn catalog_order_identity(table: &str, migration_id: &str) -> String {
    // NUL is excluded from both migration table/id components, so this remains
    // an unambiguous compact value in the redb order table.
    format!("{table}\0{migration_id}")
}

/// Refuse legacy `ALTER`/`DROP` on a table whose schema is governed by migrations.
pub fn ensure_legacy_schema_ddl_allowed_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
) -> Result<(), String> {
    let version = schema_version_in(wtx, tenant_scope, table)?;
    if version > 0 {
        return Err(format!(
            "table `{table}` has governed schema version {version}; use apply_schema_migration instead of legacy ALTER/DROP DDL"
        ));
    }
    Ok(())
}

/// `migration.validate()` plus the tenant-binding check, split out purely
/// to keep `apply_schema_migration_in`'s own CCN low.
pub fn validate_migration_identity_in(
    migration: &SchemaMigration,
    tenant_scope: &str,
) -> Result<(), String> {
    migration.validate()?;
    if migration.tenant_scope != tenant_scope {
        return Err(format!(
            "schema migration `{}` tenant binding mismatch: expected `{tenant_scope}`, got `{}`",
            migration.migration_id, migration.tenant_scope
        ));
    }
    Ok(())
}

/// The authoritative current schema/digest/version/catalog-version for
/// `migration.table`, read once so the OCC and replay checks below observe
/// a consistent snapshot.
pub fn resolve_current_schema_state_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    migration: &SchemaMigration,
) -> Result<(TableSchema, String, u64, u64), String> {
    let current = get_schema_in(wtx, &migration.table)?
        .ok_or_else(|| format!("table `{}` does not exist", migration.table))?;
    let current_digest = current.schema_digest()?;
    let current_version = schema_version_in(wtx, tenant_scope, &migration.table)?;
    let current_catalog_version = schema_catalog_version_in(wtx, tenant_scope)?;
    Ok((
        current,
        current_digest,
        current_version,
        current_catalog_version,
    ))
}

/// `Some(apply)` when `migration.migration_id` was already applied and the
/// current catalog state still matches its target (a safe idempotent
/// replay); `None` when this is a genuinely new migration to apply.
pub fn check_migration_replay_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    migration: &SchemaMigration,
    current_version: u64,
    current_digest: &str,
    current_catalog_version: u64,
) -> Result<Option<SchemaMigrationApply>, String> {
    let Some(record) = load_existing_migration_record_in(wtx, tenant_scope, migration)? else {
        return Ok(None);
    };
    validate_migration_replay_matches_current_state(
        &record,
        tenant_scope,
        migration,
        current_version,
        current_digest,
        current_catalog_version,
    )?;
    Ok(Some(SchemaMigrationApply {
        migration_id: migration.migration_id.clone(),
        schema_version: current_version,
        catalog_version: record.catalog_version,
        schema_digest: current_digest.to_string(),
        replayed: true,
    }))
}

fn load_existing_migration_record_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    migration: &SchemaMigration,
) -> Result<Option<SchemaMigrationRecord>, String> {
    let records = wtx.open_table(SCHEMA_MIGRATIONS)?;
    let found = records
        .get((
            tenant_scope,
            migration.table.as_str(),
            migration.migration_id.as_str(),
        ))
        .map_err(map_err)?;
    found
        .map(|value| {
            decode_stored::<SchemaMigrationRecord>(value.value(), "schema migration record")
        })
        .transpose()
}

fn validate_migration_replay_matches_current_state(
    record: &SchemaMigrationRecord,
    tenant_scope: &str,
    migration: &SchemaMigration,
    current_version: u64,
    current_digest: &str,
    current_catalog_version: u64,
) -> Result<(), String> {
    verify_migration_record(
        record,
        tenant_scope,
        &migration.table,
        migration.target_schema_version,
    )?;
    if record.migration != *migration {
        return Err(format!(
            "schema migration identity `{}` already exists with different immutable bytes",
            migration.migration_id
        ));
    }
    if current_version != migration.target_schema_version
        || current_digest != migration.target_schema_digest
    {
        return Err(format!(
            "schema migration replay `{}` found catalog state that does not match its target",
            migration.migration_id
        ));
    }
    if record.catalog_version > current_catalog_version {
        return Err(format!(
            "schema migration replay `{}` has a catalog version newer than the authoritative catalog",
            migration.migration_id
        ));
    }
    Ok(())
}

/// The OCC (STALE_SCHEMA_VERSION/STALE_SCHEMA_DIGEST) and ordering checks a
/// genuinely-new (non-replay) migration must pass before its operations are
/// applied.
pub fn verify_migration_occ_state_in(
    migration: &SchemaMigration,
    current: &TableSchema,
    current_version: u64,
    current_digest: &str,
) -> Result<(), String> {
    if migration.expected_schema_version != current_version {
        return Err(format!(
            "STALE_SCHEMA_VERSION: table `{}` expected {} but authoritative version is {}",
            migration.table, migration.expected_schema_version, current_version
        ));
    }
    if migration.expected_schema_digest != current_digest {
        return Err(format!(
            "STALE_SCHEMA_DIGEST: table `{}` expected {} but authoritative digest is {}",
            migration.table, migration.expected_schema_digest, current_digest
        ));
    }
    migration.validate_type_policies(current)?;
    if migration.target_schema_version != current_version.saturating_add(1) {
        return Err(format!(
            "schema migration `{}` is out of order: expected next version {}, got {}",
            migration.migration_id,
            current_version.saturating_add(1),
            migration.target_schema_version
        ));
    }
    Ok(())
}

/// Computes the next catalog version and confirms `migration`'s declared
/// target digest matches what its own operations would actually project,
/// plus the dependency/added-column validation that only makes sense
/// against that projection.
pub fn prepare_migration_projection_in(
    wtx: &SqlWrite<'_>,
    migration: &SchemaMigration,
    current: &TableSchema,
    current_catalog_version: u64,
) -> Result<u64, String> {
    let next_catalog_version = current_catalog_version
        .checked_add(1)
        .ok_or_else(|| "schema catalog version overflow".to_string())?;
    let projected = migration.projected_schema(current)?;
    if projected.schema_digest()? != migration.target_schema_digest {
        return Err(format!(
            "schema migration `{}` target digest does not match its operation projection",
            migration.migration_id
        ));
    }
    validate_migration_dependencies_in(wtx, current, migration)?;
    validate_added_columns_in(wtx, &migration.table, current, &projected, migration)?;
    Ok(next_catalog_version)
}

/// Confirms the migration's operations produced exactly its declared target
/// digest, and encodes the durable record -- but does not write it (see
/// `write_migration_commit_in`).
pub fn finalize_migration_record_in(
    wtx: &SqlWrite<'_>,
    migration: &SchemaMigration,
    next_catalog_version: u64,
) -> Result<(String, Vec<u8>), String> {
    let resulting = get_schema_in(wtx, &migration.table)?
        .ok_or_else(|| format!("table `{}` disappeared during migration", migration.table))?;
    let resulting_digest = resulting.schema_digest()?;
    if resulting_digest != migration.target_schema_digest {
        return Err(format!(
            "schema migration `{}` produced digest {}, expected {}",
            migration.migration_id, resulting_digest, migration.target_schema_digest
        ));
    }
    let record = SchemaMigrationRecord {
        migration: migration.clone(),
        outcome: MigrationOutcome::Applied,
        applied_schema_version: migration.target_schema_version,
        catalog_version: next_catalog_version,
    };
    let bytes = rmp_serde::to_vec_named(&record)
        .map_err(|error| format!("encode schema migration record: {error}"))?;
    Ok((resulting_digest, bytes))
}

/// Writes every durable side-effect of a successfully-applied migration:
/// the new schema version, the new catalog version, this migration's slot
/// in both ordered chains (each guarded against a concurrent claim), and
/// the migration record itself.
pub fn write_migration_commit_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    migration: &SchemaMigration,
    record_bytes: &[u8],
    next_catalog_version: u64,
) -> Result<(), String> {
    write_schema_and_catalog_version_in(
        wtx,
        tenant_scope,
        &migration.table,
        migration.target_schema_version,
        next_catalog_version,
    )?;
    claim_migration_order_slot_in(
        wtx,
        tenant_scope,
        &migration.table,
        migration.target_schema_version,
        &migration.migration_id,
    )?;
    claim_catalog_order_slot_in(
        wtx,
        tenant_scope,
        &migration.table,
        &migration.migration_id,
        next_catalog_version,
    )?;
    let mut records = wtx.open_table(SCHEMA_MIGRATIONS)?;
    records
        .insert(
            (
                tenant_scope,
                migration.table.as_str(),
                migration.migration_id.as_str(),
            ),
            record_bytes,
        )
        .map_err(map_err)?;
    Ok(())
}

fn write_schema_and_catalog_version_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    target_schema_version: u64,
    next_catalog_version: u64,
) -> Result<(), String> {
    {
        let mut versions = wtx.open_table(SCHEMA_VERSIONS)?;
        versions
            .insert((tenant_scope, table), target_schema_version)
            .map_err(map_err)?;
    }
    let mut versions = wtx.open_table(SCHEMA_CATALOG_VERSIONS)?;
    versions
        .insert(tenant_scope, next_catalog_version)
        .map_err(map_err)?;
    Ok(())
}

fn claim_migration_order_slot_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    target_schema_version: u64,
    migration_id: &str,
) -> Result<(), String> {
    let mut order = wtx.open_table(SCHEMA_MIGRATION_ORDER)?;
    if let Some(previous) = order
        .get((tenant_scope, table, target_schema_version))
        .map_err(map_err)?
    {
        return Err(format!(
            "concurrent schema migration claimed version {} as `{}`",
            target_schema_version,
            previous.value()
        ));
    }
    order
        .insert((tenant_scope, table, target_schema_version), migration_id)
        .map_err(map_err)?;
    Ok(())
}

fn claim_catalog_order_slot_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
    table: &str,
    migration_id: &str,
    next_catalog_version: u64,
) -> Result<(), String> {
    let mut order = wtx.open_table(SCHEMA_CATALOG_ORDER)?;
    if let Some(previous) = order
        .get((tenant_scope, next_catalog_version))
        .map_err(map_err)?
    {
        return Err(format!(
            "concurrent schema migration claimed catalog version {} as `{}`",
            next_catalog_version,
            previous.value()
        ));
    }
    let identity = catalog_order_identity(table, migration_id);
    order
        .insert((tenant_scope, next_catalog_version), identity.as_str())
        .map_err(map_err)?;
    Ok(())
}

/// Check that a stored migration record was applied for this tenant, table and schema version.
pub fn verify_migration_record(
    record: &SchemaMigrationRecord,
    tenant_scope: &str,
    table: &str,
    expected_version: u64,
) -> Result<(), String> {
    record.migration.validate()?;
    if record.outcome != MigrationOutcome::Applied {
        return Err(format!(
            "schema migration `{}` is not in Applied state",
            record.migration.migration_id
        ));
    }
    if record.migration.tenant_scope != tenant_scope
        || record.migration.table != table
        || record.applied_schema_version != record.migration.target_schema_version
        || record.migration.target_schema_version != expected_version
        || record.catalog_version == 0
    {
        return Err(format!(
            "schema migration `{}` has an invalid scope/table/version binding",
            record.migration.migration_id
        ));
    }
    Ok(())
}

/// A migration may not touch a column that THIS table's own `FOREIGN KEY`
/// constraints depend on, on either side of the reference.
fn validate_migration_local_fks(
    current: &TableSchema,
    migration: &SchemaMigration,
    affected: &HashSet<&str>,
) -> Result<(), String> {
    for constraint in current.constraints() {
        let TableConstraint::ForeignKey {
            columns,
            ref_table,
            ref_columns,
            ..
        } = constraint
        else {
            continue;
        };
        if columns
            .iter()
            .any(|column| affected.contains(column.as_str()))
        {
            return Err(format!(
                "schema migration `{}` affects local FOREIGN KEY columns; drop/rebind the FK explicitly first",
                migration.migration_id
            ));
        }
        if ref_table == &current.name
            && ref_columns
                .iter()
                .any(|column| affected.contains(column.as_str()))
        {
            return Err(format!(
                "schema migration `{}` affects referenced FOREIGN KEY columns; child constraints must be rebound explicitly first",
                migration.migration_id
            ));
        }
    }
    Ok(())
}

/// One child table's `FOREIGN KEY` constraints must not reference a column the
/// migration affects.
fn validate_migration_child_table_fks(
    current: &TableSchema,
    migration: &SchemaMigration,
    affected: &HashSet<&str>,
    child_table: &str,
    child_schema: &TableSchema,
) -> Result<(), String> {
    for constraint in child_schema.constraints() {
        let TableConstraint::ForeignKey {
            ref_table,
            ref_columns,
            ..
        } = constraint
        else {
            continue;
        };
        if ref_table == &current.name
            && ref_columns
                .iter()
                .any(|column| affected.contains(column.as_str()))
        {
            return Err(format!(
                "schema migration `{}` affects `{}` columns referenced by child table `{child_table}`",
                migration.migration_id, current.name
            ));
        }
    }
    Ok(())
}

/// The same conservative rule as [`validate_migration_local_fks`], applied to
/// every OTHER table that references `current`.
fn validate_migration_child_fks_in(
    wtx: &SqlWrite<'_>,
    current: &TableSchema,
    migration: &SchemaMigration,
    affected: &HashSet<&str>,
) -> Result<(), String> {
    for child_table in list_tables_in(wtx)? {
        let Some(child_schema) = get_schema_in(wtx, &child_table)? else {
            continue;
        };
        validate_migration_child_table_fks(
            current,
            migration,
            affected,
            &child_table,
            &child_schema,
        )?;
    }
    Ok(())
}

/// The current branch's built-in dependent catalog is pgvector ANN.  The same
/// conservative rule is used for scalar secondary indexes when that catalog is
/// present: a caller may acknowledge a coordinated rebuild, but this transaction
/// never silently drops or leaves a stale index behind.
fn validate_migration_ann_indexes_in(
    wtx: &SqlWrite<'_>,
    current: &TableSchema,
    migration: &SchemaMigration,
    affected: &HashSet<&str>,
) -> Result<(), String> {
    let indexes = wtx.open_table(ANN_INDEXES)?;
    for row in indexes.iter().map_err(map_err)? {
        let (_, value) = row.map_err(map_err)?;
        let index: AnnIndexPlan = decode_stored(value.value(), "ANN index")?;
        if index.table != current.name || !affected.contains(index.column.as_str()) {
            continue;
        }
        return Err(match migration.policy.secondary_indexes {
            SecondaryIndexPolicy::RejectAffected => format!(
                "schema migration `{}` affects indexed column `{}`; secondary index must be explicitly rebuilt",
                migration.migration_id, index.column
            ),
            SecondaryIndexPolicy::RebuildByCaller => format!(
                "schema migration `{}` acknowledged index rebuild, but the rebuild is not part of this atomic plan",
                migration.migration_id
            ),
        });
    }
    Ok(())
}

/// Check relationships and known local indexes before any row/catalog helper
/// mutates the write transaction.  The check is deliberately conservative:
/// changing a column participating in an FK is rejected because this bounded
/// migration API does not rewrite both sides atomically.  RLS is an external
/// authority; an affected plan must carry an explicit binding digest.
fn validate_migration_dependencies_in(
    wtx: &SqlWrite<'_>,
    current: &TableSchema,
    migration: &SchemaMigration,
) -> Result<(), String> {
    let affected: HashSet<&str> = migration
        .operations
        .iter()
        .flat_map(SchemaMigrationOperation::affected_columns)
        .collect();
    if !affected.is_empty() {
        validate_migration_local_fks(current, migration, &affected)?;
        validate_migration_child_fks_in(wtx, current, migration, &affected)?;
    }
    validate_migration_ann_indexes_in(wtx, current, migration, &affected)?;
    if migration.policy.require_rls_revalidation && migration.policy.rls_binding_digest.is_none() {
        return Err(format!(
            "schema migration `{}` requires an RLS binding digest",
            migration.migration_id
        ));
    }
    Ok(())
}

/// Adding a NOT NULL column without a default would make existing short rows
/// invalid.  Validate that condition before the first catalog write; the normal
/// `add_column_in` helper intentionally remains permissive for legacy SQL DDL.
fn validate_added_columns_in(
    wtx: &SqlWrite<'_>,
    table: &str,
    current: &TableSchema,
    projected: &TableSchema,
    migration: &SchemaMigration,
) -> Result<(), String> {
    if projected.columns().len() <= current.columns().len() {
        return Ok(());
    }
    let rows = wtx.open_table(ROWS)?;
    let added = &projected.columns()[current.columns().len()..];
    if added.iter().all(|column| column.nullable) {
        return Ok(());
    }
    for row in rows
        .range((table, 0u64)..=(table, u64::MAX))
        .map_err(map_err)?
    {
        let (_, value) = row.map_err(map_err)?;
        let cells: Vec<Cell> = decode_stored(value.value(), "row")?;
        if cells.len() < projected.columns().len() {
            return Err(format!(
                "schema migration `{}` adds a NOT NULL column to a table with existing rows; add it nullable, backfill, then tighten it in a separate migration",
                migration.migration_id
            ));
        }
    }
    Ok(())
}
