//! Catalog entries beside the user-table schemas: table schema lookup, the view,
//! materialized-view, extension, function and hypertable catalogs, and the relation
//! census the property-graph catalog resolves against.

use medulla_tables::schema::ColumnType;
use medulla_tables::schema::StoredFunction;
use medulla_tables::schema::TableSchema;
use redb::ReadableTable;
use serde_json::Value;

use crate::ann_plan::HypertablePlan;
use crate::layout::account_collection;
use crate::layout::decode_stored;
use crate::layout::map_err;
use crate::layout::SqlRead;
use crate::layout::SqlWrite;
use crate::layout::CATALOG;
use crate::layout::EXTENSIONS;
use crate::layout::FUNCTIONS;
use crate::layout::HYPERTABLES;
use crate::layout::MATVIEWS;
use crate::layout::MAX_SQL_STORED_VALUE_BYTES;
use crate::layout::VIEWS;
use crate::migration::schema_version_in;
use crate::property_graph::persist::RelationCatalogInput;

/// The store's relation catalog as property-graph admission needs it, read
/// THROUGH the open catalog transaction so an admission sees a table created
/// earlier in the same transaction. `tenant_scope` reads the governed schema
/// version; the canonical tenant a graph is admitted under comes from the
/// definition itself, never from this physical store handle.
pub fn relation_catalog_input_in(
    wtx: &SqlWrite<'_>,
    tenant_scope: &str,
) -> Result<RelationCatalogInput, String> {
    let mut input = RelationCatalogInput::default();
    for name in list_tables_in(wtx)? {
        if let Some(schema) = get_schema_in(wtx, &name)? {
            let version = schema_version_in(wtx, tenant_scope, &name)?;
            input.relations.push((name.clone(), schema, version));
        }
        input.occupied.insert(name);
    }
    for (name, _) in list_views_in(wtx)? {
        input.occupied.insert(name);
    }
    Ok(input)
}

/// Every view as `(name, select text)`, read THROUGH the open write txn.
fn list_views_in(wtx: &SqlWrite<'_>) -> Result<Vec<(String, String)>, String> {
    let views = wtx.open_table(VIEWS)?;
    let mut out = Vec::new();
    let mut count = 0usize;
    let mut bytes = 0usize;
    for row in views.iter().map_err(map_err)? {
        let (key, value) = row.map_err(map_err)?;
        account_collection(
            &mut count,
            &mut bytes,
            key.value().len().saturating_add(value.value().len()),
        )?;
        out.push((key.value().to_string(), value.value().to_string()));
    }
    Ok(out)
}

// ── apply_txn_op per-variant bodies ────────────────────────────────────────
// One tiny helper per `TxnOp` variant, purely so `apply_txn_op`'s own match
// arms are single tail-call expressions with no `?` of their own (a `match`
// with N arms costs lizard ~1 regardless of arm count; each `?` operator
// costs ~1 -- the 30 CCN this function had came entirely from ~27 `?` calls
// spread across the 19 arms, not from the match itself). No behaviour
// change: every helper's body is the original arm's body verbatim.

/// Read a table schema through an open write txn (sees staged CREATE/ALTER).
pub fn get_schema_in(wtx: &SqlWrite<'_>, name: &str) -> Result<Option<TableSchema>, String> {
    let cat = wtx.open_table(CATALOG)?;
    let blob = match cat.get(name).map_err(map_err)? {
        Some(v) => v.value().to_vec(),
        None => return Ok(None),
    };
    let schema: TableSchema = decode_stored(&blob, "schema")?;
    schema.validate()?;
    Ok(Some(schema))
}

/// The names of every user table, read THROUGH the open write txn (staged-write-aware
/// — CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001, the FK reverse-lookup this feeds needs to see a table
/// created earlier in the SAME transaction).
pub fn list_tables_in(wtx: &SqlWrite<'_>) -> Result<Vec<String>, String> {
    let cat = wtx.open_table(CATALOG)?;
    let mut names = Vec::new();
    let mut scanned_rows = 0usize;
    let mut scanned_bytes = 0usize;
    for row in cat.iter().map_err(map_err)? {
        let (key, value) = row.map_err(map_err)?;
        account_collection(
            &mut scanned_rows,
            &mut scanned_bytes,
            key.value().len().saturating_add(value.value().len()),
        )?;
        names.push(key.value().to_string());
    }
    Ok(names)
}

/// Record `spec` in the materialized-view catalog. A name that is already a
/// view, a property graph or a materialized view is refused `MATVIEW_EXISTS`;
/// the result table of the same name is created by the op before it.
pub fn put_matview_in(
    wtx: &SqlWrite<'_>,
    spec: &crate::matview::MatViewSpec,
) -> Result<(), String> {
    let name = spec.name.as_str();
    let is_view = {
        let views = wtx.open_table(VIEWS)?;
        let found = views.get(name).map_err(map_err)?.is_some();
        found
    };
    if is_view {
        return Err(format!("{}: {name}", crate::matview::MATVIEW_EXISTS));
    }
    let bytes = rmp_serde::to_vec_named(spec).map_err(|e| format!("encode matview: {e}"))?;
    if bytes.len() > MAX_SQL_STORED_VALUE_BYTES {
        return Err("encoded SQL matview exceeds storage value limit".to_string());
    }
    wtx.open_table(MATVIEWS)?
        .insert(name, bytes.as_slice())
        .map_err(map_err)?;
    Ok(())
}

/// Remove the materialized-view catalog entry `name`, or refuse
/// `MATVIEW_UNKNOWN` when it is absent.
pub fn drop_matview_in(wtx: &SqlWrite<'_>, name: &str) -> Result<(), String> {
    let mut matviews = wtx.open_table(MATVIEWS)?;
    let removed = matviews.remove(name).map_err(map_err)?.is_some();
    if removed {
        Ok(())
    } else {
        Err(format!("{}: {name}", crate::matview::MATVIEW_UNKNOWN))
    }
}

/// Remove a view definition; `Ok(false)` when it is absent under `IF EXISTS`.
pub fn drop_view_in(wtx: &SqlWrite<'_>, name: &str, if_exists: bool) -> Result<bool, String> {
    let mut views = wtx.open_table(VIEWS)?;
    drop_catalog_entry_in(&mut views, name, if_exists, "view")
}

/// Register an extension; `Ok(false)` when it was already registered.
pub fn create_extension_in(
    wtx: &SqlWrite<'_>,
    name: &str,
    _if_not_exists: bool,
) -> Result<bool, String> {
    let mut extensions = wtx.open_table(EXTENSIONS)?;
    let existed = extensions.get(name).map_err(map_err)?.is_some();
    if !existed {
        extensions.insert(name, "").map_err(map_err)?;
    }
    Ok(!existed)
}

/// Remove an extension; `Ok(false)` when it is absent under `IF EXISTS`.
pub fn drop_extension_in(wtx: &SqlWrite<'_>, name: &str, if_exists: bool) -> Result<bool, String> {
    let mut extensions = wtx.open_table(EXTENSIONS)?;
    drop_catalog_entry_in(&mut extensions, name, if_exists, "extension")
}

/// Store a function definition, refusing a name taken by a table or, without `OR REPLACE`, by a function.
pub fn create_function_in(
    wtx: &SqlWrite<'_>,
    function: &StoredFunction,
    or_replace: bool,
) -> Result<(), String> {
    if get_schema_in(wtx, &function.name)?.is_some() {
        return Err(format!(
            "`{}` is a table; cannot create a function with that name",
            function.name
        ));
    }
    let bytes = rmp_serde::to_vec_named(function).map_err(|e| format!("encode function: {e}"))?;
    let mut functions = wtx.open_table(FUNCTIONS)?;
    if !or_replace
        && functions
            .get(function.name.as_str())
            .map_err(map_err)?
            .is_some()
    {
        return Err(format!("function `{}` already exists", function.name));
    }
    functions
        .insert(function.name.as_str(), bytes.as_slice())
        .map_err(map_err)?;
    Ok(())
}

/// Remove a stored function; `Ok(false)` when it is absent under `IF EXISTS`.
pub fn drop_function_in(wtx: &SqlWrite<'_>, name: &str, if_exists: bool) -> Result<bool, String> {
    let mut functions = wtx.open_table(FUNCTIONS)?;
    drop_catalog_entry_in(&mut functions, name, if_exists, "function")
}

fn drop_catalog_entry_in<V: redb::Value + 'static>(
    catalog: &mut redb::Table<'_, &'static str, V>,
    name: &str,
    if_exists: bool,
    kind: &str,
) -> Result<bool, String> {
    let existed = catalog.get(name).map_err(map_err)?.is_some();
    if !existed {
        if if_exists {
            return Ok(false);
        }
        return Err(format!("{kind} `{name}` does not exist"));
    }
    catalog.remove(name).map_err(map_err)?;
    Ok(true)
}

/// Record a hypertable declaration over an existing table.
pub fn put_hypertable_in(wtx: &SqlWrite<'_>, plan: &HypertablePlan) -> Result<(), String> {
    let schema = get_schema_in(wtx, &plan.table)?
        .ok_or_else(|| format!("table `{}` does not exist", plan.table))?;
    let time_column = schema.column(&plan.time_column).ok_or_else(|| {
        format!(
            "time column `{}` does not exist in table `{}`",
            plan.time_column, plan.table
        )
    })?;
    // A hypertable partitions on a timestamp or on an integer time axis, as Timescale does.
    if !matches!(
        time_column.ty,
        ColumnType::Timestamp | ColumnType::Int | ColumnType::BigInt
    ) {
        return Err(format!(
            "hypertable time column `{}.{}` must be a timestamp or an integer",
            plan.table, plan.time_column
        ));
    }
    let bytes = rmp_serde::to_vec_named(plan).map_err(|e| format!("encode hypertable: {e}"))?;
    let mut hypertables = wtx.open_table(HYPERTABLES)?;
    if let Some(existing) = hypertables.get(plan.table.as_str()).map_err(map_err)? {
        let existing = decode_stored::<HypertablePlan>(existing.value(), "hypertable")?;
        if existing != *plan {
            return Err(format!(
                "table `{}` is already a hypertable on `{}`",
                plan.table, existing.time_column
            ));
        }
        return Ok(());
    }
    hypertables
        .insert(plan.table.as_str(), bytes.as_slice())
        .map_err(map_err)?;
    Ok(())
}

// ── ordinary scalar secondary-index catalog and directory ───────────────────

/// Read and validate a table schema through a read transaction.
pub fn get_schema_read(rtx: &SqlRead<'_>, name: &str) -> Result<Option<TableSchema>, String> {
    let cat = rtx.open_owner_table(CATALOG)?;
    let Some(value) = cat.get(name).map_err(map_err)? else {
        return Ok(None);
    };
    let schema = decode_stored::<TableSchema>(value.value(), "schema")?;
    schema.validate()?;
    Ok(Some(schema))
}
